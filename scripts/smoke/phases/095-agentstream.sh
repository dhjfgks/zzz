#!/usr/bin/env bash
# Phase 95 — the AGENT SESSION VIEW streams like the main one

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# A subagent's session view has a streaming strip of its own, and it must
# stream exactly the way the main conversation does (docs/agents/
# agent-view-streaming.md). It used to paint the final row of a *batch* render
# while handing its commits to a StreamRender, which holds a forming table
# back as a whole. The visible result: a subagent mid-table showed only the
# block's bottom border, and none of the rows above it existed anywhere on
# screen — the reported "streaming disappears inside the subagent TUI".
#
# The `agent-stream` demo launches a background subagent whose round thinks,
# then builds a comparison table, then issues a parallel two-file Write
# batch. The phase therefore checks, in the agent's own view:
#   a. the live `● Thinking…` block is visible;
#   b. mid-stream, while the agent still says it is working, the forming grid
#      rows (`│ Python`, `│ Rust`) are on screen, not merely its border;
#   c. the parallel write batch commits both cells with no resize;
#   d. once the table closes it is committed exactly once, and the thought
#      settles into its `Thought for …` cell.
stream_sess="${S}_agentstream"

launch "$stream_sess" 100 34
submit "$stream_sess" "launch a subagent that streams a table"

# The demo registers the subagent on the footer roster.
wait_for 25 "$stream_sess" -F "Stream a comparison table" ||
	fail "the subagent demo never put its row on the footer roster"

# ↓ focuses the session bar on `● main`; → steps to the agent tab, and Enter
# opens its session view. The demo leaves a pre-roll long enough for this.
keys "$stream_sess" Down
sleep 0.2
keys "$stream_sess" Right
sleep 0.2
keys "$stream_sess" Enter
wait_for 10 "$stream_sess" -E '^❯ Compare four languages' ||
	fail "the agent session view did not open on the agent's own transcript"
agent_view="$(pane "$stream_sess")"
dump "the agent session view" "$(printf '%s\n' "$agent_view" | sed -n '1,20p')"
expect_has "$agent_view" -F "Compare four languages" \
	"the agent session view did not open on the agent's own transcript"

# (a) The live thinking block. Capture the frame as soon as it appears.
thinking_frame=""
if ! wait_for 25 "$stream_sess" -F "● Thinking…"; then
	fail "the subagent's live '● Thinking…' block never showed in its session view"
else
	thinking_frame="$(pane "$stream_sess")"
	dump "the subagent's live thinking block" \
		"$(printf '%s\n' "$thinking_frame" | grep -A 4 "● Thinking…" | sed -n '1,5p')"
fi

# (b) The forming grid, sampled only while the agent's own status still says
# it is working. A broken strip would show only `└────┴…┘` at this point.
forming_grid() {
	local f
	f="$(pane "$stream_sess")"
	has "$f" -F "Working…" && has "$f" -F "│ Python" && has "$f" -F "│ Rust"
}
if poll 25 forming_grid; then
	grid_frame="$(pane "$stream_sess")"
	dump "the forming grid in the agent view's strip" \
		"$(printf '%s\n' "$grid_frame" | grep -E "│|┌|└" | sed -n '1,12p')"
else
	fail "the forming table never showed in the agent view's strip: the streaming rows are on screen nowhere (the reported bug)"
	note "the last frame seen"
	pane "$stream_sess" >&2
fi

# (c) 并行 `write` 批次的两格必须当场落进它的转录。文件工具走两段式结果
# （StreamEvent::ToolAnswered），视图的提交分支曾漏掉它，于是两格停在实时
# 状态里，直到调整尺寸重建视图才出现。读**满足等待的那一帧**：agent 仍在
# 运行时 `-S` 只返回当前屏，再捕一次可能已经把这两格滚出窗口。
writes="$(wait_pane 25 "$stream_sess" -S -200 -- -F "Wrote 3 lines to notes/sources.md")" ||
	fail "the subagent's parallel write batch never committed its cells"
for cell in "Write(notes/languages.md)" "Wrote 3 lines to notes/languages.md" \
	"Write(notes/sources.md)" "Wrote 3 lines to notes/sources.md"; do
	expect_has "$writes" -F "$cell" \
		"the subagent's parallel write batch never committed '$cell' to its transcript (it needs a resize to appear)"
done
dump "the subagent's committed write cells" \
	"$(printf '%s\n' "$writes" | grep -A 3 -F "Write(notes/" | sed -n '1,10p')"

# (d) 表格收尾时只提交一次，回合的思考落成了正式单元格。
wait_for 20 "$stream_sess" -F "Four rows, one grid." ||
	fail "the subagent never finished its table"
sleep 0.6
# 回到尾部再读整段：跟随状态下窗口顶部没有追加的 pin 摘要行，历史拼接
# 不会把同一行算两遍。
keys "$stream_sess" PageUp
sleep 0.2
keys "$stream_sess" C-End
sleep 0.3
# 表格是否只提交一次，用 agent 的 Ctrl+O 转录读：整段历史翻页在 agent 视图
# 里会把长单元格按页重复拼进来（helper 的边界问题），转录本身是直接从
# AgentRun 历史构建的，正是“提交了几次”的真值。
keys "$stream_sess" C-o
sleep 0.8
transcript_frame="$(pane "$stream_sess")"
expect_eq "$(printf '%s' "$transcript_frame" | grep -cF "│ Python")" "1" \
	"the committed table appears more than once in the transcript (expected exactly 1)"
keys "$stream_sess" q
sleep 0.3
settled="$(pane "$stream_sess" -S)"
expect_has "$settled" -F "Thought for" \
	"the subagent's settled 'Thought for …' cell is missing from its transcript"

tmux kill-session -t "$stream_sess" 2>/dev/null
note "the agent session view streams its frontier like the main one"
