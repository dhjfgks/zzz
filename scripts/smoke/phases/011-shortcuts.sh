#!/usr/bin/env bash
# Phase 11 — `?` from an empty composer toggles the shortcuts band above the box, laid out to fit the terminal

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# The `?` overlay from docs/ui/shortcuts.md has three rules to pin down: an
# empty composer opens the shortcuts band over the input box, a second `?`
# takes it away, and a composer that already holds text simply gets the
# character. The band reshapes itself to the pane's width, so each width gets
# a session of its own further down.
#
# 全屏契约：条带来自 `workspace_shortcuts`（19 项），`ShortcutsGrid` 按宽度
# 选最少行、整条放得下的列数（完整措辞优先，放不下再用去掉 for/to 的简短
# 措辞），列间至少 2、至多 6 个空列。终端太矮时最后一行留出压暗的
# `… +N more`。断言按**实际渲染**的行文与列距，不锁旧的 3/4/2 列坐标。
main_sid="${S}_shortcuts"
launch "$main_sid" 80 24
type_text "$main_sid" "?"
open_80="$(wait_pane 3 "$main_sid" -F "ctrl+c to quit")"
dump "the shortcuts band open on an 80-column pane" "$open_80"

type_text "$main_sid" "?"
sleep 0.3
hidden_80="$(pane "$main_sid")"

type_text "$main_sid" "really?"
sleep 0.3
draft_80="$(pane "$main_sid")"
dump "after typing a draft containing '?'" "$draft_80"
tmux kill-session -t "$main_sid" 2>/dev/null

# The phrase "for commands" belongs to the band alone, so seeing it is the
# cheapest way to tell an open band from a closed one.
expect_has "$open_80" -F "for commands" "'?' with an empty composer did not open the shortcuts band"
# 80 columns: three columns, full wording, seven rows — every 19th entry on
# its own. Check the shape rather than fixed column coordinates: the first row
# opens with `/ for commands`, the first column reads down, and the last of the
# first column's rows is the 7th entry (`shift+enter for newline`).
expect_has "$open_80" -E '^  / for commands ' "the 80-column band's first row does not open with '/ for commands'"
expect_has "$open_80" -E '^  ↑ for input history ' "the 80-column band does not read down its first column"
expect_has "$open_80" -E '^  shift\+enter for newline *$' "the 80-column band's seventh row is not its last first-column entry"
expect_has "$open_80" -E '^  @ for file paths ' "the band does not list the @ file picker"
expect_lacks "$open_80" -E '^(/ for|\$ for|esc to|ctrl\+)' "a shortcuts row still starts flush against the edge"
expect_lacks "$hidden_80" -F "for commands" "a second '?' did not close the shortcuts band"
# Opening the overlay must not steal the footer's row from the session.
expect_has "$open_80" -F "dummy_model_name" "the session footer vanished while the shortcuts band is open"
expect_has "$hidden_80" -F "✻ dummy_model_name" "the session footer is missing after the shortcuts band closed"
expect_has "$draft_80" -F "❯ really?" "'?' inside a draft was not typed as a literal character"
expect_lacks "$draft_80" -F "for commands" "typing a draft ending in '?' re-opened the shortcuts band"

# band_frame — open `?` in a freshly launched session, capture the band and
# close the session again. Sets band_frame to the frame that satisfied the
# open marker; the dump goes to the log like every other section's.
band_frame=""
show_band() { # SESSION COLS ROWS MARKER LOG-TITLE
	launch "$1" "$2" "$3"
	type_text "$1" "?"
	band_frame="$(wait_pane 3 "$1" -F "$4")"
	dump "$5" "$band_frame"
	tmux kill-session -t "$1" 2>/dev/null
}

# Extra width buys columns, not rows: a 120-column pane splits the band into
# four columns of five rows (5, 5, 5, 4 — the short column sits bottom right).
show_band "${S}_shortcuts_wide" 120 20 "ctrl+c to quit" "the shortcuts band on a 120-column pane"
expect_has "$band_frame" -E '^  / for commands +ctrl\+r to search history ' "the 120-column band's first row is not its first four columns"
expect_has "$band_frame" -E '^  ↑ for input history +tab to queue next turn +ctrl\+t to cycle thinking *$' "the 120-column band's last row is not the first three columns' fifth entries"
expect_has "$band_frame" -E '^  ! for shell command .*esc to quit *$' "the 120-column band's second row does not end on the way out"

# Below 53 columns the long labels no longer make two columns, so each one
# sheds its `for`/`to` and the band keeps two columns of ten rows.
show_band "${S}_shortcuts_terse" 50 24 "ctrl+c quit" "the shortcuts band on a 50-column pane"
expect_has "$band_frame" -E '^  / commands +alt\+↑ edit queue *$' "the 50-column band's first row is not two terse columns"
expect_has "$band_frame" -E '^  ctrl\+w/u/k kill text +↓ ←/→ Enter ↑ sessions *$' "the 50-column band's ninth row is not its last two entries"
expect_lacks "$band_frame" -E '^  [/!@$] for ' "the 50-column band kept the full wording"

# Narrower than 46 and even the terse columns fail to fit: the band falls
# back to a single entry per row in full wording, each entry complete. A
# fixed second column used to slice the last word at the edge
# (`shift+tab for perm`); 30 rows leave room for all nineteen.
show_band "${S}_shortcuts_narrow" 40 30 "ctrl+c to quit" "the shortcuts band on a 40-column pane"
for narrow_entry in '/ for commands' '! for shell command' '@ for file paths' 'shift\+tab for permissions' 'ctrl\+w/u/k to kill text' 'ctrl\+b to background' 'ctrl\+c to quit'; do
	expect_has "$band_frame" -E "^  ${narrow_entry}\$" "the narrow band does not list '$narrow_entry' whole on a row of its own"
done
expect_lacks "$band_frame" -E 'for commands +[!s]' "the narrow band kept a second column and cut it at the edge"

# When the pane is too short to hold the band at all, the band takes only the
# rows the region can spare (the composer keeps its own) and closes with a
# tally of the entries left out, rather than silently clipping the bottom of
# the list — which is where the exit hint lives.
show_band "${S}_shortcuts_short" 40 10 "more" "the shortcuts band on a 40x10 pane"
expect_has "$band_frame" -E '^❯' "the short band squeezed the composer off the screen"
expect_has "$band_frame" -E '^  / for commands$' "the short band lost its first entry"
expect_has "$band_frame" -E '^  … \+14 more$' "the short band does not end on a count of the fourteen entries it left out"
