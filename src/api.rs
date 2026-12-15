use crate::session;
use anyhow::{Context, Result, ensure};
use ortam::request::{LIMIT, Reply, call, invalid};
use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt, process::ExitCode, sync::Mutex, thread};
use subtle::ConstantTimeEq;
use tiny_http_dh::{Header, Method, Request, Response, Server};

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
    Ok(call(op, &data, Ok(None)))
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
