//! 全屏视图：把应用历史、进行中的回复、实时区域与覆盖层合成为整帧。
//!
//! 历史缓存和流式尾部共同构成应用自己的滚动窗口；绘制只读它们，不再向终端
//! scrollback 提交行。尺寸变化、会话切换与回退作废缓存，下一帧从源重建。
//! 图片在重建时核对文件是否仍存在，光标和宽字符由唯一终端发送路径处理。
//!
//! 时钟经边界注入，纯应用和渲染层只接收已经计算的时长。

use std::io;

use ratatui::text::{Line, Span};
use zeroth_model::input::{KeyCode, KeyEvent, KeyModifiers};

use zeroth::app::{App, DebugPage, HistoryItem, Role, View, edits_composer};
use zeroth::images;
use zeroth::links;
use zeroth::paste;
use zeroth::ui;

use super::Session;

#[derive(Default)]
pub(crate) struct FullReading {
    top: Option<usize>,
    expanded: std::collections::HashSet<usize>,
    generation: u64,
}

/// 拥有屏幕的帧的**历史**行，与其上流式覆盖的回复分开缓存。
///
/// 这种拆分正是关键。过去用一个缓存以流式文本长度为键，每来一个 chunk 就重新渲染整个会话——在 1,000 回合的会话中测得 12.8 ms，占 60 fps 帧的 77%，而且是*每个 chunk*（`docs/ui/full-screen.md` *Performance*）。这里的一切都以“可能改变已完成行**是什么**”的内容为键，而进行中的回复每帧追加在其上：于是每个 chunk 的成本是 O(reply)，而不是 O(session)。
/// 跟随尾部时 `FullTail` 中保留的最大缓存行数，使长会话的内存占用保持有界（向上滚动时旧行会按需重建）。
const FULL_TAIL_MAX_LINES: usize = 4_000;

#[derive(Default)]
pub(crate) struct FullTail {
    /// 这些行所属的会话：主会话为 `None`，否则为正在查看的 agent id。
    agent: Option<String>,
    /// 会话的身份——其 generation 和长度——这样 `/clear`、回退或 `/resume` 会触发重建，而普通追加不会（流式回复在稳定之前不在 `history` 中）。
    generation: (u64, usize),
    /// 已渲染到 `lines` 中的已提交历史切片长度（用于增量追加）。
    committed_len: usize,
    /// 是否在 `FULL_TAIL_MAX_LINES` 上限下从顶部裁掉了较旧的行。
    trimmed_head: bool,
    /// 从会话头部裁掉了多少行：`lines` 的行号加上它就是内容行号。跟随尾部时
    /// 裁到上限，一旦滚动或展开把 `full_top` 变成 `Some`，重建就会恢复未裁剪的
    /// 完整尾部，滚动状态必须按这个差值换算（`docs/ui/redesign.md` §1.10）。
    trimmed: usize,
    width: u16,
    theme: zeroth::app::Theme,
    /// banner 和已完成项。pin 和命中图读取的每项偏移量就存放在旁边的 `full_prompts` 和 `full_items` 中，并在重建时写入。
    lines: Vec<ratatui::text::Line<'static>>,
}

/// 拥有屏幕模式从 `App` 加尺寸推导出的一切——帧缓存、滚动锚点、命中图、指针状态和展开集合——都放在一个值中，因此 `Session` 不是视图的所有者（`docs/architecture/core-host-split.md` Phase 1）。
///
/// 每个字段都能从 `App` + 终端尺寸重建；没有一个是产品所需内容的唯一副本。这就是让第二个会话以后能拥有自己视图的原因，也是 `a_fresh_view_rebuilds_the_same_frame` 测试所固定的内容。
#[derive(Default)]
pub(crate) struct ConversationView {
    /// Ctrl+O overlay 增量构建的 transcript。
    pub(crate) transcript: ui::TranscriptCache,
    /// Ctrl+D overlay 构建的上下文窗口。
    pub(crate) context: ui::ContextCache,
    /// live region 的按 surface 缓存：按键之间的 composer，以及其他区域在成为 surface 之后的内容（`ui::Scene`，`docs/research/tui-rendering.md`）。
    pub(crate) live_cache: ui::SurfaceCache,
    /// 拥有屏幕的帧的已完成历史行（[`FullTail`]）。
    pub(crate) full_tail: Option<FullTail>,
    /// 滚动锚点：显示在顶部的尾部行，或 `None` 表示跟随尾部。
    pub(crate) full_top: Option<usize>,
    /// `full_top` 是否在长流式回复期间于当前回合开始时自动锚定（相对于用户手动滚动）。
    pub(crate) full_auto_anchor: bool,
    /// 我们已经自动锚定过一次的回合的 `start` 行，这样在同一回合中向下滚到底部时不会再重新锚定它。
    pub(crate) full_paused_turn: Option<usize>,
    /// 视口不在底部期间到达了多少行（F10 的 `↓ N new`）。回到底部即清零。
    pub(crate) full_unseen: u64,
    /// 上一帧的尾部长度——行数的增量就是「新到的行」。
    pub(crate) full_seen_len: usize,
    pub(crate) full_tail_dirty: bool,
    pub(crate) full_tab_hits: ui::SessionBarHits,
    pub(crate) full_tab_press: Option<Option<String>>,
    pub(crate) full_reading: std::collections::HashMap<Option<String>, FullReading>,
    /// 已绘制尾部的长度和会话窗口高度。
    pub(crate) full_len: usize,
    pub(crate) full_conv_h: usize,
    /// 本帧的流式行，追加在 [`full_tail`](Self::full_tail) 之后。
    pub(crate) full_stream_lines: Vec<ratatui::text::Line<'static>>,
    /// 流式正文行的渲染缓存：`(正文, 宽度, 路径策略, 行, 安全复用边界)`。整段
    /// 正文每帧重渲染是平方级开销（长回复时状态帧都跟着卡，#7）；文本没变就
    /// 复用，没变整段但只是变长时，只重渲染已缓存安全边界之后的增量
    /// （[`try_incremental_stream_render`]），其余情况整段重算。
    pub(crate) full_stream_render_cache: Option<StreamRenderCache>,
    /// 与上一帧绘制时完全相同的会话行。
    pub(crate) full_window: Vec<ratatui::text::Line<'static>>,
    pub(crate) full_hover: Option<(u16, u16)>,
    pub(crate) full_press: Option<(usize, u16)>,
    /// 左键按下落在输入框里：随后的拖动拉的是输入框自己的选区，不是对话
    /// 正文的（`docs/input/textarea.md`）。
    pub(crate) composer_press: bool,
    pub(crate) full_select: Option<((usize, u16), (usize, u16))>,
    pub(crate) full_bar_drag: Option<(u16, usize)>,
    pub(crate) full_start: usize,
    pub(crate) full_expanded: std::collections::HashSet<usize>,
    pub(crate) full_items: Vec<(usize, usize, usize)>,
    pub(crate) full_anchor: Option<(usize, usize)>,
    pub(crate) full_prompts: Vec<ui::UserPrompt>,
    /// 尾部里最后一条助手消息的首行：最终答复落在历史里之后，锚点就落在它
    /// 身上（`update_turn_top_anchor`）。
    pub(crate) full_answer_start: Option<usize>,
    /// 最近一条助手消息的首行（不被其后的工具项清掉）：流式段落定成历史行
    /// 时，把停在流式段里的阅读位置平移过来的落点（`prepare_full_tail`）。
    pub(crate) full_last_answer_start: Option<usize>,
    pub(crate) full_sticky_rows: usize,
    pub(crate) full_pin_row: Option<usize>,
    pub(crate) full_pin_hover: bool,
    pub(crate) full_pin_press: bool,
    pub(crate) full_live_reasoning_expanded: bool,
    pub(crate) full_live_reasoning_range: Option<(usize, usize)>,
    /// 本次启动的升级提示：`(latest, current, command)`。它不进入会话历史，
    /// 由视图记住并在每次整帧重绘时画在 banner 下方。
    pub(crate) full_notice: Option<(String, String, String)>,
}

/// F10 的计数：视口不在底部（`anchored`）时，尾部相对上一帧增长多少行就记多少；
/// 回到底部清零。`seen_len` 记的是上一帧的尾部长度，即使不在底部也每帧更新——
/// 锚定期间的行数增量才是"新到的"，累加历史长度会把一次重建算成几百条新内容。
#[must_use]
fn unseen_after(anchored: bool, unseen: u64, seen_len: usize, tail_len: usize) -> (u64, usize) {
    if anchored {
        let grew = tail_len.saturating_sub(seen_len) as u64;
        (unseen.saturating_add(grew), tail_len)
    } else {
        (0, tail_len)
    }
}

impl ConversationView {
    /// 在**清除重建**（`reflow`）之前丢弃 surface 缓存：resize、`/clear`、回退或打开 overlay 下的 reflow 都会从历史重建屏幕，因此缓存的单元格不再被认为在屏幕上。普通的 overlay 返回有意**不会**走到这里——它通过普通绘制刷新队列并复用 surface（`docs/research/tui-rendering.md`，`docs/ui/overlay-repaint.md`）。
    fn purge_surface_caches(&mut self) {
        self.live_cache.clear();
    }
}

/// 空屏字标的显示条件：主会话、还没有任何回合。
///
/// 欢迎页是固定表面，图片分支在绘制作用域之外构建；它全是静态的，
/// 不为空屏排动画帧（`docs/ui/redesign.md`）。
fn welcome_visible(app: &App) -> bool {
    app.viewed_agent().is_none()
        && app.conversation.history.is_empty()
        && app.streaming_text().is_none()
        && !app.turn_active()
}

/// 当缓存过时时，把拥有屏幕的帧的**历史**行重建到 `view` 中——这是 [`Session::full_tail_lines`] 的自由部分，接收 app、view 和宽度，使缓存可以在没有终端（以及以后没有 `Session`）的情况下被测试。它还会存储帧在行旁边读取的 pin/命中偏移量。
fn frame_history(app: &App, view: &mut ConversationView, width: u16) {
    let theme = ui::active_theme();
    let agent_id = app.viewed_agent().map(|run| run.id.as_str());
    let viewing_agent = agent_id.is_some();
    view.full_reading
        .retain(|id, _| id.as_deref().is_none_or(|id| app.agent(id).is_some()));
    let generation = if let Some(run) = app.viewed_agent() {
        (run.history.len() as u64, run.tool_queue.len())
    } else {
        (app.history_generation(), app.conversation.history.len())
    };
    // 旧尾部裁掉了多少行：只有同一会话（agent、generation、宽度、主题都相同）
    // 的行号才可直接换算；重建可能把裁剪过的尾部恢复成完整尾部，滚动状态要跟着平移。
    let previous_trimmed = view
        .full_tail
        .as_ref()
        .filter(|tail| {
            tail.agent.as_deref() == agent_id
                && tail.generation.0 == generation.0
                && tail.width == width
                && tail.theme == theme
        })
        .map(|tail| tail.trimmed);
    // 不同的会话拥有不同的滚动锚点和展开单元格。主历史被替换时只使主索引失效。
    if let Some(previous) = view
        .full_tail
        .as_ref()
        .map(|tail| (tail.agent.clone(), tail.generation, tail.width, tail.theme))
    {
        let (previous, g, _, _) = previous;
        let switched = previous.as_deref() != agent_id;
        if switched {
            view.full_reading.insert(
                previous.clone(),
                FullReading {
                    top: view.full_top.take(),
                    expanded: std::mem::take(&mut view.full_expanded),
                    generation: g.0,
                },
            );
            if let Some(saved) = view.full_reading.remove(&app.overlays.agent_view)
                && (viewing_agent || saved.generation == generation.0)
            {
                view.full_top = saved.top;
                view.full_expanded = saved.expanded;
            }
        } else if !viewing_agent && g.0 != generation.0 {
            view.full_top = None;
            view.full_expanded.clear();
        }
        if switched || (!viewing_agent && g.0 != generation.0) {
            view.full_hover = None;
            view.full_press = None;
            view.full_select = None;
            view.full_bar_drag = None;
            view.full_items.clear();
            view.full_anchor = None;
        }
    }
    let history_cached = view.full_tail.as_ref().is_some_and(|tail| {
        tail.agent.as_deref() == agent_id
            && tail.generation == generation
            && tail.width == width
            && tail.theme == theme
            && !view.full_tail_dirty
            && !(tail.trimmed_head && view.full_top.is_some())
    });
    if history_cached {
        return;
    }
    // welcome 是固定表面：在滚动作用域之外构建，图片才能落到终端上；
    // 它只在空会话出现，一旦有回合就会被普通 banner / 历史替代。
    let welcome = if welcome_visible(app) {
        Some(ui::welcome_lines(app, width))
    } else {
        None
    };
    // 全屏滚动帧只允许用户明确要求的 `show_image` 图片：完整的 conversation
    // 变体会过滤掉 `read` 图片（它们是文本事实行），welcome / Ctrl+O 的图片
    // 照旧在各自的作用域外放置。
    // 助手回复中单独的 URL 行会变成图标 + 链接行（`docs/ui/rich-links.md`）：纯重写，无抓取，无缓存。
    let row_line = |line: &Line<'static>| -> Option<Vec<Line<'static>>> {
        let text: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        let trimmed = text.trim();
        // 助手项目符号会加在消息的第一行上；其上的链接仍然是单独的链接。
        let url = trimmed.strip_prefix("● ").unwrap_or(trimmed).trim();
        // 单独的**文件路径**——整行一个路径，允许名字里有空格与非 ASCII——
        // 会变成 devicon + 路径行（`docs/ui/links.md` *File paths*）。判定在
        // `links::is_file_path_line`：首段带点的 `word/word` 更像未知主机，
        // 留给下面的 URL 行规则。
        if let Some(rows) = ui::file_link_line_lines(url, width, app.path_display()) {
            return Some(rows);
        }
        ui::link_line_lines(url, width)
    };
    let card_for = |item: &HistoryItem, line: &Line<'static>| match item {
        HistoryItem::Message(message) if message.role == Role::Assistant => row_line(line),
        _ => None,
    };
    let mut committed_len = 0usize;
    if app.viewed_agent().is_none() {
        let held = app.tool_group_range().map(|range| range.start);
        let history = ui::committed_history(&app.conversation.history, app.tool_queue(), held);
        committed_len = history.len();
        if let Some(existing) = view.full_tail.as_mut()
            && existing.agent.is_none()
            && existing.width == width
            && existing.theme == theme
            && !view.full_tail_dirty
            && !(existing.trimmed_head && view.full_top.is_some())
            && existing.generation.0 == generation.0
            && existing.committed_len > 0
            && existing.committed_len < history.len()
            && matches!(
                history.get(existing.committed_len - 1),
                Some(
                    HistoryItem::Message(_)
                        | HistoryItem::Summary(_)
                        | HistoryItem::AgentGroup(_)
                        | HistoryItem::AgentNotice(_)
                        | HistoryItem::Compaction(_)
                )
            )
            && !history[existing.committed_len..]
                .iter()
                .any(|item| matches!(item, HistoryItem::Summary(_)))
        {
            let base = existing.lines.len();
            let prev_len = existing.committed_len;
            let expanded = &view.full_expanded;
            let extra = ui::conversation_lines_carded_fullscreen_live(
                &history[prev_len..],
                width,
                app.path_display(),
                app.settings().verbose,
                |rel_idx| expanded.contains(&(prev_len + rel_idx)),
                card_for,
                |rel_idx, start, count| {
                    let abs_idx = prev_len + rel_idx;
                    match &history[abs_idx] {
                        HistoryItem::Message(message) => match message.role {
                            Role::User => {
                                // 新的一回合：上一回合的答复不再是读者该落下的位置。
                                view.full_answer_start = None;
                                view.full_last_answer_start = None;
                                view.full_prompts.push(ui::UserPrompt {
                                    start: base + start,
                                    end: base + start + count,
                                    text: std::sync::Arc::from(message.text.as_str()),
                                });
                            }
                            Role::Assistant => {
                                view.full_answer_start = Some(base + start);
                                view.full_last_answer_start = Some(base + start);
                            }
                            _ => {}
                        },
                        // 答复之后又有工具/思考在跑：过程重新占屏，读者该跟着尾部
                        // 走，而不是钉在答复首行（见 `update_turn_top_anchor`）。
                        HistoryItem::Tool(_)
                        | HistoryItem::AgentGroup(_)
                        | HistoryItem::TaskCall(_)
                        | HistoryItem::Reasoning(_)
                        | HistoryItem::HookNote(_) => view.full_answer_start = None,
                        _ => {}
                    }
                    if ui::is_expandable(&history[abs_idx]) {
                        view.full_items.push((base + start, count, abs_idx));
                    }
                },
                app.turn_active(),
            );
            let trimmed_before = existing.trimmed;
            existing.lines.extend(extra);
            existing.generation = generation;
            existing.committed_len = history.len();
            let dropped = if view.full_top.is_none() {
                trim_full_tail_to_cap(
                    &mut existing.lines,
                    &mut view.full_prompts,
                    &mut view.full_items,
                )
            } else {
                0
            };
            if dropped > 0 {
                existing.trimmed_head = true;
            }
            existing.trimmed = trimmed_before.saturating_add(dropped);
            let trimmed_after = existing.trimmed;
            rebase_scroll_state(view, trimmed_before, trimmed_after);
            return;
        }
    }
    // 主会话每次整帧重建都重新核对图片文件：整帧持有图片预留行，文件在会话
    // 中途被删时，登记表里的尺寸会让帧继续占着空白块（`docs/ui/images.md`，
    // *A picture whose file is gone*）。旧的 inline 重建也是这么做的；增量
    // 追加的路径不查，那里没有整屏重排。
    if app.viewed_agent().is_none() {
        let held = app.tool_group_range().map(|range| range.start);
        recheck_pictures(ui::committed_history(
            &app.conversation.history,
            app.tool_queue(),
            held,
        ));
    }
    let mut answer: Option<usize> = None;
    let mut last_answer: Option<usize> = None;
    let (mut lines, mut prompts, mut items, answer, last_answer) = match app.viewed_agent() {
        Some(run) => {
            // agent 的会话视图每次调用保留一个单元格：其单元格以它自己运行所产生的记录为键（`docs/agents/agent-view-streaming.md`）。
            let history = ui::committed_history(&run.history, &run.tool_queue, None).to_vec();
            recheck_pictures(&history);
            let mut prompts = Vec::new();
            let mut items = Vec::new();
            let expanded = &view.full_expanded;
            let mut lines = ui::conversation_lines_carded_fullscreen(
                &history,
                width,
                app.path_display(),
                true,
                |index| expanded.contains(&index),
                card_for,
                |index, start, count| {
                    match &history[index] {
                        HistoryItem::Message(message) => match message.role {
                            Role::User => {
                                answer = None;
                                last_answer = None;
                                prompts.push(ui::UserPrompt {
                                    start,
                                    end: start + count,
                                    text: std::sync::Arc::from(message.text.as_str()),
                                });
                            }
                            Role::Assistant => {
                                answer = Some(start);
                                last_answer = Some(start);
                            }
                            _ => {}
                        },
                        // 答复之后又起了工具：那一段过程在屏，锚点让给它。
                        HistoryItem::Tool(_)
                        | HistoryItem::AgentGroup(_)
                        | HistoryItem::TaskCall(_)
                        | HistoryItem::Reasoning(_)
                        | HistoryItem::HookNote(_) => answer = None,
                        _ => {}
                    }
                    if ui::is_expandable(&history[index]) {
                        items.push((start, count, index));
                    }
                },
            );
            // 失败通知不进入 agent 的历史（`AgentRun` 只保留 `error` 字段），
            // 因此从字段补在已解析单元格与部分回复之后——旧提交路径的顺序。
            if let Some(error) = &run.error {
                lines.extend(ui::message_lines(Role::Error, error, width));
            }
            (lines, prompts, items, answer, last_answer)
        }
        None => {
            // 保持中的 read/search 组已经作为 live 单元格渲染（`conversation_live_lines`，由 `tailed_with_stream` 追加），因此已稳定的历史必须在它之前停止；直接使用 `&app.conversation.history` 会把同一组绘制两次——一次作为过去式行，一次作为运行中的单元格（`docs/ui/full-screen.md` *A held group is one cell*）。
            let held = app.tool_group_range().map(|range| range.start);
            let history = ui::committed_history(&app.conversation.history, app.tool_queue(), held);
            let mut prompts = Vec::new();
            let mut items = Vec::new();
            let expanded = &view.full_expanded;
            let lines = ui::conversation_lines_carded_fullscreen_live(
                history,
                width,
                app.path_display(),
                app.settings().verbose,
                |index| expanded.contains(&index),
                card_for,
                |index, start, count| {
                    match &history[index] {
                        HistoryItem::Message(message) => match message.role {
                            Role::User => {
                                answer = None;
                                last_answer = None;
                                prompts.push(ui::UserPrompt {
                                    start,
                                    end: start + count,
                                    text: std::sync::Arc::from(message.text.as_str()),
                                });
                            }
                            Role::Assistant => {
                                answer = Some(start);
                                last_answer = Some(start);
                            }
                            _ => {}
                        },
                        // 答复之后又起了工具：那一段过程在屏，锚点让给它。
                        HistoryItem::Tool(_)
                        | HistoryItem::AgentGroup(_)
                        | HistoryItem::TaskCall(_)
                        | HistoryItem::Reasoning(_)
                        | HistoryItem::HookNote(_) => answer = None,
                        _ => {}
                    }
                    if ui::is_expandable(&history[index]) {
                        items.push((start, count, index));
                    }
                },
                app.turn_active(),
            );
            (lines, prompts, items, answer, last_answer)
        }
    };
    // banner 是帧顶部的品牌块：空会话用上面在滚动作用域外构建的 welcome；
    // 其余情况用纯文本 banner。纯文本是因为整帧会在图片下面滚动重绘，
    // 图形 mascot 会在它待过的位置留下鬼影（`ui::header_lines_plain`）。
    let banner = if let Some(welcome) = welcome {
        welcome
    } else {
        ui::header_lines_plain(app, width)
    };
    // `banner_tail` 会把 banner 和一个空白行放到会话上方；用户消息和项的偏移量紧随其后。
    // 全屏的升级卡片也属于 banner 块：它不在历史里，由视图状态记住并每帧重画。
    let mut banner = banner;
    if let Some((latest, current, command)) = &view.full_notice {
        banner.extend(ui::update_notice_lines(
            width,
            current,
            latest,
            &super::config::update_repo_url(),
            command,
        ));
    }
    let offset = banner.len() + usize::from(!banner.is_empty());
    for prompt in &mut prompts {
        prompt.start += offset;
        prompt.end += offset;
    }
    for (start, _, _) in &mut items {
        *start += offset;
    }
    let answer = answer.map(|start| start + offset);
    let last_answer = last_answer.map(|start| start + offset);
    lines = ui::banner_tail(banner, lines);
    let trimmed = if view.full_top.is_none() {
        let n = trim_full_tail_to_cap(&mut lines, &mut prompts, &mut items);
        if n > 0 {
            lines.shrink_to_fit();
        }
        n
    } else {
        0
    };
    view.full_prompts = prompts;
    view.full_items = items;
    view.full_answer_start = answer;
    view.full_last_answer_start = last_answer;
    view.full_tail_dirty = false;
    rebase_scroll_state(view, previous_trimmed.unwrap_or(0), trimmed);
    view.full_tail = Some(FullTail {
        agent: app.overlays.agent_view.clone(),
        generation,
        committed_len,
        trimmed_head: trimmed > 0,
        trimmed,
        width,
        theme,
        lines,
    });
}

/// 回合进行中时 live 状态多久重新布置下一次动画帧：驱动动词的 shimmer 扫动，并在无事件的暂停期间保持计时器前进。
pub(crate) const STATUS_FRAME_INTERVAL: std::time::Duration = std::time::Duration::from_millis(80);

/// How often the automation row redraws while a wakeup is armed
/// (`docs/ui/schedule.md`). The countdown is in whole seconds; waking twice a
/// second keeps the step visually on time without a per-frame cost. Only armed
/// sessions pay it — an idle session with no timer still sleeps.
pub(crate) const SCHEDULE_FRAME_INTERVAL: std::time::Duration =
    std::time::Duration::from_millis(500);

/// resize / `/clear` / 历史回退后重新渲染的历史行数上限。整帧从 `App` 历史重建，这里设上限，使病态长的会话不会让一次重绘变成无界分配；对任何真实会话，10k 实际上就是“全部”。
pub(crate) const RESIZE_REFLOW_MAX_ROWS: usize = 10_000;

/// 流式渲染缓存里记录的**安全复用边界**（Task #14）：正文在字节
/// [`byte`](Self::byte) 处切开时，前缀的渲染行与整段渲染完全一致——在
/// [`lines`](Self::lines) 之后、下一块的分隔行（`separator` 为真时）或紧接
/// 的下一行（为假时）开始拼接增量渲染即可。前缀部分（散文段落 + 其后的
/// 空行）不含围栏代码或 `$$` 数学块（可能未闭合、其内容会被之后的行改写），
/// 段落首行之前的空行保证根作用域容器（引用/列表/脚注定义）都已关闭、段落
/// 首行本身是纯散文（不是列表项/标题/引用/表格行——那些会从容器状态读初始
/// 横幅与编号）。详见 [`safe_stream_boundary`]。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StreamBoundary {
    /// 字节偏移：`text[..byte]` 是可复用前缀，`text[byte..]` 是另行渲染的增量。
    pub(crate) byte: usize,
    /// 前缀渲染出的行数（已去掉最终渲染的尾随空行裁剪），拼接时取缓存的
    /// 前 `lines` 行。
    pub(crate) lines: usize,
    /// `lines` 处是否还有一条分隔行（单个全空白缩进 span）属于下一块——
    /// 增量渲染本身不产出这条，它在整段渲染里由“前一块已存在”触发，所以复用
    /// 时要从缓存原样带上（或在缓存没有时补一条同构的行）。
    pub(crate) separator: bool,
}

/// `(正文, 宽度, 路径策略, 渲染行, 安全复用边界)`；`repaint_conversation` 清空它。
pub(crate) type StreamRenderCache = (
    String,
    u16,
    zeroth_model::tools::PathDisplay,
    Vec<Line<'static>>,
    Option<StreamBoundary>,
);

/// 渲染一行普通消息正文的方式与 `update_full_stream_lines` 相同；增量渲染都
/// 走这里，保证与全渲染逐行可比。
fn render_stream_text(
    text: &str,
    width: u16,
    paths: &zeroth_model::tools::PathDisplay,
) -> Vec<Line<'static>> {
    ui::message_lines_with_paths(Role::Assistant, text, width, Some(paths))
}

/// `ui` 渲染的块间分隔行：恰好一个等于 `INDENT`（`"  "`）的 span。
fn is_separator_row(line: &Line<'static>) -> bool {
    line.spans.len() == 1 && line.spans[0].content.as_ref() == "  "
}

/// 只含消息标记的首行占位——`ui` 对空/全空正文的渲染结果（增量全是空白或
/// 未闭合围栏等不产出内容的增量时会得到它）。
fn is_bullet_only_row(line: &Line<'static>) -> bool {
    line.spans.len() == 1 && line.spans[0].content.as_ref() == "● "
}

/// 把一段单独渲染的增量整理成可拼接的形式（Task #14）。
///
/// 单独渲染时第一行带 `● ` 消息标记、其余行带两格缩进；拼接后第一行要改
/// 回普通缩进。全部空白/不产出内容的增量渲染成单个标记行占位，归一化为空；
/// 首行不合该形状（合并不了的单 span 内容行、空行首行、分隔行首行）返回
/// `None`，交由调用方整段重渲染——保守失败好过拼错。
fn normalize_stream_delta(mut lines: Vec<Line<'static>>) -> Option<Vec<Line<'static>>> {
    if lines.len() == 1 && is_bullet_only_row(&lines[0]) {
        return Some(Vec::new());
    }
    let first = lines.first()?;
    if first.spans.is_empty() || is_separator_row(first) {
        return None;
    }
    if first.spans.len() == 1 {
        return None;
    }
    lines[0].spans[0] = Span::raw("  ");
    Some(lines)
}

/// 一行会不会是纯散文文本（不是标题/引用/列表标记/围栏/表格行/缩进代码/
/// 数学块）：这些行都从块状态读出自己的前缀或会改变块结构，含它们段落
/// 不能用作复用边界的前缀段落。与 `ui::assistant` 的块分类保持一致的
/// 保守子集——宁可漏判（不复用）也不要误判。
fn plain_prose_line(line: &str) -> bool {
    let t = line.trim_start();
    if t.is_empty() {
        return false;
    }
    // 4+ 空格（或 tab）开头是缩进代码块。
    if line.starts_with("    ") || line.starts_with('\t') {
        return false;
    }
    if t.starts_with('#') || t.starts_with('>') {
        return false;
    }
    if t == "$$" {
        return false;
    }
    // 围栏行（至多 3 个空格后 ≥3 个 ` 或 ~）。
    if fence_run(line).is_some() {
        return false;
    }
    // 无序列表标记 / 有序列表标记（`3.` / `3)`，CommonMark 允许任意位数；
    // 渲染器只认有界长度，这里宁可多排除）。
    if (t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ "))
        || t == "-"
        || t == "*"
        || t == "+"
    {
        return false;
    }
    let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0
        && (t[digits..].starts_with(". ") || t[digits..].starts_with(") ") || &t[digits..] == ".")
    {
        return false;
    }
    // 表格行以 `|` 开头，或任意位置有 `|` 且有相邻分隔行——保守地只要含 `|`
    // 就排除：散文里少见竖线，漏一次复用无碍，误判会让表格状态错位。
    if t.starts_with('|') || t.contains('|') {
        return false;
    }
    true
}

/// 行首至多 3 个空格之后的一串围栏字符（`` ` `` 或 `~`）：返回字符与长度；
/// 少于 3 个、或前面缩进超过 3 格，都返回 `None`。
fn fence_run(line: &str) -> Option<(u8, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i] == b' ' {
        i += 1;
    }
    if i > 3 || i >= bytes.len() {
        return None;
    }
    let c = bytes[i];
    if c != b'`' && c != b'~' {
        return None;
    }
    let mut n = 0;
    while i + n < bytes.len() && bytes[i + n] == c {
        n += 1;
    }
    (n >= 3).then_some((c, n))
}

/// 找出正文里**最后一个安全复用边界**的字节偏移（Task #14），找不到返回
/// `None`。边界必须是某行行首（或正文末尾），且满足
/// [`StreamBoundary`] 文档里列的条件：边界处不在围栏代码 / `$$` 数学块内，
/// 边界之前的最后一个非空行属于一个纯散文段落（[`plain_prose_line`]），
/// 该段落之前是空行（或正文开头），且段落首行处也不在围栏/数学块内。
/// 段落之后到边界之间可以有任意多空行。纯文本扫描即可，不依赖渲染器状态：
/// 围栏与数学块的开合只由整行文本决定。
fn safe_stream_boundary(text: &str) -> Option<usize> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut starts: Vec<usize> = Vec::with_capacity(lines.len());
    let mut off = 0usize;
    for line in &lines {
        starts.push(off);
        off += line.len() + 1;
    }
    // 每行行首时是否在围栏/数学块内（围栏按 CommonMark：同字符、长度
    // 不小于开围栏、其余全空白才算闭合；更保守——任意同字符围栏行都闭合，
    // 也就只会少找边界）。
    let mut fence: Option<(u8, usize)> = None;
    let mut math = false;
    let mut clean_at: Vec<bool> = Vec::with_capacity(lines.len() + 1);
    for line in &lines {
        clean_at.push(fence.is_none() && !math);
        match fence {
            Some((c, n)) => {
                if let Some((c2, n2)) = fence_run(line)
                    && c2 == c
                    && n2 >= n
                    && line.trim().trim_matches(c as char).trim().is_empty()
                {
                    fence = None;
                }
            }
            None if math => {
                if line.trim() == "$$" {
                    math = false;
                }
            }
            None if fence_run(line).is_some() => {
                if let Some(r) = fence_run(line) {
                    fence = Some(r);
                }
            }
            None => {
                if line.trim() == "$$" {
                    math = true;
                }
            }
        }
    }
    clean_at.push(fence.is_none() && !math);
    // 候选边界是行首下标 i（1..=lines.len()，等于末尾是 sentinel）。
    // 从后往前找第一个满足条件的。
    let is_blank = |idx: usize| lines[idx].trim().is_empty();
    for i in (1..=lines.len()).rev() {
        let b = if i == lines.len() {
            text.len()
        } else {
            starts[i]
        };
        if b == 0 || b > text.len() || !clean_at[i] {
            continue;
        }
        // 边界紧前一行必须为空行（sentinel 即正文最后一行必须为空），
        // 这样段落已确凿结束、pending 状态干净。
        if !is_blank(i - 1) {
            continue;
        }
        // 最后一个非空行 j 与它所在的连续非空段落 [k, j]。
        let mut j = i - 1;
        loop {
            if !is_blank(j) {
                break;
            }
            if j == 0 {
                return None;
            }
            j -= 1;
        }
        let mut k = j;
        while k > 0 && !is_blank(k - 1) {
            k -= 1;
        }
        // 段落首行之前须是空行或正文开头（连续段落的定义已保证空行/开头，
        // 写出来是为可读性）；段落必须全是纯散文，且首行处不在围栏/数学内。
        if k > 0 && !is_blank(k - 1) {
            continue;
        }
        if !clean_at[k] {
            continue;
        }
        if (k..=j).all(|idx| plain_prose_line(lines[idx])) {
            return Some(b);
        }
    }
    None
}

/// 全渲染后为整段正文计算可供下次增量复用的边界（Task #14）：文本上找到安全
/// 边界后，用前缀单独渲染一遍数行数、并确认全渲染在该行数处是否还有一条
/// 分隔行属于下一块——行数映射以真实渲染为准，不在 `view` 里另维护一份
/// 渲染器逻辑。探针渲染若得不到内容（不应发生）就放弃边界。
fn stream_boundary_for(
    text: &str,
    lines: &[Line<'static>],
    width: u16,
    paths: &zeroth_model::tools::PathDisplay,
) -> Option<StreamBoundary> {
    let byte = safe_stream_boundary(text)?;
    if byte == 0 {
        return None;
    }
    let probe = render_stream_text(&text[..byte], width, paths);
    if probe.len() == 1 && is_bullet_only_row(&probe[0]) {
        return None;
    }
    let line_count = probe.len();
    let separator = lines.get(line_count).is_some_and(is_separator_row);
    Some(StreamBoundary {
        byte,
        lines: line_count,
        separator,
    })
}

/// 增量复用：新正文以缓存正文为前缀、宽度与路径策略相同时，只渲染缓存安全
/// 边界之后的增量并拼到缓存的前缀行上（Task #14），返回拼接结果与新的安全
/// 边界（若增量里出现了更新的边界就前进到那里，否则留在原边界）。任何
/// 前置条件不满足——不是纯增长、缓存没有边界、缓存行数对不上边界、
/// 增量渲染形状异常——都返回 `None`，调用方整段重渲染。
fn try_incremental_stream_render(
    cache: &StreamRenderCache,
    text: &str,
    width: u16,
    paths: &zeroth_model::tools::PathDisplay,
) -> Option<(Vec<Line<'static>>, Option<StreamBoundary>)> {
    let (cached_text, cached_width, cached_paths, cached_lines, boundary) = cache;
    if *cached_width != width || cached_paths != paths {
        return None;
    }
    if text.len() <= cached_text.len() || !text.starts_with(cached_text.as_str()) {
        return None;
    }
    let bnd = (*boundary)?;
    if bnd.byte == 0 || bnd.byte > cached_text.len() {
        return None;
    }
    if bnd.separator {
        if !(cached_lines.get(bnd.lines).is_some_and(is_separator_row)) {
            return None;
        }
    } else if bnd.lines != cached_lines.len() {
        return None;
    }
    let delta = normalize_stream_delta(render_stream_text(&text[bnd.byte..], width, paths))?;
    let delta_len = delta.len();
    let mut out: Vec<Line<'static>> = cached_lines[..bnd.lines].to_vec();
    let base_lines = out.len();
    if delta_len > 0 {
        out.push(if bnd.separator {
            cached_lines[bnd.lines].clone()
        } else {
            Line::from(Span::raw("  "))
        });
        out.extend(delta);
    }
    // 增量里若出现了更新的安全边界就前进；探针得不到内容就留在原边界——
    // 原边界在新正文里依然安全（新增长只是它之后的追加）。
    let new_boundary = match safe_stream_boundary(text) {
        Some(b2) if b2 > bnd.byte => {
            let probe = render_stream_text(&text[bnd.byte..b2], width, paths);
            if probe.len() == 1 && is_bullet_only_row(&probe[0]) {
                Some(StreamBoundary {
                    byte: bnd.byte,
                    lines: base_lines,
                    separator: delta_len > 0,
                })
            } else {
                let kd = probe.len();
                // `out` 里的增量行就是单独渲染归一化后的同一批行（带回插入的
                // 分隔行偏移），`kd` 是增量口径的行数；越界到增量末尾即没有
                // 分隔行，行数钳到 `out` 末尾。
                let sep = out
                    .get(base_lines + usize::from(delta_len > 0) + kd)
                    .is_some_and(is_separator_row);
                Some(StreamBoundary {
                    byte: b2,
                    lines: base_lines + usize::from(delta_len > 0) + kd,
                    separator: sep,
                })
            }
        }
        _ => Some(StreamBoundary {
            byte: bnd.byte,
            lines: base_lines,
            separator: delta_len > 0,
        }),
    };
    Some((out, new_boundary))
}

impl Session<'_> {
    /// 当前状态与尺寸下实时区域的高度；绘制和鼠标命中共用同一个布局。
    pub(crate) fn live_region_height(&self) -> u16 {
        live_region_height(&self.conversation.app, self.screen.screen())
    }

    /// 为刚处理的按键调度重绘。落在 `PasteBurst` 中的普通键入字符会请求一个稍后一拍启动的*宽松*帧，而不是立即帧；**首先咨询突发检测器**，因此粘贴的字符绝不会走紧急路径而使 pty 饱和。随后编辑 composer 的按键会获得紧急帧——它使用自己的 2 ms 下限，并把已排队的动画帧提前，这样流式回复无法把一次按键压住整整一个 8.33 ms 拍。其他每个按键（导航、快捷键、一次运行的起始字符）都保持 120 fps 下限，以合并重绘（`docs/architecture/input-latency.md`，`zeroth::paste`）。
    pub(crate) fn schedule_for_key(&mut self, key: &KeyEvent) {
        let plain_char =
            matches!(key.code, KeyCode::Char(_)) && !key.modifiers.contains(KeyModifiers::CONTROL);
        if !plain_char {
            self.burst.reset(); // 导航/提交键会结束任何突发
        }
        if plain_char && self.burst.note_char(std::time::Instant::now()) {
            self.frame.schedule_frame_in(paste::BURST_CHAR_INTERVAL);
        } else if edits_composer(key) {
            self.frame.schedule_frame_urgent();
        } else {
            self.frame.schedule_frame();
        }
    }

    /// 当前状态下必须接入应用尾部的 framed-view 行——例如屏幕高的 `/hooks` 页面顶部——或者没有任何内容接入时为 `None`（`ui::view_flow`，`docs/ui/view-flow.md`）。像每次整帧重建一样设有上限。
    pub(crate) fn current_view_flow(&self) -> Option<ui::ViewFlow> {
        let screen = self.screen.screen();
        ui::view_flow_squeezed(
            &self.conversation.app,
            screen.width,
            screen.height,
            self.full_live_height(),
            RESIZE_REFLOW_MAX_ROWS,
        )
    }

    /// 拥有屏幕模式下实时区域实际的高度：让出一行给会话窗口（与绘制时
    /// 的 clamp 相同）。流式条的流动判定必须用这个值，而不是整屏。
    fn full_live_height(&self) -> u16 {
        let screen = self.screen.screen();
        self.live_region_height()
            .min(screen.height.saturating_sub(1))
    }

    /// 以当前增长后的高度渲染 live region 并放置光标。即使回复正在流式传输，composer 也保留其光标；只有 overlay 会隐藏它（`enter_overlay`）。
    ///
    /// 权限提示占用底部实时区域；关闭后同一整帧路径自然恢复对话窗口。
    pub(crate) fn draw_conversation(&mut self) -> io::Result<()> {
        // 每帧廉价地计算一次条带预览（O(一行)；正在成形的表格只重新渲染自己的块），使状态动画永远不必重新渲染整个回复——并注入其行数，以便布局预留它。见 `docs/ui/markdown.md`、`docs/ui/table-streaming.md`。
        //
        // 拥有屏幕的模式已经把流式回复作为会话的一部分绘制（`full_tail_lines`），因此其条带不预览任何内容：空预览加零行预算，而不是 `None` 回退（后者会再次渲染最后一行）。
        if self.screen.is_headless() {
            return Ok(());
        }
        self.conversation.app.set_stream_preview_rows(0);
        let preview: Option<Vec<Line<'static>>> = Some(Vec::new());
        let height = self.live_region_height();
        // 对话、实时区域和光标只经过这一条整帧绘制路径。这个块是借用作用域：
        // 渲染闭包借走 `view.live_cache`，结束后块外才能写回命中图。
        {
            let tail_len = self.prepare_full_tail();
            let screen = self.screen.screen();
            // 让出至少一行给会话窗口：溢出（工具单元格、状态行）在拥有屏幕的
            // 模式里没有终端 scrollback 可去，只能冻结在会话窗口里
            // （`docs/ui/strip-flow.md`）。区域吃掉整屏时，这一行就会被无声丢弃——
            // 例如 4 行终端里 `esc to interrupt` 直接消失（smoke 106b）。
            let live_h = height.min(screen.height.saturating_sub(1));
            let conv_area = usize::from(screen.height.saturating_sub(live_h));
            let streaming = self
                .conversation
                .app
                .streaming_text()
                .is_some_and(|t| !t.is_empty());
            let stream_len = self.view.full_stream_lines.len();
            Self::update_turn_top_anchor(
                &mut self.view,
                tail_len,
                conv_area,
                streaming,
                stream_len,
            );
            // F10 的计数（`docs/ui/redesign.md` §1.8）：不在底部时，尾部每长一行就是
            // 一条「新到的」；回到底部就清零，与提示条同时消失。
            let (unseen, seen_len) = unseen_after(
                self.view.full_top.is_some(),
                self.view.full_unseen,
                self.view.full_seen_len,
                tail_len,
            );
            self.view.full_unseen = unseen;
            self.view.full_seen_len = seen_len;
            // 点击展开后的重建会把被切换项的第一行固定到它原先占据的屏幕行，使单元格不会在指针下方跳动（`docs/ui/full-screen.md`）。
            if let Some((line, screen_row)) = self.view.full_anchor.take() {
                self.view.full_top =
                    Self::expanded_anchor_top(line, screen_row, tail_len, conv_area);
            }
            let window_start = |content_h: usize| {
                let max_top = tail_len.saturating_sub(content_h);
                self.view.full_top.map_or(max_top, |top| top.min(max_top))
            };
            let mut content_h = conv_area;
            let mut start = window_start(content_h);
            // 当整个消息都已滚走时，窗口顶部所在的回合会被固定在一个保留行上，使问题与它的答案保持在一起（`docs/ui/conversation-tool-details-and-pin.md`）。固定条带属于会话：它跨越行宽，而不是屏幕宽——侧栏和滚动条都在它之外。
            let width = usize::from(self.full_text_width());
            let mut pin = pinned_row(
                &self.view.full_prompts,
                start,
                width,
                self.view.full_pin_hover,
            );
            if pin.is_some() && content_h > 1 {
                content_h -= 1;
                start = window_start(content_h);
                pin = pinned_row(
                    &self.view.full_prompts,
                    start,
                    width,
                    self.view.full_pin_hover,
                );
            } else if content_h <= 1 {
                pin = None;
            }
            // 滚动条：会话每一行对应一个单元格，在这里准备，使 `term` 保持为绘制器（`docs/ui/full-screen.md`）。
            let bar = ui::scrollbar_rows(
                tail_len,
                content_h,
                start,
                u16::try_from(content_h).unwrap_or(u16::MAX),
            )
            .unwrap_or_default();
            let end = (start + content_h).min(tail_len);
            let history = self
                .view
                .full_tail
                .as_ref()
                .map(|tail| tail.lines.as_slice())
                .unwrap_or(&[]);
            let mut window =
                slice_full_tail_window(history, &self.view.full_stream_lines, start, end);
            self.view.full_start = start;
            self.apply_hover(&mut window);
            self.apply_selection(&mut window);
            self.view.full_len = tail_len;
            self.view.full_conv_h = content_h;
            self.view.full_sticky_rows = usize::from(pin.is_some());
            self.view.full_pin_row = pin.as_ref().map(|pin| pin.start);
            if pin.is_none() {
                // 消失的条带会带走它的悬停状态：指针现在位于会话行上。
                self.view.full_pin_hover = false;
            }
            // 绘制和命中测试复用同一份可见行，固定行仅参与绘制。
            if let Some(pin) = pin {
                window.insert(0, pin.line);
            }
            let app = &self.conversation.app;
            let mut hits = ui::SessionBarHits::default();
            self.screen.draw_frame(
                &window,
                live_h,
                &bar,
                |area, buf| {
                    hits = ui::render_workspace_live_cached(
                        area,
                        buf,
                        app,
                        preview.as_deref(),
                        &mut self.view.live_cache,
                    );
                },
                app,
                zeroth::term::FramePaint {
                    jump: self.view.full_top.is_some(),
                    unseen: self.view.full_unseen,
                },
            )?;
            if self.view.full_sticky_rows != 0 {
                window.remove(0);
            }
            self.view.full_window = window;
            self.view.full_tab_hits = hits;
        }
        Ok(())
    }

    /// 拥有屏幕的会话可以绘制到的列：屏幕减去滚动条列，用满宽度。
    fn full_text_width(&self) -> u16 {
        self.screen
            .screen()
            .width
            .saturating_sub(ui::SCROLLBAR_COLUMNS)
            .max(1)
    }

    /// 点击展开或折叠某项后会话窗口顶部的位置：该项的第一行被放回它原先占据的屏幕行（`item_start - screen_row`），然后钳制到尾部的最后一页，并——这是高单元格需要的一部分——钳制到 `item_start` 本身，因此窗口绝不会从被点击项的**下方**开始，把它自己的头部滚出顶部。`None` 表示“跟随尾部”（该项已在底部页面可见，或整个尾部都能容纳）。
    ///
    /// 这是纯函数，因此三种情况无需终端即可进行单元测试（`docs/ui/conversation-tool-details-and-pin.md`）。
    fn expanded_anchor_top(
        item_start: usize,
        screen_row: usize,
        tail_len: usize,
        conv_area: usize,
    ) -> Option<usize> {
        let max_top = tail_len.saturating_sub(conv_area);
        let top = item_start
            .saturating_sub(screen_row)
            .min(max_top)
            .min(item_start);
        (top < max_top).then_some(top)
    }

    /// 当长流式回复增长超过一个 viewport 后，把它自动锚定到**最终答复的首行**，
    /// 使读者从第一个字开始读，其余内容在下方流式传输。
    ///
    /// 锚的是答复而不是回合开头（`prompt.end`）：一个用了十个工具的回合里，
    /// 回合开头是用户提问，答复还在十张工具卡下面——把第一行留在屏顶，等于让
    /// 人先读一遍过程。位置每帧重算，正在流式时是本帧流式段的起点，答复已落地
    /// 时是它在尾部里的行（`full_answer_start`）。
    ///
    /// `full_top` 的最后一道钳位在 `window_start`：当答复短到一个屏幕放得下，
    /// `answer_start` 落在 `max_top` 之下，视图直接回到底部，不留在上方留白。
    fn update_turn_top_anchor(
        view: &mut ConversationView,
        tail_len: usize,
        conv_area: usize,
        streaming: bool,
        stream_len: usize,
    ) {
        let last_prompt = view.full_prompts.last();
        let prompt_start = last_prompt.map(|p| p.start);
        if view.full_auto_anchor && prompt_start != view.full_paused_turn {
            view.full_top = None;
            view.full_auto_anchor = false;
        }
        // 本帧读者该落在的位置：本回合的答复——正在流式时是流式段起点，
        // 已落地时是那条助手消息。没有答复（只有工具在跑）就不锚。
        let answer_start = streaming
            .then(|| tail_len.saturating_sub(stream_len))
            .or(view.full_answer_start);
        // 锚点按**内容位置**记（`docs/ui/redesign.md` §1.8）：每帧重算，而不是
        // 记住上次的行号——中间插进工具卡、旁白或折叠摘要时，行号会变，内容
        // 位置不会。
        if view.full_auto_anchor && prompt_start == view.full_paused_turn {
            // 答复之外还有事在发生时不再锚定：工具、思考、旁白都该被看到，
            // 读者要跟着尾部走。否则一个长的答复之后，模型继续调工具，视图
            // 却钉在答复首行，新内容全在视口下方——从别的标签页切回来的人
            // 只会看到停在原处的旧画面（用户报告）。
            match answer_start {
                Some(at) => view.full_top = Some(at.min(tail_len)),
                None => {
                    // 过程重新占屏：回到跟随，并清掉「本回合已暂停过」的记号，
                    // 好让同一回合里下一段长答复仍能从首字读起。用户自己滚走
                    // 造成的暂停不受影响（那条路径不经过这里）。
                    view.full_top = None;
                    view.full_auto_anchor = false;
                    view.full_paused_turn = None;
                }
            }
        }
        // 只在流式进行中**新**锚定：答复已经落地后才触发，等于事后把停在尾部的
        // 读者拽回答复首行——task 工具紧跟正文时最容易显形（正文收尾、工具
        // 结果又把尾部推过一屏，下一帧就跳回去）。已在锚定中的由上面那支延续
        // （读者本来就停在答复上），不受这道门影响。
        if streaming
            && view.full_top.is_none()
            && let Some(answer_start) = answer_start
            && let Some(prompt) = last_prompt
            && view.full_paused_turn != Some(prompt.start)
        {
            let reply_start = answer_start.min(tail_len);
            if tail_len.saturating_sub(conv_area) > reply_start {
                view.full_top = Some(reply_start);
                view.full_auto_anchor = true;
                view.full_paused_turn = Some(prompt.start);
            }
        }
    }

    /// 若缓存的历史行已过时则重建，并刷新进行中的流式尾部，返回总行数而不克隆历史。
    fn prepare_full_tail(&mut self) -> usize {
        let width = self.full_text_width();
        let prev_tail_len = self
            .view
            .full_tail
            .as_ref()
            .map_or(0, |tail| tail.lines.len());
        let prev_stream_len = self.view.full_stream_lines.len();
        let prev_top = self.view.full_top;
        frame_history(&self.conversation.app, &mut self.view, width);
        self.update_full_stream_lines(width);
        // 流式段落定/上方插入的那一帧：停在流式段里的阅读位置按内容平移，
        // 不按绝对行号沿用（否则会跳到错位内容上）。
        if let Some(top) = prev_top {
            let new_tail_len = self
                .view
                .full_tail
                .as_ref()
                .map_or(0, |tail| tail.lines.len());
            if let Some(moved) = translated_stream_top(
                top,
                prev_tail_len,
                new_tail_len,
                prev_stream_len,
                self.view.full_stream_lines.is_empty(),
                self.view.full_last_answer_start,
            ) {
                // 尾巴变长时 frame_history 的裁剪 rebase 不适用于锚定态
                //（锚定时不裁剪），平移结果直接生效。
                self.view.full_top = Some(moved);
            }
        }
        let history_len = self
            .view
            .full_tail
            .as_ref()
            .map_or(0, |tail| tail.lines.len());
        history_len + self.view.full_stream_lines.len()
    }

    /// 仅把**进行中的回复**和任何已流入页面渲染到 `self.view.full_stream_lines`，使可见窗口可以直接从 `full_tail.lines` + `full_stream_lines` 切片，而不必每帧克隆整个会话历史。
    fn update_full_stream_lines(&mut self, width: u16) {
        let streaming = self
            .conversation
            .app
            .viewed_agent()
            .and_then(|run| run.streaming.as_deref().filter(|text| !text.is_empty()))
            .map(str::to_string);
        let streaming = match streaming {
            Some(text) => Some(text),
            None => {
                if self.conversation.app.viewed_agent().is_none() {
                    self.conversation
                        .app
                        .streaming_text()
                        .filter(|text| !text.is_empty())
                        .map(str::to_string)
                } else {
                    None
                }
            }
        };
        let mut stream = Vec::new();
        if let Some(text) = streaming {
            let path_display = self.conversation.app.path_display().clone();
            let hit = self.view.full_stream_render_cache.as_ref().is_some_and(
                |(cached, cached_width, cached_path, ..)| {
                    *cached_width == width && cached == &text && cached_path == &path_display
                },
            );
            if hit {
                let (_, _, _, lines, _) = self.view.full_stream_render_cache.as_ref().expect("hit");
                stream.extend(lines.iter().cloned());
            } else if let Some((lines, boundary)) = self
                .view
                .full_stream_render_cache
                .as_ref()
                .and_then(|cache| try_incremental_stream_render(cache, &text, width, &path_display))
            {
                // 纯增长：只重渲染了缓存安全边界之后的增量（Task #14）。
                self.view.full_stream_render_cache =
                    Some((text.clone(), width, path_display, lines.clone(), boundary));
                stream.extend(lines);
            } else {
                let lines = render_stream_text(&text, width, &path_display);
                let boundary = stream_boundary_for(&text, &lines, width, &path_display);
                self.view.full_stream_render_cache =
                    Some((text.clone(), width, path_display, lines.clone(), boundary));
                stream.extend(lines);
            }
        } else {
            self.view.full_stream_render_cache = None;
        }
        let history_len = self
            .view
            .full_tail
            .as_ref()
            .map_or(0, |tail| tail.lines.len());
        if self.conversation.app.reasoning().is_none()
            || self.conversation.app.viewed_agent().is_some()
        {
            self.view.full_live_reasoning_expanded = false;
            self.view.full_live_reasoning_range = None;
        }
        let live_start = history_len + stream.len();
        let live = ui::conversation_live_lines_with_reasoning_expanded(
            &self.conversation.app,
            width,
            self.view.full_live_reasoning_expanded,
        );
        let live_reasoning_active = self.conversation.app.reasoning().is_some()
            && self.conversation.app.viewed_agent().is_none()
            && self.conversation.app.agent_group().is_none()
            && self.conversation.app.tool_queue().is_empty()
            && self
                .conversation
                .app
                .tool_drafts()
                .previews()
                .next()
                .is_none()
            && live
                .first()
                .is_some_and(|line| line.spans.iter().any(|s| s.content.contains("Thinking…")));
        self.view.full_live_reasoning_range = if live_reasoning_active && !live.is_empty() {
            Some((live_start, live.len()))
        } else {
            None
        };
        stream.extend(live);
        let flow = self.current_view_flow();
        if let Some(flow) = flow {
            stream.extend(flow.lines);
        }
        self.view.full_stream_lines = stream;
    }

    /// 给指针下的链接连续段加下划线：即悬停行中携带相同驻留 URL id 的链接 span。支持 OSC 8 的终端会自己进行悬停下划线；在拥有屏幕的模式中，应用绘制悬停效果，因为指针归我们所有（`docs/ui/full-screen.md`）。
    fn apply_hover(&self, lines: &mut [Line<'static>]) {
        let Some((col, row)) = self.view.full_hover else {
            return;
        };
        let Some(line) = lines.get_mut(usize::from(row)) else {
            return;
        };
        let Some(id) = carrier_at(line, col) else {
            return;
        };
        for span in &mut line.spans {
            if span.style.underline_color.and_then(links::carrier_id) == Some(id) {
                span.style = span
                    .style
                    .add_modifier(ratatui::style::Modifier::UNDERLINED);
            }
        }
    }

    /// 逐行反转拖拽选择覆盖的单元格——这是拥有屏幕模式自己的选择，因为鼠标捕获接管了终端的（`docs/ui/full-screen.md`）。
    fn apply_selection(&self, lines: &mut [Line<'static>]) {
        let Some((a, b)) = self.view.full_select else {
            return;
        };
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        for (offset, line) in lines.iter_mut().enumerate() {
            let row = self.view.full_start + offset;
            if row < start.0 || row > end.0 {
                continue;
            }
            let from = if row == start.0 { start.1 } else { 0 };
            let to = if row == end.0 {
                end.1.saturating_add(1)
            } else {
                u16::MAX
            };
            // 与复制将取走的单元格完全一致：`ui::highlight` 会在选择边缘拆分 span 并反转整个 grapheme，与 `ui::slice` 复制所用的测试相同（`docs/ui/full-screen.md` *Selection semantics*）。
            *line = ui::highlight(line, from, to);
        }
    }

    /// 选中的文本，来自选择锚点所索引的**尾部**——用换行连接，裁剪末尾空白，包含 gutter（内联视图的装饰规则稍后处理）。没有选择或选择只覆盖空白时为 `None`。
    pub(crate) fn full_selected_text(&self) -> Option<String> {
        let ((a_line, a_col), (b_line, b_col)) = self.view.full_select?;
        let (start, end) = if (a_line, a_col) <= (b_line, b_col) {
            ((a_line, a_col), (b_line, b_col))
        } else {
            ((b_line, b_col), (a_line, a_col))
        };
        // 尾部有两半：缓存的历史行，然后是本帧的流式行。选择索引整个内容，因此按顺序遍历两者——不需要复制历史就能补全它。
        let history = self.view.full_tail.as_ref()?.lines.iter();
        ui::selection::text(
            history.chain(self.view.full_stream_lines.iter()),
            start,
            end,
        )
    }

    /// 渲染全屏工具输出 overlay。先把滚动钳制到当前屏幕（使最后一行能到达底部但不会滚过它），然后把视图绘制到 alternate screen。
    pub(crate) fn draw_tool_view(&mut self) -> io::Result<()> {
        let screen = self.screen.screen();
        // agent 会话视图的 Ctrl+O 显示*正在查看的 agent* 的 transcript——一次全新的、有界的构建（docs/agents/agent-tool.md）；下面的主缓存不会被触碰，因此普通打开仍然保持热缓存。
        if let Some(lines) = ui::agent_transcript_lines(&self.conversation.app, screen.width) {
            let max = ui::tool_view_max_scroll_for(lines.len(), screen.height);
            self.conversation.app.settle_tool_scroll(max);
            let app = &self.conversation.app;
            return self
                .screen
                .draw_overlay(|area, buf| ui::render_tool_view(area, buf, app, &lines));
        }
        // 回退预览的打开/步进请求滚动到其高亮消息（docs/input/backtrack.md）：在正常钳制之前应用一次纯决策——它是消费式的，因此绝不会与用户自己的滚动相冲突。
        if self.conversation.app.take_backtrack_scroll() {
            let selection = self
                .view
                .transcript
                .selection(&self.conversation.app, screen.width);
            if let Some(scroll) = ui::backtrack_scroll_for(
                selection,
                self.conversation.app.pager.tool_scroll,
                screen.height,
            ) {
                self.conversation.app.apply_backtrack_scroll(scroll);
            }
        }
        // 在这里最多构建一次 transcript（当用户只是滚动时，缓存甚至会跳过构建）：同一批缓存行同时供钳制和渲染使用，因此一次滚动按键不再重新高亮整个历史（两次）。
        let max = ui::tool_view_max_scroll_for(
            self.view
                .transcript
                .line_count(&self.conversation.app, screen.width),
            screen.height,
        );
        self.conversation.app.settle_tool_scroll(max);
        let app = &self.conversation.app;
        let transcript = &mut self.view.transcript;
        self.screen
            .draw_overlay(|area, buf| transcript.render(area, buf, app))
    }

    /// 把全屏 `/resume` 会话选择器渲染到 alternate screen（transcript overlay 的孪生体）。见 `docs/state/resume.md`。
    pub(crate) fn draw_resume_picker(&mut self) -> io::Result<()> {
        let app = &self.conversation.app;
        self.screen
            .draw_overlay(|area, buf| ui::render_resume_picker(area, buf, app))
    }

    /// 把 Ctrl+D 上下文调试视图渲染到 alternate screen——transcript pager 的原始上下文姊妹视图：解析待处理的 ←/→ 步进，并针对当前屏幕确定滚动位置，然后绘制。页面来自循环拥有的 [`ui::ContextCache`]——回合运行期间该视图每个动画帧都会重绘，而每帧重建 O(conversation) 的推导会在大上下文上饿死滚动按键（“Ctrl+D 卡死”bug）——因此钳制、步进和渲染共享一次构建。见 `docs/architecture/context.md`。
    pub(crate) fn draw_context_view(&mut self) -> io::Result<()> {
        // Tab 的另一页是相同外壳下的不同主体，它从 backend 全新构建，而不是从缓存提供（`docs/state/permissions.md`）。
        if self.conversation.app.pager.debug_page == DebugPage::Classifier {
            return self.draw_classifier_page();
        }
        let screen = self.screen.screen();
        let body = self.view.context.body(&self.conversation.app, screen.width);
        let max = ui::tool_view_max_scroll_for(body.lines.len(), screen.height);
        // ←/→ 按键会在确定滚动之前针对已构建的页面（其宽度、其换行）生效。
        self.conversation.app.resolve_debug_jump(&body.headers, max);
        self.conversation.app.settle_debug_scroll(max);
        let app = &self.conversation.app;
        self.screen
            .draw_overlay(|area, buf| ui::render_context_view(area, buf, app, body))
    }

    /// 把 Ctrl+D 视图的**classifier 页面**（Tab）渲染到 alternate screen——相同外壳，不同主体（`docs/state/permissions.md`）。
    ///
    /// 该块每次绘制都从 **backend** 拉取，而不是缓存：它随回合运行而增长（每次工具调用追加一行），并随会话推进滚动其窗口，因此保持打开的页面必须在日志落地时显示它。构造上很廉价——上下文被限制为 `CONTEXT_MAX_REQUESTS` + `CONTEXT_MAX_ACTIONS` 条短行，这就是它不需要 `ContextCache` 姊妹缓存的原因。
    fn draw_classifier_page(&mut self) -> io::Result<()> {
        // 谁的审查日志？打开的 agent 会话视图调试的是**正在查看的 agent** 的运行，因此其 classifier 页面必须显示该 agent 自己的上下文——它的启动提示和它自己的调用，以及它自己的裁决实际审查时所针对的块。主 agent 的日志描述的是该屏幕上无人做出的决策。（另一个 Ctrl+D 页面一直这样切换——`ui::context_lines` 的第一个分支以 `viewed_agent` 为键——这个页面只是从未这样做。）注册表中已不再持有的 agent 会返回 `None`，渲染为页面的空占位符，而不是静默回退到主 agent。
        // 见 `docs/state/permissions.md` / `docs/agents/agent-tool.md`。
        let context = match self.conversation.app.overlays.agent_view.as_deref() {
            Some(id) => self.conversation.agent_registry.classifier_context(id),
            None => self.conversation.models.backend().classifier_context(),
        };
        self.conversation.app.set_classifier_context(context);
        let screen = self.screen.screen();
        let body = ui::classifier_body(&self.conversation.app, screen.width);
        let max = ui::tool_view_max_scroll_for(body.lines.len(), screen.height);
        self.conversation.app.resolve_debug_jump(&body.headers, max);
        self.conversation.app.settle_classifier_scroll(max);
        let app = &self.conversation.app;
        self.screen
            .draw_overlay(|area, buf| ui::render_context_view(area, buf, app, &body))
    }

    /// 绘制当前视图——绘制 tick 的整个主体。
    pub(crate) fn draw_active_view(&mut self) -> io::Result<()> {
        match self.conversation.app.nav.view {
            View::Conversation => self.draw_conversation(),
            View::ToolOutput => self.draw_tool_view(),
            View::ResumePicker => self.draw_resume_picker(),
            View::DiffReview => self.draw_diff_review(),
            View::ContextDebug => self.draw_context_view(),
        }
    }

    /// 重画当前视图——打开时为 **agent 会话视图**，否则为主会话。这是共享的 resize / 回退重绘（`docs/agents/agent-tool.md`）。
    pub(crate) fn repaint_active_view(&mut self) -> io::Result<()> {
        if self.conversation.app.overlays.agent_view.is_some() {
            self.repaint_agent_view()
        } else {
            self.repaint_conversation()
        }
    }

    /// 覆盖层返回就是重画对话；覆盖期间的事件一直进入应用历史，无需补提交。
    pub(crate) fn overlay_return_repaint(&mut self) -> io::Result<()> {
        self.draw_conversation()
    }

    /// 尺寸、历史或主题变化后使缓存失效；下一帧同时重画历史和仍在增长的回复。
    pub(crate) fn repaint_conversation(&mut self) -> io::Result<()> {
        self.view.full_tail_dirty = true;
        self.view.full_stream_render_cache = None;
        self.view.purge_surface_caches();
        self.draw_conversation()
    }

    /// 主会话与代理会话共用同一绘制入口；历史缓存以当前会话为键。
    pub(crate) fn repaint_agent_view(&mut self) -> io::Result<()> {
        self.repaint_conversation()
    }

    /// **最后绘制**的会话窗口某单元格下的链接目标——即点击打开、悬停加下划线的内容。对于没有链接的单元格或已绘制行之外的位置，返回 `None`。
    pub(crate) fn full_link_at(&self, col: u16, row: u16) -> Option<String> {
        let line = self.view.full_window.get(usize::from(row))?;
        let id = carrier_at(line, col)?;
        links::link_url(id).map(|url| url.to_string())
    }
}

/// 本帧的固定提示条：由 [`ui::pinned_prompt`] 选择的回合，绘制为一行摘要，以及它所代表的尾部行（点击目标）。没有符合条件的提示，或符合条件但内容不值得摘要时，返回 `None`。
fn pinned_row(
    prompts: &[ui::UserPrompt],
    window_start: usize,
    width: usize,
    hovered: bool,
) -> Option<PinnedRow> {
    let prompt = ui::pinned_prompt(prompts, window_start)?;
    let width = u16::try_from(width).unwrap_or(u16::MAX);
    let line = ui::pinned_prompt_line(&prompt.text, width, hovered)?;
    Some(PinnedRow {
        start: prompt.start,
        line,
    })
}

/// 一帧的固定提示：绘制在会话区域顶部的摘要行，以及点击它时滚回的目标尾部行。
struct PinnedRow {
    start: usize,
    line: Line<'static>,
}

/// `line` 上覆盖第 `col` 列的 span 的驻留链接 id（如果有）。
fn carrier_at(line: &Line<'static>, col: u16) -> Option<u32> {
    use unicode_width::UnicodeWidthStr;
    let mut x = 0u16;
    for span in &line.spans {
        let width = u16::try_from(span.content.width()).unwrap_or(u16::MAX);
        if col < x.saturating_add(width) {
            return span.style.underline_color.and_then(links::carrier_id);
        }
        x = x.saturating_add(width);
    }
    None
}

/// 在布局之前，再次查找 `history` 显示的每张图片背后的文件——这样文件已消失的图片不会保留行（`docs/ui/images.md`，*A picture whose file is gone*）。
///
/// `read` 会在自己的事实行中写明图片尺寸，恢复的会话会保留该行，而文件可能早已不在——agent 保存在 `/tmp` 下、被重启清除的截图过去会变成一整屏空白行。粘贴则完全没有事实行，因此这里也是为加载的会话中的粘贴恢复尺寸的地方。每张图片读取一次头部（[`super::workers::image_dimensions`]）；决策由 [`images::recheck_pictures`] 做出。
pub(crate) fn recheck_pictures(history: &[HistoryItem]) {
    images::recheck_pictures(history.iter().flat_map(ui::item_image_paths), |path| {
        let resolved = images::resolve_image_path(path);
        super::workers::image_dimensions(&resolved)
    });
}

/// 当前屏幕尺寸下 `app` 的 live region 高度——正是下一次绘制将使用的值。
///
/// 这是一个自由函数（不是 [`Session`] 方法），因为绘制路径调用它时 `app` 已经从 `self` 中借出。
///
/// 每个计数都在 [`ui::live_text_width`] 下取值——即区域实际**绘制**时的宽度。按更宽的数值预留会为比绘制实际占用的更少的换行行付费，因此打开的思考阶段条带多溢出一行，其底部锚定的 flow 吃掉了 `● Thinking…` 头部（已报告的 bug，`docs/ui/full-screen.md` *The live region's width*）。
fn live_region_height(app: &App, screen: ratatui::layout::Rect) -> u16 {
    // 区域**绘制**时的宽度；下面的每个高度都是换行计数，因此都属于这个宽度（`ui::live_text_width`）。
    let width = ui::live_text_width(app, screen.width);
    // composer-replacing 页面（picker / 只读页 / modal）和 composer 一样停在
    // 104 列；它们的高度必须按这个窄宽度算，否则渲染与预留会相差一行。
    let page_width = ui::composer_width(width);
    // `AskUserQuestion` modal 会替换整个区域——最先检查，与其渲染分支一致（两个 modal 会排队，因此最多只有一个打开；docs/tools/ask.md）。
    if let Some(height) = ui::ask_height(app, page_width, screen.height) {
        return height;
    }
    // 待处理的工具权限请求会替换整个区域——包括流式条带，因为回合正等待答案而阻塞。它是 modal，因此最先检查（docs/state/permissions.md）。
    if let Some(height) = ui::permission_height(app, page_width, screen.height) {
        return height;
    }
    // 启动审查接下来替换 composer——只有 modal 的优先级高于它，这与它的渲染分支顺序一致（docs/state/config-review.md）。
    if let Some(height) = ui::config_review_height(app, page_width, screen.height) {
        return height;
    }
    // 内联 `/model` 选择器、`/login` 流程、`/settings` 菜单和 ↓ 后台管理器各自用自己的 framed 主体替换 **composer**——绝不替换流式条带，它们会在自身之上预留条带的行，因此回合中打开其中一个绝不会隐藏正在运行的回合（见 docs/providers/llm.md / docs/state/settings.md / docs/tools/background.md）；打开的那个的高度会代替 composer 的高度。
    if let Some(height) = ui::model_picker_height(app, page_width, screen.height) {
        return height;
    }
    if let Some(height) = ui::key_onboarding_height(app, page_width, screen.height) {
        return height;
    }
    // 内联 `/settings` 菜单，同上（docs/state/settings.md）。
    if let Some(height) = ui::settings_height(app, page_width, screen.height) {
        return height;
    }
    // 内联 `/spinner` 选择器，同上（docs/ui/spinner.md）。
    if let Some(height) = ui::spinner_picker_height(app, page_width, screen.height) {
        return height;
    }
    // 内联 `/theme` 选择器，同上（docs/ui/theme.md）。
    if let Some(height) = ui::theme_picker_height(app, page_width, screen.height) {
        return height;
    }
    // 内联 `/skills` 菜单，同上（docs/tools/skills.md）。
    if let Some(height) = ui::skills_menu_height(app, page_width, screen.height) {
        return height;
    }
    // 只读 `/hooks` 菜单，同上（docs/tools/hooks-menu.md）。
    if let Some(height) = ui::hooks_menu_height(app, page_width, screen.height) {
        return height;
    }
    // `/secrets` 页面，同上（docs/state/secrets.md）。
    if let Some(height) = ui::secrets_picker_height(app, page_width, screen.height) {
        return height;
    }
    // 只读 `/donate` 页面，同上（docs/ui/donate.md）。
    if let Some(height) = ui::donate_picker_height(app, page_width, screen.height) {
        return height;
    }
    // 只读 `/export` 页面，同上（docs/ui/export.md）。
    if let Some(height) = ui::export_picker_height(app, page_width, screen.height) {
        return height;
    }
    // 只读 `/context` 页面，同上（docs/architecture/context-usage.md）。
    if let Some(height) = ui::context_usage_height(app, page_width, screen.height) {
        return height;
    }
    // 只读 `/usage` 页面，同上（docs/ui/usage.md）。
    if let Some(height) = ui::usage_page_height(app, page_width, screen.height) {
        return height;
    }
    if let Some(height) = ui::background_view_height(app, page_width, screen.height) {
        return height;
    }
    ui::live_region_rows(app, width, screen.height)
}

impl Session<'_> {
    /// Ctrl+O：`App::on_key` 已经切换了视图——同步 overlay。transcript 缓存在关闭后有意**保留**（`docs/ui/tool-view-performance.md`）：其冻结的前缀使下一次 Ctrl+O 能即时打开，而循环底部的 `transcript.warm` 会随着项提交持续向其追加。
    pub(crate) fn toggle_tool_view(&mut self) -> io::Result<()> {
        if self.conversation.app.nav.view == View::ToolOutput {
            self.screen.enter_overlay()?;
            // 现在就绘制 overlay，而不是等到下一个 tick——否则刚清除的 alt screen 会在一帧中显示为黑闪。
            self.draw_tool_view()
        } else {
            self.screen.exit_overlay()?;
            // overlay 显示期间的一切都已记进历史；丢弃 diff 基线，下一次绘制整屏重画对话（docs/agents/agent-tool.md）。
            self.overlay_return_repaint()
        }
    }

    /// Ctrl+D：原始上下文视图——与 Ctrl+O 相同的 overlay 流程（`docs/architecture/context.md`）。
    pub(crate) fn toggle_context_debug(&mut self) -> io::Result<()> {
        if self.conversation.app.nav.view == View::ContextDebug {
            self.screen.enter_overlay()?;
            self.draw_context_view()
        } else {
            // 随视图一起归还已渲染窗口的内存：缓存让它在显示期间的重绘保持廉价，但关闭后继续保留就会在会话剩余时间内常驻第二份完整的会话渲染副本。下一次 Ctrl+D 会重建一次。
            self.view.context.release();
            // ……以及 classifier 页面注入的块，下一次打开无论如何都会从 backend 刷新它。
            self.conversation.app.set_classifier_context(None);
            self.screen.exit_overlay()?;
            self.overlay_return_repaint()
        }
    }
}

impl Session<'_> {
    /// 一次合并的绘制 tick：刷新注入的时间、使 toast 过期、清扫 agent roster、绘制——然后，在回合进行中时**重新布置**下一次动画帧，这样即使没有回复事件到达（工具运行、思考暂停），动词的 shimmer 仍会扫动，计时器仍会前进。链条从 Submit 按键播种，并在回合结束后的第一次绘制时自行停止。
    pub(crate) fn on_draw_tick(&mut self) -> io::Result<()> {
        self.conversation.update_status_times();
        // 注入每个后台 shell 的运行时（边界拥有已启动的时钟——docs/tools/background.md），使管理器的详情视图持续更新。
        for (id, started) in &self.conversation.bg_clocks {
            self.conversation
                .app
                .set_background_runtime(id, started.elapsed());
        }
        // ……以及每个正在运行的 agent 的运行时，再加上 linger 清扫（docs/agents/agent-tool.md）。
        self.tick_agent_roster();
        self.expire_toast();
        // 在绘制之前：空闲计时器耗尽的问题会在这一帧关闭（docs/tools/ask.md）。
        self.tick_ask_clock();
        self.draw_active_view()?;
        // ↓ 管理器 band 会像活动回合一样重新布置帧：否则其详情视图的 Runtime 不会在没有事件时跳动——非空的 agent roster 也是如此（其已用时间计数器会跳动，而 linger 清扫需要帧来触发）。这些都不会在 alternate screen overlay 下重新布置，因为那里没有任何内容在屏幕上，而无故重绘会让用户失去文本选择（[`App::wants_animation_frames`]，`docs/ui/overlay-repaint.md`）；链条会在返回后的第一次绘制时重新播种。
        if self.conversation.app.wants_animation_frames() {
            self.frame.schedule_frame_in(STATUS_FRAME_INTERVAL);
        }
        // 武装了定时唤醒时，倒计时每秒要走一格：否则等待期间屏幕完全静止，
        // 用户看不出定时器还活着、还有多久（docs/ui/schedule.md）。
        if self.conversation.loop_deadline.is_some() {
            self.frame.schedule_frame_in(SCHEDULE_FRAME_INTERVAL);
        }
        Ok(())
    }

    /// 当临时 toast 的截止时间过去时使其过期（这样这一帧绘制时就没有它）；当它仍停留时，为最终的清除保留一个待处理帧——合并的按键帧可能消耗 [`Session::toast`] 调度的那个帧，因此在这里重新布置可保证清除会发生。
    /// 见 `docs/ui/toast.md`。
    fn expire_toast(&mut self) {
        if let Some(deadline) = self.conversation.toast_deadline {
            let now = std::time::Instant::now();
            if now >= deadline {
                self.conversation.app.clear_toast();
                self.conversation.toast_deadline = None;
            } else {
                self.frame.schedule_frame_in(deadline - now);
            }
        }
    }
}

impl super::conversation::Conversation {
    /// 在绘制前把 live 状态的时间写到 `App` 上：回合已运行多久（显示用整秒；shimmer 相位用亚秒）以及当前思考阶段时长（思考时为 `Some`）。时间是不纯的，因此这是边界的工作——纯 `App`/`ui` 只会看到已计算好的值。没有回合进行时为空操作。
    pub(crate) fn update_status_times(&mut self) {
        let elapsed = self
            .clocks
            .turn_start
            .map_or(std::time::Duration::ZERO, |start| start.elapsed());
        let thinking = self.clocks.thinking_start.map(|start| start.elapsed());
        self.app.set_status_times(elapsed, thinking);
        // 当前运行命令自己的已用时间（没有运行时为 None）：其单元格显示的 `(Ns)`（docs/ui/tool-streaming.md），以及被遮蔽的延迟 Ctrl+B 提示的门控（docs/tools/background.md）。
        self.app
            .set_command_elapsed(self.clocks.command_start.map(|start| start.elapsed()));
        // live region 脉动项目符号的动画相位——是相位，不是测量值：没有任何地方显示它（docs/ui/tool-pulse.md）。
        let now = self.clocks.loop_start.elapsed();
        self.app.set_pulse(now);
        // 打开的 read/search 组的 `⎿` 行在同一时钟上逐步遍历其调用，每个值保持足够长的时间以便阅读（docs/ui/tool-groups.md *The hint row*）。
        self.app.advance_group_hint(now);
        // 自动化行（`/loop` / `/goal`）的倒计时：边界每帧把"离下一次唤醒还有多久"
        // 交出去，UI 不持有时钟（docs/ui/schedule.md）。没有武装的定时器就交 None
        // ——模型可能在上一轮里刚刚取消，这里不替它保留一个假数字。
        let remaining = self
            .loop_deadline
            .map(|deadline| deadline.saturating_duration_since(tokio::time::Instant::now()));
        self.app.refresh_schedule_view(remaining);
    }
}

/// 在逻辑拼接 `history ++ stream` 上切出 `[start..end]`，因此每帧只克隆可见 viewport 的行。
fn slice_full_tail_window(
    history: &[ratatui::text::Line<'static>],
    stream: &[ratatui::text::Line<'static>],
    start: usize,
    end: usize,
) -> Vec<ratatui::text::Line<'static>> {
    if start >= end {
        return Vec::new();
    }
    let h_len = history.len();
    // 留出固定行的位置，避免插入时扩容。
    let mut out = Vec::with_capacity(end - start + 1);
    if start < h_len {
        let h_end = end.min(h_len);
        out.extend_from_slice(&history[start..h_end]);
    }
    if end > h_len {
        let s_start = start.saturating_sub(h_len);
        let s_end = (end - h_len).min(stream.len());
        if s_start < s_end {
            out.extend_from_slice(&stream[s_start..s_end]);
        }
    }
    out
}

/// 重建把会话头部丢弃或恢复后，把按行号记录的滚动状态换算到新的行空间：
/// 新行号 = 旧行号 + 旧裁剪数 − 新裁剪数。没有这一步，从裁剪过的尾部滚一下
/// 就会按旧坐标落到差出整个裁剪头的位置（`docs/ui/redesign.md` §1.10）。
/// 流式段落定那一帧的阅读位置平移：上一帧停在流式行里（`prev_top` 落在旧尾巴
/// 之后），这一帧流式行没了（落定）或尾巴在上方变长了。绝对行号直接沿用会指
/// 到错位的内容——落定后落到最近答复首行 + 同偏移，变长时平移增量。
fn translated_stream_top(
    prev_top: usize,
    prev_tail_len: usize,
    new_tail_len: usize,
    prev_stream_len: usize,
    now_stream_empty: bool,
    last_answer_start: Option<usize>,
) -> Option<usize> {
    if prev_top < prev_tail_len {
        return None;
    }
    let offset = prev_top - prev_tail_len;
    if now_stream_empty && prev_stream_len > 0 {
        return last_answer_start.map(|start| start + offset);
    }
    if new_tail_len > prev_tail_len {
        return Some(prev_top + (new_tail_len - prev_tail_len));
    }
    None
}

fn rebase_scroll_state(view: &mut ConversationView, trimmed_before: usize, trimmed_after: usize) {
    if trimmed_before == trimmed_after {
        return;
    }
    let rebase = |line: usize| {
        line.saturating_add(trimmed_before)
            .saturating_sub(trimmed_after)
    };
    view.full_top = view.full_top.map(rebase);
    view.full_anchor = view
        .full_anchor
        .map(|(line, screen_row)| (rebase(line), screen_row));
    view.full_seen_len = rebase(view.full_seen_len);
    view.full_paused_turn = view.full_paused_turn.map(rebase);
    // 答复的首行若被裁掉，就不再指向任何东西——宁可不锚，也别锚到顶部。
    view.full_answer_start = view.full_answer_start.and_then(|line| {
        let absolute = line.saturating_add(trimmed_before);
        (absolute >= trimmed_after).then(|| absolute - trimmed_after)
    });
    view.full_last_answer_start = view.full_last_answer_start.and_then(|line| {
        let absolute = line.saturating_add(trimmed_before);
        (absolute >= trimmed_after).then(|| absolute - trimmed_after)
    });
}

/// 丢弃超过 `FULL_TAIL_MAX_LINES` 的最旧行，并相应移动提示/项的行的偏移量。返回被裁剪的行数。
fn trim_full_tail_to_cap(
    lines: &mut Vec<ratatui::text::Line<'static>>,
    prompts: &mut Vec<ui::UserPrompt>,
    items: &mut Vec<(usize, usize, usize)>,
) -> usize {
    if lines.len() <= FULL_TAIL_MAX_LINES {
        return 0;
    }
    let drop_n = lines.len() - FULL_TAIL_MAX_LINES;
    lines.drain(..drop_n);
    // 在移动之前先丢弃完全位于被移除头部内的标注：否则在饱和后从第 0 行开始的提示/项，与真正从新顶部开始的那个无法区分。
    prompts.retain(|p| p.end > drop_n);
    items.retain(|(s, c, _)| s.saturating_add(*c) > drop_n);
    for p in prompts.iter_mut() {
        p.start = p.start.saturating_sub(drop_n);
        p.end = p.end.saturating_sub(drop_n);
    }
    for (start, count, _) in items.iter_mut() {
        let end = start.saturating_add(*count);
        *start = start.saturating_sub(drop_n);
        *count = end.saturating_sub(drop_n).saturating_sub(*start);
    }
    drop_n
}

#[cfg(test)]
mod tests;
