//! 只读 `/usage` 页：启动以来的每次请求，按 provider 上报的数字摊开——
//! 输入、输出、缓存读/写与缓存命中率。设计说明见 `docs/ui/usage.md`。
//!
//! `/context` 回答“现在窗口里装了什么”；这一页回答“这个进程一共花了多少”。
//! 账目每帧直接从 [`App::usage_since_launch`] 读，页面除“开着”标记外不持有
//! 任何状态。它替换输入框、把流式条留在上方，并和 `/context` 一样是可先舍弃
//! 顶部、再流动的带框页（`docs/ui/view-flow.md`）。

use super::model_view::{model_placeholder_row, model_rule, model_wrapped_rows};
use super::theme::*;
use super::wrap::{clamp_spans, cols};
use super::*;

use zeroth_model::context_usage::UsageLedger;

/// 页面的标题行。
fn title_line(width: u16) -> Line<'static> {
    super::header::page_title_line(USAGE_TITLE, width)
}

/// `text` 右侧补空格，补到 `width` 显示列（标签是 ASCII，但仍按列算）。
fn pad_right(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(cols(text))))
}

/// `1 request` / `N requests` —— 标题旁的请求数。
fn request_count(requests: u64) -> String {
    if requests == 1 {
        "1 request".to_string()
    } else {
        format!("{requests} requests")
    }
}

/// 累计账目的标题行：`Since launch · N requests`。
fn since_launch_line(ledger: &UsageLedger, width: u16) -> Line<'static> {
    let dim = Style::new().fg(model_meta_color());
    let mut spans = vec![
        Span::raw(MODEL_INDENT),
        Span::styled(USAGE_SINCE_LAUNCH, Style::new().fg(model_id_color())),
    ];
    if ledger.requests > 0 {
        spans.push(Span::styled(" · ", dim));
        spans.push(Span::styled(request_count(ledger.requests), dim));
    }
    clamp_spans(spans, width as usize)
}

/// 一行账目：补白的标签、列间隔、值。值可以是若干 span（缓存命中带计量条）。
fn ledger_row(
    label: &'static str,
    value: Vec<Span<'static>>,
    label_w: usize,
    width: u16,
) -> Line<'static> {
    let mut spans = vec![
        Span::raw(MODEL_INDENT),
        Span::styled(pad_right(label, label_w), Style::new().fg(model_id_color())),
        Span::raw(CONTEXT_USAGE_LABEL_GAP),
    ];
    spans.extend(value);
    clamp_spans(spans, width as usize)
}

/// 一个 token 数：亮色、按页脚的读法做量级缩写。
fn token_value(tokens: u64) -> Vec<Span<'static>> {
    let shown = format_token_count(usize::try_from(tokens).unwrap_or(usize::MAX));
    vec![Span::styled(shown, Style::new().fg(ai_color()))]
}

/// 缓存命中：一条固定宽度的计量条，后面是取整但不撒谎的百分数。
fn cache_hit_value(share: f64) -> Vec<Span<'static>> {
    #[allow(clippy::cast_precision_loss)] // 只用于显示，格数本来就小
    let filled = ((share * USAGE_METER_CELLS as f64).round() as usize).min(USAGE_METER_CELLS);
    vec![
        Span::styled(
            CONTEXT_USAGE_METER_FILL.repeat(filled),
            Style::new().fg(context_usage_meter_color()),
        ),
        Span::styled(
            CONTEXT_USAGE_METER_EMPTY.repeat(USAGE_METER_CELLS - filled),
            Style::new().fg(context_usage_free_color()),
        ),
        Span::raw("  "),
        Span::styled(usage_cache_percent(share), Style::new().fg(ai_color())),
    ]
}

/// 账目的各行，按阅读顺序。缓存行只在 provider 报过相应数字时出现：没有
/// prompt cache 的后端什么都不说，而不是写三个看起来像测量值的 0。
fn ledger_rows(ledger: &UsageLedger, width: u16) -> Vec<Line<'static>> {
    let label_w = [
        USAGE_INPUT,
        USAGE_OUTPUT,
        USAGE_CACHE_READ,
        USAGE_CACHE_WRITE,
        USAGE_CACHE_HIT,
    ]
    .iter()
    .map(|label| cols(label))
    .max()
    .unwrap_or(0);

    let mut rows = vec![
        ledger_row(USAGE_INPUT, token_value(ledger.input), label_w, width),
        ledger_row(USAGE_OUTPUT, token_value(ledger.output), label_w, width),
    ];
    if ledger.cached > 0 {
        rows.push(ledger_row(
            USAGE_CACHE_READ,
            token_value(ledger.cached),
            label_w,
            width,
        ));
    }
    if ledger.cache_write > 0 {
        rows.push(ledger_row(
            USAGE_CACHE_WRITE,
            token_value(ledger.cache_write),
            label_w,
            width,
        ));
    }
    if ledger.cached > 0
        && let Some(share) = ledger.cache_share()
    {
        rows.push(ledger_row(
            USAGE_CACHE_HIT,
            cache_hit_value(share),
            label_w,
            width,
        ));
    }
    rows
}

/// 把各块拼成带框页面：顶横线、块之间恰一个空行、底横线——与 `/export` /
/// `/context` 同一个框架（`docs/ui/view-flow.md` 的 *The frame hugs its
/// content*）。
fn framed(blocks: Vec<Vec<Line<'static>>>, width: u16) -> Vec<Line<'static>> {
    let mut lines = vec![model_rule(width)];
    let mut opened = false;
    for block in blocks.into_iter().filter(|block| !block.is_empty()) {
        if opened {
            lines.push(Line::default());
        }
        lines.extend(block);
        opened = true;
    }
    lines.push(model_rule(width));
    lines
}

/// 整张带框页面；页面关闭时为空。账目每帧现读，所以回合中途到达的 usage 帧
/// 下一帧就上屏，不需要刷新调用（`docs/ui/usage.md`）。
#[must_use]
pub fn usage_view_lines(app: &App, width: u16) -> Vec<Line<'static>> {
    if app.menus.usage_page.is_none() {
        return Vec::new();
    }
    let ledger = app.usage_since_launch();
    let body = if ledger.requests > 0 {
        let mut block = vec![since_launch_line(&ledger, width)];
        block.extend(ledger_rows(&ledger, width));
        block
    } else {
        // 离线演示与还没跑过请求的会话：说事实，不编分母。
        vec![model_placeholder_row(
            CONTEXT_USAGE_NO_USAGE,
            model_meta_color(),
            width,
        )]
    };
    framed(
        vec![
            vec![title_line(width)],
            model_wrapped_rows(USAGE_BLURB, model_meta_color(), width),
            body,
            vec![model_placeholder_row(USAGE_HINT, model_meta_color(), width)],
        ],
        width,
    )
}

/// 页面自身框架占的行数——[`usage_page_height`] 在条带下预留的就是它，
/// `render_live` 交给 [`render_usage_page`] 的也是它。
pub(super) fn usage_menu_rows(app: &App, width: u16) -> u16 {
    u16::try_from(usage_view_lines(app, width).len()).unwrap_or(u16::MAX)
}

/// `/usage` 页打开时内联实时区的高度，关闭时为 `None`（调用方退回
/// [`live_height`]）。与同级页面一样，它替换输入区、把流式条留在上方，
/// 并被终端高度钳制。
#[must_use]
pub fn usage_page_height(app: &App, width: u16, term_height: u16) -> Option<u16> {
    app.menus.usage_page.as_ref()?;
    Some(super::layout::view_height(
        app,
        width,
        usage_menu_rows(app, width),
        term_height,
    ))
}

/// 把 `/usage` 页画进实时区、顶替输入区：底部对齐，挤不下时先牺牲页面顶部
/// （`docs/ui/view-flow.md`）。纯函数；落笔由 `render_live` 负责。
pub fn render_usage_page(area: Rect, buf: &mut Buffer, app: &App) {
    super::view_flow::render_framed_tail(area, buf, usage_view_lines(app, area.width));
}
