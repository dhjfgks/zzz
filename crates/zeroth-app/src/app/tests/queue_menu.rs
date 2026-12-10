//! `/queue`: cancel or recall one pending message by position
//! (`docs/input/queue.md`).

use super::*;

/// A fresh app with an AI turn already streaming.
fn live_turn() -> App {
    let mut app = App::new();
    app.begin_stream();
    app
}

fn enter(app: &mut App, text: &str) {
    app.editor.input = TextArea::from_text(text);
    app.on_key(key(KeyCode::Enter));
}

fn tab(app: &mut App, text: &str) {
    app.editor.input = TextArea::from_text(text);
    app.on_key(key(KeyCode::Tab));
}

#[test]
fn the_rows_lay_steers_before_follow_up_turns() {
    let mut app = live_turn();
    enter(&mut app, "steer now");
    tab(&mut app, "later one");
    tab(&mut app, "later two");
    app.open_queue_menu();
    let rows = app.queue_menu_rows();
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(texts, ["steer now", "later one", "later two"]);
    assert_eq!(
        rows[0].label,
        zeroth_state::i18n::ui::queue_menu_this_turn()
    );
    assert_eq!(
        rows[1].label,
        zeroth_state::i18n::ui::queue_menu_next_turn()
    );
    assert!(matches!(rows[0].target, QueueTarget::Steer { id: 0 }));
    assert!(matches!(
        rows[1].target,
        QueueTarget::Entry { batch: 0, text: 0 }
    ));
    assert!(matches!(
        rows[2].target,
        QueueTarget::Entry { batch: 1, text: 0 }
    ));
}

#[test]
fn cancelling_the_first_steer_uses_its_stable_id() {
    let mut app = live_turn();
    for text in ["one", "two", "three"] {
        enter(&mut app, text);
    }
    app.open_queue_menu();
    let action = app.on_key(key(KeyCode::Char('x')));
    assert_eq!(
        action,
        Action::CancelSteer { id: 0 },
        "the first is selected"
    );
    assert!(app.cancel_steer(0));
    let rows = app.queue_menu_rows();
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(texts, ["two", "three"]);
}

#[test]
fn recalling_a_middle_steer_asks_the_boundary_by_id() {
    let mut app = live_turn();
    enter(&mut app, "one");
    enter(&mut app, "two");
    app.open_queue_menu();
    app.on_key(key(KeyCode::Down));
    assert_eq!(
        app.on_key(key(KeyCode::Enter)),
        Action::RecallSteer { id: 1 }
    );
    assert!(
        app.overlays.queue_menu.is_none(),
        "the panel closes to edit"
    );
    // The boundary removes the id from the shared queue and hands it back:
    let entry = zeroth_state::steer::SteerEntry {
        id: 1,
        text: "two".to_string(),
    };
    app.recall_steered(&entry);
    assert_eq!(app.editor.input.text(), "two");
    let rows = app.queue_menu_rows();
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(texts, ["one"]);
}

#[test]
fn cancelling_the_middle_steer_uses_its_stable_id() {
    let mut app = live_turn();
    for text in ["one", "two", "three"] {
        enter(&mut app, text);
    }
    app.open_queue_menu();
    app.on_key(key(KeyCode::Down));
    let action = app.on_key(key(KeyCode::Char('x')));
    assert_eq!(action, Action::CancelSteer { id: 1 });
    // The boundary removes the id from the shared queue, then the app drops
    // the mirror row; the other two keep their order.
    assert!(app.cancel_steer(1));
    let rows = app.queue_menu_rows();
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(texts, ["one", "three"]);
}

#[test]
fn cancelling_the_middle_follow_up_text_keeps_the_rest_of_the_batch() {
    let mut app = App::new();
    app.composer.queued.push_back(batch(&["a", "b", "c"]));
    app.open_queue_menu();
    app.on_key(key(KeyCode::Down));
    assert_eq!(app.on_key(key(KeyCode::Delete)), Action::None);
    let rows = app.queue_menu_rows();
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(texts, ["a", "c"]);
    assert_eq!(app.composer.queued, [batch(&["a", "c"])]);
}

#[test]
fn recalling_the_first_follow_up_entry_edits_it() {
    let mut app = App::new();
    app.composer.queued.push_back(batch(&["a", "b"]));
    app.open_queue_menu();
    assert_eq!(app.on_key(key(KeyCode::Enter)), Action::None);
    assert_eq!(app.editor.input.text(), "a");
    assert_eq!(app.composer.queued, [batch(&["b"])]);
    assert!(
        app.overlays.queue_menu.is_none(),
        "the panel closes so the recalled text can be edited"
    );
}

#[test]
fn recalling_a_shell_entry_restores_the_bang() {
    let mut app = App::new();
    app.composer
        .queued
        .push_back(QueuedTurn::Shell("cargo test".to_string()));
    app.open_queue_menu();
    app.on_key(key(KeyCode::Enter));
    assert!(app.shell_mode, "the bang comes back as shell mode");
    assert_eq!(app.editor.input.text(), "cargo test");
    assert!(app.composer.queued.is_empty());
}

#[test]
fn an_image_batch_is_one_unsplittable_row() {
    let mut app = App::new();
    app.composer.queued.push_back(QueuedTurn::Messages {
        texts: vec!["with a picture".to_string(), "and a note".to_string()],
        images: vec![("[Image #1]".to_string(), PathBuf::from("/tmp/smoke.png"))],
    });
    app.open_queue_menu();
    let rows = app.queue_menu_rows();
    assert_eq!(rows.len(), 1, "the attachment pins the batch together");
    assert_eq!(rows[0].images, 1);
    assert!(matches!(rows[0].target, QueueTarget::Batch { batch: 0 }));
    app.on_key(key(KeyCode::Char('x')));
    assert!(app.composer.queued.is_empty());
}

#[test]
fn ctrl_x_clears_both_pending_sets() {
    let mut app = live_turn();
    enter(&mut app, "steer");
    tab(&mut app, "later");
    app.open_queue_menu();
    let ctrl_x = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL);
    assert_eq!(app.on_key(ctrl_x), Action::ClearSteers);
    assert!(app.steered.is_empty());
    assert!(app.composer.queued.is_empty());
    assert!(app.queue_menu_rows().is_empty());
}

#[test]
fn a_delivered_steer_leaves_the_rows() {
    let mut app = live_turn();
    enter(&mut app, "one");
    enter(&mut app, "two");
    app.open_queue_menu();
    assert!(app.deliver_steered("one"));
    let rows = app.queue_menu_rows();
    let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(texts, ["two"]);
}

#[test]
fn the_selection_clamps_when_rows_disappear() {
    let mut app = live_turn();
    enter(&mut app, "one");
    enter(&mut app, "two");
    app.open_queue_menu();
    app.on_key(key(KeyCode::End));
    app.cancel_steer(1);
    assert_eq!(
        app.highlighted_queue_row().map(|row| row.text),
        Some("one".to_string()),
        "the stale index is read as the last remaining row"
    );
    app.on_key(key(KeyCode::Up));
    assert_eq!(
        app.highlighted_queue_row().map(|row| row.text),
        Some("one".to_string())
    );
}

#[test]
fn escape_closes_without_touching_the_queue() {
    let mut app = live_turn();
    enter(&mut app, "keep me");
    app.open_queue_menu();
    assert_eq!(app.on_key(key(KeyCode::Esc)), Action::None);
    assert!(app.overlays.queue_menu.is_none());
    assert_eq!(app.steered.len(), 1);
}

#[test]
fn the_queue_command_opens_the_panel() {
    let mut app = App::new();
    type_chars(&mut app, "/queue");
    assert!(app.command_menu.is_some());
    assert_eq!(app.on_key(key(KeyCode::Enter)), Action::OpenQueueMenu);
    assert!(app.overlays.queue_menu.is_some());
    assert!(app.editor.input.is_empty(), "the /queue token was consumed");
}

#[test]
fn the_queue_command_is_in_the_palette() {
    assert!(
        super::super::commands::COMMANDS
            .iter()
            .any(|command| command.name == "queue"),
        "/queue must be discoverable in the palette"
    );
}
