//! `/usage` 页面（`docs/ui/usage.md`）：命令、打开/关闭与按键归属。

use super::*;

/// 注册表里 `/usage` 紧挨着 `/context`：一个看窗口，一个看这一趟的账。
#[test]
fn the_palette_lists_usage_right_after_context() {
    let names: Vec<&str> = COMMANDS.iter().map(|c| c.name.as_ref()).collect();
    let context = names
        .iter()
        .position(|n| *n == "context")
        .expect("/context is registered");
    assert_eq!(names.get(context + 1), Some(&"usage"));
    assert_eq!(COMMANDS[context + 1].effect, CommandEffect::Usage);
    assert_eq!(
        COMMANDS[context + 1].description,
        "Show this session's token and cache totals"
    );
}

/// 输入 `/usage` 打开页面；只读页和 `/context` 一样，回合中途也能开。
#[test]
fn slash_usage_opens_the_page_idle_and_mid_turn() {
    for mid_turn in [false, true] {
        let mut app = App::new();
        if mid_turn {
            app.begin_stream();
        }
        app.shortcuts_open = true;
        type_str(&mut app, "/usage");
        assert_eq!(
            app.on_key(key(KeyCode::Enter)),
            Action::OpenUsage,
            "mid-turn {mid_turn}"
        );
        assert!(app.menus.usage_page.is_some(), "mid-turn {mid_turn}");
        assert!(app.editor.input.is_empty(), "the command token is consumed");
        assert!(app.command_menu.is_none());
        assert!(!app.shortcuts_open, "the bands sharing the composer close");
    }
}

/// Esc 与 Ctrl+C 都只关页面，绝不退出，也不碰正在跑的回合。
#[test]
fn esc_and_ctrl_c_close_the_page() {
    for close in [key(KeyCode::Esc), ctrl('c')] {
        let mut app = App::new();
        app.open_usage();
        assert_eq!(app.on_key(close), Action::CloseUsage);
        assert!(app.menus.usage_page.is_none());
        assert_eq!(app.nav.view, View::Conversation);
    }
}

/// Ctrl+O / Ctrl+D 是“看一眼”的只读覆盖层，和 `/context` 一样放行；
/// 页面在它们后面等着。
#[test]
fn the_read_only_overlays_open_over_the_page() {
    let mut app = App::new();
    app.open_usage();
    assert_eq!(app.on_key(ctrl('o')), Action::ToggleToolView);
    assert_eq!(app.nav.view, View::ToolOutput);
    assert!(app.menus.usage_page.is_some());
    app.on_key(key(KeyCode::Esc));
    assert_eq!(app.nav.view, View::Conversation);
    assert!(app.menus.usage_page.is_some());
    assert_eq!(app.on_key(ctrl('d')), Action::ToggleContextDebug);
    assert_eq!(app.nav.view, View::ContextDebug);
}

/// 页面打开时，上方仍在跑的工具单元格不带 Ctrl+B 提示——所有替换输入区的
/// 页面都这样，提示不能和页面抢键。
#[test]
fn a_running_cell_keeps_no_hint_while_the_page_is_open() {
    let mut app = App::new();
    app.begin_stream();
    app.open_usage();
    assert_eq!(app.background_hint_elapsed(), None);
}
