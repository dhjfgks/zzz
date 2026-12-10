//! `/queue` 的管理列表画在输入框上方的排队带里（`docs/input/queue.md`）。

use super::*;
use zeroth_model::input::{KeyCode, KeyEvent, KeyModifiers};
use zeroth_state::steer::SteerEntry;

fn steer(id: u64, text: &str) -> SteerEntry {
    SteerEntry {
        id,
        text: text.to_string(),
    }
}

fn rows(app: &App) -> Vec<String> {
    queued_lines(app, 60).iter().map(plain).collect()
}

#[test]
fn the_panel_lists_every_pending_message_with_the_selection() {
    let mut app = App::new();
    app.steered.push_back(steer(0, "one"));
    app.steered.push_back(steer(1, "two"));
    app.composer.queued.push_back(batch(&["later"]));
    app.open_queue_menu();
    let lines = rows(&app);
    assert!(
        lines[0].contains("Pending messages (3)"),
        "the title carries the count: {lines:?}"
    );
    let selected = lines
        .iter()
        .position(|line| line.contains("→"))
        .expect("a selected row");
    assert!(lines[selected].contains("This turn"), "{lines:?}");
    assert!(lines[selected].contains("one"), "{lines:?}");
    assert!(
        lines.iter().any(|line| line.contains("two")),
        "the second steer is listed: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Next turn") && line.contains("later")),
        "the follow-up is listed: {lines:?}"
    );
    assert!(
        lines.last().is_some_and(|line| line.contains("x cancel")),
        "the key hint is the last row: {lines:?}"
    );
}

#[test]
fn moving_the_selection_moves_the_arrow() {
    let mut app = App::new();
    app.steered.push_back(steer(0, "one"));
    app.steered.push_back(steer(1, "two"));
    app.open_queue_menu();
    app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    let lines = rows(&app);
    let selected = lines
        .iter()
        .find(|line| line.contains("→"))
        .expect("a selected row");
    assert!(selected.contains("two"), "{lines:?}");
}

#[test]
fn an_empty_panel_says_nothing_is_waiting() {
    let mut app = App::new();
    app.open_queue_menu();
    let lines = rows(&app);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Nothing is waiting.")),
        "{lines:?}"
    );
    assert!(lines.last().is_some_and(|line| line.contains("x cancel")));
}

#[test]
fn a_long_queue_windows_around_the_selection() {
    let mut app = App::new();
    for index in 0..12 {
        app.steered
            .push_back(steer(index, &format!("message {index}")));
    }
    app.open_queue_menu();
    app.on_key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
    let at_end = rows(&app);
    assert!(
        at_end.iter().any(|line| line.contains("↑ 4 more")),
        "the top is folded away: {at_end:?}"
    );
    assert!(
        at_end
            .iter()
            .any(|line| line.contains("→") && line.contains("message 11")),
        "the last row is selected and visible: {at_end:?}"
    );
    app.on_key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
    let at_start = rows(&app);
    assert!(
        at_start.iter().any(|line| line.contains("↓ 4 more")),
        "the bottom is folded away: {at_start:?}"
    );
    assert!(
        at_start
            .iter()
            .any(|line| line.contains("→") && line.contains("message 0")),
        "{at_start:?}"
    );
}

#[test]
fn an_image_batch_shows_its_attachment_count() {
    let mut app = App::new();
    app.composer.queued.push_back(QueuedTurn::Messages {
        texts: vec!["with a picture".to_string()],
        images: vec![(
            "[Image #1]".to_string(),
            std::path::PathBuf::from("/tmp/smoke.png"),
        )],
    });
    app.open_queue_menu();
    let lines = rows(&app);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("with a picture") && line.contains("[1 image(s)]")),
        "{lines:?}"
    );
}
