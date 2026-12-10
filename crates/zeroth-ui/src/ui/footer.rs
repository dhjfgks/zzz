//! The live region's last row: the session footer and everything that takes
//! its slot (the Ctrl+R search line, the `!` shell hint, the backtrack hint),
//! plus the toast above the box and the queued-message rows.
//! See `docs/ui/footer.md`, `docs/ui/toast.md`, `docs/input/queue.md`.

use super::theme::*;
use super::wrap::{cols, truncate_cols};
use super::*;
use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use zeroth_model::types::SessionInfo;
pub use zeroth_model::types::display_cwd;

/// How many rows the pending messages occupy in the strip at `width`: the total
/// wrapped height of every one of them (each styled like a user message),
/// uncapped — the whole backlog shows, ; 0 when nothing is pending.
/// [`live_height`] reserves this and [`render_live`] paints exactly this many —
/// the two must agree (both go through [`queued_lines`], so they can't drift).
/// `live_height`'s terminal-height clamp still bounds the region as a whole.
#[must_use]
pub fn queued_rows(app: &App, width: u16) -> u16 {
    // Saturating: the queue is uncapped, and a plain `as` cast would silently
    // wrap a >65,535-row backlog into a tiny (wrong) height.
    with_queued_lines(app, width, |lines| {
        lines.len().min(usize::from(u16::MAX)) as u16
    })
}

/// The frame's memoized pending rows: `queued_lines`'s build, kept until
/// something it reads changes.
struct QueuedMemo {
    /// A fingerprint of every input [`build_queued_lines`] reads — the width,
    /// which conversation is on screen, and the exact text of both its pending
    /// sets. Content-derived rather than a mutation counter on purpose: the
    /// queues are plain fields several modules (and the whole test tree) write
    /// directly, so a counter would be one forgotten bump away from painting
    /// rows that are no longer there.
    signature: u64,
    lines: Vec<Line<'static>>,
}

thread_local! {
    /// One memo per thread: the loop draws on one, and each test thread gets
    /// its own (a fingerprint match means the *inputs* match, so a shared
    /// entry could only ever serve identical rows anyway).
    static QUEUED_MEMO: RefCell<Option<QueuedMemo>> = const { RefCell::new(None) };
    /// How many times the rows have actually been **built** on this thread —
    /// the memo's own test hook (see [`queued_builds`]).
    static QUEUED_BUILDS: Cell<u64> = const { Cell::new(0) };
}

/// How many times [`queued_lines`] has built its rows on this thread, as
/// opposed to answering from the memo. The property the memo exists for is a
/// *cost*, and a cost is only pinned by counting it.
#[cfg(test)]
#[must_use]
pub(crate) fn queued_builds() -> u64 {
    QUEUED_BUILDS.with(Cell::get)
}

/// Run `f` over the pending rows, building them only when the memo's
/// fingerprint has moved.
///
/// **Why this is memoized at all.** `queued_lines` is reached six or seven
/// times per draw — [`live_height`] and [`preview_budget`]'s row sums,
/// [`cursor_position`]'s seat, `render_live`'s layout, and its paint — and
/// each build word-wraps and styles the *whole* backlog. While a turn runs the
/// draw tick re-arms every 32 ms, so a growing queue re-rendered rows that had
/// not changed since the last keystroke about two hundred times a second.
/// Measured on a stalled turn with fifty ~530-character messages queued: **75
/// CPU ticks per five idle seconds against a 6-tick empty-queue baseline** —
/// 15% of a core spent on a screen holding still, which is what "pressing Tab
/// with a message again and again lags the TUI" was. One build now serves the
/// whole frame: **13 ticks** on the same workload, the queue's own cost down
/// from 69 to 7.
fn with_queued_lines<T>(app: &App, width: u16, f: impl FnOnce(&[Line<'static>]) -> T) -> T {
    let signature = queued_signature(app, width);
    let stale = QUEUED_MEMO.with(|memo| {
        memo.borrow()
            .as_ref()
            .is_none_or(|entry| entry.signature != signature)
    });
    if stale {
        // Built outside the cell's borrow: nothing in the builder may re-enter
        // it, and not holding it is how that stays true rather than a promise.
        let lines = build_queued_lines(app, width);
        QUEUED_BUILDS.with(|builds| builds.set(builds.get().saturating_add(1)));
        QUEUED_MEMO.with(|memo| *memo.borrow_mut() = Some(QueuedMemo { signature, lines }));
    }
    QUEUED_MEMO.with(|memo| {
        f(memo
            .borrow()
            .as_ref()
            .map_or(&[][..], |entry| entry.lines.as_slice()))
    })
}

/// The fingerprint the memo turns on: the width, the active theme, **which**
/// conversation's rows these are, and the exact texts of that conversation's
/// two pending sets — precisely what [`build_queued_lines`] reads and nothing
/// else.
fn queued_signature(app: &App, width: u16) -> u64 {
    let mut hasher = DefaultHasher::new();
    width.hash(&mut hasher);
    // The rows' colours come from the active theme, so a `/theme` switch
    // must rebuild them too (`docs/ui/theme.md`).
    super::palette::active_theme().hash(&mut hasher);
    // 等待行的文案随语言变（`docs/ui/redesign.md` §1.13），也随正在跑的工具、
    // 它的秒数和能不能转后台变——漏掉任何一项，memo 就会把上一帧的行还回来。
    zeroth_state::i18n::lang().hash(&mut hasher);
    if let Some(tool) = app.current_tool() {
        tool.name.hash(&mut hasher);
        tool.args.hash(&mut hasher);
        tool.backgroundable().hash(&mut hasher);
        tool.interrupt_cost().hash(&mut hasher);
    }
    app.command_elapsed().map(|d| d.as_secs()).hash(&mut hasher);
    // The `/queue` panel renders over either branch, so its selection belongs
    // to the key in both.
    app.overlays.queue_menu.hash(&mut hasher);
    if let Some(agent) = app.viewed_agent() {
        // The branch itself is part of the key: the same texts render as a
        // different page depending on whose session is on screen.
        0u8.hash(&mut hasher);
        agent.queued.hash(&mut hasher);
        agent.followups.hash(&mut hasher);
    } else {
        1u8.hash(&mut hasher);
        app.steered.hash(&mut hasher);
        app.composer.queued.hash(&mut hasher);
    }
    hasher.finish()
}

/// `/queue` 管理列表一次最多显示的行数（选中行始终在窗口里）。
const QUEUE_MENU_WINDOW: usize = 8;

/// `/queue` 面板的行：标题、窗口内的待处理项、空状态与快捷键提示。
fn queue_menu_lines(
    app: &App,
    menu: &zeroth_app::app::QueueMenu,
    inner: u16,
) -> Vec<Line<'static>> {
    use zeroth_state::i18n::ui;
    let rows = app.queue_menu_rows();
    let title = format!("{} ({})", ui::queue_menu_title(), rows.len());
    let mut lines = vec![Line::from(vec![
        Span::raw(QUEUED_INDENT),
        Span::styled(
            truncate_cols(&title, inner as usize),
            Style::new().fg(footer_color()),
        ),
    ])];
    if rows.is_empty() {
        lines.push(Line::from(vec![
            Span::raw(QUEUED_INDENT),
            Span::styled(
                truncate_cols(ui::queue_menu_empty(), inner as usize),
                Style::new().fg(footer_color()),
            ),
        ]));
    } else {
        let selected = menu.selected.min(rows.len() - 1);
        let start = selected
            .saturating_sub(QUEUE_MENU_WINDOW / 2)
            .min(rows.len().saturating_sub(QUEUE_MENU_WINDOW));
        let end = (start + QUEUE_MENU_WINDOW).min(rows.len());
        if start > 0 {
            lines.push(Line::from(vec![
                Span::raw(QUEUED_INDENT),
                Span::styled(
                    truncate_cols(&format!("↑ {start} more"), inner as usize),
                    Style::new().fg(footer_color()),
                ),
            ]));
        }
        for (offset, row) in rows[start..end].iter().enumerate() {
            let absolute = start + offset;
            let marker = if absolute == selected { "→ " } else { "  " };
            let images = if row.images > 0 {
                format!("  [{}]", ui::queue_menu_images(row.images))
            } else {
                String::new()
            };
            let prefix = format!("{marker}{}  {images}  ", row.label);
            let room = usize::from(inner).saturating_sub(cols(&prefix));
            let text = truncate_cols(&row.text.replace('\n', " "), room);
            lines.push(Line::from(vec![
                Span::raw(QUEUED_INDENT),
                Span::styled(prefix, Style::new().fg(footer_color())),
                Span::raw(text),
            ]));
        }
        let more = rows.len().saturating_sub(end);
        if more > 0 {
            lines.push(Line::from(vec![
                Span::raw(QUEUED_INDENT),
                Span::styled(
                    truncate_cols(&format!("↓ {more} more"), inner as usize),
                    Style::new().fg(footer_color()),
                ),
            ]));
        }
    }
    lines.push(Line::from(vec![
        Span::raw(QUEUED_INDENT),
        Span::styled(
            truncate_cols(ui::queue_menu_hint(), inner as usize),
            Style::new().fg(footer_color()),
        ),
    ]));
    lines
}

/// The styled lines for the messages waiting above the box: each rendered like
/// a sent user message ([`message_lines`] — the `❯ ` bullet, dark background,
/// wrapped to `width` minus the `QUEUED_INDENT` every row is inset by),
/// concatenated — every pending message shows (no display cap). A **blank row
/// divides each turn** from the next, so Tab-opened follow-ups read as separate
/// turns from what is going into the one running (`docs/input/queue.md`).
///
/// Whose messages depends on which conversation is on screen — the same rows
/// either way, because a pending message is a pending message:
///
/// - the **main** view shows what the running turn is about to read
///   ([`App::steered`], first — it happens next) over the follow-up turns
///   (`App::composer.queued`);
/// - an **agent session view** shows that agent's own two sets — what its
///   running loop is about to read
///   ([`AgentRun::queued`](zeroth_context::agents::AgentRun::queued)) over its Tab
///   follow-up turns ([`AgentRun::followups`](zeroth_context::agents::AgentRun::followups))
///   — and nothing else: the view is the agent's world, and the main
///   session's rows re-appear on return.
///
/// Empty when nothing is pending.
#[must_use]
pub fn queued_lines(app: &App, width: u16) -> Vec<Line<'static>> {
    with_queued_lines(app, width, <[Line<'static>]>::to_vec)
}

/// [`queued_lines`]' actual build — the one the memo caches.
fn build_queued_lines(app: &App, width: u16) -> Vec<Line<'static>> {
    let inner = width.saturating_sub(cols(QUEUED_INDENT) as u16);
    let mut lines = Vec::new();
    // A blank row divides each pending turn from the next, so Tab-opened
    // follow-ups (and standalone shell commands) read as separate turns.
    let divide = |lines: &mut Vec<Line<'static>>| {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
    };
    let user_rows = |text: &str| {
        message_lines(Role::User, text, inner)
            .into_iter()
            .map(indent_queued_line)
    };
    let label_row = |label: &str| {
        Line::from(vec![
            Span::raw(QUEUED_INDENT),
            Span::styled(
                truncate_cols(label, inner as usize),
                Style::new().fg(footer_color()),
            ),
        ])
    };
    if let Some(agent) = app.viewed_agent() {
        // The main branch's shape exactly: what the running loop reads next
        // leads as one undivided block, its Tab follow-up turns come after,
        // a blank row dividing each of them (`docs/input/queue.md`).
        if !agent.queued.is_empty() {
            lines.push(label_row(zeroth_state::i18n::ui::queued_current_label()));
            for text in &agent.queued {
                lines.extend(user_rows(text));
            }
        }
        if !agent.followups.is_empty() {
            divide(&mut lines);
            lines.push(label_row(zeroth_state::i18n::ui::queued_next_label()));
            for (index, text) in agent.followups.iter().enumerate() {
                if index > 0 {
                    divide(&mut lines);
                }
                lines.extend(user_rows(text));
            }
        }
        return lines;
    }
    // 正在跑的回合下一步要读的内容排在最前——它就是接下来会发生的事。它们是一个
    // 不分隔的块：模型在下一个轮次边界一起读到。
    //
    // 标签同时是**等待行**（`docs/ui/redesign.md` §1.13）：只写「待发送」不够，
    // 用户要知道自己在跟什么抢时间、抢输了会怎样，才能决定要不要按
    // ctrl+enter 立刻打断。三段缺一不可：在等谁、等了多久、打断的代价。
    if let Some(menu) = app.overlays.queue_menu.as_ref() {
        return queue_menu_lines(app, menu, inner);
    }
    if !app.steered.is_empty() {
        lines.push(steer_waiting_row(app, inner));
        for entry in &app.steered {
            lines.extend(user_rows(&entry.text));
        }
        // 按键说明紧跟这些消息：它们下一步会怎样（注入本回合 / 排队 / 立刻发送 /
        // 停止）本来就该写在消息旁边，而不是藏在帮助页里。
        lines.push(label_row(zeroth_state::i18n::ui::steer_keys()));
    }
    if !app.composer.queued.is_empty() {
        divide(&mut lines);
        lines.push(label_row(zeroth_state::i18n::ui::queued_next_label()));
    }
    for (index, entry) in app.composer.queued.iter().enumerate() {
        if index > 0 {
            divide(&mut lines);
        }
        match entry {
            QueuedTurn::Messages { texts, .. } => {
                for msg in texts {
                    lines.extend(user_rows(msg));
                }
            }
            // A queued `!` command renders like the exec cell it becomes: the
            // red `! command` Role::Shell header (docs/input/shell-command.md).
            QueuedTurn::Shell(cmd) => lines.extend(
                message_lines(Role::Shell, cmd, inner)
                    .into_iter()
                    .map(indent_queued_line),
            ),
        }
    }
    lines
}

/// 一条 steer 的等待行：`与 cargo test 一起送达 · 已运行 12s · 打断会留下半写产物`。
///
/// 三段各自独立取值：工具名来自 [`App::current_tool`]，秒数来自
/// [`App::command_elapsed`]（边界注入的时钟），代价来自工具自己声明的
/// [`interrupt_cost`](zeroth_model::tools::ToolCall::interrupt_cost)。任何一段取不到
/// 就整行退回到旧的静态标签——宁可少说，也不编造「正在跑什么」。
fn steer_waiting_row(app: &App, width: u16) -> Line<'static> {
    use zeroth_state::i18n::ui as tr;
    let Some(tool) = app.current_tool() else {
        // 没有正在跑的调用：说得出「在等谁」才配写等待行，否则用旧的静态标签。
        return Line::from(vec![
            Span::raw(QUEUED_INDENT),
            Span::styled(
                truncate_cols(
                    zeroth_state::i18n::ui::queued_current_label(),
                    width as usize,
                ),
                Style::new().fg(footer_color()),
            ),
        ]);
    };
    let name = if tool.args.trim().is_empty() {
        tool.name.clone()
    } else {
        format!("{}({})", tool.name, first_line(&tool.args))
    };
    let mut parts = vec![tr::steer_waits_on(&name)];
    if let Some(elapsed) = app.command_elapsed() {
        parts.push(tr::steer_running_for(elapsed.as_secs()));
    }
    parts.push(
        match tool.interrupt_cost() {
            zeroth_model::tools::InterruptCost::Free => tr::steer_cost_free(),
            // 能转后台的命令不杀进程：代价从「留半写产物」降为「继续跑」。
            zeroth_model::tools::InterruptCost::Costly if tool.backgroundable() => {
                tr::steer_cost_background()
            }
            zeroth_model::tools::InterruptCost::Costly => tr::steer_cost_costly(),
            zeroth_model::tools::InterruptCost::Stuck => tr::steer_cost_stuck(),
            zeroth_model::tools::InterruptCost::Blocking => tr::steer_cost_costly(),
        }
        .to_string(),
    );
    let text = parts.join(STEER_WAIT_SEPARATOR);
    Line::from(vec![
        Span::raw(QUEUED_INDENT),
        Span::styled(
            truncate_cols(&text, width as usize),
            Style::new().fg(footer_color()),
        ),
    ])
}

/// 工具参数的第一行，逗号链只留开头：等待行是一行，不能因为一个长命令换行。
fn first_line(args: &str) -> String {
    let line = args.lines().next().unwrap_or("").trim();
    truncate_cols(line, STEER_TOOL_MAX_COLS).to_string()
}

/// Prefix one queued-message row with the [`QUEUED_INDENT`], keeping the indent
/// *outside* the message's styling (the dark user-message block starts after it):
/// the line-level style is folded into each span so the rebuilt line — and with
/// it the indent — can stay unstyled.
fn indent_queued_line(line: Line<'static>) -> Line<'static> {
    let base = line.style;
    let mut spans = vec![Span::raw(QUEUED_INDENT)];
    spans.extend(
        line.spans
            .into_iter()
            .map(|span| Span::styled(span.content, base.patch(span.style))),
    );
    Line::from(spans)
}

/// Rows the session-context footer occupies under the box: one once `main.rs`
/// has injected the session info ([`zeroth_app::app::App::set_session_info`]) and
/// no band is open — the palette / `?` shortcuts band **displaces** the footer
/// — else
/// zero. [`live_height`] adds this; [`render_live`] paints exactly this many —
/// the two must agree, like [`menu_rows`].
#[must_use]
pub fn footer_rows(app: &App, _band_rows: u16) -> u16 {
    // The Ctrl+R search line takes the slot whenever a search is open — even
    // with no session info injected, unlike the ambient footer (no band can be
    // open during a search; see docs/input/history-search.md).
    if app.overlays.history_search.is_some() {
        return 1;
    }
    // The `!` shell-mode hint takes the slot the same way (no band can be open
    // in shell mode either; see docs/input/shell-command.md).
    if app.shell_mode {
        return 1;
    }
    // A primed backtrack's "esc again…" hint likewise (priming requires an
    // empty composer, so no band/search/shell can be open with it; see
    // docs/input/backtrack.md).
    if app.composer.backtrack.primed {
        return 1;
    }
    // The roster selection's hint line likewise (its gate requires an empty
    // composer with no palette/picker open; see docs/agents/agent-tool.md).
    if app.agent_selection().is_some() {
        return 1;
    }
    u16::from(app.host.session.is_some()) * footer_height(app)
}

/// The ambient session footer is **two** rows (`docs/ui/footer.md`): the
/// location line above (cwd, branch) and the stats line below (usage, cache,
/// context share, model, permission mode). No session means no footer.
#[must_use]
pub fn footer_height(app: &App) -> u16 {
    u16::from(app.host.session.is_some()) * 2
}

/// The primed-backtrack footer line : the
/// `FOOTER_INDENT`, the `esc` key bold-cyan like the search-line hint keys,
/// then the dim ` again to edit previous message` label. Takes the footer
/// slot while [`zeroth_app::app::Backtrack::primed`]. See `docs/input/backtrack.md`.
#[must_use]
pub fn backtrack_hint_line() -> Line<'static> {
    Line::from(vec![
        Span::raw(FOOTER_INDENT),
        Span::styled(
            BACKTRACK_HINT_KEY,
            Style::new()
                .fg(search_query_color())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            zeroth_state::i18n::ui::backtrack_hint_label(),
            Style::new().fg(footer_color()),
        ),
    ])
}

/// The footer's single line: the `FOOTER_INDENT`, then `{model} · {cwd}` —
/// status line with theme colours on: the model in the accent, the
/// path in green, the ` · ` separators dim (`docs/ui/footer.md`) — cut with a
/// trailing `…` when it overflows `width` (
/// `truncate_line_with_ellipsis_if_overflow`). A reasoning-capable model
/// carries its thinking mode right beside the name (`{model} {mode}`, Ctrl+T
/// cycles it — `docs/providers/reasoning.md`), in the status line's thinking colour.
/// Empty when no session info has been injected.
/// The part of a model id a provider already implies: the last path segment —
/// `commandcode/deepseek/deepseek-v4.1-flash` reads `deepseek-v4.1-flash` under
/// its `[provider]` bracket. A bare id stays whole; a trailing slash keeps the
/// full id rather than showing an empty suffix.
fn model_suffix(model: &str) -> &str {
    match model.rsplit_once('/') {
        Some((_, tail)) if !tail.is_empty() => tail,
        _ => model,
    }
}

fn compact_cwd(cwd: &str, max_cols: usize) -> String {
    if cols(cwd) <= max_cols {
        return cwd.to_string();
    }
    let parts: Vec<&str> = cwd.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() > 1 {
        let mut kept = Vec::new();
        let mut used = cols(STATUS_ELLIPSIS);
        for part in parts.iter().rev() {
            let need = 1 + cols(part);
            if !kept.is_empty() && used + need > max_cols {
                break;
            }
            kept.push(*part);
            used += need;
            if used >= max_cols {
                break;
            }
        }
        kept.reverse();
        let candidate = format!("{STATUS_ELLIPSIS}/{}", kept.join("/"));
        if cols(&candidate) <= max_cols {
            return candidate;
        }
    }
    let cut = truncate_cols(cwd, max_cols.saturating_sub(cols(STATUS_ELLIPSIS)));
    format!("{cut}{STATUS_ELLIPSIS}")
}

/// 格式化底部状态栏的工作目录：多级路径默认折叠为 `…/<末级目录>`。
fn default_footer_cwd(cwd: &str) -> String {
    if cwd.matches('/').count() > 1
        && let Some(last) = cwd.split('/').rfind(|part| !part.is_empty())
    {
        return format!("{STATUS_ELLIPSIS}/{last}");
    }
    cwd.to_string()
}

/// 页脚的两行（`docs/ui/footer.md`）：上边一行是"我在哪"，下边一行是"花了多少"。
///
/// 从一行拆成两行，是因为一行永远不够：cwd、分支、模型、思考档位、
/// 上下文占比、后台 shell、权限模式——七段挤在一行时，最左边的几段最先被
/// 省略号吃掉，而它们恰好是眼睛最先要找的那两样。位置一行、指标一行之后，
/// 左边不再需要压缩 cwd 来给模型腾地方。
#[must_use]
pub fn footer_lines(app: &App, width: u16) -> Vec<Line<'static>> {
    footer_lines_leading(app, width, cols(FOOTER_INDENT))
}

/// [`footer_lines`] 的 `lead` 变体：图形终端上页脚徽标的宽度（`docs/ui/footer.md`），
/// 内容因此从徽标右侧开始。徽标只移动起点，权限模式仍然贴终端右缘。
#[must_use]
pub fn footer_lines_leading(app: &App, width: u16, lead: usize) -> Vec<Line<'static>> {
    let Some(session) = &app.host.session else {
        // 会话信息还没注入（启动第一帧）：两行都不画，不留空白行垫高实时区。
        return Vec::new();
    };
    vec![
        footer_location_line(session, width, lead),
        footer_stats_line(app, session, width, lead),
    ]
}

/// 页脚第一行：`{cwd} ({分支}{*})`。两者都是位置，所以同一行；cwd 太长时
/// 先压缩它自己（[`compact_cwd`]），不是把分支挤掉——分支比路径更容易
/// 被认错。
fn footer_location_line(session: &SessionInfo, width: u16, lead: usize) -> Line<'static> {
    let dim = Style::new().fg(footer_color());
    let mut spans = vec![Span::raw(" ".repeat(lead))];
    let budget = (width as usize).saturating_sub(lead);
    let base = default_footer_cwd(&session.cwd);
    let tail = session
        .git_branch
        .as_deref()
        .filter(|branch| !branch.is_empty())
        .map(|branch| format!(" ({branch}{})", if session.git_dirty { "*" } else { "" }))
        .unwrap_or_default();
    let room = budget.saturating_sub(cols(&tail)).max(8);
    let shown = if cols(&base) > room {
        compact_cwd(&base, room)
    } else {
        base
    };
    spans.push(Span::styled(shown, Style::new().fg(footer_cwd_color())));
    if !tail.is_empty() {
        spans.push(Span::styled(
            tail,
            Style::new().fg(footer_qualifier_color()),
        ));
    }
    if spans.iter().map(|s| cols(&s.content)).sum::<usize>() >= width as usize {
        return Line::from(truncate_spans(spans, width as usize, dim));
    }
    Line::from(spans)
}

/// 页脚第二行：左边是上下文占比与后台 shell，右边是模型与档位，权限模式
/// 贴右缘。
///
/// 启动以来的 token 与缓存账目**不在这里**：那是按需信息，归 `/usage` 页
/// （`docs/ui/usage.md`）。常驻行只留读正文时就决定行为的那几段。
/// 左段整段装不下时**整段丢**，不留 `34.5` 这种半个数。
fn footer_stats_line(app: &App, session: &SessionInfo, width: u16, lead: usize) -> Line<'static> {
    let dim = Style::new().fg(footer_color());
    let model_style = Style::new().fg(footer_model_color());
    let qualifier = Style::new().fg(footer_qualifier_color());

    // 可转向草稿：左段换成提示，模型链不画；权限模式仍然贴右缘——草稿
    // 正在排队不该把“现在会怎么执行”藏起来（`docs/input/queue.md`）。
    let steerable = if app.viewed_agent().is_some() {
        app.viewed_agent_running()
    } else {
        app.turn_steerable()
    };
    if steerable && !app.editor.input.is_empty() && !app.shell_mode && app.images.is_empty() {
        let mut spans = vec![
            Span::raw(" ".repeat(lead)),
            Span::styled(zeroth_state::i18n::ui::footer_steer_queue_hint(), dim),
        ];
        if let Some(mode) = app.permission_mode() {
            let label = mode.display_label();
            let used: usize = spans.iter().map(|s| cols(&s.content)).sum();
            let pad = (width as usize).saturating_sub(used + cols(label));
            if pad > 0 {
                spans.push(Span::raw(" ".repeat(pad)));
            }
            spans.push(Span::styled(
                label.to_string(),
                Style::new().fg(footer_mode_color(mode)),
            ));
        }
        return Line::from(spans);
    }

    // 权限模式贴右缘，先把它和空隙从预算里扣掉：它是唯一带安全含义的
    // 一段，省略号不能吃（`docs/state/permissions.md`）。
    let mode = app.permission_mode();
    let reserved = mode.map_or(0, |mode| cols(mode.display_label()) + FOOTER_MODE_GAP);

    // 右段：`✻ 模型 [思考档位] [速度档位]`。子代理会话视图显示那个代理
    // 钉住的模型，且不带思考档位（launch 时已经和会话模型一起丢掉了，
    // `docs/agents/subagents.md`）。
    let mut right: Vec<Span<'static>> = vec![Span::styled("✻ ", model_style)];
    match app.viewed_agent_model() {
        Some(pinned) => right.push(Span::styled(pinned.to_string(), model_style)),
        None => {
            let shown = if session.provider.is_empty() {
                session.model.clone()
            } else {
                model_suffix(&session.model).to_string()
            };
            right.push(Span::styled(shown, model_style));
            if let Some(thinking) = app.thinking.as_ref().and_then(|thinking| thinking.mode) {
                right.push(Span::styled(format!(" {}", thinking.label()), qualifier));
            }
            if let Some(tier) = app.speed.as_ref().and_then(|speed| speed.selected()) {
                right.push(Span::styled(format!(" {}", tier.label()), qualifier));
            }
        }
    }

    // 左段只回答“这一趟的上下文还剩多少”。启动以来的 token 与缓存账目
    // 在 `/usage`：常驻区不再和按需页重复同一份数字（`docs/ui/usage.md`）。
    let mut left: Vec<Span<'static>> = Vec::new();
    if let Some((used, window)) = app.context_gauge()
        && window > 0
    {
        left.push(context_span(app, used, window));
    }
    // 后台 shell 计数跟在这一行末尾，而不是另起一行：多一行就是一次跳屏
    // （用户报告的"跳屏幕"），而计数属于"现在有什么在跑"的既有事实。
    let shells = app.background().len();
    if shells > 0 {
        let plural = if shells == 1 { "" } else { "s" };
        let style = if app.background_focused() {
            Style::new().fg(footer_focus_fg()).bg(footer_focus_bg())
        } else {
            dim
        };
        left.push(Span::styled(format!("{shells} shell{plural}"), style));
    }

    let budget = (width as usize).saturating_sub(lead + reserved);
    let mut right_width: usize = right.iter().map(|s| cols(&s.content)).sum();
    // 右段自己就超宽时先截它——不能让模型名把行尾顶出屏幕。
    if right_width > budget {
        right = truncate_spans(right, budget, dim);
        right_width = right.iter().map(|s| cols(&s.content)).sum();
    }
    let room = budget.saturating_sub(right_width);

    let mut spans = vec![Span::raw(" ".repeat(lead))];
    let mut used = 0usize;
    for span in left {
        let width_cols = cols(&span.content);
        let gap = usize::from(used > 0);
        if used + gap + width_cols > room {
            break;
        }
        if gap > 0 {
            spans.push(Span::raw(" "));
        }
        used += gap + width_cols;
        spans.push(span);
    }
    // 右段靠右：pad 到"整行减去权限模式与它前面的空隙"。
    let target = (width as usize).saturating_sub(reserved + right_width);
    let pad = target.saturating_sub(lead + used);
    if pad > 0 {
        spans.push(Span::raw(" ".repeat(pad)));
    }
    spans.extend(right);
    if let Some(mode) = mode {
        let label = mode.display_label();
        let used: usize = spans.iter().map(|s| cols(&s.content)).sum();
        let pad = (width as usize).saturating_sub(used + cols(label));
        if pad > 0 {
            spans.push(Span::raw(" ".repeat(pad)));
        }
        spans.push(Span::styled(
            label.to_string(),
            Style::new().fg(footer_mode_color(mode)),
        ));
    }
    Line::from(spans)
}

/// 上下文占比：`34.5%/200k (auto)`。没有格子——六格装不下一位小数，而
/// 一个 34% 在六格里会落成 33%，格子于是和数字互相否认。颜色承担全部
/// 状态：阈值与自动压缩走同一个函数，越线就变暖。
fn context_span(app: &App, used: u64, window: u64) -> Span<'static> {
    #[allow(clippy::cast_precision_loss)]
    let percent = (used as f64 * 100.0) / window as f64;
    let auto = if app.auto_compact_enabled() {
        " (auto)"
    } else {
        ""
    };
    let window_label = compact_count(window);
    Span::styled(
        format!("{percent:.1}%/{window_label}{auto}"),
        Style::new().fg(footer_gauge_color(
            used,
            window,
            app.context_usage_threshold(),
        )),
    )
}

/// `u64` 计数转成页脚用的量级缩写（`8.1k`、`1.2M`）。
fn compact_count(count: u64) -> String {
    format_token_count(usize::try_from(count).unwrap_or(usize::MAX))
}

/// 把 span 序列截到 `width` 列，末段补 `…`。只用在页脚第一行：那里整段
/// 省略比留下半个路径诚实。
fn truncate_spans(spans: Vec<Span<'static>>, width: usize, tail: Style) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut used = 0usize;
    for span in spans {
        let span_cols = cols(&span.content);
        if used + span_cols <= width {
            used += span_cols;
            out.push(span);
            continue;
        }
        let cut = truncate_cols(
            &span.content,
            width.saturating_sub(used + cols(STATUS_ELLIPSIS)),
        );
        if !cut.is_empty() {
            out.push(Span::styled(cut, span.style));
        }
        out.push(Span::styled(STATUS_ELLIPSIS.to_string(), tail));
        return out;
    }
    out
}

/// How many rows the transient toast reserves above the box: 0 when none is
/// live, else 1 (a single row, truncated to the width). Added to the strip by
/// [`live_height`]/`live_layout`, between the queued messages and the box's
/// top rule. See `docs/ui/toast.md`.
#[must_use]
pub fn toast_rows(app: &App) -> u16 {
    u16::from(app.toast().is_some())
}

/// The transient toast's single line: the `TOAST_INDENT` then the message,
/// dim for an info toast (`toast_color()`) or a softened red for a failure
/// (`toast_error_color()`), cut with a trailing `…` when it overflows `width`
/// (like the footer). Empty when no toast is live. See `docs/ui/toast.md`.
#[must_use]
pub fn toast_line(app: &App, width: u16) -> Line<'static> {
    let Some(toast) = app.toast() else {
        return Line::default();
    };
    let color = match toast.kind {
        ToastKind::Info => toast_color(),
        ToastKind::Error => toast_error_color(),
    };
    let style = Style::new().fg(color);
    let budget = (width as usize).saturating_sub(cols(TOAST_INDENT));
    let text = if cols(&toast.text) <= budget {
        toast.text.clone()
    } else {
        let mut cut = truncate_cols(&toast.text, budget.saturating_sub(cols(STATUS_ELLIPSIS)));
        cut.push_str(STATUS_ELLIPSIS);
        cut
    };
    Line::from(vec![Span::raw(TOAST_INDENT), Span::styled(text, style)])
}

/// The `!` shell-mode footer line: the `FOOTER_INDENT` then `Shell mode` in
/// red (`shell_mode_color()`) — `shell_mode_footer_line`. Shown in the
/// footer slot whenever the composer holds a `!command` (see
/// `docs/input/shell-command.md`).
#[must_use]
pub fn shell_mode_line() -> Line<'static> {
    Line::from(vec![
        Span::raw(FOOTER_INDENT),
        Span::styled(
            zeroth_state::i18n::ui::shell_mode_label(),
            Style::new().fg(shell_mode_color()),
        ),
    ])
}

/// The Ctrl+R search's footer-slot line —
/// `history_search_footer_line`: the dim `reverse-i-search: ` prompt behind
/// the `FOOTER_INDENT`, the query cyan, then per state the accept/cancel
/// hints (keys cyan **bold**, labels dim) or the red no-match notice. The
/// hardware cursor sits at the end of the query ([`cursor_position`]).
#[must_use]
pub fn search_line(search: &HistorySearch) -> Line<'static> {
    let dim = Style::new().fg(footer_color());
    let key = Style::new()
        .fg(search_query_color())
        .add_modifier(Modifier::BOLD);
    let mut spans = vec![
        Span::raw(FOOTER_INDENT),
        Span::styled(zeroth_state::i18n::ui::search_prompt(), dim),
        Span::styled(search.query.clone(), Style::new().fg(search_query_color())),
    ];
    match search.state {
        SearchState::Idle => {}
        SearchState::Match { .. } => {
            spans.push(Span::styled("  ", dim));
            spans.push(Span::styled("enter", key));
            spans.push(Span::styled(" accept", dim));
            spans.push(Span::styled(" · ", dim));
            spans.push(Span::styled("esc", key));
            spans.push(Span::styled(" cancel", dim));
        }
        SearchState::NoMatch => {
            spans.push(Span::styled(
                zeroth_state::i18n::ui::search_no_match(),
                Style::new().fg(error_color()),
            ));
        }
    }
    Line::from(spans)
}
