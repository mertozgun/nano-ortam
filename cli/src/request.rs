use crate::ChildGuard;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env,
    io::{Read, Seek, Write},
    process::{ExitCode, Stdio},
    sync::Mutex,
    thread,
};
pub const LIMIT: usize = 12 * 1024 * 1024;
pub type Reply = (u16, Value);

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

pub(crate) fn pin(value: &str) -> Result<()> {
    ensure!(crate::target(value)?.1.is_some(), "expected NAME@ID");
    Ok(())
}

pub(crate) fn run(
    host: Option<&str>,
    args: &[impl AsRef<std::ffi::OsStr>],
    input: &[u8],
) -> Result<std::process::Output> {
    let stdin = if input.is_empty() {
        Stdio::null()
    } else {
        let mut file = tempfile::tempfile()?;
        file.write_all(input)?;
        file.rewind()?;
        Stdio::from(file)
    };
    let mut child = ChildGuard(
        crate::client_command(env::current_exe()?, host)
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

fn execute(op: &str, data: &[u8], host: Result<Option<String>>) -> Result<Reply> {
    let mut args = vec![op.to_owned()];
    let mut input = Vec::new();
    let mut encoding = Encoding::Utf8;
    match op {
        "create" => {
            let config: Create = serde_json::from_slice(data)?;
            crate::valid(&config.name)?;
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
            crate::valid(&copy.name)?;
            args.extend([copy.computer, copy.name]);
            match (op, copy.request) {
                ("save", Some(key)) => {
                    crate::valid(&key)?;
                    args.extend(["--request".into(), key]);
                }
                ("fork", None) => {}
                _ => anyhow::bail!("only save requires a request key"),
            }
            args.push("--json".into());
        }
        "inspect" => {
            let target: Inspect = serde_json::from_slice(data)?;
            crate::target(&target.computer)?;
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
    Ok(host
        .and_then(|host| run(host.as_deref(), &args, &input))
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

pub fn invalid() -> Reply {
    (400, json!({"error":"invalid_request"}))
}

pub fn call(op: &str, data: &[u8], host: Result<Option<String>>) -> Reply {
    if data.len() > LIMIT {
        return (413, json!({"error":"too_large"}));
    }
    if !data.trim_ascii_start().starts_with(b"{") {
        return invalid();
    }
    execute(op, data, host).unwrap_or_else(|_| invalid())
}

pub fn local(op: &str, host: Result<Option<String>>) -> Result<ExitCode> {
    let mut data = Vec::new();
    std::io::stdin()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut data)?;
    let (status, result) = call(op, &data, host);
    writeln!(std::io::stdout(), "{result}")?;
    Ok(if status == 200 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
