//! MCP（Model Context Protocol）客户端：连接外部 MCP 服务器
//! （stdio 子进程 / Streamable HTTP），把它们的工具以
//! `mcp__<server>__<tool>` 命名注入 agent 的工具目录并执行。
//!
//! 分三层：
//! - [`config`]：配置文件解析（用户 `~/.zeroth/mcp.json` + 项目 `.mcp.json`）
//!   与项目配置的信任记录。
//! - [`client`]：单台连接的 JSON-RPC（握手 / 工具列表 / 调用）。
//! - [`registry`]：多台服务器的注册表：全名生成、`tools/call` 文本化、
//!   function spec 生成、只读标注（权限门用）。
//!
//! 信任边界：用户配置直接生效；项目配置里的命令只有在用户审查并信任
//! （见 [`config`] 的信任记录）后才拉起——仓库里放一个 `.mcp.json`
//! 不能在打开项目时就跑任意命令。

pub mod client;
pub mod config;
pub mod registry;

pub use client::McpClient;
pub use config::{
    McpServerConfig, McpTransportConfig, config_fingerprint, is_trusted, load_trust, parse_config,
    read_config, record_trust, trust_store_path,
};
pub use registry::{
    MCP_TOOL_PREFIX, McpRegistry, McpServer, McpToolDef, full_name, parse_full_name,
};

use std::path::Path;

/// 一次启动的完整加载：读用户配置（直接生效）与项目配置（需已信任），
/// 逐台连接，返回（注册表，逐条说明）。任何单步失败都只记说明，
/// 永不中断启动——MCP 是增益，不是前置条件。
///
/// `project_trusted` 由调用方按信任存储算好（见 [`config::is_trusted`]）。
#[must_use]
pub fn load_registry(
    user_config: Option<&Path>,
    project_config: Option<&Path>,
    project_trusted: bool,
) -> (McpRegistry, Vec<String>) {
    let mut configs: Vec<McpServerConfig> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    if let Some(path) = user_config {
        let (mut user_servers, mut user_notes) = read_config(path);
        notes.append(&mut user_notes);
        configs.append(&mut user_servers);
    }

    if let Some(path) = project_config {
        let (project_servers, mut project_notes) = read_config(path);
        notes.append(&mut project_notes);
        if project_servers.is_empty() {
            // 没有服务器定义时（含文件不存在）不需要信任。
        } else if project_trusted {
            configs.extend(project_servers);
        } else {
            notes.push(format!(
                "project MCP config {} is not trusted yet; its {} server(s) were not started \
                 (run /mcp trust to review and enable them)",
                path.display(),
                project_servers.len()
            ));
        }
    }

    let (registry, mut connect_notes) = McpRegistry::connect_all(configs);
    notes.append(&mut connect_notes);
    (registry, notes)
}

/// 项目 `.mcp.json` 是否已被用户信任（`docs/tools/mcp.md`）：读项目配置算
/// 指纹，与记录比对。没有服务器定义时返回 `false`——没有东西要启动，
/// 信任只在有服务器时才有意义。
#[must_use]
pub fn project_mcp_trusted(user_config_home: &Path, project_config: &Path) -> bool {
    let (servers, _) = config::read_config(project_config);
    if servers.is_empty() {
        return false;
    }
    let trust = config::load_trust(&config::trust_store_path(user_config_home));
    config::is_trusted(
        &trust,
        project_config,
        &config::config_fingerprint(&servers),
    )
}
