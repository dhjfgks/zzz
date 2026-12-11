#!/usr/bin/env bash
# Phase 28 — /copy copies the last assistant response to the clipboard

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# The fixture this phase needs is the ABSENCE of a native clipboard, so that
# the app's OSC 52 fallback is what carries the text and tmux's paste buffer is
# where it can be read back. On a macOS GUI login a pasteboard exists: the
# native path wins, nothing is written as OSC 52, and forcing the fallback
# would mean clobbering the developer's real clipboard — never. Skip loudly
# instead of failing a mechanism this machine cannot reach; the native half is
# covered by `tests/clipboard_macos.rs` under `--ignored` in CI.
if [ "$(uname -s)" = Darwin ] && command -v launchctl >/dev/null 2>&1 &&
	[ "$(launchctl managername 2>/dev/null)" = Aqua ]; then
	smoke_skip "a GUI login has a native clipboard, so the OSC 52 fallback this phase reads cannot fire (set-clipboard would not see it)"
fi

# Headless (the display variables are unset suite-wide), arboard finds no
# clipboard server, so /copy falls back to OSC 52. The suite's tmux server runs
# with `set-clipboard on`, which stores the sequence in a paste buffer instead
# of merely forwarding it; `show-buffer` then reads it back. Two cases:
#   - nothing has been answered yet → the info toast "No agent response to
#     copy", styled dim like /export's "Nothing to export";
#   - after a finished reply → the toast "Copied last message to clipboard",
#     and the buffer holds the reply's tail.
copy_sess="${S}_copy"
launch "$copy_sess" 80 24
tmux set-option -g set-clipboard on

# --- empty conversation ------------------------------------------------------
submit "$copy_sess" "/copy"
empty_toast="$(wait_pane 3 "$copy_sess" -S -20 -- -F "No agent response to copy")"
empty_styled="$(pane "$copy_sess" -e)"
dump "/copy with nothing to copy" "$empty_toast"

# --- a reply to copy ---------------------------------------------------------
submit "$copy_sess" "hello there"
# 收尾的交接段落必须先提交、画面先静止，最后一段才会进入历史，/copy 才找得到。
# `wait_settled` 只看画面是否稳定；45 ms 一片的流可能在答复中途暂停、短暂不再
# 变化，而最后一段还在流。再等状态行变成回执，last_assistant_text() 才拿得到完整答复。
settled="$(wait_settled 15 "$copy_sess" -F "$SETTLED_REPLY")"
wait_turn_idle 15 "$copy_sess" || fail "the reply never settled before /copy"

# Drop pre-existing buffers so show-buffer can only be showing OUR copy.
until ! tmux delete-buffer 2>/dev/null; do :; done

submit "$copy_sess" "/copy"
copied_toast="$(wait_pane 3 "$copy_sess" -S -20 -- -F "Copied last message to clipboard")"
clipboard="$(tmux show-buffer 2>/dev/null)"
dump "after /copy" "$copied_toast"
dump "tmux clipboard buffer (the OSC 52 fallback landed here)" "$clipboard"

tmux kill-session -t "$copy_sess" 2>/dev/null

expect_has "$empty_toast" -F "No agent response to copy" "/copy with no assistant message did not show 'No agent response to copy'"
# 默认主题 Zeroth 用 dim 色画 info toast（palette().dim = #808897 =
# 128;136;151）；Phase 120 对 /diff 的 info toast 做的也是这项检查。
if ! has "$(grep -F 'No agent response to copy' <<<"$empty_styled")" -F '38;2;128;136;151'; then
	fail "/copy with nothing to copy is not styled as a dim info toast"
fi
expect_has "$copied_toast" -F "Copied last message to clipboard" "/copy did not confirm with 'Copied last message to clipboard'"
expect_has "$clipboard" -F "$SETTLED_REPLY" "/copy's OSC 52 fallback did not put the reply on the clipboard (tmux buffer missing the reply tail)"
