//! Focus routing and conversation switching in the full-screen workspace.
use super::*;

fn workspace() -> App {
    let mut app = App::new();
    app.start_agent_group(false, &agent_specs(false));
    app
}

#[test]
fn workspace_walk_separates_focus_from_view_and_ignores_shells() {
    let mut app = workspace();
    app.bg_started("shell", "sleep 99", None, false, None);
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.session_bar_focused(), Some(0));
    assert!(!app.background_focused());
    app.on_key(key(KeyCode::Right));
    assert_eq!(app.session_bar_focused(), Some(1));
    assert!(app.overlays.agent_view.is_none());
    assert_eq!(
        app.on_key(key(KeyCode::Enter)),
        Action::ViewAgent("a1".into())
    );
    assert_eq!(app.session_bar_focused(), Some(1));
    app.on_key(key(KeyCode::Left));
    assert_eq!(app.on_key(key(KeyCode::Enter)), Action::LeaveAgentView);
    app.on_key(key(KeyCode::Up));
    assert_eq!(app.session_bar_focused(), None);
    assert_eq!(app.sessions().len(), 2);
}

#[test]
fn workspace_down_respects_history_drafts_help_and_modal_precedence() {
    let mut app = workspace();
    app.composer.input_history.record("first");
    app.on_key(key(KeyCode::Up));
    assert_eq!(app.editor.input.text(), "first");
    app.on_key(key(KeyCode::Down));
    assert!(app.editor.input.is_empty());
    assert_eq!(app.session_bar_focused(), None);
    for draft in ["two\nlines", "/", "@file", "!"] {
        let mut app = workspace();
        app.on_paste(draft);
        app.on_key(key(KeyCode::Down));
        assert_eq!(app.session_bar_focused(), None, "{draft}");
    }
    app.on_key(key(KeyCode::Char('?')));
    app.on_key(key(KeyCode::Down));
    assert!(!app.shortcuts_open);
    assert_eq!(app.session_bar_focused(), None);
    app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::ALT));
    assert_eq!(app.session_bar_focused(), None);
    app.on_key(key(KeyCode::Down));
    app.open_ask(AskRequest {
        id: "ask".into(),
        questions: vec![],
    });
    assert_eq!(app.session_bar_focused(), None);
    assert_eq!(app.select_session_tab(Some("a1")), Action::None);
}

#[test]
fn workspace_click_uses_identity_and_preserves_each_draft() {
    let mut app = workspace();
    app.on_paste("main draft");
    app.editor.input.set_cursor(2);
    assert_eq!(
        app.select_session_tab(Some("a1")),
        Action::ViewAgent("a1".into())
    );
    assert!(app.editor.input.is_empty());
    app.on_paste("agent draft");
    assert_eq!(app.select_session_tab(None), Action::LeaveAgentView);
    assert_eq!(
        (app.editor.input.text(), app.editor.input.cursor()),
        ("main draft", 2)
    );
    app.remove_agent("a1");
    assert_eq!(app.select_session_tab(Some("a1")), Action::None);
    assert_eq!(app.editor.input.text(), "main draft");
}

#[test]
fn workspace_focus_tracks_identity_when_roster_changes() {
    let mut app = workspace();
    app.on_key(key(KeyCode::Down));
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Right));
    app.remove_agent("a1");
    assert_eq!(app.session_bar_focused(), Some(1));
    assert_eq!(
        app.on_key(key(KeyCode::Enter)),
        Action::ViewAgent("a2".into())
    );
    app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
    assert_eq!(app.editor.input.text(), "\n");
    assert_eq!(app.session_bar_focused(), None);
}

#[test]
fn workspace_down_targets_the_shell_count_or_the_session_bar() {
    let mut app = app_with_shells(&["sleep 99"]);
    app.on_key(key(KeyCode::Down));
    assert!(app.background_focused());
    assert_eq!(app.session_bar_focused(), None);
    // 有 shell 但没有 agent 标签时，条上只有 `● main · 1 shell`，计数是唯一
    // 可操作的东西：↓ 点亮它，而不是聚焦一个无处可切的条；Enter 随后打开
    // 管理器（docs/ui/redesign.md §1.11）。
    let mut app = App::new();
    app.bg_started("shell", "sleep 99", None, false, None);
    app.on_key(key(KeyCode::Down));
    assert!(app.background_focused(), "↓ lights the shell count");
    assert_eq!(app.session_bar_focused(), None);

    // 有 agent 标签时条上就有地方可去，↓ 聚焦条，shell 计数不动。
    let mut app = workspace();
    app.bg_started("shell", "sleep 99", None, false, None);
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.session_bar_focused(), Some(0), "↓ focuses the roster");
    assert!(!app.background_focused());
}

#[test]
fn x_on_a_focused_agent_tab_stops_that_agent() {
    // 会话条接管旧页脚花名册的 `x`：聚焦 main 时什么也不停，聚焦 agent 标签
    // 时停掉它；这个键不再落进 composer。
    let mut app = workspace();
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.on_key(key(KeyCode::Char('x'))), Action::None);
    assert_eq!(app.editor.input.text(), "");
    app.on_key(key(KeyCode::Right));
    assert_eq!(
        app.on_key(key(KeyCode::Char('x'))),
        Action::StopAgent("a1".into())
    );
    assert_eq!(app.editor.input.text(), "");
}
