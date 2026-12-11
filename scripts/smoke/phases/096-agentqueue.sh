#!/usr/bin/env bash
# Phase 96 — 子 agent 会话的轮中排队与主会话一致

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# agent 会话视图拥有与主会话相同的中途排队机制（docs/input/queue.md）——
# 一套机制，两个层级。在演示子 agent 工作时打开它的会话并输入一条消息：
# 它会像主会话一样以 "  ❯ also add Elixir" 缩进排在输入框上方等待，随后
# agent 自己的循环在下一个 ROUND 边界（它的并行 write 批次）读走它，在
# **该 agent 的**转录里以第 0 列提交，此时 agent 仍在运行。这条消息绝不能
# 碰到主会话。此前视图在输入瞬间就记录消息——谎称 agent 已读到其实没读的
# 东西——而且完全不显示待处理状态。
SESSION="${S}_agentqueue"
tmux new-session -d -s "$SESSION" -x 100 -y 34 "$APP"
sleep 0.7
tmux send-keys -t "$SESSION" -l "launch a subagent that streams a table"
sleep 0.3
tmux send-keys -t "$SESSION" Enter
wait_for 20 "$SESSION" -F "Stream a comparison table" # 后台启动把它的标签放到会话条
# ↓ 聚焦会话条并停在 `● main`，再按 → 移到该 agent，Enter 打开它的会话
# 视图（演示的预滚时间为这一步留好了时间）。
tmux send-keys -t "$SESSION" Down
sleep 0.15
tmux send-keys -t "$SESSION" Right
sleep 0.15
tmux send-keys -t "$SESSION" Enter
# 先认它自己的启动提示，再发送消息；只认任务名会误中主会话的启动单元格。
wait_for 5 "$SESSION" -E '^❯ Compare four languages' ||
	fail "the agent's session view did not open on its own task"
submit "$SESSION" "also add Elixir"

# 等消息以缩进行等待在输入框上方，而不是被提交。
PENDING_FRAME=""
for _ in $(seq 1 40); do
	frame="$(pane "$SESSION")"
	if printf '%s' "$frame" | grep -qF "  ❯ also add Elixir"; then
		PENDING_FRAME="$frame"
		break
	fi
	sleep 0.1
done
if [ -z "$PENDING_FRAME" ]; then
	fail "a message typed into a running agent's session never showed pending ('  ❯ also add Elixir' inset above the box)"
	echo "---- the last frame seen ----" >&2
	tmux capture-pane -t "$SESSION" -p >&2
else
	echo "==== Phase 96: the agent's own queued row ===="
	printf '%s\n' "$PENDING_FRAME" | grep -F "❯ also add Elixir"
fi

# 轮次边界读走消息时仍在运行：状态与排队区只在可见屏上，不能用 -S 翻历史。
# 启动提示可能已经滚出当前屏，先用会话条的实心标签确认归属；落定后再查完整历史。
DELIVERED_FRAME=""
for _ in $(seq 1 300); do
	frame="$(pane "$SESSION")"
	if has "$frame" -E '^❯ also add Elixir$' &&
		has "$frame" -F "esc to interrupt"; then
		DELIVERED_FRAME="$frame"
		break
	fi
	sleep 0.1
done
if [ -z "$DELIVERED_FRAME" ]; then
	fail "the agent never took the queued message into its running turn ('❯ also add Elixir' at column 0 while its status line was still up)"
	dump "the last frame seen" "$(pane "$SESSION")"
else
	dump "taken into the agent's own running turn" "$DELIVERED_FRAME"
	expect_has "$DELIVERED_FRAME" -E '^◯ main  ● Stream a comparison table$' \
		"the delivered message is not in the viewed agent's session"
fi
wait_turn_idle 30 "$SESSION" || fail "the agent's running turn never settled"
# 回到尾部再读整段历史：窗口顶部的 pin 摘要行会在拼接结果里复制一份
# 已投递气泡（`❯ also add Elixir`），跟随状态下没有这一行。
keys "$SESSION" PageUp
sleep 0.2
keys "$SESSION" C-End
sleep 0.3
AGENT_HISTORY="$(pane "$SESSION" -S)"
dump "the agent's whole history" "$AGENT_HISTORY"
expect_has "$AGENT_HISTORY" -F "Compare four languages" \
	"the delivered message is not on the agent's own transcript"
expect_eq "$(grep -cE '^❯ also add Elixir$' <<<"$DELIVERED_FRAME")" "1" \
	"the queued message should become exactly one agent user bubble"
write_at="$(grep -nF 'Wrote 3 lines to notes/sources.md' <<<"$AGENT_HISTORY" | head -1 | cut -d: -f1)"
delivered_at="$(grep -nE '^❯ also add Elixir$' <<<"$AGENT_HISTORY" | head -1 | cut -d: -f1)"
[ -n "$write_at" ] && [ -n "$delivered_at" ] && [ "$write_at" -lt "$delivered_at" ] ||
	fail "the queued message was not delivered after the agent's write batch"

# 用会话条明确切回 main，避免 Esc 只把焦点从条交回 composer、视图仍未切换。
keys "$SESSION" Down
keys "$SESSION" Left
keys "$SESSION" Enter
# 主会话的条以 `● main` 开头；agent 视图里 main 会降为 `◯ main`。
wait_for 5 "$SESSION" -E '^● main' ||
	fail "the session bar did not return to the main conversation"
wait_turn_idle 30 "$SESSION" || fail "the main conversation never settled after the agent returned"
MAIN_AFTER="$(pane "$SESSION" -S)"
expect_has "$MAIN_AFTER" -E '^❯ launch a subagent that streams a table$' \
	"the main conversation lost its launch message on return"
expect_lacks "$MAIN_AFTER" -F "also add Elixir" \
	"the agent's message leaked into the MAIN conversation on return"
tmux kill-session -t "$SESSION" 2>/dev/null
echo "==== Phase 96: the subagent session's mid-turn queue matches the main one ===="
