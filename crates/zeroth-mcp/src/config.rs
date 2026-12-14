//! MCP 服务器配置：从用户配置 `~/.zeroth/mcp.json` 与项目配置 `.mcp.json`
//! 读取服务器定义（stdio 子进程或 HTTP 端点），以及项目配置的信任记录。
//!
//! 文件形状与 Claude Code 的 `.mcp.json` 兼容：
//!
//! ```json
//! { "mcpServers": {
//!     "local": { "command": "npx", "args": ["-y", "some-server"], "env": {} },
//!     "remote": { "url": "https://mcp.example.com/mcp", "headers": {} }
//! } }
//! ```
//!
//! 也接受 `{"servers": {...}}` 与顶层直接是名字映射的形状。值里的
//! `${VAR}` / `${VAR:-default}` 会在解析时展开（与 Claude Code 一致）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 一台 MCP 服务器的连接方式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpTransportConfig {
    /// 拉起子进程，用 stdio 走 JSON-RPC（换行分隔）。
    Stdio {
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        cwd: Option<String>,
    },
    /// Streamable HTTP：向 `url` POST JSON-RPC。
    Http {
        url: String,
        headers: Vec<(String, String)>,
    },
}

/// 一台服务器的完整定义（已展开环境变量、已剔除禁用的条目由调用方决定）。
#[derive(Debug, Clone)]
pub struct McpServerConfig {
    pub name: String,
    pub transport: McpTransportConfig,
    /// `false` 的服务器保留定义但不连接（`/mcp` 命令里能看到）。
    pub enabled: bool,
    /// 单次请求超时（握手用更短的上限，见 `client`）。
    pub timeout: Duration,
}

impl McpServerConfig {
    /// 配置的指纹：内容变了指纹就变，信任记录据此失效（改过命令必须重新审查）。
    #[must_use]
    pub fn fingerprint(&self) -> String {
        let mut text = self.name.clone();
        match &self.transport {
            McpTransportConfig::Stdio {
                command,
                args,
                env,
                cwd,
            } => {
                text.push('\n');
                text.push_str(command);
                for arg in args {
                    text.push('\n');
                    text.push_str(arg);
                }
                let mut pairs: Vec<&(String, String)> = env.iter().collect();
                pairs.sort();
                for (key, value) in pairs {
                    text.push('\n');
                    text.push_str(key);
                    text.push('=');
                    text.push_str(value);
                }
                if let Some(cwd) = cwd {
                    text.push('\n');
                    text.push_str(cwd);
                }
            }
            McpTransportConfig::Http { url, headers } => {
                text.push('\n');
                text.push_str(url);
                let mut pairs: Vec<&(String, String)> = headers.iter().collect();
                pairs.sort();
                for (key, value) in pairs {
                    text.push('\n');
                    text.push_str(key);
                    text.push('=');
                    text.push_str(value);
                }
            }
        }
        fnv1a_hex(text.as_bytes())
    }
}

/// FNV-1a 64 位哈希，十六进制输出。只用作“内容有没有变”的变更检测，
/// 不是密码学签名——信任存储在用户自己的配置目录里，本就可信。
#[must_use]
pub fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// 默认单次请求超时。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
/// 握手（initialize）超时：服务器拉起失败要快速暴露，而不是卡一分钟。
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);

fn expand_env(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let expr = &after[..end];
        let (name, fallback) = match expr.split_once(":-") {
            Some((name, fallback)) => (name, Some(fallback)),
            None => (expr, None),
        };
        match std::env::var(name) {
            Ok(v) => out.push_str(&v),
            Err(_) => {
                if let Some(fallback) = fallback {
                    out.push_str(fallback);
                }
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn string_list(value: Option<&serde_json::Value>) -> Vec<String> {
    match value {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(expand_env)
            .collect(),
        _ => Vec::new(),
    }
}

fn string_map(value: Option<&serde_json::Value>) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    if let Some(serde_json::Value::Object(map)) = value {
        for (key, val) in map {
            if let Some(val) = val.as_str() {
                pairs.push((key.clone(), expand_env(val)));
            }
        }
    }
    pairs
}

fn parse_entry(name: &str, entry: &serde_json::Value) -> Result<McpServerConfig, String> {
    if name.is_empty() {
        return Err("a server entry has no `name`".to_string());
    }
    let obj = entry
        .as_object()
        .ok_or_else(|| format!("server `{name}`: definition is not an object"))?;
    // `enabled: false` 或 Claude Code 惯用的 `disabled: true` 都算禁用。
    let enabled = match obj.get("enabled").and_then(serde_json::Value::as_bool) {
        Some(value) => value,
        None => !obj
            .get("disabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
    };
    let timeout = obj
        .get("timeout")
        .or_else(|| obj.get("timeout_secs"))
        .and_then(serde_json::Value::as_u64)
        .map(Duration::from_secs)
        .unwrap_or(DEFAULT_TIMEOUT);
    let url = obj
        .get("url")
        .or_else(|| obj.get("httpUrl"))
        .or_else(|| obj.get("endpoint"))
        .and_then(serde_json::Value::as_str);
    if let Some(url) = url {
        let url = expand_env(url);
        if url.is_empty() {
            return Err(format!("server `{name}`: url is empty after expansion"));
        }
        return Ok(McpServerConfig {
            name: name.to_string(),
            transport: McpTransportConfig::Http {
                url,
                headers: string_map(obj.get("headers")),
            },
            enabled,
            timeout,
        });
    }
    let command = obj
        .get("command")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            format!("server `{name}`: neither `command` (stdio) nor `url` (HTTP) is set")
        })?;
    let command = expand_env(command);
    if command.is_empty() {
        return Err(format!("server `{name}`: command is empty after expansion"));
    }
    Ok(McpServerConfig {
        name: name.to_string(),
        transport: McpTransportConfig::Stdio {
            command,
            args: string_list(obj.get("args")),
            env: string_map(obj.get("env")),
            cwd: obj
                .get("cwd")
                .and_then(serde_json::Value::as_str)
                .map(expand_env),
        },
        enabled,
        timeout,
    })
}

/// 解析一份 MCP 配置文件的文本，返回（服务器定义，逐条警告）。
/// 单台服务器写坏只跳过它并留警告，不连累其余。
#[must_use]
pub fn parse_config(text: &str, source: &str) -> (Vec<McpServerConfig>, Vec<String>) {
    let root: serde_json::Value = match serde_json::from_str(text) {
        Ok(root) => root,
        Err(err) => return (Vec::new(), vec![format!("{source}: invalid JSON: {err}")]),
    };
    let mut servers = Vec::new();
    let mut notes = Vec::new();
    let mut push = |name: &str, entry: &serde_json::Value| match parse_entry(name, entry) {
        Ok(config) => servers.push(config),
        Err(err) => notes.push(format!("{source}: {err}")),
    };

    let root_obj = root.as_object();
    let named_map = root_obj.and_then(|obj| {
        obj.get("mcpServers")
            .or_else(|| obj.get("servers"))
            .and_then(serde_json::Value::as_object)
    });
    if let Some(map) = named_map {
        for (name, entry) in map {
            push(name, entry);
        }
        return (servers, notes);
    }
    if let Some(array) = root_obj
        .and_then(|obj| obj.get("servers"))
        .and_then(serde_json::Value::as_array)
    {
        for entry in array {
            match entry.get("name").and_then(serde_json::Value::as_str) {
                Some(name) => push(name, entry),
                None => push("", entry),
            }
        }
        return (servers, notes);
    }
    // 顶层直接是名字 → 定义的映射（跳过下划线/美元开头的元信息键）。
    if let Some(obj) = &root_obj {
        for (name, entry) in obj.iter() {
            if name.starts_with('_') || name.starts_with('$') {
                continue;
            }
            push(name, entry);
        }
        return (servers, notes);
    }
    notes.push(format!("{source}: top level is not an object"));
    (servers, notes)
}

/// 读取并解析一个配置文件；文件不存在返回空（不是错误）。
#[must_use]
pub fn read_config(path: &Path) -> (Vec<McpServerConfig>, Vec<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_config(&text, &path.display().to_string()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => (Vec::new(), Vec::new()),
        Err(err) => (Vec::new(), vec![format!("{}: {err}", path.display())]),
    }
}

// ---------------------------------------------------------------- 信任存储

/// 项目 MCP 配置的信任记录文件：`~/.zeroth/mcp-trust.json`，
/// 形状 `{"projects": {"<配置文件绝对路径>": "<指纹>"}}`。
#[must_use]
pub fn trust_store_path(user_config_home: &Path) -> PathBuf {
    user_config_home.join("mcp-trust.json")
}

/// 读信任记录；文件缺失或损坏按空记录处理（宁可重新审查，不可误放行）。
#[must_use]
pub fn load_trust(path: &Path) -> BTreeMap<String, String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let Ok(root) = serde_json::from_str::<serde_json::Value>(&text) else {
        return BTreeMap::new();
    };
    let mut map = BTreeMap::new();
    if let Some(obj) = root.get("projects").and_then(serde_json::Value::as_object) {
        for (key, value) in obj {
            if let Some(value) = value.as_str() {
                map.insert(key.clone(), value.to_string());
            }
        }
    }
    map
}

/// 这份项目配置的当前指纹是否已在信任记录里（内容改过即失效）。
#[must_use]
pub fn is_trusted(trust: &BTreeMap<String, String>, config_path: &Path, fingerprint: &str) -> bool {
    trust.get(&config_path.display().to_string()) == Some(&fingerprint.to_string())
}

/// 把一份项目配置记为已信任（写回存储文件）。`user_config_home` 是
/// `~/.zeroth` 目录。
pub fn record_trust(
    user_config_home: &Path,
    config_path: &Path,
    fingerprint: &str,
) -> std::io::Result<()> {
    let path = trust_store_path(user_config_home);
    let mut trust = load_trust(&path);
    trust.insert(config_path.display().to_string(), fingerprint.to_string());
    let projects: serde_json::Map<String, serde_json::Value> = trust
        .into_iter()
        .map(|(k, v)| (k, serde_json::Value::String(v)))
        .collect();
    let root = serde_json::json!({ "projects": projects });
    let text = serde_json::to_string_pretty(&root).unwrap_or_default();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)
}

/// 一份配置里全部启用服务器的合成指纹（信任审查的对象：整份文件）。
#[must_use]
pub fn config_fingerprint(servers: &[McpServerConfig]) -> String {
    let joined: Vec<String> = servers.iter().map(McpServerConfig::fingerprint).collect();
    fnv1a_hex(joined.join("\n").as_bytes())
}
