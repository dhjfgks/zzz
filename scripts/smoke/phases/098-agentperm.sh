#!/usr/bin/env bash
# Phase 98 — 子 agent 的权限提示只展示当前会话的调用

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# 演示在 general-purpose agent 内宣告两个 Bash 调用，逐条审批。主会话显示
# 启动它的 Agent 单元格；打开它自己的会话后，提示上方必须换成它的 Bash
# 批次，且提示标题仍说明调用来自哪个 agent。两次 Enter 分别放行 ls -la
# 与 pwd，等它结束后切回 main，不能把 Esc 误送进仍运行的主回合造成中断。
SUBC_SESSION="${S}_agentperm"
launch "$SUBC_SESSION" 100 34

submit "$SUBC_SESSION" "subagent permission demo"

if ! wait_for 20 "$SUBC_SESSION" -F "Run ls -la via subagent"; then
	fail "the gated subagent demo never put its row on the footer roster"
fi
roster="$(pane "$SUBC_SESSION")"
dump "the subagent run on the footer roster" "$roster"

# ↓ 聚焦会话条，→ 到 agent 标签，Enter 打开它自己的会话。
tmux send-keys -t "$SUBC_SESSION" Down
sleep 0.2
tmux send-keys -t "$SUBC_SESSION" Right
sleep 0.2
tmux send-keys -t "$SUBC_SESSION" Enter

# 框标签由 `agent_view_rule_label` 给出两侧空格；任务名在主会话启动格里也有，
# 不能拿它单独证明切换成功。它自己的启动提示才是无歧义的信号。
if ! wait_for 6 "$SUBC_SESSION" -F '❯ Run `ls -la` and `pwd`, then report what you saw.'; then
	fail "the agent view never opened on its own task"
fi

# 权限选项、提示上下文都是当前帧的 UI，始终读可见屏，不用 -S。
agent_view="$(wait_pane 20 "$SUBC_SESSION" -F "Do you want to proceed?")" ||
	fail "the first nested Bash command never asked for approval"
dump "inside the agent view: the gated command's prompt" "$agent_view"

keys "$SUBC_SESSION" Enter
second_prompt="$(wait_pane 20 "$SUBC_SESSION" -F "don't ask again for: pwd")" ||
	fail "the second nested Bash command never asked for approval"
dump "the second gated command in the agent view" "$second_prompt"

keys "$SUBC_SESSION" Enter
# 当前 agent 的完整回答在它自己的历史里；先等空闲，再读历史，不能等视窗里的
# summary（长回答会锚在首行）。审批已清掉会话条焦点，可安全走回 main。
wait_for 30 "$SUBC_SESSION" -F "One directory, one file" || fail "the approved agent never answered"
wait_turn_idle 30 "$SUBC_SESSION" || fail "the approved agent never settled"
agent_done="$(pane "$SUBC_SESSION" -S)"
expect_has "$agent_done" -F "One directory, one file" "the approved agent never answered"
expect_has "$agent_done" -F "Bash(ls -la)" "the approved first call is missing from the agent transcript"
expect_has "$agent_done" -F "Bash(pwd)" "the approved second call is missing from the agent transcript"
keys "$SUBC_SESSION" Down
keys "$SUBC_SESSION" Left
keys "$SUBC_SESSION" Enter
# 主会话的条以 `● main` 开头；agent 视图里 main 会降为 `◯ main`。
wait_for 5 "$SUBC_SESSION" -E '^● main' ||
	fail "the session bar did not return to main"
wait_for 5 "$SUBC_SESSION" -E '^❯ subagent permission demo$' ||
	fail "the main conversation did not come back"
wait_turn_idle 30 "$SUBC_SESSION" || fail "the main turn never settled after both approvals"
agent_back="$(pane "$SUBC_SESSION" -S)"
dump "back to the main conversation" "$agent_back"
expect_has "$agent_back" -E '^❯ subagent permission demo$' "the main conversation was not restored"
expect_lacks "$agent_back" -F "Conversation interrupted" "leaving the agent view interrupted the main turn"

expect_has "$roster" -F "Agent(Run ls -la via subagent)" "the roster cell does not carry the Agent( summary"
expect_has "$agent_view" -F "Bash(ls -la)" "the nested call is not shown as a Bash cell"
expect_lacks "$agent_view" -F "Unhandled" "the agent view reports an unhandled nested tool"
expect_has "$agent_view" -F "Bash(pwd)" "the next nested call is not shown as a Bash cell"
nested_waiting="$(printf '%s\n' "$agent_view" | grep -cF "⎿  Waiting…")"
if [ "$nested_waiting" -ne 2 ]; then
	fail "expected both nested calls to be waiting (2 cells), saw $nested_waiting"
fi
expect_lacks "$agent_view" -F "Agent(Run ls -la via subagent)" "the whole task is still one collapsible cell rather than an expanded agent view"
expect_has "$agent_view" -F "Bash command · from the general-purpose agent" "the tool cell lost its agent annotation"
expect_has "$second_prompt" -F "Bash(pwd)" "the second prompt lost the call it is about"

tmux kill-session -t "$SUBC_SESSION" 2>/dev/null
echo "==== Phase 98: a subagent's prompt asks about the screen it opens on ===="
