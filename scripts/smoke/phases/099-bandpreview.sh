#!/usr/bin/env bash
# Phase 99 — a BAND OPENED UNDER A TALL STREAMING PREVIEW keeps the composer

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# docs/ui/table-streaming.md, "The preview slot is budgeted". The strip's
# preview used to be capped against a FIXED chrome allowance (box, status
# line, footer), so a forming table always ate the region's entire slack.
# Open `/`, `?` or `@` mid-table on a small terminal and the band asked for
# rows the terminal did not own: the constraint solver gave them to the strip
# and the textarea vanished until the turn ended — the reported bug. The
# budget now pays every other row the region owes first and the preview
# tail-follows into whatever is left, so box, band and status line coexist.
# This phase drives the reported size, once with each of the three bands.
sid="${S}_bandpreview"
# 全屏契约：表格不再是输入框上方的“预览槽”，而是对话里的流式单元格，因此
# band 只需在**回合仍在进行**时打开即可覆盖“band + 状态条 + composer 共存”。
# 用 ZEROTH_CHUNK_DELAY_MS=120 让表格慢流，等待时间足够打开 band。
for band_key in "/" "?" "@s"; do
	tmux kill-session -t "$sid" 2>/dev/null
	launch -e "$sid" 51 24 "env $CFG_ENV_NOHIST ZEROTH_CHUNK_DELAY_MS=120 $BIN"
	submit "$sid" "response again but now with table"

	# 全屏的主会话没有独立的预览槽：流式回复就在会话窗口里，窗口自动锚在
	# 答复首行。等表格的引导句出现（它在锚点上，一定可见），band 才有“正在
	# 流式的长内容”可叠。
	if ! wait_for 25 "$sid" -F "Here's a table"; then
		fail "the table demo never started streaming"
	fi

	type_text "$sid" "$band_key"
	sleep 0.5
	band_pane="$(pane "$sid")"
	dump "Phase 99: '$band_key' opened mid-table on a 51x24 pane" "$band_pane"

	# The composer survives: its prompt row, plus both rules of the box.
	expect_has "$band_pane" -E '^❯' "'$band_key' mid-table squeezed the composer off the screen"
	# count_rules works in byte mode (the suite's POSIX locale makes `─+`
	# repeat the glyph's last byte); a rule row is one made only of `─`.
	band_rules="$(count_rules "$band_pane")"
	if [ "$band_rules" -ne 2 ]; then
		fail "the box lost a rule under the '$band_key' band ($band_rules of 2)"
	fi
	# Neither the band nor the turn's status line may be traded away.
	expect_has "$band_pane" -F "Working…" "the status line went missing under the '$band_key' band"

	# The first entry of the `?` band, in either wording: under 53 columns
	# it drops `for`/`to` to save two columns (docs/ui/shortcuts.md), and
	# that is exactly what leaves the strip rows to preview the table.
	case "$band_key" in
	"/") band_probe="/clear" ;;
	"?") band_probe="^  / (for )?commands " ;;
	*) band_probe="Dir" ;;
	esac
	expect_has "$band_pane" -E "$band_probe" "the '$band_key' band did not open"

	# The live turn still owns the conversation: the forming table is still
	# there above the band, tail-following into the rows that remain.
	expect_has "$band_pane" -E "(Here's a table|Code Snippet|ID: [0-9])" "the streaming conversation vanished under the band"
done
tmux kill-session -t "$sid" 2>/dev/null
note "a band opened under a tall streaming preview keeps the composer"
