//! 回合进行中，已结束的工具在默认视图里折成一行
//! （`docs/ui/redesign.md` §1.3 / `docs/ui/tool-streaming.md`）。
//!
//! 正在跑的那条仍由实时预览展开；这里测的是历史里已经结束的调用：它们只留
//! 头部 + 一行事实，正文等点击或 Ctrl+O。回合结束后仍由 C11 再收一层。

use super::*;

const WIDTH: u16 = 100;

fn user() -> HistoryItem {
    HistoryItem::Message(Message {
        role: Role::User,
        text: "do it".to_string(),
        timestamp: String::new(),
        images: Vec::new(),
    })
}

fn call(name: &str, args: &str, status: ToolStatus, output: &str) -> HistoryItem {
    HistoryItem::Tool(tool(name, args, status, output))
}

fn summary() -> HistoryItem {
    HistoryItem::Summary(TurnSummary {
        verb: "Worked",
        timestamp: String::new(),
        secs: 1,
        shells: 0,
        tokens: 0,
        estimated: 0,
        cached: 0,
        cache_write: 0,
    })
}

/// 默认（非 verbose）全屏会话的行；`expanded` 是用户点开的那一项。
fn rendered(history: &[HistoryItem], compact_settled: bool, expanded: usize) -> Vec<String> {
    conversation_lines_carded_fullscreen_live(
        history,
        WIDTH,
        &PathDisplay::VERBATIM,
        false,
        |index| index == expanded,
        |_, _| None,
        |_, _, _| {},
        compact_settled,
    )
    .iter()
    .map(plain)
    .collect()
}

fn has(rows: &[String], needle: &str) -> bool {
    rows.iter().any(|row| row.contains(needle))
}

/// 已结束的 Read 只留 `Read(path) · N lines`，正文不上屏。直接的 Read 在默认
/// 视图里会被读/搜批次折成组行，所以这里测单元格本身。
#[test]
fn a_settled_read_summary_is_its_line_count() {
    let read = tool("Read", "f.txt", ToolStatus::Ok, "1 a\n2 b\n3 c");
    let rows: Vec<String> =
        crate::ui::tool::tool_compact_lines(&read, WIDTH, &PathDisplay::VERBATIM)
            .iter()
            .map(plain)
            .collect();
    assert!(
        has(&rows, "Read(f.txt) · 3 lines"),
        "the count rides the header: {rows:?}"
    );
    assert!(!has(&rows, "1 a"), "the body stayed on screen: {rows:?}");
}

/// Edit 的重复头（`Updated a.rs …`）被收成纯计数。
#[test]
fn an_edit_folds_to_its_diff_counts() {
    let history = vec![
        user(),
        call(
            "Edit",
            "a.rs",
            ToolStatus::Ok,
            "Updated a.rs (+1 -1)\n1 -old\n1 +new",
        ),
    ];
    let folded = rendered(&history, true, usize::MAX);
    let line = folded
        .iter()
        .find(|row| row.contains("Edit(a.rs)"))
        .unwrap_or_else(|| panic!("the Edit branch: {folded:?}"));
    assert_eq!(
        line.trim_start(),
        "╰─ ✓ Edit(a.rs) · +1 -1",
        "the whole cell is one branch line: {folded:?}"
    );
    assert!(!has(&folded, "+new"), "the diff body stayed: {folded:?}");

    let full = rendered(&history, false, usize::MAX);
    assert!(
        has(&full, "+new"),
        "without an active turn the body stays: {full:?}"
    );
}

/// 命令只留第一行输出；后面的行留给 Ctrl+O。
#[test]
fn a_command_folds_to_its_first_output_line() {
    let history = vec![
        user(),
        call("Bash", "echo hello", ToolStatus::Ok, "hello\nworld"),
    ];
    let folded = rendered(&history, true, usize::MAX);
    let line = folded
        .iter()
        .find(|row| row.contains("Bash(echo hello)"))
        .unwrap_or_else(|| panic!("the Bash branch: {folded:?}"));
    assert_eq!(
        line.trim_start(),
        "╰─ ✓ Bash(echo hello) · hello",
        "the first output line rides the branch: {folded:?}"
    );
    assert!(!has(&folded, "world"), "the rest stayed: {folded:?}");
}

/// 失败时留的是错误信号行，不是第一条普通输出。
#[test]
fn a_failed_command_keeps_its_error_signal() {
    let history = vec![
        user(),
        call(
            "Bash",
            "cargo build",
            ToolStatus::Failed,
            "building\nerror: nope\nlast line",
        ),
    ];
    let folded = rendered(&history, true, usize::MAX);
    assert!(has(&folded, "error: nope"), "{folded:?}");
    assert!(
        !has(&folded, "building"),
        "the first line hid the error: {folded:?}"
    );
}

/// 用户点开的那一条仍是完整详情。
#[test]
fn an_expanded_tool_keeps_its_body() {
    let history = vec![
        user(),
        call(
            "Edit",
            "a.rs",
            ToolStatus::Ok,
            "Updated a.rs (+1 -1)\n1 -old\n1 +new",
        ),
    ];
    let expanded = rendered(&history, true, 1);
    assert!(
        has(&expanded, "+new"),
        "the clicked tool stayed folded: {expanded:?}"
    );
}

/// 展开的 C11 回看是“看全部”，不能再把里面的工具折成一行。
#[test]
fn an_expanded_turn_keeps_full_tool_bodies() {
    let history = vec![
        user(),
        call(
            "Edit",
            "a.rs",
            ToolStatus::Ok,
            "Updated a.rs (+1 -1)\n1 -old\n1 +new",
        ),
        summary(),
    ];
    let expanded = rendered(&history, true, 1);
    assert!(
        has(&expanded, "+new"),
        "the expanded turn hid its bodies: {expanded:?}"
    );
}
