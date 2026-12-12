//! 验证会话栏与展开工作台的显示和点击映射。
use super::*;
use zeroth_model::input::{KeyCode, KeyEvent, KeyModifiers};

#[test]
fn workspace_bar_hit_map_matches_display_cells_and_windows_to_focus() {
    let mut app = App::new();
    app.start_agent_group(
        false,
        &[zeroth_model::events::AgentSpec {
            id: "a1".into(),
            description: "界面測試".into(),
            agent_type: "test".into(),
            prompt: "task".into(),
            background: false,
            call_id: None,
            arguments: None,
        }],
    );
    app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    app.on_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    let area = Rect::new(2, 3, 7, 1);
    let mut buf = Buffer::empty(area);
    let hits = super::super::session_bar::render_session_bar(area, &mut buf, &app);
    assert_eq!(hits.tab_at(2, 3), Some(Some("a1")));
    assert_eq!(hits.tab_at(5, 3), Some(Some("a1")));
    assert_eq!(hits.tab_at(9, 3), None);
    assert_eq!(hits.tab_at(2, 2), None);
    assert_eq!(buf[(4, 3)].symbol(), "界");
}

#[test]
fn session_bar_hides_without_subagents() {
    let app = App::new();
    assert_eq!(agent_list_rows(&app), 0);
    let area = Rect::new(0, 0, 40, 1);
    let mut buf = Buffer::empty(area);
    let hits = super::super::session_bar::render_session_bar(area, &mut buf, &app);
    assert_eq!(hits.tab_at(2, 0), None);
}

#[test]
fn focused_board_scrolls_with_selection_and_collapses_on_escape() {
    let mut app = App::new();
    let specs: Vec<_> = (1..=7)
        .map(|n| zeroth_model::events::AgentSpec {
            id: format!("a{n}"),
            description: format!("Task {n}"),
            agent_type: "acceptance".into(),
            prompt: "review".into(),
            background: false,
            call_id: None,
            arguments: None,
        })
        .collect();
    app.start_agent_group(false, &specs);
    assert_eq!(agent_list_rows(&app), 1);
    app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    for _ in 0..7 {
        app.on_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    }
    assert_eq!(agent_list_rows(&app), 6);
    let area = Rect::new(3, 2, 110, 6);
    let mut buf = Buffer::empty(area);
    let hits = super::super::session_bar::render_session_bar(area, &mut buf, &app);
    assert_eq!(hits.tab_at(3, 2), Some(Some("a3")));
    assert_eq!(hits.tab_at(3, 6), Some(Some("a7")));
    assert_eq!(hits.tab_at(2, 6), None);
    let row: String = (3..113).map(|x| buf[(x, 6)].symbol()).collect();
    assert!(
        row.contains("Task 7") && row.contains("acceptance"),
        "{row}"
    );
    app.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(agent_list_rows(&app), 1);
}
