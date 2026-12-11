#!/usr/bin/env bash
# Phase 85 — the VIEW FLOW

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# View flow (docs/ui/view-flow.md). A framed page taller than the screen keeps
# its **tail** on screen — the hint and closing rule remain visible — while the
# rows above it are bottom-anchored away. In the one-screen interface the page
# is painted inside the live region, so this phase pins that shape: the tail is
# present, the visible screen is not a half-cut box, and Esc walks back one
# level at a time to the composer. (Appending the skipped top rows to the
# app-owned tail is the flow mechanism; a framed page owns its keys, so the
# phase leaves paging to the page's own navigation.)
flow_sess="${S}_viewflow"
flow_cfg="$(mktemp -d)"
filler="$(printf 'lorem-ipsum-filler-%03d ' {1..220})"
hook_cmd="echo FLOW_TOP_OF_COMMAND ${filler}FLOW_DEEP_MARKER_85 done"
printf '{ "hooks": { "PreToolUse": [ { "matcher": "Bash", "hooks": [ { "type": "command", "command": "%s" } ] } ] } }' \
	"$hook_cmd" >"$flow_cfg/hooks.json"
flow_app="env ZEROTH_PROJECT_CONFIG=0 ZEROTH_CONFIG_DIR=$flow_cfg ZEROTH_CHECKPOINTS=0 ZEROTH_HISTORY_FILE=/dev/null ZEROTH_STARTUP_DELAY_MS=$SMOKE_STARTUP_MS $BIN"

# The startup review asks about the hook first. Its command is taller than the
# screen and is cut to fit at that first frame, not flowed (docs/state/config-review.md).
launch -n "$flow_sess" 100 24 "$flow_app"
trust_hooks "$flow_sess"

# /hooks → PreToolUse → its matchers → its hooks → the screen-tall detail page.
type_text "$flow_sess" "/hooks"
sleep 0.4
keys "$flow_sess" Enter
sleep 0.5
keys "$flow_sess" Enter
sleep 0.4
keys "$flow_sess" Enter
sleep 0.4
keys "$flow_sess" Enter
sleep 0.8

visible="$(pane "$flow_sess")"
dump "the screen-tall detail page (visible pane)" "$visible"

# The screen holds the page's tail: the hint and the bottom rule.
expect_has "$visible" -F "Esc to go back" "the detail tail (Esc to go back) is not on screen"
if ! printf '%s\n' "$visible" | tail -1 | grep -qF "──"; then
	fail "the bottom rule is not the last screen row"
fi
# The fixture must really overflow: the page top is off screen.
expect_lacks "$visible" -F "Hook details" \
	"the page fits the pane; the fixture must overflow for this phase to test the flow"

# Esc back to the hooks level: the page is a frame on the same screen, so the
# matcher page paints in place (the visible screen is the truth here; paging
# the app tail while a framed page owns the keys would read the page itself).
keys "$flow_sess" Escape
sleep 0.6
back="$(tmux capture-pane -t "$flow_sess" -p)"
dump "back at the hooks level after the flow" "$back"
expect_has "$back" -F "PreToolUse - Matcher: Bash" \
	"Esc from the flowed detail did not return to the hooks level"
expect_lacks "$back" -F "FLOW_DEEP_MARKER_85" "the detail page survived the back navigation"

# Esc out the rest of the way: the composer and footer return, and neither the
# menu nor the page leaves a trace on the screen.
keys "$flow_sess" Escape
sleep 0.2
keys "$flow_sess" Escape
sleep 0.2
keys "$flow_sess" Escape
sleep 0.6
closed="$(tmux capture-pane -t "$flow_sess" -p)"
dump "closed back to the composer" "$closed"
expect_has "$closed" -F "dummy_model_name" "the composer (and its footer) did not come back"
for stale in "Hook details" "FLOW_TOP_OF_COMMAND" "Open a hook to trust it"; do
	expect_lacks "$closed" -F "$stale" "'$stale' survived the close"
done
tmux kill-session -t "$flow_sess" 2>/dev/null || true
rm -rf "$flow_cfg"
