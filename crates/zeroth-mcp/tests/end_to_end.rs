//! End-to-end MCP client tests: the stdio fixture server
//! (`tests/support/mcp_echo_server.py`) and a tiny HTTP MCP responder
//! built on a raw socket — no external crates, no network beyond
//! loopback (`docs/tools/mcp.md`).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::Duration;

use zeroth_mcp::McpRegistry;
use zeroth_mcp::config::{McpServerConfig, McpTransportConfig, parse_config};

fn fixture_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/support/mcp_echo_server.py")
}

fn stdio_config() -> McpServerConfig {
    McpServerConfig {
        name: "echo".to_string(),
        transport: McpTransportConfig::Stdio {
            command: "python3".to_string(),
            args: vec![fixture_script().to_string_lossy().into_owned()],
            env: Vec::new(),
            cwd: None,
        },
        enabled: true,
        timeout: Duration::from_secs(10),
    }
}

#[test]
fn stdio_server_handshake_lists_and_calls_tools() {
    if std::process::Command::new("python3")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("python3 unavailable; skipping stdio MCP test");
        return;
    }
    let (registry, notes) = McpRegistry::connect_all(vec![stdio_config()]);
    assert!(
        notes.iter().all(|note| !note.contains("failed")),
        "connect notes: {notes:?}"
    );
    assert!(!registry.is_empty());

    let specs = registry.specs();
    let names: Vec<&str> = specs
        .iter()
        .filter_map(|spec| spec["function"]["name"].as_str())
        .collect();
    assert!(
        names.contains(&"mcp__echo__echo"),
        "specs should offer the echo tool: {names:?}"
    );
    assert!(names.contains(&"mcp__echo__write"));

    // Read-only self-report drives the permission gate.
    assert!(registry.is_read_only("mcp__echo__echo"));
    assert!(!registry.is_read_only("mcp__echo__write"));

    let (text, is_error) = registry.call("mcp__echo__echo", r#"{"text":"hello mcp"}"#);
    assert!(!is_error, "echo call failed: {text}");
    assert!(text.contains("hello mcp"), "echo reply: {text}");

    let (text, is_error) = registry.call("mcp__echo__write", r#"{"text":"data"}"#);
    assert!(!is_error, "write call failed: {text}");
    assert!(text.contains("wrote: data"), "write reply: {text}");

    // A tool-level failure comes back as an error result, not a panic.
    let (text, is_error) = registry.call("mcp__echo__boom", "{}");
    assert!(is_error, "boom should report isError: {text}");
    assert!(text.contains("it broke"), "boom reply: {text}");

    // Unknown tool names are reported, never routed anywhere.
    let (text, is_error) = registry.call("mcp__echo__nope", "{}");
    assert!(is_error, "unknown tool should error: {text}");
}

#[test]
fn config_parsing_reads_stdio_http_and_skips_disabled_servers() {
    let text = r#"{
        "mcpServers": {
            "local": {
                "command": "python3",
                "args": ["server.py"],
                "env": {"TOKEN": "abc"}
            },
            "remote": {
                "type": "http",
                "url": "https://example.invalid/mcp",
                "headers": {"Authorization": "Bearer x"}
            },
            "off": {
                "command": "python3",
                "args": ["off.py"],
                "disabled": true
            },
            "broken": {
                "url": ""
            }
        }
    }"#;
    let (configs, notes) = parse_config(text, "test config");
    // JSON object iteration order is not part of the contract (it flips
    // with serde_json's `preserve_order` feature unification), so compare
    // as a set and look entries up by name.
    let mut names: Vec<&str> = configs.iter().map(|c| c.name.as_str()).collect();
    names.sort_unstable();
    // The disabled entry keeps its definition (marked not enabled) so
    // `/mcp` can show it; the broken one is dropped with a note.
    assert_eq!(names, ["local", "off", "remote"], "notes: {notes:?}");
    assert!(!notes.is_empty(), "the broken entry should leave a note");
    let by_name = |name: &str| {
        configs
            .iter()
            .find(|c| c.name == name)
            .expect("server present")
    };
    assert!(by_name("local").enabled, "local is enabled");
    assert!(!by_name("off").enabled, "off stays disabled");
    assert!(
        matches!(by_name("local").transport, McpTransportConfig::Stdio { .. }),
        "local is stdio"
    );
    assert!(
        matches!(by_name("remote").transport, McpTransportConfig::Http { .. }),
        "remote is HTTP"
    );
}

/// A one-connection-at-a-time HTTP MCP responder on loopback: answers
/// `initialize`, accepts the `initialized` notification with 202, then
/// serves `tools/list` and `tools/call` from the same fixtures as the
/// stdio script.
fn spawn_http_fixture() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    std::thread::spawn(move || {
        // initialize + initialized notification + tools/list + tools/call.
        for _ in 0..4 {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buf = [0u8; 8192];
            let read = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..read]);
            let body = request
                .split("\r\n\r\n")
                .nth(1)
                .unwrap_or_default()
                .to_string();
            let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            let method = parsed["method"].as_str().unwrap_or("");
            let id = parsed["id"].clone();
            let reply = |result: serde_json::Value| {
                let payload = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": result,
                })
                .to_string();
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                )
            };
            let response = match method {
                "initialize" => reply(serde_json::json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "http-fixture", "version": "0.1.0"},
                })),
                "notifications/initialized" => {
                    "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                }
                "tools/list" => reply(serde_json::json!({
                    "tools": [{
                        "name": "echo",
                        "description": "Echo the given text back.",
                        "inputSchema": {
                            "type": "object",
                            "properties": {"text": {"type": "string"}},
                            "required": ["text"],
                        },
                        "annotations": {"readOnlyHint": true},
                    }],
                })),
                "tools/call" => {
                    let text = parsed["params"]["arguments"]["text"]
                        .as_str()
                        .unwrap_or_default();
                    reply(serde_json::json!({
                        "content": [{"type": "text", "text": text}],
                    }))
                }
                _ => format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    2, "{}"
                ),
            };
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("http://{addr}/mcp")
}

#[test]
fn http_server_handshake_lists_and_calls_tools() {
    let url = spawn_http_fixture();
    let config = McpServerConfig {
        name: "remote".to_string(),
        transport: McpTransportConfig::Http {
            url,
            headers: Vec::new(),
        },
        enabled: true,
        timeout: Duration::from_secs(10),
    };
    let (registry, notes) = McpRegistry::connect_all(vec![config]);
    assert!(
        notes.iter().all(|note| !note.contains("failed")),
        "connect notes: {notes:?}"
    );
    assert!(registry.is_read_only("mcp__remote__echo"));
    let (text, is_error) = registry.call("mcp__remote__echo", r#"{"text":"over http"}"#);
    assert!(!is_error, "http echo call failed: {text}");
    assert!(text.contains("over http"), "http echo reply: {text}");
}
