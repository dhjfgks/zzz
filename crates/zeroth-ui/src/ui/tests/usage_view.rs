//! 只读 `/usage` 页（`docs/ui/usage.md`）的渲染测试。

use super::*;
use zeroth_model::events::TokenUsage;

/// 足够容纳整页的终端尺寸。
const TALL: u16 = 200;

fn open_ui() -> App {
    let mut app = with_session();
    app.open_usage();
    app
}

/// 像主循环那样在回合中途应用一帧用量。
fn record(app: &mut App, usage: TokenUsage) {
    app.begin_stream();
    app.apply_usage(&usage);
}

fn sheet(app: &App, width: u16) -> Vec<String> {
    usage_view_lines(app, width)
        .iter()
        .map(|line| plain(line).trim_end().to_string())
        .collect()
}

fn contains(rows: &[String], needle: &str) -> bool {
    rows.iter().any(|row| row.contains(needle))
}

/// 页面把启动以来的账目逐项摊开：请求数、输入、输出、缓存读/写与命中率。
#[test]
fn the_page_reports_the_since_launch_ledger() {
    let mut app = open_ui();
    record(
        &mut app,
        TokenUsage {
            input: 38_100,
            output: 1_200,
            cached: 31_600,
            cache_write: 2_100,
            ..TokenUsage::default()
        },
    );
    let rows = sheet(&app, 100);
    for expect in [
        "Usage",
        "Since launch",
        "1 request",
        "Input",
        "38.1k",
        "Output",
        "1.2k",
        "Cache read",
        "31.6k",
        "Cache write",
        "2.1k",
        "Cache hit",
        "83%",
    ] {
        assert!(contains(&rows, expect), "{expect:?}: {rows:?}");
    }
}

/// 没有一帧用量（离线演示）时，页面说事实，不编数字。
#[test]
fn the_page_says_when_nothing_was_reported() {
    let app = open_ui();
    let rows = sheet(&app, 80);
    assert!(contains(&rows, "no usage reported yet"), "{rows:?}");
    assert!(
        !rows
            .iter()
            .any(|row| row.trim_start().starts_with("Input ")),
        "no ledger rows: {rows:?}"
    );
    assert!(!contains(&rows, "Since launch"), "{rows:?}");
}

/// 后端不报缓存时，缓存行整行不出现，而不是写三个 0。
#[test]
fn the_page_omits_cache_rows_without_cache_numbers() {
    let mut app = open_ui();
    record(
        &mut app,
        TokenUsage {
            input: 1_000,
            output: 50,
            ..TokenUsage::default()
        },
    );
    let rows = sheet(&app, 80);
    assert!(contains(&rows, "Input"), "{rows:?}");
    assert!(contains(&rows, "Output"), "{rows:?}");
    assert!(!contains(&rows, "Cache read"), "{rows:?}");
    assert!(!contains(&rows, "Cache write"), "{rows:?}");
    assert!(!contains(&rows, "Cache hit"), "{rows:?}");
}

/// 页面高度只在打开时预留；矮终端把它钳到终端高度。
#[test]
fn the_page_reserves_its_rows_only_while_open() {
    let mut app = with_session();
    assert_eq!(usage_page_height(&app, 80, TALL), None);
    app.open_usage();
    let painted = u16::try_from(usage_view_lines(&app, 80).len()).expect("fits u16");
    assert_eq!(usage_page_height(&app, 80, TALL), Some(painted));
    assert_eq!(usage_page_height(&app, 80, 4), Some(4));
}

/// 命中率两端不说谎：99.6% 不写成 100%，0.3% 不写成 0%。
#[test]
fn the_cache_share_never_reads_as_all_or_none() {
    for (cached, shown, wrong) in [(996, ">99%", "100%"), (3, "<1%", " 0%")] {
        let mut app = open_ui();
        record(
            &mut app,
            TokenUsage {
                input: 1_000,
                output: 10,
                cached,
                ..TokenUsage::default()
            },
        );
        let rows = sheet(&app, 100);
        assert!(contains(&rows, shown), "{shown:?}: {rows:?}");
        assert!(!contains(&rows, wrong), "{wrong:?}: {rows:?}");
    }
}
