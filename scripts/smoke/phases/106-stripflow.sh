#!/usr/bin/env bash
# Phase 106 — the live cells at the end of the conversation on a short terminal

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# 全屏契约：应用拥有整块屏幕，没有终端 scrollback 可“冻结”溢出的流式条。
# 短终端上运行中的工具单元格就是会话流结尾的 live 单元格：帧给 composer
# 留下它的行，其余按头部裁到会话窗口里。旧 phase 的“头部流进 scrollback、
# 恰好一份、回合结束后清除”是 inline 机制，已随 scrollback 删除。
#
# 现在要钉住的是：12 行终端里，批次宣告后状态行与 composer 都在；回合结束
# 后每个调用恰好提交一次，且没有 live 的 `⎿ Waiting…`/`⎿ Running…` 行残留。
STRIP_SESSION="${S}_stripflow"
# 12 rows leaves room for the composer, the footer and the status line, but
# not for a three-cell batch.
launch "$STRIP_SESSION" 80 12
submit "$STRIP_SESSION" "run three pings in parallel"

# Wait for the batch to be announced and the status line to be up, then freeze
# that frame.
strip_head=""
strip_caught() {
	strip_head="$(pane "$STRIP_SESSION")"
	has "$strip_head" -F "esc to interrupt" && has "$strip_head" -F "Waiting…" || return 1
}
poll 20 strip_caught
echo "==== Phase 106: the squeezed frame mid-batch (visible pane) ===="
printf '%s\n' "$strip_head"

# The composer keeps its own row, and the running turn keeps its status line;
# the queued sibling at least stays in the live tail.
expect_has "$strip_head" -E '^❯' "the 12-row frame lost the composer mid-batch"
for marker in "Bash(ping -c 20 x.invalid)" "esc to interrupt"; do
	expect_has "$strip_head" -F "$marker" "'$marker' is not on the squeezed screen"
done

# Turn's end: the live rows go, and the three cells commit once each.
done_pane="$(wait_pane 30 "$STRIP_SESSION" -S -- -E "$SUMMARY_RE")"
echo "==== Phase 106: the turn resolved, the live cells committed ===="
printf '%s\n' "$done_pane" | tail -16
expect_lacks "$done_pane" -F "esc to interrupt" "the live status line survived the turn"

# Whole-row checks for the live cell rows: this demo's closing narration quotes
# `⎿ Waiting…` mid-sentence, so a substring match would trip over the prose.
for stale in "Waiting…" "Running…"; do
	expect_lacks "$done_pane" -E "^[[:space:]]*⎿[[:space:]]+${stale}( \\([^)]*\\))?[[:space:]]*\$" "a live '⎿ $stale' row survived the turn"
done
for cell in "Bash(ping -c 20 google.com)" "Bash(ping -c 20 facebook.com)" "Bash(ping -c 20 x.invalid)"; do
	committed="$(printf '%s\n' "$done_pane" | grep -cF "$cell" || true)"
	if [ "$committed" != "1" ]; then
		fail "'$cell' committed $committed times, expected exactly 1"
	fi
done
expect_has "$done_pane" -F "run three pings in parallel" "the conversation did not survive the turn"

tmux kill-session -t "$STRIP_SESSION" 2>/dev/null
