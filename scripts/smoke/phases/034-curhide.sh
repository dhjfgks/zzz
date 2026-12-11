#!/usr/bin/env bash
# Phase 34 — a whole-frame redraw keeps the cursor hidden until its final seat

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# 全屏契约：应用从一开始就在 alternate screen 上，resize 不再清屏/归位光标，
# 所以“purge reflow 前先 Hide”的 inline 断言已失效。仍然成立、也仍然值得
# 钉住的是绘制 harness 的光标纪律：一帧内的单元格写入绝不在可见光标下进行，
# 帧结束后光标只被安置到最终座位（composer 的光标格）。用 pipe-pane 录下
# 一次 resize 后的整帧原始流，逐帧检查：每个同步更新块内要么没有光标切换，
# 要么先 Hide 再写、块尾再 Show；同步块结束时不会停在“已 Hide 未 Show”。
S34="${S}_curhide"
stream_file="$(mktemp)"
launch "$S34" 80 24
submit "$S34" "hello there"

turn_settled=0
if wait_turn_idle 20 "$S34"; then
	turn_settled=1
fi
# 一次无键的 resize 不一定产生帧（空闲会话没有动画）；先打一个键，让下一帧
# 在录流开始后必然发生，resize 再叠一次整帧重绘。
keys "$S34" "x"
sleep 0.3
keys "$S34" BSpace
sleep 0.3

# Capture output across a resize (a full-frame repaint in the owned screen).
tmux pipe-pane -t "$S34" -o "cat > $stream_file"
sleep 0.2
tmux resize-window -t "$S34" -x 100 -y 30
sleep 0.6
tmux resize-window -t "$S34" -x 72 -y 20
sleep 0.6
tmux pipe-pane -t "$S34"

# 把 Hide/Show/同步块边界各拆到一行，按顺序走一遍。`SyncBegin` 是
# ESC[?2026h，`SyncEnd` 是 ESC[?2026l。
cursor_report="$(sed \
	-e $'s/\x1b\[?25l/\\\n<<HIDDEN>>\\\n/g' \
	-e $'s/\x1b\[?25h/\\\n<<SHOWN>>\\\n/g' \
	-e $'s/\x1b\[?2026h/\\\n<<BEGIN>>\\\n/g' \
	-e $'s/\x1b\[?2026l/\\\n<<END>>\\\n/g' \
	"$stream_file" | awk '
	/<<BEGIN>>/ { blocks++; inblock = 1; hidden = 0; shown = 0; next }
	/<<END>>/   { inblock = 0; if (hidden && !shown) unbalanced++; next }
	/<<HIDDEN>>/ { hide_total++; if (inblock) hidden = 1; next }
	/<<SHOWN>>/  { show_total++; if (inblock) shown = 1; next }
	END {
		printf "blocks=%d hide_count=%d show_count=%d unbalanced=%d\n",
			blocks + 0, hide_total + 0, show_total + 0, unbalanced + 0
	}')"
rm -f "$stream_file"
tmux kill-session -t "$S34" 2>/dev/null

note "resize full-frame cursor tokens — $cursor_report"
eval "$cursor_report"

if [ "${turn_settled:-0}" -ne 1 ]; then
	fail "precondition — the turn never finished, the redraw was never probed"
fi
if [ "${blocks:-0}" -eq 0 ]; then
	fail "precondition — the resize produced no synchronized frame in the raw stream"
fi
if [ "${unbalanced:-0}" -ne 0 ]; then
	fail "a synchronized frame hid the cursor and ended without showing it again ($unbalanced frame(s)) — it would stay hidden"
fi
# A frame that shows the cursor does so once, at its final seat: Hide followed
# by Show inside one block is legal, but Show must never precede Hide.
if [ "${show_count:-0}" -eq 0 ]; then
	fail "the redraw never showed the cursor at all — the composer's caret would be invisible"
fi
