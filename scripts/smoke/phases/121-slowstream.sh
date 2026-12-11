#!/usr/bin/env bash
# Phase 121 — a SLOW token-by-token markdown stream never flickers, duplicates or rewrites a row
# smoke: tags=serial

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# A model that emits a few tokens a second stresses the full-screen composer in
# a way a fast one never does: every transient markdown state — half-open `**`,
# a lone fence backtick, an empty heading, a table header before its delimiter,
# a wrapped code line — stays on screen for hundreds of milliseconds. The
# dummy's markdown tour streams all block kinds token by token
# (`stream::tokens`) at ZEROTH_CHUNK_DELAY_MS, and this phase watches the turn
# two ways:
#   1. no content row may appear twice on the visible screen — the frame
#      composes history + the live reply once per tick, so a row drawn in both
#      places would duplicate it until the next token. A duplicate counts only
#      after two consecutive samples (a mid-frame capture can read a
#      synchronized update half-parsed);
#   2. the raw byte log (`tmux pipe-pane`): every live-region clear must sit
#      inside a synchronized-update frame (Phase 15's rule, over a turn far
#      longer than Phase 15's).
# Afterwards the settled transcript must contain each phrase once, in document
# order, with the box flush at the bottom. A second 40x12 session runs faster:
# there the Rust signature wraps to three rows and the table degrades to
# records.
slow_sess="${S}_slowstream"
narrow_sess="${S}_slownarrow"
raw_stream="$SMOKE_TMP/slow.raw"
slow_prompt="stream some markdown to me"
# One distinctive phrase per content line, in document order. Each must land
# exactly once; a wrapped line carries its phrase on its first row only.
TOUR_LINES=(
	"A markdown tour, streamed slowly"
	"I'm the built-in demo backend, and this reply"
	"## Inline styles"
	"Prose with"
	"## Lists"
	"A bullet long enough to wrap"
	"A bullet carrying"
	"A nested bullet under that one"
	"And one level deeper still"
	"An ordered item"
	"A second one, with"
	"A two-digit ordinal"
	"A finished task"
	"An open task"
	"A blockquote spanning"
	"two source lines, both dimmed"
	"## Code"
	"def fibonacci"
	"The n-th Fibonacci number"
	"a, b = 0, 1"
	"for _ in range"
	"a, b = b, a + b"
	"return a  # the blank line above"
	"fn very_long_function_name"
	"format!("
	"## A table"
	"Element"
	"Heading"
	"Fence"
	"Table"
	"### The end"
	"Every block kind, at a pace"
	"Two commands away"
)

tour_file="$SMOKE_TMP/tour-lines"
printf '%s\n' "${TOUR_LINES[@]}" >"$tour_file"
# Report every phrase seen more than once as `|phrase(count)` in one awk pass.
repeated_phrases() { # CAPTURE → duplicates, or empty
	printf '%s\n' "$1" | awk -v list="$tour_file" '
		BEGIN { while ((getline phrase < list) > 0) phrases[++total] = phrase }
		{ for (i = 1; i <= total; i++) if (index($0, phrases[i])) seen[i]++ }
		END { for (i = 1; i <= total; i++) if (seen[i] > 1) printf "|%s(%d)", phrases[i], seen[i] }'
}

launch "$slow_sess" 80 24 "env $CFG_ENV_NOHIST ZEROTH_STARTUP_DELAY_MS=$SMOKE_STARTUP_MS ZEROTH_CHUNK_DELAY_MS=${SMOKE_SLOW_CHUNK_MS:-90} $BIN"
launch "$narrow_sess" 40 12 "env $CFG_ENV_NOHIST ZEROTH_STARTUP_DELAY_MS=$SMOKE_STARTUP_MS ZEROTH_CHUNK_DELAY_MS=${SMOKE_NARROW_CHUNK_MS:-45} $BIN"
tmux pipe-pane -t "$slow_sess" -o "cat > $raw_stream"
submit "$slow_sess" "$slow_prompt"
submit "$narrow_sess" "$slow_prompt"
wait_for 5 "$slow_sess" -F "esc to interrupt" || fail "the slow turn never began"

# ---- observe the wide session ---------------------------------------------
# Sample the **visible screen**: the app owns the whole frame, so a content
# row can only duplicate inside the frame itself, and paging with `-S` during
# a 90 ms stream would chase a moving window.
samples=0
dupe_samples=0
sticky_dupes=""
last_dupes=""
last_footer() { printf '%s\n' "$1" | grep -nF 'dummy_model_name' | tail -1 | cut -d: -f1; }
while :; do
	screen="$(tmux capture-pane -t "$slow_sess" -p)"
	samples=$((samples + 1))

	# 1. No content row twice on the visible screen.
	dupes="$(repeated_phrases "$screen")"
	# Keep a periodic mid-stream frame for diagnosis (roughly every 4s).
	if [ $((samples % 60)) -eq 1 ]; then
		dump "mid-stream frame (sample $samples)" "$screen"
	fi
	if [ -n "$dupes" ]; then
		if [ "$dupes" = "$last_dupes" ]; then
			sticky_dupes="$dupes"
			note "a duplicated row persisted across two samples: $dupes"
			printf '%s\n' "$screen"
		else
			dupe_samples=$((dupe_samples + 1))
		fi
	fi
	last_dupes="$dupes"

	# The turn is over when the status clause leaves the frame; the summary may
	# sit below an auto-anchored reply, so it is not the stop signal
	# (`turn_is_idle`, docs/ui/full-screen.md).
	if turn_is_idle "$slow_sess"; then
		break
	fi
	if [ "$samples" -gt 2400 ]; then
		fail "the slow turn exceeded the sampling budget"
		break
	fi
	sleep 0.05
done
tmux pipe-pane -t "$slow_sess"
final_all="$(pane "$slow_sess" -S)"
tmux send-keys -t "$slow_sess" C-End
sleep 0.3
final_screen="$(tmux capture-pane -t "$slow_sess" -p)"
dump "settled wide session (visible screen)" "$final_screen"
note "samples=$samples transient duplicate samples=$dupe_samples sticky duplicates='${sticky_dupes}'"

# ---- 3. the raw byte stream ------------------------------------------------
sync_stats=$(sed -e $'s/\x1b\[?2026h/\\\n@SYNC@\\\n/g' \
	-e $'s/\x1b\[?2026l/\\\n@ENDSYNC@\\\n/g' \
	-e $'s/\x1b\[0\{0,1\}J/\\\n@ERASE@\\\n/g' "$raw_stream" | awk '
	/@SYNC@/ { depth = 1; opened = 1; frames++; next }
	/@ENDSYNC@/ { depth = 0; next }
	/@ERASE@/ { clears++; if (opened && depth == 0) stray++ }
	END { printf "frames=%d clears=%d outside=%d", frames + 0, clears + 0, stray + 0 }')
raw_bytes=$(wc -c <"$raw_stream")
note "raw stream: $raw_bytes bytes; $sync_stats"

# ---- wide-session assertions ----------------------------------------------
if [ -n "$sticky_dupes" ]; then
	fail "a content row stayed duplicated for two consecutive samples: $sticky_dupes"
fi
case "$sync_stats" in
frames=0*) fail "the byte log contains no synchronized frames at all (recording broken?)" ;;
esac
case "$sync_stats" in
*outside=0) ;;
*) fail "a live-region clear happened outside a synchronized-update frame ($sync_stats)" ;;
esac
case "$sync_stats" in
*clears=0\ *) ;;
*) fail "a frame blanked the screen before repainting ($sync_stats): a terminal without mode 2026 could show it boxless" ;;
esac
expect_has "$final_screen" -E "^$SUMMARY_RE" "the slow turn never settled"

# Every phrase once, in document order.
previous_row=0
for phrase in "${TOUR_LINES[@]}"; do
	hits=$(printf '%s\n' "$final_all" | grep -cF -- "$phrase")
	if [ "$hits" -ne 1 ]; then
		fail "'$phrase' occurs $hits time(s) in the settled transcript (want exactly one)"
		continue
	fi
	row=$(printf '%s\n' "$final_all" | grep -nF -- "$phrase" | head -1 | cut -d: -f1)
	if [ "$row" -le "$previous_row" ]; then
		fail "'$phrase' is out of document order (row $row after row $previous_row)"
	fi
	previous_row=$row
done

# The box is flush at the bottom: the footer occupies the pane's last row.
footer_row=$(last_footer "$final_screen")
if [ "${footer_row:-0}" -lt 24 ]; then
	fail "after the slow turn the footer is on row ${footer_row:-none} of the 24-row pane (the box rose off the bottom)"
fi
expect_eq "$(count_bare_prompts "$final_screen")" 1 "expected exactly one composer prompt after the slow turn"
expect_eq "$(count_rules "$final_screen")" 2 "expected exactly one input box (two rules) after the slow turn"

# All grid rows share one width (emoji cells are two columns).
grid_widths="$(printf '%s\n' "$final_all" | grep -E '^[[:space:]]*(│([^│]*│){3,}|[┌├└]─{5,}.*[┐┤┘])' | sed 's/^[[:space:]]*//' | awk '{
	row = $0
	gsub(/│|┌|┐|└|┘|├|┤|┬|┴|┼|─/, "#", row)
	gsub(/✅/, "##", row); gsub(/❌/, "##", row)
	print length(row)
}' | sort -u | tr '\n' ' ')"
if [ "$(printf '%s' "$grid_widths" | wc -w)" -ne 1 ]; then
	fail "the streamed table's grid rows differ in width (${grid_widths})"
fi

# ---- the narrow session ----------------------------------------------------
# Wait on the turn-end signal, then follow the tail before reading the screen.
if ! wait_turn_idle 240 "$narrow_sess"; then
	fail "the narrow turn never settled"
fi
narrow_all="$(pane "$narrow_sess" -S)"
tmux send-keys -t "$narrow_sess" C-End
sleep 0.3
narrow_screen="$(tmux capture-pane -t "$narrow_sess" -p)"
dump "settled narrow session (visible screen)" "$narrow_screen"
expect_has "$narrow_screen" -E "^$SUMMARY_RE" "the narrow turn never settled"
for phrase in "A markdown tour" "def fibonacci" "fn very_long_function_name" "Two commands away"; do
	hits=$(printf '%s\n' "$narrow_all" | grep -cF -- "$phrase")
	if [ "$hits" -ne 1 ]; then
		fail "narrow: '$phrase' occurs $hits time(s) in the settled transcript (want exactly one)"
	fi
done
narrow_footer=$(last_footer "$narrow_screen")
if [ "${narrow_footer:-0}" -lt 12 ]; then
	fail "narrow: the footer is on row ${narrow_footer:-none} of the 12-row pane after the turn"
fi
expect_eq "$(count_bare_prompts "$narrow_screen")" 1 "narrow: expected exactly one composer prompt after the turn"
tmux kill-session -t "$slow_sess" 2>/dev/null
tmux kill-session -t "$narrow_sess" 2>/dev/null
