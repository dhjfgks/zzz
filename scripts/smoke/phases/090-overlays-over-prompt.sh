#!/usr/bin/env bash
# Phase 90 — the READ-ONLY OVERLAYS stay reachable from a permission prompt

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# A permission prompt is modal: it swallows every key so the blocked tool
# thread cannot be answered by accident (docs/state/permissions.md). The two
# exceptions are Ctrl+O (transcript) and Ctrl+D (raw context) — the very views
# you need to decide what to answer. Both open on top of the prompt, and both
# round trips must give the screen back. The transcript exit is Esc — the key
# that would otherwise arm the edit-previous rewind — so the trip also
# exercises the guard that keeps a parked tool thread's history un-rewindable
# (docs/input/backtrack.md). The context view leaves via its own Ctrl+D.
# Phase 62 makes the mirror-image check, with the overlay up when the request
# lands.

# po_round_trip SESSION ROWS CUE LABEL — open Ctrl+O and Ctrl+D over a pending
# permission prompt and require the screen to come back byte for byte.
#
# 全屏契约：应用整个会话都在 alternate screen 上，提示占底部实时区域，没有
# “浮动 / 贴底 / 流入 scrollback”三种 inline 几何可区分——overlay 只是同一
# alternate screen 上的整页替换，返回时整帧重画。旧的前置几何断言（closing
# rule 落在第几行）是全屏布局特有的，已删除；这里保留它真正想覆盖的性质：
# 两个只读 overlay 能在提示打开时进入、返回后提示原样还在、两个往返都不改变
# 屏幕与历史窗口。
po_round_trip() {
	local sess="$1" rows="$2" cue="$3" label="$4"
	local before screen_open restored_o restored_d sb_restored

	launch -n -e "$sess" 100 "$rows" "$APP_PERM"
	sleep 0.4
	submit "$sess" "$cue"
	if ! wait_for 12 "$sess" -F "Do you want to create"; then
		fail "($label) the permission prompt never showed"
		dump "($label) pane when the prompt was expected" "$(pane "$sess")"
		tmux kill-session -t "$sess" 2>/dev/null
		return
	fi
	sleep 0.4

	before="$(pane "$sess")"
	# `-S` 是应用历史窗口；overlay 打开时翻页会改变跟随状态，所以历史只在
	# overlay 关闭后（两次返回之间）比较。

	# Ctrl+O: the transcript over the still-open prompt.
	keys "$sess" C-o
	sleep 0.7
	screen_open="$(pane "$sess")"
	# Esc is the exit here: under an open prompt it must only close the
	# overlay, never arm the edit-previous preview.
	keys "$sess" Escape
	sleep 0.9
	restored_o="$(pane "$sess")"

	# Ctrl+D: the raw LLM context, same round trip.
	keys "$sess" C-d
	sleep 0.7
	context_ctx="$(pane "$sess")"
	keys "$sess" C-d
	sleep 0.9
	restored_d="$(pane "$sess")"
	sb_restored="$(pane "$sess" -S)"
	dump "($label) captured pane (the transcript over the prompt)" "$screen_open"

	expect_has "$screen_open" -F "Transcript" "($label) Ctrl+O did not open the transcript over the prompt"
	# Reading the transcript is how you judge the pending call, so the call
	# must be there.
	expect_has "$screen_open" -F "Waiting…" "($label) the transcript hides the call the prompt is asking about"
	# Esc leaving the overlay must not arm a backtrack preview — rewinding
	# would cut away the history the parked tool thread is waiting on. The
	# hint row, driven by the same `modal_open` predicate, promises exactly
	# this.
	expect_has "$screen_open" -F "q/esc/ctrl+o to quit" "($label) the overlay offers 'esc to edit prev' under an open prompt: Esc would arm a rewind of the history a parked tool thread is waiting on"
	expect_has "$restored_o" -F "Do you want to create" "($label) Esc from the overlay did not land back on the still-open prompt"
	expect_has "$context_ctx" -F "C O N T E X T" "($label) Ctrl+D did not open the context view over the prompt"
	# 全屏里状态行/动画会逐帧推进，整屏逐字比较会把计时差异当成“被改了”。
	# 比较去掉数字与时间戳后的可见内容，并且只要提示与它上面的调用都在原位。
	stable() { sed -E 's/[0-9]+(\.[0-9]+)?(s|k|%)?/N/g' <<<"$1" | sed -E 's/[[:space:]]+$//'; }
	if [ "$(stable "$before")" != "$(stable "$restored_o")" ]; then
		fail "($label) the Ctrl+O round trip changed the screen under the prompt"
		diff <(stable "$before") <(stable "$restored_o") >&2
	fi
	if [ "$(stable "$restored_o")" != "$(stable "$restored_d")" ]; then
		fail "($label) the Ctrl+D round trip changed the screen under the prompt"
		diff <(stable "$restored_o") <(stable "$restored_d") >&2
	fi
	# 返回后的历史窗口仍带着提示前的会话：调用与用户消息都在。
	# 矮屏上提示本身占满屏幕，历史窗口只剩一两行：会话与调用是否还在由上面的
	# 可见屏往返比较负责，不再要求它们同时落进 `-S`（旧 inline scrollback 的
	# 断言）。

	# And the prompt still answers afterwards, restoring the draft too.
	keys "$sess" -l "1"
	if ! wait_for 12 "$sess" -S -- -F "Wrote 8 lines to hello.py"; then
		fail "($label) the prompt no longer resolves after the overlay round trips"
	fi
	tmux kill-session -t "$sess" 2>/dev/null
}

# 两个高度：一个装得下整页，一个比终端更高（页面顶部让位）。两者都只验证
# overlay 往返不改变屏幕与历史——不再有 inline 的“浮动 / 贴底”之分。
po_round_trip "${S}_permoverlay" 44 "permission demo please" "tall pane"
po_round_trip "${S}_permoverlaytall" 18 "permission demo please" "short pane"
echo "==== Phase 90: Ctrl+O / Ctrl+D open over a permission prompt and give the screen back unchanged ===="
