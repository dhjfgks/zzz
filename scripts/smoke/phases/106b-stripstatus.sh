#!/usr/bin/env bash
# Phase 106b — the tiny full-screen frame keeps the composer coherent

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# A 4-row terminal cannot show the conversation, the strip and the composer at
# once. In the one-screen interface there is no terminal scrollback to freeze
# the overflow into; the frame gives the composer its rows and elides the rest.
# What must still hold: the composer is on screen, the frame is stable while a
# wedged backend keeps the turn open, and no stale status line is left behind
# once it no longer fits.
S106B="${S}_stripstatus"
launch "$S106B" 80 4 "env $CFG_ENV_NOHIST ZEROTH_STALL_MS=60000 $BIN"

submit "$S106B" "stall please"
sleep 2

live="$(tmux capture-pane -t "$S106B" -p)"
dump "a 4-row terminal — the composer keeps its frame" "$live"
expect_has "$live" -F "❯" "the 4-row frame lost the composer"
expect_eq "$(count_rules "$live")" 2 "the 4-row frame did not keep the input box's two rules"

# The wedged turn does not churn the frame: two samples a beat apart agree
# (the status line, when it fits at all, is the only animated row).
sleep 0.5
again="$(tmux capture-pane -t "$S106B" -p)"
[ "$live" = "$again" ] || fail "the 4-row frame changed without a key or a reply"

tmux kill-session -t "$S106B" 2>/dev/null || true
