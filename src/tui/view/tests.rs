use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::{
    ConversationView, FULL_TAIL_MAX_LINES, Session, StreamRenderCache, frame_history,
    live_region_height, render_stream_text, stream_boundary_for, trim_full_tail_to_cap,
    try_incremental_stream_render,
};
use zeroth::app::App;
use zeroth::ui;

#[test]
fn a_purge_rebuild_drops_the_surface_caches() {
    // `reflow` 会清空屏幕，所以缓存的 surface 不再被认为
    // 还在屏幕上。普通的 overlay 返回从不调用它
    //（`docs/research/tui-rendering.md`）。
    let mut view = ConversationView::default();
    let area = Rect::new(0, 0, 10, 1);
    {
        let mut scene = ui::Scene::new(area, &mut view.live_cache);
        scene.surface(ui::SurfaceId::Footer, area, 1, |_, _| {});
    }
    assert_eq!(view.live_cache.len(), 1);
    view.purge_surface_caches();
    assert!(view.live_cache.is_empty(), "the live cache is dropped");
}

#[test]
fn an_expanded_cell_never_pushes_its_own_header_off_the_top() {
    // workspace 目标 `docs/ui/conversation-tool-details-and-pin.md`
    // 承认的问题：展开的 cell 比窗口更高时，可能把窗口顶部钳到
    // **低于** cell 第一行的位置，就在打开它的那次点击之后
    // 把它自己的 header 滚走。锚点在每种情况下都保持
    // item 的第一行可见。
    let top = |item, row, len, area| Session::expanded_anchor_top(item, row, len, area);
    // 普通情况：被点击的行被精确还原。
    assert_eq!(top(100, 5, 200, 20), Some(95));
    // 靠近末尾的高 cell：follow-tail 钳制会把它的第一
    // 行放到窗口之上，所以窗口改为从该 item 开始。
    let tall = top(10, 5, 200, 20).expect("the item anchors");
    assert!(10 >= tall, "the item's first line is on screen: {tall}");
    // 点击行已位于最后一页的 item 跟随
    // tail；follow-tail 窗口仍然从该 item 处或其上方开始。
    let tail_len = 200;
    let window = 20;
    let item = 190;
    assert_eq!(top(item, 5, tail_len, window), None);
    let follow_top = tail_len - window;
    assert!(
        item >= follow_top,
        "the follow-tail window starts at the item or above: {follow_top}"
    );
    // 整个 tail 放得下：无需锚定。
    assert_eq!(top(3, 0, 10, 20), None);
    // 最前面的 item 仍位于顶部，绝不会在其下方。
    assert_eq!(top(0, 3, 100, 20), Some(0));
}

/// 一个全屏 app，带一个已打开的 thinking 阶段。
fn thinking_app() -> App {
    let mut app = App::new();
    app.begin_stream();
    app.begin_reasoning();
    app.push_thinking(
        "Interesting: tmux output missing version. Let me check tmux and also run a \
             quick sanity test to demonstrate. The user wants all capabilities shown: read \
             code, run a targeted test, use a subagent, web search. Let me check the \
             uncommitted docs changes too.",
    );
    app
}

/// 仅根据 `ui` 的计数算出的区域高度，取它实际绘制的宽度——
/// 即边界必须预留的量。这里单独写出，而不是从
/// [`live_region_height`] 读回，这样两者相互独立。
fn wanted_height(app: &App, painted_w: u16, term_h: u16) -> u16 {
    let band = ui::band_rows(app, painted_w);
    ui::live_height(
        &app.editor.input,
        painted_w,
        term_h,
        ui::strip_has_status(app),
        ui::fitted_preview_rows(app, painted_w, term_h),
        ui::hang_rows(app, painted_w),
        ui::queued_rows(app, painted_w),
        ui::toast_rows(app),
        band,
        ui::footer_rows(app, band),
        ui::agent_list_rows(app),
    )
}

#[test]
fn a_fresh_view_rebuilds_the_same_frame_rows_from_the_app_and_a_width() {
    // `docs/architecture/core-host-split.md` 的第 1 阶段：frame cache 是
    // 一个由 `App` 加宽度派生出的 view 值，所以第二个全新 view
    // 绘出的 history 行与增量构建的那个相同——
    // 而 cache 命中也是同样的行。
    use zeroth::app::{HistoryItem, Message, Role};
    let mut app = App::new();
    for (role, text) in [
        (Role::User, "what does the parser do here?"),
        (
            Role::Assistant,
            "It peeks one token ahead, so the tag it records is the one the \
                 parser sees later.",
        ),
    ] {
        app.conversation.history.push(HistoryItem::Message(Message {
            role,
            text: text.to_string(),
            timestamp: "10:00 AM".to_string(),
            images: Vec::new(),
        }));
    }
    let plain = |lines: &[ratatui::text::Line<'static>]| -> Vec<String> {
        lines
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    };
    let mut built = ConversationView::default();
    frame_history(&app, &mut built, 80);
    let first = plain(&built.full_tail.as_ref().expect("built").lines);
    // cache 命中不重建任何东西，绘制同样的行。
    frame_history(&app, &mut built, 80);
    let cached = plain(&built.full_tail.as_ref().expect("cached").lines);
    // 全新 view 从 app 和宽度重新派生它们。
    let mut fresh = ConversationView::default();
    frame_history(&app, &mut fresh, 80);
    let again = plain(&fresh.full_tail.as_ref().expect("rebuilt").lines);
    assert_eq!(first, cached, "a cache hit repaints the same rows");
    assert_eq!(
        first, again,
        "a fresh view derives the same rows from App + width"
    );
    assert!(!first.is_empty(), "the fixture paints something");
}

#[test]
fn full_tail_cap_drops_oldest_rows_and_shifts_prompts() {
    use std::sync::Arc;

    let mut lines: Vec<ratatui::text::Line<'static>> = (0..FULL_TAIL_MAX_LINES + 5)
        .map(|i| ratatui::text::Line::from(format!("line {i}")))
        .collect();
    let mut prompts = vec![
        ui::UserPrompt {
            start: 0,
            end: 2,
            text: Arc::from("dropped"),
        },
        ui::UserPrompt {
            start: 3,
            end: 7,
            text: Arc::from("straddles the cut"),
        },
        ui::UserPrompt {
            start: FULL_TAIL_MAX_LINES + 2,
            end: FULL_TAIL_MAX_LINES + 4,
            text: Arc::from("kept"),
        },
    ];
    let mut items = vec![(0, 2, 0), (3, 4, 1), (FULL_TAIL_MAX_LINES + 2, 2, 2)];

    assert_eq!(
        trim_full_tail_to_cap(&mut lines, &mut prompts, &mut items),
        5,
        "the returned drop count feeds the scroll-state rebase"
    );
    assert_eq!(lines.len(), FULL_TAIL_MAX_LINES);
    assert_eq!(prompts.len(), 2, "a prompt wholly cut away is dropped");
    assert_eq!((prompts[0].start, prompts[0].end), (0, 2));
    assert_eq!(
        (prompts[1].start, prompts[1].end),
        (FULL_TAIL_MAX_LINES - 3, FULL_TAIL_MAX_LINES - 1)
    );
    assert_eq!(items.len(), 2);
    assert_eq!(items[0], (0, 2, 1));
}

fn line_text(line: &ratatui::text::Line<'static>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect()
}

/// 一个超过尾部上限的全屏会话：跟随尾部时头部被裁掉，因此 `FullTail::trimmed`
/// 非零，且最后 `kept` 行按裁剪后的行号记。
fn capped_session(kept: usize) -> App {
    use zeroth::app::{HistoryItem, Message, Role};

    let mut app = App::new();
    let body = (0..FULL_TAIL_MAX_LINES + kept)
        .map(|i| format!("row {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    app.conversation.history.push(HistoryItem::Message(Message {
        role: Role::Assistant,
        text: body,
        timestamp: "10:00 AM".to_string(),
        images: Vec::new(),
    }));
    app
}

#[test]
fn scrolling_a_trimmed_tail_restores_the_head_without_jumping() {
    // 跟随尾部时尾部被裁到 `FULL_TAIL_MAX_LINES`；一旦滚动把 `full_top` 变成
    // `Some`，重建会恢复完整尾部。裁剪后的行号必须平移到未裁剪的行空间，
    // 否则轻滑一格就会跳到差出整个被裁头部的陌生位置
    // （`docs/ui/redesign.md` §1.10）。
    let app = capped_session(200);
    let mut view = ConversationView::default();
    frame_history(&app, &mut view, 80);
    let (trimmed, tail_len) = {
        let tail = view.full_tail.as_ref().expect("built");
        assert!(tail.trimmed_head, "the fixture exceeds the cap");
        assert!(tail.trimmed > 0);
        (tail.trimmed, tail.lines.len())
    };
    let top_in_tail = tail_len - 10;
    let before = line_text(&view.full_tail.as_ref().expect("built").lines[top_in_tail]);

    view.full_top = Some(top_in_tail);
    frame_history(&app, &mut view, 80);

    let tail = view.full_tail.as_ref().expect("rebuilt");
    assert!(!tail.trimmed_head, "scrolling up restores the trimmed head");
    assert_eq!(tail.trimmed, 0);
    assert_eq!(
        view.full_top,
        Some(top_in_tail + trimmed),
        "the row under the viewport top is unchanged"
    );
    assert_eq!(
        line_text(&tail.lines[view.full_top.expect("anchored")]),
        before
    );
}

#[test]
fn a_rebuild_that_trims_more_keeps_a_pending_anchor_on_its_own_row() {
    // 点击展开一张卡片会挂起 `full_anchor`（此时仍在跟随尾部）。随后提交的新行
    // 让头部裁掉更多，挂起锚点的行号必须跟着平移，点击的那一行才会留原处。
    use zeroth::app::{HistoryItem, Message, Role};

    let mut app = capped_session(200);
    let mut view = ConversationView::default();
    frame_history(&app, &mut view, 80);
    let trimmed_before = view.full_tail.as_ref().expect("built").trimmed;
    let anchor_line = view.full_tail.as_ref().expect("built").lines.len() - 100;
    let before = line_text(&view.full_tail.as_ref().expect("built").lines[anchor_line]);
    view.full_anchor = Some((anchor_line, 7));

    app.conversation.history.push(HistoryItem::Message(Message {
        role: Role::Assistant,
        text: (0..80)
            .map(|i| format!("new row {i}"))
            .collect::<Vec<_>>()
            .join("\n"),
        timestamp: "10:01 AM".to_string(),
        images: Vec::new(),
    }));
    frame_history(&app, &mut view, 80);

    let tail = view.full_tail.as_ref().expect("rebuilt");
    assert!(
        tail.trimmed > trimmed_before,
        "the fixture trims more head rows"
    );
    let (line, screen_row) = view.full_anchor.expect("the pending anchor is kept");
    assert_eq!(screen_row, 7);
    assert_eq!(line, anchor_line - (tail.trimmed - trimmed_before));
    assert_eq!(line_text(&tail.lines[line]), before);
}

#[test]
fn a_held_read_group_is_not_drawn_as_settled_history() {
    // 全屏从 history 重建，然后追加 live cell。
    // held 的 read/search 组是 live 那一半，所以已定稿的那一半必须
    // 在它之前停下——直接使用 `&app.conversation.history` 会把同一组画两次
    //（`docs/ui/full-screen.md` *A held group is one cell*）。
    use zeroth::app::ToolPlacement;
    let mut app = App::new();
    app.begin_stream();
    app.start_tool(
        "Read",
        "held-once-marker",
        Some(r#"{"path":"/tmp/held-once-marker"}"#),
    );
    app.end_tool("body", true);
    assert!(
        matches!(app.place_resolved_tool(), ToolPlacement::Held),
        "the read opens a group"
    );
    let mut view = ConversationView::default();
    frame_history(&app, &mut view, 80);
    let text: String = view
        .full_tail
        .as_ref()
        .expect("built")
        .lines
        .iter()
        .flat_map(|line| line.spans.iter().map(|span| span.content.as_ref()))
        .collect::<Vec<_>>()
        .join(
            "
",
        );
    assert!(
        !text.contains("held-once-marker"),
        "the held read is not settled history: {text}"
    );
}

#[test]
fn the_live_region_reserves_its_height_at_the_width_it_paints() {
    // 报告的 bug：live 区域的高度按**全屏宽度**预留，却按更窄的宽度
    // 绘制，于是 thinking block 折成的显示行比预留多一行——strip 的
    // 底部锚定流保留了最新的行、丢掉了 `● Thinking…` 开头
    // （`docs/ui/strip-flow.md`、`docs/ui/full-screen.md`）。
    //
    // 侧栏删除后，live 区域就是全屏宽度；测试仍然锁住“预留宽度 =
    // 绘制宽度”这条边界决策，防止将来再出现第二次宽度。
    let app = thinking_app();
    let term_h = 31;
    let widths = [80u16, 96, 111, 112, 120, 149, 160, 180, 200];
    for screen_w in widths {
        let screen = Rect::new(0, 0, screen_w, term_h);
        let reserved = live_region_height(&app, screen);
        let want = wanted_height(&app, screen_w, term_h);
        let mut buf = Buffer::empty(Rect::new(0, 0, screen_w, reserved));
        ui::render_workspace_live(buf.area, &mut buf, &app, Some(&[]));
        let painted: Vec<String> = (0..reserved)
            .map(|y| (0..screen_w).map(|x| buf[(x, y)].symbol()).collect())
            .collect();
        assert_eq!(
            reserved,
            want,
            "screen_w={screen_w}: the region reserved {reserved} rows but its \
             content needs {want}\n{}",
            painted.join("\n")
        );
        // block 本身已是 conversation 的一部分，按绘制宽度构建：
        // 它的 header 打头，每一行都放得下
        //（`docs/ui/full-screen.md` *Live cells ride the conversation*）。
        let block = ui::conversation_live_lines(&app, screen_w);
        let texts: Vec<String> = block
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert!(
            texts.first().is_some_and(|row| row.contains("Thinking…")),
            "screen_w={screen_w}: the block's header is missing\n{}",
            texts.join("\n")
        );
        for line in &block {
            assert!(
                line.width() <= usize::from(screen_w),
                "screen_w={screen_w}: {:?} overflows",
                line.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            );
        }
    }
}

#[test]
fn turn_top_anchor_pins_long_streaming_reply_and_releases_on_new_turn() {
    let mut view = ConversationView::default();
    view.full_prompts.push(ui::UserPrompt {
        start: 10,
        end: 11,
        text: "hello".into(),
    });

    // 短回复能放进 viewport：继续跟随底部。
    super::Session::update_turn_top_anchor(&mut view, 25, 20, true, 14);
    assert_eq!(view.full_top, None);
    assert!(!view.full_auto_anchor);

    // 回复增长超出 viewport：固定在回复起点（11）。
    super::Session::update_turn_top_anchor(&mut view, 35, 20, true, 24);
    assert_eq!(view.full_top, Some(11));
    assert!(view.full_auto_anchor);
    assert_eq!(view.full_paused_turn, Some(10));

    // 用户手动滚到底部：本回合剩余时间里保持不固定。
    view.full_top = None;
    view.full_auto_anchor = false;
    super::Session::update_turn_top_anchor(&mut view, 40, 20, true, 29);
    assert_eq!(view.full_top, None);

    // 若处于自动锚定且新回合到来，释放锚点以跟随新回合。
    view.full_top = Some(10);
    view.full_auto_anchor = true;
    view.full_prompts.push(ui::UserPrompt {
        start: 45,
        end: 46,
        text: "next".into(),
    });
    super::Session::update_turn_top_anchor(&mut view, 50, 20, true, 4);
    assert_eq!(view.full_top, None);
    assert!(!view.full_auto_anchor);
}

#[test]
fn frame_history_excludes_streaming_text_so_tailed_with_stream_never_doubles_first_line() {
    let mut app = App::new();
    app.record_user_message("你是");
    app.begin_stream();
    app.push_chunk("我是 Zer");

    let mut view = ConversationView::default();
    frame_history(&app, &mut view, 80);
    let cached: Vec<String> = view
        .full_tail
        .as_ref()
        .unwrap()
        .lines
        .iter()
        .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert!(
        !cached.iter().any(|row| row.contains("我是 Zer")),
        "frame_history must cache only finished history, never streaming text: {cached:?}"
    );
}

#[test]
fn slice_full_tail_window_spans_history_and_stream_without_cloning_all() {
    let history: Vec<ratatui::text::Line<'static>> = (0..5)
        .map(|i| ratatui::text::Line::from(format!("h{i}")))
        .collect();
    let stream: Vec<ratatui::text::Line<'static>> = (0..3)
        .map(|i| ratatui::text::Line::from(format!("s{i}")))
        .collect();
    let window = super::slice_full_tail_window(&history, &stream, 3, 7);
    let texts: Vec<String> = window.iter().map(|l| l.to_string()).collect();
    assert_eq!(texts, vec!["h3", "h4", "s0", "s1"]);
}

#[test]
fn unseen_rows_count_only_while_the_viewport_is_off_the_bottom() {
    // 底部：永远清零，且跟上长度。
    assert_eq!(super::unseen_after(false, 9, 100, 120), (0, 120));
    // 锚定中：只算增量。
    assert_eq!(super::unseen_after(true, 3, 100, 106), (9, 106));
    // 重建把长度缩回去（折叠）不算负数。
    assert_eq!(super::unseen_after(true, 4, 100, 80), (4, 80));
}

#[test]
fn the_auto_anchor_is_recomputed_from_the_replys_content_position() {
    // 锚点跟着内容走（`docs/ui/redesign.md` §1.8）：同一回合里尾部变长，
    // 视口仍停在本回合回复的首行，而不是记住的旧行号。
    let mut view = super::ConversationView::default();
    view.full_prompts.push(ui::UserPrompt {
        start: 10,
        end: 14,
        text: std::sync::Arc::from("go"),
    });
    super::Session::update_turn_top_anchor(&mut view, 40, 20, true, 26);
    assert_eq!(
        view.full_top,
        Some(14),
        "anchored at the reply's first line"
    );
    super::Session::update_turn_top_anchor(&mut view, 60, 20, true, 46);
    assert_eq!(view.full_top, Some(14), "the anchor did not drift");
}

#[test]
fn the_auto_anchor_lands_on_the_answer_not_on_the_prompts_first_tool() {
    // 用户报告：一个用了工具的长回合结束后，视图停在回合开头（提问 + 工具卡），
    // 最终答复只在屏幕最底下露出一截。读者要读的是答复，所以自动锚定落在
    // 本帧答复的首行——工具段已经在它上面收成一行。
    let mut view = super::ConversationView::default();
    view.full_prompts.push(ui::UserPrompt {
        start: 10,
        end: 11,
        text: std::sync::Arc::from("go"),
    });
    // 流式段从第 30 行开始（尾部 60 行、流占 30 行，比一个 20 行的视口长）。
    super::Session::update_turn_top_anchor(&mut view, 60, 20, true, 30);
    assert_eq!(view.full_top, Some(30), "the answer's first row, not 11");
    assert_eq!(view.full_paused_turn, Some(10), "still this turn's anchor");

    // 答复落地（流结束），再长出来两行 hist（回执、通知）：锚点仍落在答复上。
    view.full_answer_start = Some(41);
    super::Session::update_turn_top_anchor(&mut view, 62, 20, false, 0);
    assert_eq!(view.full_top, Some(41));
}

#[test]
fn the_anchor_releases_when_the_turn_moves_on_to_tools() {
    // 用户报告：从别的标签页切回来，视图停在原处、新调用的工具全在视口下方。
    // 长答复把它锚在答复首行是设计；答复之后又开始调工具时，过程要占屏，
    // 视图回到跟随尾部。
    let mut view = super::ConversationView::default();
    view.full_prompts.push(ui::UserPrompt {
        start: 10,
        end: 11,
        text: std::sync::Arc::from("go"),
    });
    super::Session::update_turn_top_anchor(&mut view, 60, 20, true, 30);
    assert_eq!(view.full_top, Some(30), "anchored while the answer streams");
    assert!(view.full_auto_anchor);

    // 答复落地（full_answer_start 被后续工具清成 None），工具在跑：释放。
    view.full_answer_start = None;
    super::Session::update_turn_top_anchor(&mut view, 70, 20, false, 0);
    assert_eq!(view.full_top, None, "the view follows the tail again");
    assert!(!view.full_auto_anchor);

    // 新一段答复开始流：重新锚到它的首行。
    super::Session::update_turn_top_anchor(&mut view, 90, 20, true, 32);
    assert_eq!(view.full_top, Some(58));
    assert!(view.full_auto_anchor);
}

/// Task #14: 前缀增量渲染必须与整段渲染逐行一致。两个阶段：先渲染一段流式
/// 前缀并为它建缓存，再喂一段以它开头的长文本——若增量路径被走通（返回
/// `Some`），其结果必须与直接整段渲染的输出完全相同。samples 覆盖围栏、
/// 列表、引用、标题、表格、数学块、病态长段落，以及故意选在不安全点（围栏
/// 内、列表中间、表格中间）的缓存边界。
#[test]
fn incremental_stream_render_matches_full_render() {
    use zeroth_model::tools::PathDisplay as PD;

    const WIDTH: u16 = 40;
    let pd = PD::VERBATIM;

    // 缓存条目从真整段渲染构建——与生产路径完全一样。
    fn cache_for(text: &str, width: u16, pd: &PD) -> StreamRenderCache {
        let lines = render_stream_text(text, width, pd);
        let boundary = stream_boundary_for(text, &lines, width, pd);
        (text.to_string(), width, pd.clone(), lines, boundary)
    }

    let cases: &[(&str, &str)] = &[
        // 普通散文段落 + 后续散文。
        (
            "First paragraph here.\n\nSecond para",
            "First paragraph here.\n\nSecond paragraph continues\nwith more lines of prose.\n\nThird block.",
        ),
        // 围栏代码块之后的一整段。
        (
            "Intro.\n\n```rust\nfn main() {\n    let x = 1;\n}\n```\n\nAfter the code",
            "Intro.\n\n```rust\nfn main() {\n    let x = 1;\n}\n```\n\nAfter the code block\nmore prose follows here.\n\n## Heading\n\n- one\n- two and more",
        ),
        // 列表（有序 + 任务）之后。
        (
            "Steps:\n\n1. first step\n2. second step\n- [ ] pending\n- [x] done\n\nClosing",
            "Steps:\n\n1. first step\n2. second step\n- [ ] pending\n- [x] done\n\nClosing paragraph\nwraps here.\n\n> a quote\n> second line",
        ),
        // 缓存边界落在围栏内部：必须拒绝增量（返回 None）而不是错切。
        (
            "Before.\n\n```\nsome code",
            "Before.\n\n```\nsome code\nmore code\n```\n\nAfter fence.",
        ),
        // 缓存边界落在列表中间（没有空行）：拒绝增量。
        (
            "- item one\n- item two",
            "- item one\n- item two\n- item three\n\nA paragraph after.",
        ),
        // 标题 + 引用。
        (
            "# Title\n\n> quoted text\n> more quote\n\nBody",
            "# Title\n\n> quoted text\n> more quote\n\nBody text\ncontinues.\n\nNew para.",
        ),
        // 表格区之后。
        (
            "Data:\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nNotes",
            "Data:\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nNotes here\nand there.\n\n| x | y |\n|---|---|\n| 3 | 4 |",
        ),
        // 缓存边界落在表格中间：拒绝增量（表还 open着，不能在中途切）。
        (
            "| a | b |\n|---|---|\n| 1 | 2 |",
            "| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n\nAfter table.",
        ),
        // 数学块之后。
        (
            "Math:\n\n$$\nx + y\n$$\n\nDone",
            "Math:\n\n$$\nx + y\n$$\n\nDone deal.\n\n```\ncode\n```",
        ),
        // 缩进代码块之后。
        (
            "Text.\n\n    indented code\n    more code\n\nProse",
            "Text.\n\n    indented code\n    more code\n\nProse again\nmore prose.\n\n- a\n- b",
        ),
        // 无空行、单段长文本：没有安全边界 ⇒ 拒绝增量并安全回落。
        (
            "one long paragraph with no breaks at all in it whatsoever yes",
            "one long paragraph with no breaks at all in it whatsoever yes indeed and more to come",
        ),
        // 增量最终在新文本里打开一个围栏。
        (
            "Opening.\n\nMiddle",
            "Opening.\n\nMiddle\n\n```python\nprint('hi')\nprint('bye')\n```\n\nTail notes.",
        ),
        // 旧缓存是新文本的前缀，但边界在解析上不安全（引用内部）。
        (
            "> quote line one\n> quote line two",
            "> quote line one\n> quote line two\n> quote line three\n\nOutside.",
        ),
        // 前缀里有行尾 `\r`（CR 会被渲染器忽略的部分也要一致）。
        (
            "CRLF before.\r\n\r\nNext part",
            "CRLF before.\r\n\r\nNext part\ncontinues.\n\nAnother.",
        ),
        // 非 ASCII 文本。
        (
            "你好世界，这是第一段。\n\n第二段在这里，继续写下去。",
            "你好世界，这是第一段。\n\n第二段在这里，继续写下去。\n\n第三段开始了，还有更多。",
        ),
        // 边界后恰好追加一个空行（分隔行补偿路径）。
        ("Para one.\n\nPara two", "Para one.\n\nPara two\n\n"),
    ];

    for (cached_text, long_text) in cases {
        assert!(
            long_text.starts_with(cached_text),
            "fixture bug: long={long_text:?} cached={cached_text:?}"
        );
        let cache = cache_for(cached_text, WIDTH, &pd);
        // 完整渲染是真理。
        let full = render_stream_text(long_text, WIDTH, &pd);
        match try_incremental_stream_render(&cache, long_text, WIDTH, &pd) {
            Some((lines, new_boundary)) => {
                assert_eq!(
                    lines, full,
                    "incremental output must equal full render.\ncached={cached_text:?}\nlong={long_text:?}"
                );
                // 且新边界要能继续往后链式增量：再长一截做同一断言。
                let longer = format!("{long_text}\n\nA further paragraph\nwith lines.");
                let full2 = render_stream_text(&longer, WIDTH, &pd);
                let cache2 = (
                    long_text.to_string(),
                    WIDTH,
                    pd.clone(),
                    lines,
                    new_boundary,
                );
                if let Some((lines2, _)) =
                    try_incremental_stream_render(&cache2, &longer, WIDTH, &pd)
                {
                    assert_eq!(
                        lines2, full2,
                        "chained incremental output must equal full render.\ncached={cached_text:?}"
                    );
                }
            }
            None => {
                // 回落整段渲染是允许的（安全起见降级），但生产路径直接走整段，
                // 不需要断言等式；可以断言的是：拒绝增量时不要 panic/越界。
            }
        }
    }

    // 长增长回复（300 段交替散文/围栏/列表逐段增长）：每一步要么回落整段、
    // 要么增量结果与整段完全一致，且至少有若干步真正走了增量——否则 O(n²)
    // 没治好，守恒等式只是摆设。
    let mut text = String::from("Opening paragraph of the growing reply.\n");
    let mut cache: Option<StreamRenderCache> = None;
    let mut incremental_steps = 0usize;
    for i in 0..300 {
        text.push_str(&format!(
            "\nParagraph {i} with some prose that keeps going and going.\n\n"
        ));
        if i % 7 == 3 {
            text.push_str(&format!("```rust\nlet v{i} = {i};\n```\n\n"));
        }
        if i % 11 == 5 {
            text.push_str("- alpha item\n- beta item\n\n");
        }
        let full = render_stream_text(&text, WIDTH, &pd);
        match cache
            .as_ref()
            .and_then(|c| try_incremental_stream_render(c, &text, WIDTH, &pd))
        {
            Some((lines, boundary)) => {
                incremental_steps += 1;
                assert_eq!(
                    lines, full,
                    "step {i} incremental diverged from full render"
                );
                cache = Some((text.clone(), WIDTH, pd.clone(), lines, boundary));
            }
            None => {
                let boundary = stream_boundary_for(&text, &full, WIDTH, &pd);
                cache = Some((text.clone(), WIDTH, pd.clone(), full, boundary));
            }
        }
    }
    assert!(
        incremental_steps >= 250,
        "expected most growth steps to take the incremental path, got {incremental_steps}"
    );
}

#[test]
fn translated_stream_top_follows_content_not_absolute_rows() {
    // 落定帧：停在流式段第 5 行，落到答复首行 + 5。
    assert_eq!(
        super::translated_stream_top(105, 100, 130, 20, true, Some(90)),
        Some(95)
    );
    // 还没落定、尾巴在上方变长：平移增量。
    assert_eq!(
        super::translated_stream_top(105, 100, 130, 20, false, Some(90)),
        Some(135)
    );
    // 没停在流式段里：不动。
    assert_eq!(
        super::translated_stream_top(50, 100, 130, 20, true, Some(90)),
        None
    );
    // 没停在流式段里且没落定：不动。
    assert_eq!(
        super::translated_stream_top(105, 100, 100, 20, false, Some(90)),
        None
    );
}
