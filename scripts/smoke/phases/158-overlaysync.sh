#!/usr/bin/env bash
# Phase 158 — an overlay paints inside synchronized frames on the one screen

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# The Ctrl+O transcript (and every `/resume`, `/diff` page with it) is a page
# on the alternate screen the app already owns: opening and closing it never
# switches the screen and never clears it. The only alternate-screen switch in
# the recording is the teardown's LeaveAlternateScreen when the app quits.
# Every frame that paints the page is a synchronized `ESC[?2026h … l` block
# (docs/ui/flicker.md).
S158="${S}_overlaysync"
RAW158="$(mktemp)"
launch "$S158" 80 24
tmux pipe-pane -t "$S158" -o "cat > $RAW158"
tmux send-keys -t "$S158" C-o
wait_for 5 "$S158" -F "Transcript"
tmux send-keys -t "$S158" Escape
sleep 0.6
# Quit only after the return's repaint has run, so the teardown's own
# LeaveAlternateScreen is not what the check reads.
tmux send-keys -t "$S158" C-c
sleep 0.4
tmux pipe-pane -t "$S158"
tmux kill-session -t "$S158" 2>/dev/null

sync_switch=$(sed -e $'s/\x1b\[?2026h/\\\n@SYNC@\\\n/g' \
	-e $'s/\x1b\[?2026l/\\\n@ENDS@\\\n/g' \
	-e $'s/\x1b\[?1049h/\\\n@ALTIN@\\\n/g' \
	-e $'s/\x1b\[?1049l/\\\n@ALTOUT@\\\n/g' \
	-e $'s/\x1b\[2J/\\\n@CLR@\\\n/g' "$RAW158" | awk '
	/@SYNC@/ { depth = 1; frames++; next }
	/@ENDS@/ { depth = 0; next }
	/@ALTIN@/ { altin++; next }
	/@ALTOUT@/ { altout++; next }
	/@CLR@/ { clr++; if (depth == 0) clrout++; next }
	END { printf "frames=%d altin=%d altout=%d clr=%d clrout=%d", frames + 0, altin + 0, altout + 0, clr + 0, clrout + 0 }')
rm -f "$RAW158"
echo "==== Phase 158: overlay frames on the one alternate screen — $sync_switch ===="

case "$sync_switch" in
*altin=0* | *altout=1*) ;;
*)
	fail "opening or closing the overlay switched the alternate screen ($sync_switch) — it is a page on the screen the app already owns"
	;;
esac
case "$sync_switch" in
*clr=0* | *clrout=0*) ;;
*)
	fail "an overlay frame cleared the screen instead of repainting it ($sync_switch)"
	;;
esac
case "$sync_switch" in
*frames=0* | *frames=1*)
	fail "the overlay was not painted in synchronized frames ($sync_switch)"
	;;
esac
