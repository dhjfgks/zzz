#!/usr/bin/env bash
# Phase 110 — the `/spinner` picker

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# `/spinner` (docs/ui/spinner.md): the theme picker's shape over the status
# line's spinner styles, and LIVE. A title, a dim subtitle, a five-row window
# with its counter, each row drawing its own spinner, and the highlighted style
# previewed as a whole status line beside the list at 90 columns — both ticking
# with no turn running, because opening the picker re-arms the animation.
#
# Then the switch: Enter saves `{config}/spinner.json`, confirms with a toast,
# and the NEXT turn's status line opens in the new style — caught mid
# pre-stream pause, Phase 20's trick of a 2 s startup delay. A second process on
# the same config home finally launches with it.
S110="${S}_spinner"
cfg="$(mktemp -d)"
app="env ZEROTH_PROJECT_CONFIG=0 ZEROTH_CONFIG_DIR=$cfg ZEROTH_CHECKPOINTS=0 ZEROTH_SKILLS_DIR=$SMOKE_SKILLS ZEROTH_HISTORY_FILE=/dev/null ZEROTH_STARTUP_DELAY_MS=2000 $BIN"

# at OPTS… — the pane (options optional; an empty argument would be read as a
# target).
at() { tmux capture-pane -t "$S110" -p ${1+"$@"}; }
# the row naming style STYLE, wherever it sits behind the indent.
row_of() { grep -E "(^| )$1 " <<<"${2:-$frame}"; }
# how many braille cells a row draws.
braille() { smoke_braille_cells "$1"; }
# the preview line (it is the one that ends in `Working…`).
preview() { grep -F "Working…" <<<"${1:-$frame}"; }
# every string listed is somewhere on the page.
expect_page() { # expect_page PAGE TEXT…
	local content="$1" want
	shift
	for want in "$@"; do
		expect_has "$content" -F "$want" "the picker is missing '$want'"
	done
}
# Types `/spinner` and leaves the PALETTE on screen in `$frame`. Waiting on the
# palette row rather than sleeping: CI's first frame after typing arrives later
# than a laptop's.
ask_palette() {
	type_text "$S110" "/spinner"
	frame="$(wait_pane 10 "$S110" -F "Choose the status spinner style")" ||
		fail "/spinner never reached the palette"
}
# Enter on the palette opens the picker; leaves it on screen in `$frame`.
confirm_palette() {
	keys "$S110" Enter
	frame="$(wait_pane 10 "$S110" -F "Select spinner")" ||
		fail "the palette's Enter did not open the picker"
}
# Types `/spinner`, confirms, and leaves the picker on screen in `$frame`.
open_picker() {
	ask_palette
	confirm_palette
}

launch -e "$S110" 90 30 "$app"
ask_palette
echo "==== Phase 110: the palette filtered to /spinner ===="
printf '%s\n' "$frame"
expect_has "$frame" -F "Choose the status spinner style" "/spinner is missing from the slash-command palette"

confirm_palette
echo "==== Phase 110: the picker open (pulse — the default — highlighted, every row live) ===="
printf '%s\n' "$frame"
expect_page "$frame" "Select spinner" "The status line's animation — saved for this directory" \
	"→ pulse" "blocks" "bars" "line" "dots" "(7/9)" \
	"Pulse" "Working…" "esc to interrupt" "One dot breathing dim to bright, like a running tool" \
	"↑/↓ to navigate · Type to search · Enter to choose · Esc to cancel"
expect_lacks "$frame" -E "(^| )(comet|gravity|wave|sparkle) " "the five-row window shows the styles past it"

# A fresh config home has no spinner.json, so the catalog's default (pulse)
# holds the seat — and the ✓.
row_of pulse "$frame" | grep -qF "✓" ||
	fail "the default style (pulse) does not wear the ✓ on a fresh config home"
# Beside the list, the preview's caption (`Pulse`) sits on the list's first row.
row_of dots "$frame" | grep -qF "Pulse" ||
	fail "the preview is not laid beside the list on 90 columns"

# The status line preview wears the highlighted default: one breathing `●`,
# never the comet's `( … ● … )` walls.
pulse_preview="$(preview "$frame")"
grep -q '(.*●.*)' <<<"$pulse_preview" && fail "the preview wears the comet rather than the default pulse dot"
[ "$(braille "$pulse_preview")" -eq 0 ] || fail "the preview is not a single dot: '$pulse_preview'"

# ↑ to blocks: marker, description and preview all follow the selection.
keys "$S110" Up
sleep 0.4
frame="$(at)"
echo "==== Phase 110: ↑ previews blocks ===="
printf '%s\n' "$frame"
expect_has "$frame" -F "→ blocks" "the marker did not follow the selection"
expect_has "$frame" -F "The mascot's block glyphs, turning in its gradient" "the description did not follow the selection"
preview "$frame" | grep -q 'Working' || fail "the preview lost its status line after ↑"

# Live with no turn running: the preview must have moved between two captures
# 0.3 s apart. 每帧都随帧时钟重绘（色带/字形推进），所以两次相隔 0.3 s 的
# 采样不可能逐字相同。
first="$(preview "$frame")"
sleep 0.3
second="$(preview "$(at)")"
echo "==== Phase 110: the preview line 0.3 s apart ===="
printf '%s\n%s\n' "$first" "$second"
[ "$first" = "$second" ] && fail "the preview did not animate with no turn running"

# Type-to-search reads descriptions too: `circling` narrows to dots (its
# description is "The classic braille dots, circling"). Enter then switches.
type_text "$S110" "circling"
sleep 0.3
frame="$(at)"
expect_has "$frame" -F "→ dots" "'circling' did not narrow the list to the dots style"
expect_lacks "$frame" -E "(^| )(comet|gravity|wave|sparkle|line) " "'circling' left other styles listed"

keys "$S110" Enter
sleep 0.6
frame="$(at)"
echo "==== Phase 110: after Enter — the toast ===="
printf '%s\n' "$frame"
expect_has "$frame" -F "Spinner: dots" "the switch was not confirmed with a toast"
grep -qF '"spinner": "dots"' "$cfg/spinner.json" 2>/dev/null ||
	fail "spinner.json was not written (or holds the wrong style)"

# The next turn opens in the new style: sampled mid pre-stream pause, where the
# line carries a braille glyph before the verb and no comet wall.
submit "$S110" "$USER_MSG"
sleep 0.9
# NOT `status`: that name is lib.sh's own (a phase may set it to fail the run),
# and clobbering it with a captured line makes finish compare text with an
# integer. `strip` says what this is.
strip="$(at | grep -F "esc to interrupt")"
echo "==== Phase 110: the status line mid-pause wears dots ===="
printf '%s\n' "$strip"
expect_has "$strip" -E '⠋|⠙|⠹|⠸|⠼|⠴|⠦|⠧|⠇|⠏' "the status line did not open with a braille glyph"
expect_lacks "$strip" '(.*●.*)' "the status line still opens with the comet"

# 回合结束用状态行形状（`turn_is_idle`）判定，而不是等 SETTLED_REPLY 出现在
# 可见屏——长回复锚在首行，handoff 句可能在窗口下方。
wait_turn_idle 20 "$S110" || fail "the turn after the spinner switch never finished"
submit "$S110" "/quit"
sleep 0.6
tmux kill-session -t "$S110" 2>/dev/null

# A fresh process on the same config home opens seated on dots, wearing the ✓
# the bootstrap seed put there.
launch -e "$S110" 90 30 "$app"
open_picker
echo "==== Phase 110: a fresh launch keeps the saved style ===="
printf '%s\n' "$frame"
expect_has "$frame" -F "→ dots" "the saved style did not seat the highlight on dots after a relaunch"
row_of dots "$frame" | grep -qF "✓" || fail "the saved style does not wear the ✓ after a relaunch"

tmux kill-session -t "$S110" 2>/dev/null
rm -rf "$cfg"
