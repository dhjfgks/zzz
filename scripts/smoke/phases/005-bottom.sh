#!/usr/bin/env bash
# Phase 5 — after a reply finishes, the input box stays flush at the BOTTOM

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# The composer must remain pinned to the last row once a reply completes. While
# a reply streams, the strip above the box (the preview and its gap) can push
# that box down to the edge of a small terminal; when the strip disappears the
# box has to stay where it was instead of floating up and leaving empty rows
# underneath. A 40x12 pane makes a single exchange taller than the screen,
# which is the only way to observe the regression.
SESS5="${S}_bottom"
launch "$SESS5" 40 12
submit "$SESS5" "hello there"

# 全屏契约：回合结束时状态行消失即“结束”，摘要行落在会话历史里（可能在可见
# 窗口上方），所以先等回合真正开始、再等它空闲，然后 C-End 回尾读可见屏的
# 底部布局。不要用 wait_settled 等 SETTLED_REPLY 出现在可见屏——长回复锚在
# 首行，收尾的 handoff 句会在窗口下方。
wait_for 15 "$SESS5" -E "^● [A-Z][a-z]+… \\(|^$SUMMARY_RE" || fail "the turn never started on the short terminal"
wait_turn_idle 25 "$SESS5" || fail "the reply never finished on the short terminal (Phase 5 could not settle)"
keys "$SESS5" C-End
sleep 0.3
pane5="$(pane "$SESS5")"
hist5="$(pane "$SESS5" -S)"
echo "==== captured pane (box settled at the bottom after the reply) ===="
printf '%s\n' "$pane5"

# Number of empty rows at the foot of the pane: walk upwards from the last row
# and stop at the first one that still holds a visible character. Only ASCII
# blanks and tabs count as empty; the box's multibyte rule is content.
blanks5="$(printf '%s\n' "$pane5" | awk '
	{ row[NR] = $0 }
	END {
		n = 0
		for (i = NR; i >= 1; i--) {
			line = row[i]
			gsub(/[ \t]/, "", line)
			if (line != "") break
			n++
		}
		print n
	}')"
tmux kill-session -t "$SESS5" 2>/dev/null

if ! has "$hist5" -F "$SETTLED_REPLY"; then
	fail "the reply never finished on the short terminal (Phase 5 could not settle)"
else
	# A finished turn swaps the live status line for its committed summary,
	# so the past-tense receipt has to be present in the history window.
	expect_has "$hist5" -E "^$SUMMARY_RE" "the committed turn summary ('Worked for Ns') was not shown after the reply finished"
	if [ "${blanks5:-99}" -ne 0 ]; then
		fail "$blanks5 blank row(s) left below the input box after the reply settled — the box should stay flush at the bottom"
	fi
fi
