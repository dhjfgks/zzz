#!/usr/bin/env bash
# Phase 57 — the running bullet's BLINK

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# docs/ui/tool-pulse.md describes the running tool bullet: it is painted in the
# permission prompt's grey (no longer blue), and in the live region it blinks —
# visible for about half a second, then replaced by blanks of its own width
# while the header text holds its column, like Claude Code's running dot.
# Colour alone is not the point; motion is, and no unit test observes motion.
# So this phase samples the painted pane across frames while a batch runs and
# requires that:
#   * the running call's header was seen both with its bullet and without it;
#   * no frame hid more than one bullet — queued `⎿ Waiting…` siblings keep
#     their `●`, only the running call blinks;
#   * a visible bullet uses the single resting grey, never the darker shade of
#     the retired breathing animation;
#   * the cell still turns green when the call resolves.
SESS57="${S}_pulse"
launch "$SESS57" 100 34

# The dummy backend's `parallel` turn starts three long Bash(ping …) calls, so
# the pane shows a running call and waiting siblings together.
submit "$SESS57" "parallel"

batch="$(wait_pane 12.5 "$SESS57" -F "Waiting…")"
dump "a batch mid-flight" "$batch"

# For each frame, count headers that carry their `●` (`├─ ● Bash(ping …)`) and
# headers standing on two blanks instead (`├─   Bash(ping …)` — the hidden half
# of the blink, text still in place). The card's rail prefix (`├─`/`╰─`) sits
# ahead of the bullet in the full-screen conversation, so the sample is
# anchored on the rail, not the row start. A second capture with -e keeps the
# SGR codes, so each shown bullet's colour can be read from the
# `ESC[1m ESC[38;2;R;G;Bm ●` sequence.
samples=""
palette=""
hidden_frames=0
whole_frames=0
double_frames=0
for _ in $(seq 1 30); do
	frame="$(tmux capture-pane -t "$SESS57" -p 2>/dev/null)"
	# 批次一旦落定，头部变成 `✓ Bash(…)`、项目符号消失；那不再是“隐藏半周期”，
	# 继续采样会把结算后的帧误算成多枚 bullet 同时隐藏。
	printf '%s\n' "$frame" | grep -qE "$SUMMARY_RE|✓ Bash\(ping" && break
	# 全屏的 live 批次单元格可能是 rail 卡片（`├─ ● Bash(…)`），也可能只是
	# 缩进的 live 单元格（`    ● Bash(…)`）；两种形态都以 `● Bash(ping ` 开头。
	# 隐藏半周期把 bullet 换成等宽空格，同一行变成 `…   Bash(ping `，没有 `●`。
	read -r with_bullet without_bullet <<<"$(printf '%s\n' "$frame" | awk '
		/Bash\(ping / { if ($0 ~ /● Bash\(ping /) shown++; else hidden++ }
		END { print shown + 0, hidden + 0 }')"
	samples+="$with_bullet,$without_bullet
"
	[ "$without_bullet" -ge 1 ] && hidden_frames=$((hidden_frames + 1))
	[ "$without_bullet" -eq 0 ] && [ "$with_bullet" -ge 1 ] && whole_frames=$((whole_frames + 1))
	[ "$without_bullet" -gt 1 ] && double_frames=$((double_frames + 1))

	# 只读**运行中工具 bullet** 的颜色：状态行的 pulse 圆点也会呼吸，同一帧里
	# 它的混合灰不是“第二灰”。
	# `-e` 的捕获把样式转义插在字形之间，`● Bash(ping` 不再是一个连续子串；
	# 用参数里的 `google.com` 定位单元格所在行，取该行第一个前景色——bullet
	# 在文本之前绘制，它的颜色就是第一个 `38;2;…`。
	frame_colours="$(tmux capture-pane -t "$SESS57" -p -e 2>/dev/null |
		grep 'google.com' |
		awk '{ if (match($0, /38;2;[0-9]+;[0-9]+;[0-9]+/)) { s = substr($0, RSTART + 5, RLENGTH - 5); print s } }' |
		paste -sd, -)"
	palette+="$frame_colours
"
	sleep 0.07
done

echo "==== Phase 57: sampled Bash(ping …) headers per frame (shown,hidden) ===="
printf '%s' "$samples"
echo "==== Phase 57: sampled bullet colours (one frame per line) ===="
printf '%s' "$palette"

# The sole grey a bullet may wear is the default theme's tool_running_color()
# (== tool_waiting_color()) = palette().dim. 默认主题 Focus 的 dim 是
# #808897 = 128;136;151（crates/zeroth-ui/src/ui/palette.rs 的 ZEROTH 表）。
# 更暗的“第二灰”（如 pulse_dim #3A404A = 58;64;74）就是被退役的呼吸动画的
# 残影，正是这个相位要抓的缺陷。
second_grey="$(printf '%s' "$palette" | tr ',' '\n' | awk -F';' '
	NF == 3 && $1 + 0 <= 120 && $2 + 0 <= 128 && $3 + 0 <= 143 && $0 != "128;136;151" { print; exit }')"

echo "==== Phase 57: frames with the running bullet hidden: $hidden_frames · every header shown: $whole_frames · more than one hidden: $double_frames ===="

# Now let the turn resolve so the green can be checked on the committed frame.
# The finished frame is read with -e (colours intact).
finished=""
for _ in $(seq 1 400); do
	coloured="$(tmux capture-pane -t "$SESS57" -p -e 2>/dev/null)"
	if printf '%s' "$coloured" | grep -qE "$SUMMARY_RE"; then
		finished="$coloured"
		break
	fi
	sleep 0.1
done
tmux kill-session -t "$SESS57" 2>/dev/null

echo "==== Phase 57: running bullet blinks, waiting stays put, resolved lands green ===="

if [ -z "$batch" ]; then
	fail "the parallel batch never showed a running + waiting pair"
fi
# #61AFEF (97;175;239) is the blue that must be gone for good.
expect_lacks "$palette" "97;175;239" "a bullet is still painted the old blue"
if [ "$hidden_frames" -lt 1 ]; then
	fail "the running bullet never hid (the blink is not animating)"
fi
if [ "$whole_frames" -lt 1 ]; then
	fail "no frame showed every header's bullet (the running bullet never came back)"
fi
if [ "$double_frames" -ne 0 ]; then
	fail "a frame hid more than one bullet (a ⎿ Waiting… sibling blinked; only the running call may)"
fi
# Blinking hides the bullet; it must not fade it. Any shade darker than the
# resting grey (the retired animation's dark end, pulse_dim #585B70 =
# 88;91;112, or anything like it) is the defect this phase hunts.
if [ -n "$second_grey" ]; then
	fail "a bullet wore a second grey ($second_grey): the blink must hide the bullet, never dim it"
fi
expect_has "$palette" "128;136;151" "no bullet wore the resting grey"
if [ -z "$finished" ]; then
	fail "the batch never finished"
fi
# The resolved cell must land on the default theme's tool_ok_color(),
# palette().success = Focus #7FBF8F = 127;191;143.
expect_has "$finished" "127;191;143" "a resolved cell lost its green bullet"
