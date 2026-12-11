#!/usr/bin/env bash
# 第 10 阶段 — ↑ 把上一条消息召回输入框；越过最新一条再按 ↓ 清空；↑ + Enter 重新提交

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# 契约见 docs/input/input-history.md。全屏下已提交的用户行在会话历史窗口里
# （`-S`），召回后的草稿只在可见屏的 composer（`-S` 不含 composer）。所以
# 两边分开数：↑ 之后可见屏应多一行草稿，历史里仍有已提交的那一条；↓ 越过
# 最新一条后可见屏草稿消失。
S="${S}_recall"
SAID="history one"

launch "$S" 80 24
submit "$S" "$SAID"
wait_summaries 20.1 "$S" 1 >/dev/null # 最多 ~20s：等第一回合结束

tmux send-keys -t "$S" Up
sleep 0.4
after_up="$(pane "$S")"
echo "==== ↑ 之后的屏幕（上一条被召回输入框） ===="
printf '%s\n' "$after_up"
seen_up=$(printf '%s\n' "$after_up" | grep -cF "❯ $SAID")
hist_up=$(pane "$S" -S | grep -cF "❯ $SAID")

tmux send-keys -t "$S" Down
sleep 0.4
seen_down=$(pane "$S" | grep -cF "❯ $SAID")

# 再召回一次，然后回车——这次真的发出去。等回合空闲（状态行形状消失）再读
# 历史窗口，摘要可能落在可见屏下方。
tmux send-keys -t "$S" Up
sleep 0.3
tmux send-keys -t "$S" Enter
# 等第二回合的回执出现在**可见屏**：回合结束时视图回尾，回执行就在 composer
# 上方；`-S` 的整段翻页在这里既慢、又可能还停在跟随锚点，不适合做等待。
deadline=$((SECONDS + 30))
second_screen=""
while [ $SECONDS -lt $deadline ]; do
	tmux send-keys -t "$S" C-End
	sleep 0.4
	second_screen="$(pane "$S")"
	printf '%s\n' "$second_screen" | grep -qE "^$SUMMARY_TURN2 [0-9]+s" && break
done
printf '%s\n' "$second_screen" | grep -qE "^$SUMMARY_TURN2 [0-9]+s" ||
	fail "↑ + Enter 重新提交之后，第二回合始终没有跑完"
after_send="$(pane "$S" -S)"
echo "==== 重新提交之后的屏幕 ===="
printf '%s\n' "$after_send"
seen_resent=$(printf '%s\n' "$after_send" | grep -cF "❯ $SAID")
echo "==== 第 10 阶段：'❯ $SAID' 出现次数 — ↑后可见屏=$seen_up 历史=$hist_up，↓后可见屏=$seen_down，重提后历史=$seen_resent ===="
tmux kill-session -t "$S" 2>/dev/null

if [ "${seen_up:-0}" -lt 1 ] || [ "${hist_up:-0}" -lt 1 ]; then
	fail "↑ 没有把已发出的消息召回输入框（可见屏 $seen_up 行草稿、历史 $hist_up 行已提交，两者都应至少 1 行）"
fi
if [ "${seen_down:-99}" -ne "${hist_up:-0}" ]; then
	fail "越过最新一条再按 ↓ 没有清空召回草稿（可见屏 $seen_down 行，应只剩历史里的 $hist_up 行已提交气泡）"
fi
if [ "${seen_resent:-0}" -lt 2 ]; then
	fail "召回的消息没有被重新提交——历史里应出现第二行 '❯ $SAID'（实际 $seen_resent 行）"
fi
