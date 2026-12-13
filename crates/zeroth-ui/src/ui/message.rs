//! Rendering of one committed message — the role-bulleted user, assistant,
//! system, error and shell lines — plus the `/compact` marker cell
//! (`docs/architecture/compact.md`).
//!
//! The full-history walk itself sits in
//! [`conversation`](super::conversation).

use super::assistant::{assistant_lines_with_paths, expand_code_tabs};
use super::theme::*;
use super::wrap::{cols, wrap_output};
use super::*;

/// Bullet glyph and accent for a role, used by every literal message line.
fn role_bullet(role: Role) -> (&'static str, Color) {
    match role {
        Role::User => (USER_BULLET, user_color()),
        Role::Assistant => (AI_BULLET, ai_color()),
        Role::Error => (ERROR_BULLET, error_color()),
        Role::System => (SYSTEM_BULLET, system_color()),
        Role::Shell => (SHELL_BULLET, shell_mode_color()),
    }
}

/// Build the styled, wrapped lines for a single message.
///
/// Line one opens with a coloured role bullet; later lines are indented so
/// their text lines up under the first line's body. The lines are owned and
/// `'static`, ready for the frame painter.
#[must_use]
pub fn message_lines(role: Role, text: &str, width: u16) -> Vec<Line<'static>> {
    message_lines_with_paths(role, text, width, None)
}

/// [`message_lines`] plus the session's path policy: path-like tokens in an
/// assistant reply turn into `file://` links, while literal roles ignore the
/// policy (`docs/ui/rich-links.md`).
#[must_use]
pub fn message_lines_with_paths(
    role: Role,
    text: &str,
    width: u16,
    paths: Option<&zeroth_model::tools::PathDisplay>,
) -> Vec<Line<'static>> {
    let (bullet, color) = role_bullet(role);
    if role == Role::Assistant {
        return assistant_lines_with_paths(text, width, bullet, color, paths);
    }
    let content_width = width.saturating_sub(BULLET_WIDTH).max(1);
    let bullet_style = Style::new().fg(color).add_modifier(Modifier::BOLD);
    // A user message and a shell command's header (`! pwd`) both sit on the
    // dark full-width block; other roles have no background.
    let dark = matches!(role, Role::User | Role::Shell);
    let background = if dark {
        Style::new().bg(user_bg_color())
    } else {
        Style::default()
    };

    // Only assistant replies go through markdown; everything else is literal,
    // so a pasted ``` stays text and the dark-row width math below keeps
    // plain wrapped lines. Tabs are expanded and spacing is preserved by
    // `wrap_output`, the same wrapper tool output uses.
    let wrapped = wrap_output(&expand_code_tabs(text), content_width);
    let mut lines = Vec::with_capacity(wrapped.len());
    for (index, row) in wrapped.into_iter().enumerate() {
        let row = if dark {
            // Pad by columns, not chars, so CJK and emoji still fill the row.
            let filler = " ".repeat((content_width as usize).saturating_sub(cols(&row)));
            row + &filler
        } else {
            row
        };
        let spans = if index == 0 {
            vec![
                Span::styled(bullet.to_string(), bullet_style),
                Span::raw(row),
            ]
        } else {
            vec![Span::raw(INDENT.to_string()), Span::raw(row)]
        };
        lines.push(Line::from(spans).style(background));
    }
    lines
}

/// 回合旁白（C2b，`docs/ui/redesign.md` §1.3.1）：回合运行中、工具调用之间
/// 给用户看的一行。正文仍走助手 markdown 渲染，但身份必须独立——标记是
/// accent 粗斜的空心 `▹`，正文是 accent 色斜体（与标记同色、整行一色），
/// 既不是最终答复也不是工具输出。已有显式前景色的 span（链接、引用、
/// 列表标记、代码）保留原色，只补斜体。
#[must_use]
pub fn interim_note_lines(
    text: &str,
    width: u16,
    paths: Option<&zeroth_model::tools::PathDisplay>,
) -> Vec<Line<'static>> {
    let mut lines = assistant_lines_with_paths(text, width, NOTE_BULLET, note_color(), paths);
    for line in &mut lines {
        for span in &mut line.spans {
            if span.style.fg.is_none() {
                span.style = span.style.fg(note_color());
            }
            span.style = span.style.add_modifier(Modifier::ITALIC);
        }
    }
    lines
}

/// Wrap `text` under the role bullet's indent and paint every row dim. Shared
/// by the two cells that show a model-read body beneath a heading.
fn dim_indented_body(text: &str, width: u16) -> Vec<Line<'static>> {
    let dim = Style::new().fg(tool_dim_color());
    let body_width = width.saturating_sub(BULLET_WIDTH).max(1);
    wrap_text(text, body_width)
        .into_iter()
        .map(|row| Line::from(vec![Span::raw(INDENT.to_string()), Span::styled(row, dim)]))
        .collect()
}

/// The inline `/compact` cell: a one-line `● Context compacted` notice in the
/// system-notice dress (cyan bullet, literal text). It may carry up to three
/// dim clauses: ` · {before} → {after} tokens` when the gauge was recorded
/// (0/0, as old rollouts have, hides it), ` · {elapsed}` when the summarising
/// turn's duration was recorded (humanised by [`format_elapsed`]; 0 hides
/// it), and ` · auto` for an automatic compaction. The line is never wrapped,
/// following the [`summary_lines`] precedent; the summary body only appears
/// in the Ctrl+O transcript (`compaction_full_lines`). See
/// `docs/architecture/compact.md`.
#[must_use]
pub fn compaction_lines(
    compaction: &zeroth_model::types::Compaction,
    width: u16,
) -> Vec<Line<'static>> {
    let _ = width; // the marker is one unwrapped line, like summary_lines
    let bullet_style = Style::new().fg(system_color()).add_modifier(Modifier::BOLD);
    let dim = Style::new().fg(tool_dim_color());
    let mut spans = Vec::with_capacity(5);
    spans.push(Span::styled(SYSTEM_BULLET.to_string(), bullet_style));
    spans.push(Span::raw(COMPACTED_NOTICE.to_string()));
    if compaction.before > 0 || compaction.after > 0 {
        let before = usize::try_from(compaction.before).unwrap_or(usize::MAX);
        let after = usize::try_from(compaction.after).unwrap_or(usize::MAX);
        let clause = format!(
            " · {} → {} tokens",
            format_token_count(before),
            format_token_count(after)
        );
        spans.push(Span::styled(clause, dim));
    }
    if compaction.secs > 0 {
        spans.push(Span::styled(
            format!(" · {}", format_elapsed(compaction.secs)),
            dim,
        ));
    }
    if compaction.auto {
        spans.push(Span::styled(" · auto".to_string(), dim));
    }
    vec![Line::from(spans)]
}

/// The Ctrl+O transcript's expanded `/compact` cell: the marker line followed
/// by the model-written handoff summary, dim and indented — exactly what the
/// bridge replays to the model, readable in place. With an empty summary only
/// the marker shows. See `docs/architecture/compact.md`.
pub(super) fn compaction_full_lines(
    compaction: &zeroth_model::types::Compaction,
    width: u16,
) -> Vec<Line<'static>> {
    let mut lines = compaction_lines(compaction, width);
    if !compaction.summary.is_empty() {
        lines.extend(dim_indented_body(&compaction.summary, width));
    }
    lines
}

/// A hook-injected entry's transcript cell (`docs/tools/hooks.md`): a dim
/// `● {label}` heading above the wire text, wrapped and indented — the text
/// the model read, readable in place. This is **transcript-only**: the inline
/// view skips such items (they stay hidden there too), so nowhere else
/// renders it.
pub(super) fn hook_note_lines(
    note: &zeroth_model::types::HookNote,
    width: u16,
) -> Vec<Line<'static>> {
    let dim = Style::new().fg(tool_dim_color());
    let heading = format!("{SYSTEM_BULLET}{}", note.label);
    let mut lines = vec![Line::from(Span::styled(heading, dim))];
    lines.extend(dim_indented_body(&note.text, width));
    lines
}

/// The stamp footer under a **user** message in the transcript: one blank row
/// and then the dim timestamp, right-aligned flush to `width`. Empty when the
/// timestamp is empty (no clock was injected). Only user messages display
/// this; other item kinds record a stamp but never show it. The **transcript
/// builder is the only caller** — the inline view carries no stamp.
pub(super) fn user_stamp_lines(timestamp: &str, width: u16) -> Vec<Line<'static>> {
    if timestamp.is_empty() {
        return Vec::new();
    }
    let left = " ".repeat((width as usize).saturating_sub(cols(timestamp)));
    let stamp = Style::new().fg(timestamp_color());
    vec![
        Line::default(),
        Line::from(vec![
            Span::raw(left),
            Span::styled(timestamp.to_string(), stamp),
        ]),
    ]
}
