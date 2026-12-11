#!/usr/bin/env bash
# Phase 54 — background agents on the session bar

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# 后台 agent 与**会话栏**（旧页脚花名册已删除，docs/ui/workspace.md）。提到
# "background agents" 的提示会立刻以
# `● 2 background agents launched (↓ to manage · ctrl+o to expand)` 落定；
# 两个 agent 各占条上一个标签。↓ 聚焦条上的 `● main`，→ 走到第一个 agent
# 标签，Enter 进入它的会话视图（视图顶边的标签就是它的 description）；从
# 视图里 ↓ 再聚焦条、← 回 `● main`、Enter 回到主会话。agent 定稿后，在它
# 的标签上按 `x` 会清掉该行（运行中的 x 是“停止并停留”，演示的 agent 太短，
# 只覆盖清除这一半）。
SESSION="${S}_bgagents"
launch "$SESSION" 100 44
submit "$SESSION" "call background agents for the weather"

# 会话栏那一行里的 agent 标签数。标签用 description 开头（`Fetch current
# weather …`），一个 agent 一个。
chip_count() { printf '%s\n' "$1" | tail -1 | grep -o 'Fetch current weather' | wc -l | tr -d ' '; }

await_launch_cell() {
	local frame=""
	for _ in $(seq 1 400); do
		frame="$(tmux capture-pane -t "$SESSION" -p)"
		if printf '%s' "$frame" | grep -qF "2 background agents launched" &&
			printf '%s' "$frame" | grep -qE "$SUMMARY_RE"; then
			break
		fi
		sleep 0.05
	done
	printf '%s' "$frame"
}
LAUNCHED_FRAME="$(await_launch_cell)"
echo "==== Phase 54: captured pane (background agents launched) ===="
printf '%s\n' "$LAUNCHED_FRAME"
CHIPS_BEFORE="$(chip_count "$LAUNCHED_FRAME")"

# ↓ 聚焦条上的 `● main`（有条时 ↓ 直接聚焦条，不点 shell 计数）。
tmux send-keys -t "$SESSION" Down
sleep 0.3
MAIN_SELECTED="$(tmux capture-pane -t "$SESSION" -p)"
echo "==== Phase 54: captured pane (bar focused on main) ===="
printf '%s\n' "$MAIN_SELECTED"

# → 到第一个 agent 标签，Enter 打开它的会话视图。
tmux send-keys -t "$SESSION" Right
sleep 0.3
AGENT_SELECTED="$(tmux capture-pane -t "$SESSION" -p)"
tmux send-keys -t "$SESSION" Enter
VIEW_FRAME="$(wait_pane 8 "$SESSION" -- -F "Fetch current weather")" ||
	VIEW_FRAME="$(tmux capture-pane -t "$SESSION" -p)"
echo "==== Phase 54: captured pane (the agent session view) ===="
printf '%s\n' "$VIEW_FRAME"

# 视图里 ↓ 聚焦条（落在被查看的标签上），← 回 main，Enter 离开视图。
tmux send-keys -t "$SESSION" Down
sleep 0.3
tmux send-keys -t "$SESSION" Left
sleep 0.3
tmux send-keys -t "$SESSION" Enter
sleep 0.6
RESUMED_IN_MAIN="$(tmux capture-pane -t "$SESSION" -p)"
echo "==== Phase 54: captured pane (back in the main session) ===="
printf '%s\n' "$RESUMED_IN_MAIN"

# 演示的 agent 很短，但主回合结束前它们可能仍在跑。x 对运行中的行是“停止
# 并停留”（红色 notice），对定稿的行是一次清除——两种结果都算通过；无论哪种，
# 标签都不会毫无反应。
tmux send-keys -t "$SESSION" Down
sleep 0.3
tmux send-keys -t "$SESSION" Right
sleep 0.3
tmux send-keys -t "$SESSION" -l "x"
sleep 0.8
CLEARED_FRAME="$(tmux capture-pane -t "$SESSION" -p)"
echo "==== Phase 54: captured pane (x cleared the settled agent) ===="
printf '%s\n' "$CLEARED_FRAME"
CHIPS_AFTER="$(chip_count "$CLEARED_FRAME")"
tmux kill-session -t "$SESSION" 2>/dev/null

echo "==== Phase 54: background agents — launch cell, session bar, x clear ===="
if [ -z "$LAUNCHED_FRAME" ]; then
	fail "the background launch cell never committed"
fi
if [ "${CHIPS_BEFORE:-0}" -lt 2 ]; then
	fail "the session bar does not list both background agents (chips: $CHIPS_BEFORE)"
fi
expect_has "$MAIN_SELECTED" -F "● main" "↓ did not focus the session bar on ● main"
expect_has "$VIEW_FRAME" -F "Fetch current weather" "Enter did not open the agent's session view"
if [ "${CHIPS_AFTER:-0}" -ne $((CHIPS_BEFORE - 1)) ] &&
	! printf '%s\n' "$CLEARED_FRAME" | grep -qF "was stopped by user"; then
	fail "x on the focused agent tab did nothing (chips $CHIPS_BEFORE -> $CHIPS_AFTER, no stop notice)"
fi