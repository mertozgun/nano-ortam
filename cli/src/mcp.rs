use crate::request::{LIMIT, pin, run};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};
use std::process::ExitCode;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shell {
    command: String,
    #[serde(default)]
    stdin: String,
}

fn tools() -> Value {
    json!({"tools":[
        {
            "name":"shell",
            "description":"Run a fresh sh command in the assigned Linux computer, starting in /home/debian with DISPLAY=:99. Use this for files, tests and xdotool. Optional stdin supplies text to the command. Check exit code, stdout and stderr. After a connection failure, check the result before repeating work.",
            "inputSchema":{"type":"object","properties":{
                "command":{"type":"string","minLength":1},
                "stdin":{"type":"string"}
            },"required":["command"],"additionalProperties":false}
        },
        {
            "name":"screenshot",
            "description":"See the assigned computer's running desktop as a PNG. Ask the operator to start the desktop if unavailable.",
            "inputSchema":{"type":"object","properties":{},"additionalProperties":false}
        }
    ]})
}

fn text(message: &str, failed: bool) -> Value {
    json!({"isError":failed,"content":[{"type":"text","text":message}]})
}

fn call(host: &str, computer: &str, params: &Value) -> Option<Value> {
    let args = params.get("arguments");
    let name = params["name"].as_str()?;
    let result = match (name, args) {
        ("shell", Some(args @ Value::Object(_))) => {
            let Shell { command, stdin } = Shell::deserialize(args).ok()?;
            if command.is_empty() || command.contains('\0') {
                return None;
            }

            let cmd = [
                "exec",
                computer,
                "--",
                "env",
                "DISPLAY=:99",
                "sh",
                "-c",
                command.as_str(),
            ];
            run(Some(host), &cmd, stdin.as_bytes())
        }
        ("screenshot", args) if args.is_none_or(|a| a == &json!({})) => {
            run(Some(host), &["desktop", computer, "screen"], &[])
        }
        _ => return None,
    };
    let Ok(output) = result else {
        return Some(text(
            "Outcome unconfirmed. Check the computer before retrying.",
            true,
        ));
    };
    if name == "screenshot" && output.status.success() {
        if !output.stdout.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Some(text("Expected a PNG from the desktop.", true));
        }
        return Some(json!({"content":[{
            "type":"image","mimeType":"image/png","data":STANDARD.encode(output.stdout)
        }]}));
    }
    let result = json!({
        "code":output.status.code(),
        "stdout":String::from_utf8_lossy(&output.stdout),
        "stderr":String::from_utf8_lossy(&output.stderr)
    });
    Some(text(&result.to_string(), !output.status.success()))
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn reply(host: &str, computer: &str, initialized: &mut bool, line: &[u8]) -> Option<Value> {
    let Ok(request) = serde_json::from_slice::<Value>(line) else {
        return Some(error(&Value::Null, -32700, "Parse error"));
    };
    if request["jsonrpc"] != "2.0" || !request["method"].is_string() {
        return Some(error(&Value::Null, -32600, "Invalid request"));
    }
    let id = request.get("id")?;
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return Some(error(&Value::Null, -32600, "Invalid request ID"));
    }
    let params = &request["params"];
    let result = match request["method"].as_str()? {
        "ping" => json!({}),
        "initialize" if !*initialized && params["protocolVersion"].is_string() => {
            *initialized = true;
            let version = params["protocolVersion"]
                .as_str()
                .filter(|v| matches!(*v, "2024-11-05" | "2025-03-26" | "2025-06-18"))
                .unwrap_or("2025-11-25");
            json!({
                "protocolVersion": version,
                "capabilities": {"tools":{}},
                "serverInfo": {"name":"ortam","version":env!("CARGO_PKG_VERSION")},
                "instructions": format!("Work inside {computer}. Use the Ortam shell for project commands and files, and screenshot for its desktop. Local tools operate on a different machine.")
            })
        }
        "initialize" => return Some(error(id, -32602, "Invalid initialization")),
        _ if !*initialized => return Some(error(id, -32600, "Initialize first")),
        "tools/list" => tools(),
        "tools/call" => match call(host, computer, params) {
            Some(result) => result,
            None => return Some(error(id, -32602, "Invalid tool or arguments")),
        },
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

pub fn serve(host: String, computer: &str) -> Result<ExitCode> {
    crate::destination(&host)?;
    pin(computer)?;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut line = Vec::new();
    let mut initialized = false;
    loop {
        line.clear();
        let size = input
            .by_ref()
            .take(LIMIT as u64 + 1)
            .read_until(b'\n', &mut line)?;
        if size == 0 {
            return Ok(ExitCode::SUCCESS);
        }
        if size > LIMIT {
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            writeln!(
                output,
                "{}",
                error(&Value::Null, -32600, "MCP request too large")
            )?;
            continue;
        }
        ensure!(line.ends_with(b"\n"), "Incomplete MCP request");
        if let Some(value) = reply(&host, computer, &mut initialized, &line) {
            writeln!(output, "{value}")?;
            output.flush()?;
        }
    }
}
