//! 真正的工具执行器——实际运行 `bash` 命令、并为模型的工具调用读写文件系统的
//! I/O 边界（见 `docs/tools/tools.md`）。它所包裹的纯核心（参数解析、编辑引擎、
//! 读取格式化、diff）位于 [`zeroth_tools`]。
//!
//! 与 `main.rs`/`term.rs` 一样的边界代码：进程/文件 I/O 通过手动和
//! `scripts/smoke.sh` 验证，而确定性的文件操作（读/写/编辑往返）
//! 在临时文件上有针对性的测试。

use crate::background::{BackgroundRegistry, BgOrigin};
use crate::stream::CancelToken;
use zeroth_tools::{self, ToolCallRequest, ToolOutcome};

pub use zeroth_tools::ToolProgress;
pub use zeroth_tools_bash::{
    KILL_GRACE, background_handoff_text, background_launch_text, tty_background_launch_text,
    tty_handoff_text,
};
use zeroth_tools_bash::{run_bash, run_list, run_session_tool};

/// 运行模型的工具调用。生产环境由 [`RealToolExecutor`] 实现，
/// 在 agent-loop 测试中由 fake 实现。
pub trait ToolExecutor {
    /// 执行一次工具调用，返回面向模型的结果。绝不 panic——每个失败都会变成一个
    /// 非 ok 的 [`ToolOutcome`]，模型读取后可以从中恢复。
    ///
    /// `on_output` 是工具**实时输出**（[`ToolProgress`]）的接收端：
    /// 流式工具（`bash`、`bash_session`）在命令运行时调用它，
    /// 因此 TUI 可以持续跟踪运行中的 cell（通过
    /// [`ToolScreen`](crate::stream::StreamEvent::ToolScreen) 呈现；见
    /// `docs/ui/tool-streaming.md`）。一次性产出结果的工具
    /// （`read`/`write`/`edit`）则从不调用它——完整结果仍会
    /// 在返回的 [`ToolOutcome`] 中带回。
    fn execute(
        &self,
        call: &ToolCallRequest,
        cancel: &CancelToken,
        on_output: &mut dyn FnMut(ToolProgress<'_>),
    ) -> ToolOutcome;
}

/// 真正的执行器：在 `sh -c` 下运行命令，并在应用的工作目录中操作文件系统。
/// 无状态——路径基于进程 cwd 解析，与 `!` shell 相同的信任模型
/// （`docs/input/shell-command.md`）。附加的 [`BackgroundRegistry`] 会启用
/// `run_in_background` 以及 `bash` 的 Ctrl+B 交接（见
/// `docs/tools/background.md`）；没有它时，这些会解析为可恢复错误/不可用。
#[derive(Debug, Clone, Default)]
pub struct RealToolExecutor {
    background: Option<BackgroundRegistry>,
    /// 当此执行器运行某个 **subagent** 的工具调用时，该 subagent 就是启动者
    /// （`docs/agents/agent-tool.md`）：它的 `run_in_background` 启动会把这个
    /// origin 带入共享 shell 列表，而 Ctrl+B 锁存保持不变
    /// （交接属于主回合的前台命令——subagent 并发的 `bash` 绝不能抢走它）。
    bg_origin: Option<BgOrigin>,
    /// 终端分离辅助程序（`crate::subprocess`）：TUI 自身的二进制文件，
    /// 在 `setsid` 二进制缺失时作为 re-exec 回退层级使用
    /// （macOS、最小化镜像）——这样 `bash` 子进程运行时**没有
    /// 控制终端**，`/dev/tty` 密码提示（`sudo`）会快速失败，
    /// 而不是劫持 TUI。`None`（测试、没有该钩子的嵌入方）
    /// 只会缩短层级链。
    detach_helper: Option<std::path::PathBuf>,
    /// 搜索规则及其冷却状态（当边界附加了它们时）——`web_search` 遍历、
    /// `web_fetch` 借助它们救援（`docs/tools/web-search.md`）。
    /// 在从未附加它们的运行中为 `None`，此时这些工具也不会被提供。
    #[cfg(feature = "web-tools")]
    web: Option<std::sync::Arc<zeroth_web::web::walk::Search>>,
    /// 当前模型的图像输入支持（`ModelConfig::vision`）：
    /// `Some(false)` 会让图像 `read` 作为可恢复错误失败，
    /// 而不是附上 provider 会连同整个回合一起拒绝的像素
    /// （`docs/tools/tools.md`）。`None`/`Some(true)` 正常附加。
    vision: Option<bool>,
    /// 工具运行所在的目录——会话的 `/cd` 句柄
    /// （`docs/state/change-directory.md`）。`None` 表示进程 cwd，
    /// 这也是每个单元测试以及从未执行过 `/cd` 的会话所得到的值。
    work_dir: Option<zeroth_fs::workdir::WorkDir>,
    /// 本次运行的工具认为自己在何处：驱动它的客户端、它们工作的目录，
    /// 以及提示是否会阻止它们。需要宿主所缺能力的工具会以可恢复方式失败，
    /// 而不是根据客户端类型分支。
    host: zeroth_tools::host::ToolHost,
    /// Rollout root for `session_search`; `None` = spec not offered.
    session_root: Option<std::path::PathBuf>,
    /// 已连接的 MCP 服务器（`docs/tools/mcp.md`）：`mcp__*` 调用按完整名
    /// 路由到对应服务器。`None` 时这些工具不可达——后端也从不提供它们的
    /// 规格（`sync_tool_specs` 只在注册表非空时注入）。
    #[cfg(feature = "mcp")]
    mcp: Option<std::sync::Arc<zeroth_mcp::McpRegistry>>,
}

impl RealToolExecutor {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 附加共享的后台注册表（生产路径——`main.rs` 将其贯穿到后端）。
    /// 见 `docs/tools/background.md`。
    #[must_use]
    pub fn with_background(mut self, registry: BackgroundRegistry) -> Self {
        self.background = Some(registry);
        self
    }

    /// 将此执行器的后台启动归属到 **subagent**
    /// （`docs/agents/agent-tool.md`）：它的 `run_in_background` shell 会加入同一个
    /// 共享列表——叠加进页脚计数——并标记为启动者，
    /// 而 Ctrl+B 交接锁存保持不变（它属于主回合的前台命令）。
    #[must_use]
    pub fn with_background_origin(mut self, origin: BgOrigin) -> Self {
        self.bg_origin = Some(origin);
        self
    }

    /// 附加搜索状态，**启用 `web_search` 和 `web_fetch`**
    /// （`docs/tools/web-search.md`）。后端在相同条件下提供这些工具，
    /// 因此会话绝不会只有 spec 而没有执行器。
    #[cfg(feature = "web-tools")]
    #[must_use]
    pub fn with_web(mut self, search: std::sync::Arc<zeroth_web::web::walk::Search>) -> Self {
        self.web = Some(search);
        self
    }

    /// Attach the rollout root, **enabling `session_search`**.
    #[must_use]
    pub fn with_sessions_root(mut self, root: std::path::PathBuf) -> Self {
        self.session_root = Some(root);
        self
    }

    /// 附加已连接的 MCP 服务器注册表，**启用 `mcp__<server>__<tool>` 调用**
    /// （`docs/tools/mcp.md`）：模型发的完整名先在注册表里找服务器与工具，
    /// 找不到就是可恢复的 “unknown MCP tool”——和未知工具同一个下场。
    #[cfg(feature = "mcp")]
    #[must_use]
    pub fn with_mcp(mut self, mcp: std::sync::Arc<zeroth_mcp::McpRegistry>) -> Self {
        self.mcp = Some(mcp);
        self
    }

    /// 让 `bash` 子进程经由终端分离辅助程序运行（生产环境——`main.rs`
    /// 在启动时解析自身二进制一次，后端再从注册表复制它）。
    /// 见 `crate::subprocess`。
    #[must_use]
    pub fn with_detach_helper(mut self, helper: Option<std::path::PathBuf>) -> Self {
        self.detach_helper = helper;
        self
    }

    /// 告知执行器当前模型的图像输入支持（后端从它的 `ModelConfig`
    /// 复制而来）。见 `docs/tools/tools.md`。
    #[must_use]
    pub fn with_vision(mut self, vision: Option<bool>) -> Self {
        self.vision = vision;
        self
    }

    /// 告知执行器工具运行所在的目录（`/cd`，
    /// `docs/state/change-directory.md`）。未设置时即为进程 cwd。
    #[must_use]
    pub fn with_work_dir(mut self, dir: zeroth_fs::workdir::WorkDir) -> Self {
        self.work_dir = Some(dir);
        self
    }

    /// 告知执行器它在哪里运行。后端根据本次运行自身的事实构建它
    /// （`-p` 批处理是无头的，附加的 ask gate 意味着有人在看）；
    /// 工具读取它，而不是询问客户端。
    #[must_use]
    pub fn with_host(mut self, host: zeroth_tools::host::ToolHost) -> Self {
        self.host = host;
        self
    }

    /// 工具可以假定本次运行的哪些情况。
    #[must_use]
    pub fn host(&self) -> &zeroth_tools::host::ToolHost {
        &self.host
    }

    /// 本次调用的工具运行所在目录：附加了会话的 `/cd` 句柄时使用它，
    /// 否则读取调用时的进程 cwd。
    fn work_dir(&self) -> std::path::PathBuf {
        self.work_dir.as_ref().map_or_else(
            || std::env::current_dir().unwrap_or_default(),
            |dir| dir.path(),
        )
    }
}

impl ToolExecutor for RealToolExecutor {
    fn execute(
        &self,
        call: &ToolCallRequest,
        cancel: &CancelToken,
        on_output: &mut dyn FnMut(ToolProgress<'_>),
    ) -> ToolOutcome {
        let background = self.background.as_ref();
        let origin = self.bg_origin.as_ref();
        // 会话的 `/cd` 目录，每次调用读取一次，好让下面每个分支——
        // 命令的 cwd、文件工具的相对路径、显示路径——对会话的工作位置
        // 达成一致（`docs/state/change-directory.md`）。
        let work_dir = self.work_dir();
        match call.name.as_str() {
            "bash" => run_bash(
                &call.arguments,
                cancel,
                background,
                origin,
                self.detach_helper.as_deref(),
                &call.id,
                &work_dir,
                on_output,
            ),
            zeroth_tools::BASH_SEND_TOOL
            | zeroth_tools::BASH_WAIT_TOOL
            | zeroth_tools::BASH_KILL_TOOL
            | zeroth_tools::BASH_SESSION_TOOL_NAME => run_session_tool(
                &call.name,
                &call.arguments,
                cancel,
                background,
                origin,
                &call.id,
                on_output,
            ),
            zeroth_tools::BASH_LIST_TOOL => run_list(background),
            "read" => zeroth_tools_file::run_read_in(
                &call.arguments,
                self.vision,
                credential_config_home().as_deref(),
                Some(&work_dir),
            ),
            zeroth_tools::SHOW_IMAGE_TOOL => {
                zeroth_tools_file::run_show_image_in(&call.arguments, Some(&work_dir))
            }
            #[cfg(feature = "web-tools")]
            zeroth_tools::WEB_SEARCH_TOOL => {
                zeroth_tools_web::run_web_search(&call.arguments, self.web.as_deref())
            }
            #[cfg(feature = "web-tools")]
            zeroth_tools::WEB_FETCH_TOOL => {
                zeroth_tools_web::run_web_fetch(&call.arguments, self.web.as_deref())
            }
            crate::agent_memory::REMEMBER_TOOL_NAME => {
                zeroth_tools_memory::run_remember(&call.arguments, Some(&work_dir))
            }
            zeroth_model::tool_names::SESSION_SEARCH_TOOL => {
                run_session_search(&call.arguments, self.session_root.as_deref(), cancel)
            }
            "write" => zeroth_tools_file::run_write_in(&call.arguments, Some(&work_dir)),
            "edit" => zeroth_tools_file::run_edit_in(&call.arguments, Some(&work_dir)),
            zeroth_tools::GREP_TOOL => {
                zeroth_tools_search::run_grep(&call.arguments, &work_dir, cancel)
            }
            zeroth_tools::GLOB_TOOL => {
                zeroth_tools_search::run_glob(&call.arguments, &work_dir, cancel)
            }
            #[cfg(feature = "mcp")]
            name if name.starts_with(zeroth_mcp::MCP_TOOL_PREFIX) => {
                run_mcp_tool(name, &call.arguments, self.mcp.as_deref())
            }
            other => ToolOutcome::error(format!("unknown tool: {other}")),
        }
    }
}

/// 一次 MCP 工具调用：注册表按完整名路由到服务器，回来的文本原样给模型，
/// 服务器的 `isError` 决定成败（`docs/tools/mcp.md`）。没有注册表时不可达
/// ——规格根本不会下发给模型，这里的错误只是兜底。
#[cfg(feature = "mcp")]
fn run_mcp_tool(name: &str, arguments: &str, mcp: Option<&zeroth_mcp::McpRegistry>) -> ToolOutcome {
    match mcp {
        Some(registry) => {
            let (text, is_error) = registry.call(name, arguments);
            if is_error {
                ToolOutcome::error(text)
            } else {
                ToolOutcome::ok(text)
            }
        }
        None => ToolOutcome::error(format!(
            "MCP tool `{name}` is not available: no MCP servers are connected"
        )),
    }
}

/// Total rendered cap for `session_search` results (~4KB).
const SESSION_SEARCH_OUTPUT_CAP: usize = 4096;
/// Default hit-session limit when the model omits `limit`.
const SESSION_SEARCH_DEFAULT_LIMIT: usize = 8;
/// Hard hit-session limit regardless of the requested `limit`.
const SESSION_SEARCH_MAX_LIMIT: usize = 20;
/// Default expand message limit when the model omits `message_limit`.
const SESSION_EXPAND_DEFAULT_LIMIT: usize = 8;
/// Hard expand message limit regardless of the requested `message_limit`.
const SESSION_EXPAND_MAX_LIMIT: usize = 20;
/// Total rendered cap (chars) for one expanded slice (~8KB).
const SESSION_EXPAND_OUTPUT_CAP: usize = 8192;

/// `session_search` 的执行：扫 rollout 正文、只回短摘录，总长封顶。
/// 工具结果路径——不进系统提示词、不进每回合上下文构建。
fn run_session_search(
    arguments: &str,
    root: Option<&std::path::Path>,
    cancel: &CancelToken,
) -> ToolOutcome {
    let Some(root) = root else {
        return ToolOutcome::error("session_search is not available in this run".to_string());
    };
    let args: zeroth_tools::SessionSearchArgs = match zeroth_tools::parse_args(arguments) {
        Ok(args) => args,
        Err(e) => return ToolOutcome::error(e),
    };
    // Expand mode: an exact session id (from a prior hit) returns one
    // bounded user/assistant slice instead of a fresh keyword search.
    if let Some(session_id) = args
        .session_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return run_session_expand(root, session_id, &args);
    }
    let query = args.query.trim();
    if query.is_empty() {
        return ToolOutcome::error(
            "session_search: `query` must not be empty (or pass `session_id` to expand a hit)"
                .to_string(),
        );
    }
    let limit = args
        .limit
        .unwrap_or(SESSION_SEARCH_DEFAULT_LIMIT)
        .clamp(1, SESSION_SEARCH_MAX_LIMIT);
    let hits = crate::session::search_session_contents(
        root,
        query,
        args.project.as_deref(),
        limit,
        cancel,
    );
    if hits.is_empty() {
        return ToolOutcome::ok(format!("No past sessions mention “{query}”."));
    }
    let mut out = format!(
        "{} past session(s) mention “{query}”. Excerpts are short; expand one \
         with `session_id` + `message_offset` = its first-hit `message_index`, \
         or use /resume <id> for the full transcript:\n",
        hits.len()
    );
    for hit in &hits {
        let when = if hit.timestamp.is_empty() {
            "unknown time"
        } else {
            &hit.timestamp
        };
        let project = if hit.cwd.is_empty() {
            "unknown project"
        } else {
            &hit.cwd
        };
        let line = format!(
            "\n- [{when}] {project} (id {}, {} match(es), first hit at message_index {}, {} user/assistant message(s) total)\n  …{}…",
            hit.id, hit.count, hit.first_message_index, hit.message_count, hit.excerpt
        );
        if out.len() + line.len() > SESSION_SEARCH_OUTPUT_CAP {
            break;
        }
        out.push_str(&line);
    }
    ToolOutcome::ok(out)
}

/// `session_search` expand mode: render one bounded user/assistant slice
/// of a single past session. Tool-result path only — never system prompt.
fn run_session_expand(
    root: &std::path::Path,
    session_id: &str,
    args: &zeroth_tools::SessionSearchArgs,
) -> ToolOutcome {
    let offset = args.message_offset.unwrap_or_default();
    let limit = args
        .message_limit
        .unwrap_or(SESSION_EXPAND_DEFAULT_LIMIT)
        .clamp(1, SESSION_EXPAND_MAX_LIMIT);
    let Some(slice) = crate::session::expand_session_slice(root, session_id, offset, limit) else {
        return ToolOutcome::error(format!(
            "session_search: no past session with id “{session_id}” (use an exact id from a previous search hit)"
        ));
    };
    let mut out = format!(
        "Past session {} ({}, {} user/assistant message(s) total), showing messages from index {}:\n",
        slice.id, slice.timestamp, slice.total_messages, slice.offset
    );
    if slice.messages.is_empty() {
        out.push_str("\n(No user/assistant messages at or after this offset — try a smaller `message_offset`.)");
    }
    for msg in &slice.messages {
        out.push_str(&format!("\n\n[{} #{}]\n{}", msg.role, msg.index, msg.text));
    }
    if slice.truncated {
        out.push_str(&format!("\n\n[Truncated: showing part of this slice — continue with `message_offset` {} and/or a smaller `message_limit`.]", slice.messages.last().map_or(offset, |m| m.index + 1)));
    }
    // Final char cap (kernel already bounds message text; labels/notes add overhead).
    if out.chars().count() > SESSION_EXPAND_OUTPUT_CAP {
        let note = "\n\n[Truncated to the output cap — continue with a larger `message_offset`.]";
        let keep = SESSION_EXPAND_OUTPUT_CAP - note.chars().count();
        out = out.chars().take(keep).collect::<String>() + note;
    }
    ToolOutcome::ok(out)
}

/// 用户的凭据存储目录（当配置了持久化时）。
fn credential_config_home() -> Option<std::path::PathBuf> {
    zeroth_model::paths::config_home()
}

/// 系统临时目录下用于测试文件的唯一临时路径。
#[cfg(test)]
fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("zeroth-exec-test-{name}"))
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "web-tools"))]
mod web_tests;

#[cfg(test)]
mod work_dir_tests;
