use crate::{ChildGuard, fleet, session};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{Read, Seek, Write},
    os::unix::fs::PermissionsExt,
    process::{ExitCode, Stdio},
    sync::Mutex,
    thread,
};
use subtle::ConstantTimeEq;
use tiny_http_dh::{Header, Method, Request, Response, Server};

const LIMIT: usize = 12 * 1024 * 1024;
type Reply = (u16, Value);

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Encoding {
    #[default]
    Utf8,
    Base64,
}

impl Encoding {
    fn decode(&self, text: String) -> Result<Vec<u8>> {
        Ok(match self {
            Self::Utf8 => text.into_bytes(),
            Self::Base64 => STANDARD.decode(text)?,
        })
    }

    fn encode(&self, data: Vec<u8>) -> Result<String> {
        Ok(match self {
            Self::Utf8 => String::from_utf8(data)?,
            Self::Base64 => STANDARD.encode(data),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    name: String,
    memory: Option<u32>,
    cpus: Option<u32>,
    #[serde(default)]
    internet: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inspect {
    computer: String,
    #[serde(default)]
    live: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    computer: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CopyRequest {
    computer: String,
    name: String,
    request: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    computer: String,
    path: String,
    data: Option<String>,
    #[serde(default)]
    encoding: Encoding,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exec {
    computer: String,
    argv: Vec<String>,
    #[serde(default)]
    stdin: String,
    #[serde(default)]
    encoding: Encoding,
}

fn pin(value: &str) -> Result<()> {
    ensure!(session::target(value)?.1.is_some(), "expected NAME@ID");
    Ok(())
}

fn run(args: &[String], input: &[u8]) -> Result<std::process::Output> {
    let stdin = if input.is_empty() {
        Stdio::null()
    } else {
        let mut file = tempfile::tempfile()?;
        file.write_all(input)?;
        file.rewind()?;
        Stdio::from(file)
    };
    let mut child = ChildGuard(
        fleet::client_command(env::current_exe()?, fleet::controller()?.as_deref())
            .args(args)
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?,
    );
    let mut stderr = child.0.stderr.take().unwrap();
    let mut stdout = child.0.stdout.take().unwrap();
    let child = Mutex::new(child);
    let read = |pipe: &mut dyn Read| -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        if pipe.take(LIMIT as u64 + 1).read_to_end(&mut bytes).is_err() || bytes.len() > LIMIT {
            let _ = child.lock().unwrap().0.kill();
            anyhow::bail!("incomplete output");
        }
        Ok(bytes)
    };
    let (stdout, stderr) = thread::scope(|s| {
        let error = s.spawn(move || read(&mut stderr));
        (read(&mut stdout), error.join().unwrap())
    });
    let status = child.into_inner().unwrap().0.wait()?;
    Ok(std::process::Output {
        status,
        stdout: stdout?,
        stderr: stderr?,
    })
}

fn execute(op: &str, data: &[u8]) -> Result<Reply> {
    let mut args = vec![op.to_owned()];
    let mut input = Vec::new();
    let mut encoding = Encoding::Utf8;
    match op {
        "create" => {
            let config: Create = serde_json::from_slice(data)?;
            session::valid(&config.name)?;
            args = vec!["up".into(), config.name, "--new".into()];
            if let Some(m) = config.memory {
                args.extend(["--memory".into(), m.to_string()]);
            }
            if let Some(n) = config.cpus {
                args.extend(["--cpus".into(), n.to_string()]);
            }
            if config.internet {
                args.push("--internet".into());
            }
            args.push("--json".into());
        }
        "save" | "fork" => {
            let copy: CopyRequest = serde_json::from_slice(data)?;
            session::valid(&copy.name)?;
            args.extend([copy.computer, copy.name]);
            match (op, copy.request) {
                ("save", Some(key)) => {
                    session::valid(&key)?;
                    args.extend(["--request".into(), key]);
                }
                ("fork", None) => {}
                _ => anyhow::bail!("only save requires a request key"),
            }
            args.push("--json".into());
        }
        "inspect" => {
            let target: Inspect = serde_json::from_slice(data)?;
            session::target(&target.computer)?;
            args.push(target.computer);
            if target.live {
                args.push("--live".into());
            }
        }
        "up" | "suspend" | "stop" | "delete" => {
            let target: Target = serde_json::from_slice(data)?;
            args.push(target.computer);
            if op == "up" {
                args.push("--json".into());
            }
        }
        "read" | "write" => {
            let file: File = serde_json::from_slice(data)?;
            ensure!(
                !file.path.is_empty() && (op == "write") == file.data.is_some(),
                "invalid file request"
            );
            args.extend([file.computer, file.path]);
            encoding = file.encoding;
            if let Some(text) = file.data {
                input = encoding.decode(text)?;
            }
        }
        "exec" => {
            let command: Exec = serde_json::from_slice(data)?;
            ensure!(!command.argv.is_empty(), "missing argv");
            args.extend([command.computer, "--".into()]);
            args.extend(command.argv);
            encoding = command.encoding;
            input = encoding.decode(command.stdin)?;
        }
        _ => anyhow::bail!("unknown operation"),
    }
    if !matches!(op, "create" | "inspect") {
        pin(&args[1])?;
    }
    ensure!(args.iter().all(|v| !v.contains('\0')), "NUL argument");
    Ok(run(&args, &input)
        .and_then(|output| outcome(op, &args, encoding, output))
        .unwrap_or_else(|_| (502, json!({"error":"unconfirmed"}))))
}

fn outcome(
    op: &str,
    args: &[String],
    encoding: Encoding,
    output: std::process::Output,
) -> Result<Reply> {
    let code = output.status.code().context("interrupted")?;
    let out = output.stdout;
    if op == "exec" {
        let stdout = encoding.encode(out)?;
        let stderr = encoding.encode(output.stderr)?;
        return Ok((200, json!({"code":code,"stdout":stdout,"stderr":stderr})));
    }
    if matches!(op, "stop" | "suspend" | "delete" | "write" | "read") {
        ensure!(code == 0, "unconfirmed");
        return Ok((
            200,
            if op == "read" {
                json!({"data":encoding.encode(out)?})
            } else {
                json!({})
            },
        ));
    }
    let info: Value = serde_json::from_slice(&out)?;
    if op == "inspect" {
        match info["error"].as_str() {
            Some("missing") => return Ok((404, json!({"error":"missing"}))),
            Some("replaced") => return Ok((409, json!({"error":"replaced"}))),
            _ => {}
        }
    }
    let name = info["name"].as_str().context("missing name")?;
    let id = info["id"].as_str().context("missing ID")?;
    let computer = format!("{name}@{id}");
    pin(&computer)?;
    let expected = if matches!(op, "save" | "fork") {
        &args[2]
    } else {
        &args[1]
    };
    ensure!(expected == name || expected == &computer, "wrong computer");
    if code != 0 || !info["error"].is_null() {
        return Ok((502, json!({"error":"unconfirmed","computer":computer})));
    }
    let mut result = json!({"computer":computer});
    if op == "inspect" {
        for field in ["config", "state", "live"] {
            if let Some(value) = info.get(field) {
                result[field] = value.clone();
            }
        }
    }
    Ok((200, result))
}

fn handle(req: &mut Request, auth: &[u8]) -> Result<Reply> {
    let header = |key: &'static str| {
        req.headers()
            .iter()
            .find(|h| h.field.equiv(key))
            .map(|h| h.value.as_str())
            .unwrap_or("")
    };
    if !bool::from(auth.ct_eq(header("Authorization").as_bytes())) {
        return Ok((401, json!({"error":"unauthorized"})));
    }
    ensure!(
        req.method() == &Method::Post && header("Content-Type") == "application/json",
        "expected JSON POST"
    );
    let size = req.body_length().context("missing size")?;
    if size > LIMIT {
        return Ok((413, json!({"error":"too_large"})));
    }
    let mut data = vec![0; size];
    req.as_reader().read_exact(&mut data)?;
    let op = req.url().strip_prefix('/').context("missing operation")?;
    static COMMANDS: [Mutex<()>; 6] = [const { Mutex::new(()) }; 6];
    let _slot;
    if matches!(op, "exec" | "read" | "write") {
        let Some(slot) = COMMANDS.iter().find_map(|s| s.try_lock().ok()) else {
            return Ok((503, json!({"error":"busy"})));
        };
        _slot = slot;
    }
    Ok(call(op, &data))
}

fn invalid() -> Reply {
    (400, json!({"error":"invalid_request"}))
}

fn call(op: &str, data: &[u8]) -> Reply {
    if data.len() > LIMIT {
        return (413, json!({"error":"too_large"}));
    }
    if !data.trim_ascii_start().starts_with(b"{") {
        return invalid();
    }
    execute(op, data).unwrap_or_else(|_| invalid())
}

pub fn local(op: &str) -> Result<ExitCode> {
    let mut data = Vec::new();
    std::io::stdin()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut data)?;
    let (status, result) = call(op, &data);
    writeln!(std::io::stdout(), "{result}")?;
    Ok(if status == 200 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

pub fn serve(args: &[String]) -> Result<ExitCode> {
    let [path, opts @ ..] = args else {
        anyhow::bail!(session::SERVER)
    };
    let port = match opts {
        [] => 7744,
        [p] => p.parse::<u16>()?,
        _ => anyhow::bail!(session::SERVER),
    };
    ensure!(
        fs::metadata(path)?.permissions().mode() & 0o077 == 0,
        "token file must be private"
    );
    let token = fs::read_to_string(path)?;
    let token = token.trim();
    ensure!(
        token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()),
        "expected 64 hex digits"
    );
    let auth = format!("Bearer {token}");
    let server = Server::http(("127.0.0.1", port)).map_err(|e| anyhow::anyhow!("{e}"))?;
    println!("http://{}", server.server_addr());
    thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                for mut req in server.incoming_requests() {
                    let (status, body) =
                        handle(&mut req, auth.as_bytes()).unwrap_or_else(|_| invalid());
                    let _ = req.respond(
                        Response::from_string(body.to_string())
                            .with_status_code(status)
                            .with_header(
                                Header::from_bytes("Content-Type", "application/json").unwrap(),
                            ),
                    );
                }
            });
        }
    });
    Ok(ExitCode::SUCCESS)
}
