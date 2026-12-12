#!/usr/bin/env bash
# 阶段 171：回合结束时状态栏的慢 Git 查询不能阻塞下一条消息。
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin
sess="${S}_slowgit"
work="$(mktemp -d "$SMOKE_TMP/slowgit.XXXXXX")"
cat > "$work/git" <<'GIT'
#!/bin/sh
case "$*" in
    *"rev-parse --abbrev-ref HEAD") echo main ;;
    *"status --porcelain"*)
        if [ ! -f armed ]; then
            touch armed
        elif [ ! -f started ]; then
            touch started
            sleep 7
            touch finished
        fi ;;
    *) exec "$REAL_GIT" "$@" ;;
esac
GIT
chmod +x "$work/git"
launch -c "$work" "$sess" 100 40 "env $CFG_ENV_NOHIST REAL_GIT=$(command -v git) PATH=$work:\$PATH ZEROTH_TIMING=$work/timing ZEROTH_DUMMY=1 ZEROTH_STARTUP_DELAY_MS=0 ZEROTH_CHUNK_DELAY_MS=0 $BIN_ABS"
submit "$sess" first
for _ in {1..100}; do
    [ -f "$work/started" ] && break
    sleep 0.1
done
[ -f "$work/started" ] || fail "git status did not start"
submit "$sess" second
start="$(perl -MTime::HiRes=time -e 'print time')"
for _ in {1..180}; do
    [ "$(grep -c 'request.messages' "$work/timing")" -ge 2 ] && break
    sleep 0.05
done
grep -E 'request.messages|turn-end' "$work/timing"
[ "$(grep -c 'request.messages' "$work/timing")" -ge 2 ] || fail "second request missing"
perl -MTime::HiRes=time -e 'printf "Enter to second request preparation: %.3fs\n", time - shift' "$start"
[ ! -f "$work/finished" ] || fail "second reply waited for git status"
# 等慢查询自行退出，检查合并的下一次刷新也能完成。
for _ in {1..120}; do
    [ "$(grep -c 'footer.git-status' "$work/timing")" -ge 3 ] && break
    sleep 0.1
done
grep 'footer.git-status' "$work/timing"
[ "$(grep -c 'footer.git-status' "$work/timing")" -ge 3 ] || fail "missing follow-up refresh"
tmux kill-session -t "$sess"
smoke_finish
