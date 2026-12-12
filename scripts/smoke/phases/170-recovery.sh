#!/usr/bin/env bash
# 阶段 170：中断任务只在确认后载入，绝不自动重放。

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin
sess="${S}_recovery"
store="$(mktemp -d "$SMOKE_TMP/recovery.XXXXXX")"
work="$(mktemp -d "$SMOKE_TMP/work170.XXXXXX")"
printf 'before\n' > "$work/file.txt"
run="env $CFG_ENV_NOHIST ZEROTH_CHECKPOINTS=1 ZEROTH_CHECKPOINTS_DIR=$SMOKE_TMP/snap170 ZEROTH_SESSIONS_DIR=$store ZEROTH_STALL_MS=30000 $BIN_ABS"
launch -c "$work" "$sess" 110 30 "$run"
submit "$sess" "recovery-marker"
wait_for 5 "$sess" -F "recovery-marker" || fail "missing input"
for _ in {1..50}; do
    [ -n "$(find "$store" -name '*.state' -print -quit)" ] && break
    sleep 0.1
done
tmux kill-session -t "$sess"
printf 'after\n' > "$work/file.txt"
launch -c "$work" -w "Interrupted: model" "$sess" 110 30 "$run"
dump "中断任务列表" "$(pane "$sess")"
keys "$sess" Escape
wait_for 5 "$sess" -E '^❯' || fail "dismiss did not open a fresh conversation"
tmux kill-session -t "$sess"
launch -c "$work" -w "Interrupted: model" "$sess" 110 30 "$run"
keys "$sess" Enter
wait_for 5 "$sess" -F "History loaded" || fail "history was not loaded"
dump "只浏览，不重放" "$(pane "$sess")"
expect_eq "$(grep -h -c 'recovery-marker' "$(find "$store" -name 'rollout-*.jsonl' -print -quit)")" "1" "the prompt was replayed"
expect_eq "$(cat "$work/file.txt")" "after" "recovery restored an obsolete checkpoint"
tmux kill-session -t "$sess"
smoke_finish
