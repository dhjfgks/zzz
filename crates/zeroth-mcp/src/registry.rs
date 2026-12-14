//! 已连接的 MCP 服务器注册表：服务器名 + 工具名拼成模型看到的工具名
//! `mcp__<server>__<tool>`（与 Claude Code 的命名一致，模型在别处学过），
//! `tools/call` 的结果文本化为回给模型的输出。
//!
//! 只读判定：服务器工具注解 `annotations.readOnlyHint == true` 才算只读——
//! 它在权限门里决定“要不要弹批准框”。缺注解按不可信处理（默认需要批准），
//! 与内置工具的保守策略一致。

use serde_json::{Value, json};

use crate::client::McpClient;
use crate::config::McpServerConfig;

/// 工具名前缀：所有 MCP 工具以此开头（并行安全判定、权限门都靠它识别）。
pub const MCP_TOOL_PREFIX: &str = "mcp__";

/// 模型看到的工具名最大长度（多数供应商的工具名上限是 64）。
const MAX_TOOL_NAME: usize = 64;

/// 一台服务器暴露的一个工具（`tools/list` 的一条）。
#[derive(Debug, Clone)]
pub struct McpToolDef {
    /// 服务器名（配置里的键）。
    pub server: String,
    /// 服务器侧的原始工具名。
    pub name: String,
    /// 模型调用时用的全名：`mcp__<server>__<tool>`。
    pub full_name: String,
    pub description: String,
    /// 模型看到的参数 schema（服务器给的 `inputSchema`，规整过）。
    pub input_schema: Value,
    /// 服务器自报只读（`annotations.readOnlyHint`）。
    pub read_only_hint: bool,
}

/// 一台已连接的服务器。
#[derive(Debug)]
pub struct McpServer {
    pub config: McpServerConfig,
    /// 握手时服务器自报的 `serverInfo`（展示用）。
    pub server_info: Value,
    pub tools: Vec<McpToolDef>,
    client: McpClient,
}

impl McpServer {
    /// 连接并握手、拉工具列表；任一步失败返回错误文本（含 stderr 尾巴）。
    fn connect(config: McpServerConfig) -> Result<Self, String> {
        let client = McpClient::connect_transport(&config.transport, config.timeout)?;
        let server_info = client.initialize().map_err(|err| {
            let tail = client.stderr_tail();
            if tail.is_empty() {
                err.to_string()
            } else {
                format!("{err}\n--- server stderr ---\n{tail}")
            }
        })?;
        let listed = client.list_tools()?;
        let tools = listed
            .iter()
            .map(|item| decode_tool(&config.name, item))
            .collect();
        Ok(Self {
            config,
            server_info,
            tools,
            client,
        })
    }

    /// 调用本服务器的一个工具（按服务器侧原名）。
    pub fn call(&self, tool: &str, arguments: Value) -> Result<Value, String> {
        self.client.call_tool(tool, arguments)
    }

    /// 展示名：`name version` 或 `name`。
    #[must_use]
    pub fn display_name(&self) -> String {
        let name = self
            .server_info
            .get("serverInfo")
            .and_then(|info| info.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(&self.config.name);
        match self
            .server_info
            .get("serverInfo")
            .and_then(|info| info.get("version"))
            .and_then(Value::as_str)
        {
            Some(version) => format!("{name} {version}"),
            None => name.to_string(),
        }
    }
}

/// 全部已连接服务器的注册表。连接在启动时一次性完成（`connect_all`），
/// 之后只读（工具列表不会变），调用可并发（单台连接内部串行化）。
#[derive(Debug)]
pub struct McpRegistry {
    servers: Vec<McpServer>,
}

impl McpRegistry {
    /// 连接全部启用的服务器；单台失败记一条警告继续（不连累其余）。
    #[must_use]
    pub fn connect_all(configs: Vec<McpServerConfig>) -> (Self, Vec<String>) {
        let mut servers = Vec::new();
        let mut notes = Vec::new();
        for config in configs {
            if !config.enabled {
                notes.push(format!(
                    "MCP server `{}` is disabled in config",
                    config.name
                ));
                continue;
            }
            let name = config.name.clone();
            match McpServer::connect(config) {
                Ok(server) => {
                    let count = server.tools.len();
                    let name = server.config.name.clone();
                    servers.push(server);
                    notes.push(format!("MCP server `{name}` connected ({count} tools)"));
                }
                Err(err) => notes.push(format!("MCP server `{name}` failed to connect: {err}")),
            }
        }
        (Self { servers }, notes)
    }

    /// 空注册表（无任何服务器连上）。
    #[must_use]
    pub fn empty() -> Self {
        Self {
            servers: Vec::new(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }

    #[must_use]
    pub fn servers(&self) -> &[McpServer] {
        &self.servers
    }

    /// 全部工具的 function spec（喂给模型的工具目录那一段）。
    #[must_use]
    pub fn specs(&self) -> Vec<Value> {
        let mut specs = Vec::new();
        for server in &self.servers {
            for tool in &server.tools {
                specs.push(tool_spec(tool));
            }
        }
        specs
    }

    /// 按模型工具名找（服务器，工具定义）。
    #[must_use]
    pub fn find(&self, full_name: &str) -> Option<(&McpServer, &McpToolDef)> {
        let (server_name, tool_name) = parse_full_name(full_name)?;
        let server = self.servers.iter().find(|s| s.config.name == server_name)?;
        let tool = server.tools.iter().find(|t| t.name == tool_name)?;
        Some((server, tool))
    }

    /// 这个模型工具名是不是 MCP 只读工具（权限门的快路径）。
    #[must_use]
    pub fn is_read_only(&self, full_name: &str) -> bool {
        self.find(full_name)
            .is_some_and(|(_, tool)| tool.read_only_hint)
    }

    /// 执行一个 MCP 工具调用，返回（回给模型的文本，是否错误）。
    pub fn call(&self, full_name: &str, arguments: &str) -> (String, bool) {
        let Some((server, tool)) = self.find(full_name) else {
            return (format!("unknown MCP tool: {full_name}"), true);
        };
        let args: Value = if arguments.trim().is_empty() {
            json!({})
        } else {
            match serde_json::from_str(arguments) {
                Ok(value) => value,
                Err(err) => return (format!("invalid MCP tool arguments: {err}"), true),
            }
        };
        match server.call(&tool.name, args) {
            Ok(result) => format_call_result(&result),
            Err(err) => (format!("MCP tool {} failed: {err}", tool.full_name), true),
        }
    }

    /// `/mcp` 命令的状态清单行。
    #[must_use]
    pub fn status_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for server in &self.servers {
            lines.push(format!(
                "{} — {} tool{}",
                server.display_name(),
                server.tools.len(),
                if server.tools.len() == 1 { "" } else { "s" }
            ));
            for tool in &server.tools {
                let marker = if tool.read_only_hint {
                    "[read-only]"
                } else {
                    "[approval]"
                };
                lines.push(format!("  {} {marker}", tool.full_name));
            }
        }
        lines
    }
}

fn decode_tool(server: &str, item: &Value) -> McpToolDef {
    let name = item
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let title = item
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let description = item
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or(title)
        .to_string();
    let read_only_hint = item
        .get("annotations")
        .and_then(|a| a.get("readOnlyHint"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    McpToolDef {
        full_name: full_name(server, &name),
        server: server.to_string(),
        input_schema: normalize_schema(item.get("inputSchema")),
        name,
        description,
        read_only_hint,
    }
}

/// 把服务器的 `inputSchema` 规整成函数参数 schema：必须是对象类型，
/// 供应商不接受时至少给个空对象属性表。
fn normalize_schema(schema: Option<&Value>) -> Value {
    match schema {
        Some(value @ Value::Object(_)) => {
            let mut obj = value.as_object().cloned().unwrap_or_default();
            obj.entry("type".to_string())
                .or_insert_with(|| json!("object"));
            Value::Object(obj)
        }
        _ => json!({ "type": "object", "properties": {} }),
    }
}

fn tool_spec(tool: &McpToolDef) -> Value {
    let description = if tool.description.is_empty() {
        format!("[MCP:{}] {}", tool.server, tool.name)
    } else {
        format!("[MCP:{}] {}", tool.server, tool.description)
    };
    json!({
        "type": "function",
        "function": {
            "name": tool.full_name,
            "description": description,
            "parameters": tool.input_schema,
        }
    })
}

/// `mcp__<server>__<tool>`：两段都做字符清洗（只留 `[A-Za-z0-9_-]`，
/// 其余变 `_`），总长超限时截断并加哈希后缀保证唯一。
#[must_use]
pub fn full_name(server: &str, tool: &str) -> String {
    let mut name = format!("{MCP_TOOL_PREFIX}{}__{}", sanitize(server), sanitize(tool));
    if name.chars().count() > MAX_TOOL_NAME {
        let suffix = crate::config::fnv1a_hex(name.as_bytes());
        let keep = MAX_TOOL_NAME.saturating_sub(9);
        let truncated: String = name.chars().take(keep).collect();
        name = format!("{truncated}_{}", &suffix[..8]);
    }
    name
}

fn sanitize(part: &str) -> String {
    part.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

/// 拆 `mcp__<server>__<tool>`；格式不对返回 `None`。
/// 注意服务器名/工具名本身可能含 `__`，拆第一个分隔符，工具名再拼回去。
#[must_use]
pub fn parse_full_name(full_name: &str) -> Option<(&str, &str)> {
    let rest = full_name.strip_prefix(MCP_TOOL_PREFIX)?;
    let (server, tool) = rest.split_once("__")?;
    if server.is_empty() || tool.is_empty() {
        return None;
    }
    Some((server, tool))
}

/// `tools/call` 结果文本化：`content` 里的 text 块拼接；
/// 非文本块报个占位；只有 `structuredContent` 时用它；`isError` 如实上报。
#[must_use]
pub fn format_call_result(result: &Value) -> (String, bool) {
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut texts: Vec<String> = Vec::new();
    if let Some(blocks) = result.get("content").and_then(Value::as_array) {
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(text) = block.get("text").and_then(Value::as_str) {
                        texts.push(text.to_string());
                    }
                }
                Some(other) => texts.push(format!("[{other} content from MCP server omitted]")),
                None => texts.push(block.to_string()),
            }
        }
    }
    if texts.is_empty()
        && let Some(structured) = result.get("structuredContent")
        && !structured.is_null()
    {
        texts.push(
            serde_json::to_string_pretty(structured).unwrap_or_else(|_| structured.to_string()),
        );
    }
    (texts.join("\n"), is_error)
}
