//! HTTP transport bearer gate: a config with `http_token` set must refuse
//! unauthenticated and wrong-token requests with 401 + a bearer challenge,
//! and pass a correct token through to the MCP service. Also proves the
//! fail-closed config rule from the other side: a non-loopback bind without
//! a token never starts.

use std::time::Duration;

use anyhow::{Context, Result};

const TEST_CONFIG: &str = r#"
[pve]
host = "192.168.88.88"
token_id = "a"
token_value = "b"

[server]
http_bind = "127.0.0.1:0"
http_token = "test-secret-123"
"#;

/// Port-0 bind: the bridge writes the actually-bound port to a port file
/// (atomic replace) — stderr is buffered under pipes, so a supervisor must
/// not read the bind announcement from there.
fn spawn_http_bridge() -> Result<(u16, std::process::Child)> {
    let dir = tempfile::tempdir()?;
    let config_path = dir.path().join("pve-mcp.toml");
    let port_file = dir.path().join("http.port");
    std::fs::write(&config_path, TEST_CONFIG)?;
    let exe = env!("CARGO_BIN_EXE_pve-mcp");
    let mut child = std::process::Command::new(exe)
        .arg("--config")
        .arg(&config_path)
        .arg("--port-file")
        .arg(&port_file)
        .arg("http")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("spawning http bridge")?;
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        if std::time::Instant::now() > deadline {
            anyhow::bail!("http bridge did not report a port in time");
        }
        if let Ok(Some(status)) = child.try_wait() {
            anyhow::bail!("http bridge died early: {status:?}");
        }
        if let Ok(text) = std::fs::read_to_string(&port_file) {
            if let Ok(port) = text.trim().parse::<u16>() {
                if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                    return Ok((port, child));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Minimal HTTP/1.1 client for the gate tests (no extra dev-dep): send a
/// raw request over TCP, return (status_code, headers_text).
fn raw_request(port: u16, path: &str, auth: Option<&str>) -> Result<(u16, String)> {
    use std::io::{BufRead, BufReader, Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let auth_line = auth
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: 2\r\n{auth_line}\r\n{{}}",
    );
    stream.write_all(request.as_bytes())?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader.read_line(&mut status_line)?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .context("status line")?
        .parse()?;
    // Read headers.
    let mut headers = String::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" {
            break;
        }
        headers.push_str(&line);
    }
    // Drain any body so the connection closes cleanly.
    let mut body = String::new();
    let _ = reader.read_to_string(&mut body);
    Ok((status, headers))
}

#[test]
fn http_bearer_gate_401_and_pass_through() -> Result<()> {
    let (port, mut child) = spawn_http_bridge()?;

    // No token: 401 with the bearer challenge.
    let (status, headers) = raw_request(port, "/mcp", None)?;
    assert_eq!(status, 401, "no-token request must be refused");
    assert!(
        headers.to_lowercase().contains("www-authenticate: bearer"),
        "401 must carry a bearer challenge: {headers}"
    );

    // Wrong token: still 401.
    let (status, _) = raw_request(port, "/mcp", Some("wrong-token"))?;
    assert_eq!(status, 401, "wrong token must be refused");

    // Correct token: the gate passes through — the MCP service answers
    // (any non-401 status proves the gate accepted the credential).
    let (status, _) = raw_request(port, "/mcp", Some("test-secret-123"))?;
    assert_ne!(
        status, 401,
        "correct token must pass the gate (got {status})"
    );

    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}

#[test]
fn non_loopback_bind_without_token_refuses_to_start() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let config_path = dir.path().join("pve-mcp.toml");
    std::fs::write(
        &config_path,
        r#"
[pve]
host = "192.168.88.88"
token_id = "a"
token_value = "b"

[server]
http_bind = "0.0.0.0:8766"
"#,
    )?;
    let exe = env!("CARGO_BIN_EXE_pve-mcp");
    let output = std::process::Command::new(exe)
        .arg("--config")
        .arg(&config_path)
        .arg("http")
        .output()
        .context("running http bridge with bad config")?;
    assert!(
        !output.status.success(),
        "non-loopback bind without http_token must refuse to start"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("http_token") && stderr.contains("loopback"),
        "refusal must name the fix: {stderr}"
    );
    Ok(())
}
