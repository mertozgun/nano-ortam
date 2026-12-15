use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    process::{Command, Stdio},
};

#[test]
fn one_chat_one_computer() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join(".config/ortam");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("controller"), "lab\n").unwrap();
    let ssh = dir.path().join("ssh");
    fs::write(&ssh, r#"#!/bin/sh
set -eu
while [ "$1" != "--" ]; do shift; done
test "$2" = lab
echo changed > "$HOME/.config/ortam/controller"
case "$3" in
  *"'exec' 'dev@0123456789abcdef0123456789abcdef' '--' "*" 'scrot' '-'") printf '\211PNG\r\n\032\n';;
  *"'exec' 'dev@0123456789abcdef0123456789abcdef' '--' "*" 'cat'") /bin/cat; echo failed >&2; exit 7;;
  *) exit 99;;
esac
"#).unwrap();
    fs::set_permissions(ssh, fs::Permissions::from_mode(0o700)).unwrap();
    let client = |target: &str| {
        Command::new(env!("CARGO_BIN_EXE_ortam"))
            .env_clear()
            .env("HOME", dir.path())
            .env("PATH", format!("{}:/bin:/usr/bin", dir.path().display()))
            .args(["mcp", target])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    };
    assert!(!client("dev").wait_with_output().unwrap().status.success());
    let mut child = client("dev@0123456789abcdef0123456789abcdef");
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "invalid").unwrap();
    for mut message in [
        json!({"id":-1,"method":"tools/call","params":{"name":"shell","arguments":{"command":"cat"}}}),
        json!({"id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}),
        json!({"method":"notifications/initialized"}),
        json!({"id":"list","method":"tools/list"}),
        json!({"id":2,"method":"tools/call","params":{"name":"shell","arguments":{"command":"cat","computer":"other"}}}),
        json!({"id":3,"method":"tools/call","params":{"name":"shell","arguments":{"command":"cat","stdin":"hello\nworld"}}}),
        json!({"id":4,"method":"tools/call","params":{"name":"screenshot"}}),
        json!({"id":5,"method":"ping"}),
        json!({"id":6,"method":"tools/call","params":{"name":"screenshot","arguments":{"computer":"other"}}}),
        json!({"id":7,"method":"tools/call","params":{"name":"delete"}}),
        json!({"id":8,"method":"tools/call","params":{"name":"shell","arguments":["cat"]}}),
    ] {
        message["jsonrpc"] = json!("2.0");
        writeln!(input, "{message}").unwrap();
    }
    input
        .write_all(&vec![b'x'; ortam::request::LIMIT + 1])
        .unwrap();
    writeln!(input, "too large").unwrap();
    writeln!(input, "{}", json!({"jsonrpc":"2.0","id":9,"method":"ping"})).unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let raw = String::from_utf8(output.stdout).unwrap();
    let messages: Vec<Value> = raw
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(messages.len(), 13);
    assert_eq!(messages[0]["error"]["code"], -32700);
    assert_eq!(messages[1]["error"]["code"], -32600);
    let replies = &messages[2..];
    assert_eq!(replies[0]["result"]["capabilities"]["tools"], json!({}));
    assert_eq!(replies[1]["id"], "list");
    assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), 2);
    assert_eq!(replies[2]["error"]["code"], -32602);
    assert_eq!(replies[3]["result"]["isError"], true);
    let result: Value =
        serde_json::from_str(replies[3]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(
        result,
        json!({"code":7,"stdout":"hello\nworld","stderr":"failed\n"})
    );
    assert_eq!(
        replies[4]["result"]["content"][0],
        json!({"type":"image","mimeType":"image/png","data":"iVBORw0KGgo="})
    );
    assert_eq!(replies[5]["result"], json!({}));
    assert_eq!(replies[6]["error"]["code"], -32602);
    assert_eq!(replies[7]["error"]["code"], -32602);
    assert_eq!(replies[8]["error"]["code"], -32602);
    assert_eq!(replies[9]["error"]["code"], -32600);
    assert_eq!(replies[10]["result"], json!({}));
}
