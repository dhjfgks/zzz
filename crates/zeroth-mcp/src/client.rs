//! MCP 协议客户端：一台服务器一条连接，两种传输（stdio 子进程 /
//! Streamable HTTP），同步 JSON-RPC。握手 negotiate 协议版本，
//! `tools/list`（含分页）与 `tools/call` 是我们用到的全部方法。
//!
//! stdio 传输的坑（按 MCP 规范处理）：
//! - 消息以换行分隔、一行一条 JSON；服务器的 stderr 不是协议，
//!   捕获它只用来在拉起失败时给用户看尾巴。
//! - 服务器可能主动发请求（`ping`、`sampling/createMessage` 等）：
//!   `ping` 回空结果，其余回 `-32601`（方法不存在），读取不能被它们卡住。
//! - 响应按 `id` 配对，通知（无 `id`）跳过。

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::config::{HANDSHAKE_TIMEOUT, McpTransportConfig};

/// 我们请求的协议版本。服务器回什么我们就认什么（规范要求忽略不认识的字段）。
const PROTOCOL_VERSION: &str = "2025-03-26";
const CLIENT_NAME: &str = "zeroth";
const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 一条已握手的连接：所有请求串行化（stdio 本来就串行；HTTP 亦然，
/// 这样会话头的读写不需要额外的锁）。
#[derive(Debug)]
pub struct McpClient {
    inner: Mutex<Inner>,
}

#[derive(Debug)]
struct Inner {
    transport: Transport,
    next_id: i64,
    /// 本台服务器的单次请求默认超时。
    timeout: Duration,
}

#[derive(Debug)]
enum Transport {
    Stdio(StdioTransport),
    Http(HttpTransport),
}

#[derive(Debug)]
struct StdioTransport {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    stderr_tail: Arc<Mutex<Vec<String>>>,
}

#[derive(Debug)]
struct HttpTransport {
    client: reqwest::blocking::Client,
    url: String,
    headers: Vec<(String, String)>,
    session_id: Option<String>,
}

impl McpClient {
    /// 按配置建立传输（不握手；握手在 [`McpClient::initialize`]）。
    pub fn connect_transport(
        transport: &McpTransportConfig,
        timeout: Duration,
    ) -> Result<Self, String> {
        let transport = match transport {
            McpTransportConfig::Stdio {
                command,
                args,
                env,
                cwd,
            } => Transport::Stdio(StdioTransport::spawn(command, args, env, cwd.as_deref())?),
            McpTransportConfig::Http { url, headers } => {
                let client = reqwest::blocking::Client::builder()
                    .timeout(timeout.max(HANDSHAKE_TIMEOUT))
                    .build()
                    .map_err(|err| format!("build HTTP client: {err}"))?;
                Transport::Http(HttpTransport {
                    client,
                    url: url.clone(),
                    headers: headers.clone(),
                    session_id: None,
                })
            }
        };
        Ok(Self {
            inner: Mutex::new(Inner {
                transport,
                next_id: 0,
                timeout,
            }),
        })
    }

    /// `initialize` 握手 + `notifications/initialized`。
    pub fn initialize(&self) -> Result<Value, String> {
        let result = self.request_within(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": CLIENT_NAME, "version": CLIENT_VERSION }
            }),
            HANDSHAKE_TIMEOUT,
        )?;
        self.notify("notifications/initialized", json!({}));
        Ok(result)
    }

    /// `tools/list`，跟分页游标拉全。
    pub fn list_tools(&self) -> Result<Vec<Value>, String> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut params = json!({});
            if let Some(cursor) = &cursor {
                params["cursor"] = json!(cursor);
            }
            let page = self.request("tools/list", params)?;
            match page.get("tools").and_then(Value::as_array) {
                Some(items) => tools.extend(items.iter().cloned()),
                None => return Err("tools/list reply has no `tools` array".to_string()),
            }
            match page.get("nextCursor").and_then(Value::as_str) {
                Some(next) if !next.is_empty() => cursor = Some(next.to_string()),
                _ => return Ok(tools),
            }
        }
    }

    /// `tools/call`：返回原始结果对象（`content` / `isError` /
    /// `structuredContent`），文本化在上层（`registry`）做。
    pub fn call_tool(&self, name: &str, arguments: Value) -> Result<Value, String> {
        self.request(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
    }

    /// 服务器在握手里自报的信息（`serverInfo`），展示用。
    pub fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let timeout = self
            .inner
            .lock()
            .map(|g| g.timeout)
            .unwrap_or(HANDSHAKE_TIMEOUT);
        self.request_within(method, params, timeout)
    }

    fn request_within(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "MCP connection lock poisoned".to_string())?;
        guard.next_id += 1;
        let id = guard.next_id;
        let message = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        match &mut guard.transport {
            Transport::Stdio(stdio) => stdio.request(&message, id, timeout),
            Transport::Http(http) => http.request(&message, id, timeout),
        }
    }

    fn notify(&self, method: &str, params: Value) {
        let Ok(mut guard) = self.inner.lock() else {
            return;
        };
        let message = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        match &mut guard.transport {
            Transport::Stdio(stdio) => {
                let _ = stdio.send(&message);
            }
            Transport::Http(http) => {
                let _ = http.notify(&message);
            }
        }
    }

    /// stdio 子进程最近的 stderr 尾巴（拉起失败时拼进错误信息）。
    #[must_use]
    pub fn stderr_tail(&self) -> String {
        let Ok(guard) = self.inner.lock() else {
            return String::new();
        };
        match &guard.transport {
            Transport::Stdio(stdio) => stdio
                .stderr_tail
                .lock()
                .map(|lines| lines.join("\n"))
                .unwrap_or_default(),
            Transport::Http(_) => String::new(),
        }
    }
}

impl StdioTransport {
    fn spawn(
        command: &str,
        args: &[String],
        env: &[(String, String)],
        cwd: Option<&str>,
    ) -> Result<Self, String> {
        let mut cmd = Command::new(command);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in env {
            cmd.env(key, value);
        }
        if let Some(cwd) = cwd {
            cmd.current_dir(cwd);
        }
        let mut child = cmd
            .spawn()
            .map_err(|err| format!("spawn `{command}`: {err}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "spawned child has no stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "spawned child has no stdout".to_string())?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| "spawned child has no stderr".to_string())?;

        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        let stderr_tail = Arc::new(Mutex::new(Vec::<String>::new()));
        let tail = Arc::clone(&stderr_tail);
        std::thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if let Ok(mut lines) = tail.lock() {
                    lines.push(line);
                    if lines.len() > 20 {
                        lines.remove(0);
                    }
                }
            }
        });

        Ok(Self {
            child,
            stdin,
            lines: rx,
            stderr_tail,
        })
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        let mut text = serde_json::to_string(message).map_err(|err| err.to_string())?;
        text.push('\n');
        self.stdin
            .write_all(text.as_bytes())
            .map_err(|err| format!("write to MCP server: {err}"))?;
        self.stdin
            .flush()
            .map_err(|err| format!("flush to MCP server: {err}"))
    }

    fn request(&mut self, message: &Value, id: i64, timeout: Duration) -> Result<Value, String> {
        self.send(message)?;
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .ok_or_else(|| {
                    format!(
                        "timed out after {}s waiting for MCP reply",
                        timeout.as_secs()
                    )
                })?;
            let line = self
                .lines
                .recv_timeout(remaining)
                .map_err(|err| match err {
                    mpsc::RecvTimeoutError::Timeout => format!(
                        "timed out after {}s waiting for MCP reply",
                        timeout.as_secs()
                    ),
                    mpsc::RecvTimeoutError::Disconnected => {
                        "MCP server closed its stdout".to_string()
                    }
                })?;
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let value: Value = match serde_json::from_str(line) {
                Ok(value) => value,
                Err(_) => continue,
            };
            // 服务器主动请求（带 id 和 method）：回掉，别让读取循环卡死。
            if value.get("id").is_some() && value.get("method").is_some() {
                let method = value
                    .get("method")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let reply = if method == "ping" {
                    json!({ "jsonrpc": "2.0", "id": value["id"], "result": {} })
                } else {
                    json!({
                        "jsonrpc": "2.0", "id": value["id"],
                        "error": { "code": -32601, "message": format!("client does not handle `{method}`") }
                    })
                };
                let _ = self.send(&reply);
                continue;
            }
            // 通知（只有 method）：跳过。
            if value.get("method").is_some() {
                continue;
            }
            if value.get("id").and_then(Value::as_i64) != Some(id) {
                continue;
            }
            if let Some(error) = value.get("error") {
                let message = error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("MCP error");
                let code = error.get("code").and_then(Value::as_i64);
                return Err(match code {
                    Some(code) => format!("MCP error {code}: {message}"),
                    None => format!("MCP error: {message}"),
                });
            }
            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

impl Drop for StdioTransport {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl HttpTransport {
    fn post(
        &mut self,
        message: &Value,
        timeout: Duration,
    ) -> Result<reqwest::blocking::Response, String> {
        let mut request = self
            .client
            .post(&self.url)
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .timeout(timeout);
        for (key, value) in &self.headers {
            request = request.header(key.as_str(), value.as_str());
        }
        if let Some(session) = &self.session_id {
            request = request.header("Mcp-Session-Id", session.as_str());
        }
        let response = request
            .json(message)
            .send()
            .map_err(|err| format!("POST {}: {err}", self.url))?;
        if let Some(session) = response
            .headers()
            .get("Mcp-Session-Id")
            .and_then(|v| v.to_str().ok())
        {
            self.session_id = Some(session.to_string());
        }
        Ok(response)
    }

    fn request(&mut self, message: &Value, id: i64, timeout: Duration) -> Result<Value, String> {
        let response = self.post(message, timeout)?;
        let status = response.status();
        let content_type = response
            .headers()
            .get("Content-Type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        let body = response
            .text()
            .map_err(|err| format!("read MCP reply: {err}"))?;
        if !status.is_success() {
            let snippet: String = body.chars().take(300).collect();
            return Err(format!("MCP HTTP {status}: {snippet}"));
        }
        if content_type.contains("text/event-stream") {
            return parse_sse_for_id(&body, id)?
                .ok_or_else(|| "no reply with matching id in SSE stream".to_string());
        }
        let value: Value = serde_json::from_str(body.trim())
            .map_err(|err| format!("MCP reply is not JSON: {err}"))?;
        // 批量响应（数组）里按 id 找；单条直接看。
        let candidates: Vec<Value> = match &value {
            Value::Array(items) => items.clone(),
            other => vec![other.clone()],
        };
        for candidate in candidates {
            if candidate.get("id").and_then(Value::as_i64) != Some(id) {
                continue;
            }
            if let Some(error) = candidate.get("error") {
                let message = error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("MCP error");
                return Err(format!("MCP error: {message}"));
            }
            return Ok(candidate.get("result").cloned().unwrap_or(Value::Null));
        }
        Err("MCP reply id does not match request".to_string())
    }

    fn notify(&mut self, message: &Value) -> Result<(), String> {
        let response = self.post(message, HANDSHAKE_TIMEOUT)?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(format!("MCP HTTP {}", response.status()))
        }
    }
}

/// 从 SSE 文本里找 `id` 匹配的那条消息的 `result`；服务器回了 JSON-RPC
/// 错误则按错误上报（`Ok(None)` = 流里没有这条）。
fn parse_sse_for_id(body: &str, id: i64) -> Result<Option<Value>, String> {
    for line in body.lines() {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if value.get("id").and_then(Value::as_i64) != Some(id) {
            continue;
        }
        if let Some(error) = value.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("MCP error");
            return Err(format!("MCP error: {message}"));
        }
        return Ok(value.get("result").cloned());
    }
    Ok(None)
}
