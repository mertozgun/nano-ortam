use anyhow::{Context, Result, ensure};
use curl::easy::{Easy, List};
use serde_json::{Value, json};
use std::{env, fs};

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [token_file, source, student] = args.as_slice() else {
        anyhow::bail!("expected TOKEN_FILE COURSE@ID STUDENT")
    };
    let token = fs::read_to_string(token_file)?;
    let mut headers = List::new();
    headers.append("Content-Type: application/json")?;
    headers.append(&format!("Authorization: Bearer {}", token.trim()))?;
    let mut http = Easy::new();
    http.proxy("")?;
    http.http_headers(headers)?;
    let mut post = |op: &str, body: Value| -> Result<Value> {
        http.url(&format!("http://127.0.0.1:7744/{op}"))?;
        http.post_fields_copy(&serde_json::to_vec(&body)?)?;
        let mut reply = Vec::new();
        {
            let mut request = http.transfer();
            request.write_function(|chunk| {
                reply.extend_from_slice(chunk);
                Ok(chunk.len())
            })?;
            request.perform()?;
        }
        let status = http.response_code()?;
        ensure!(status == 200, "{op} returned HTTP {status}");
        Ok(serde_json::from_slice(&reply)?)
    };

    let lab = post(
        "save",
        json!({
            "computer": source, "name": format!("lab-{student}"), "request": student
        }),
    )?;
    let computer = lab["computer"].as_str().context("missing computer ID")?;
    post("up", json!({"computer":computer}))?;
    let result = post(
        "exec",
        json!({
            "computer": computer,
            "argv": ["sh", "-ec", "if test -f lesson.txt; then cat lesson.txt; else echo 'First lesson'; fi"]
        }),
    )?;
    ensure!(result["code"] == 0, "check the lesson on {computer}");
    println!(
        "{computer} — {}",
        result["stdout"].as_str().context("missing output")?.trim()
    );
    Ok(())
}
