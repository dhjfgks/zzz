#!/usr/bin/env bash
# scripts/smoke/lib.sh — the fixture every smoke phase stands on.
#
# A phase file sources this, calls `smoke_begin`, and then drives the binary
# through the vocabulary below. The runner (scripts/smoke.sh) sources the same
# file for the phase-identity readers, so names come from one definition and
# not two. What lives here is everything around the app: the environment the
# suite declares, a private tmux server per phase, a temp tree that holds the
# config home and all work dirs, the waiting/asserting helpers, the failure
# ledger, and the teardown that removes the lot.
#
# One EXIT trap does the teardown (`smoke_finish`). If a phase installs its
# own `trap … EXIT`, that trap — and the fixture cleanup and the verdict line
# it owed us — is gone. So phases register work with `smoke_on_exit`, which
# re-asserts the trap; the runner also refuses to trust a phase that printed
# no verdict and sweeps whatever fixture it left behind. The worst case is a
# failure, never a false green.
#
# Isolation is per PHASE: one tmux server on one socket, one $SMOKE_TMP
# containing the config home, skills/agents roots, sessions and work dirs, and
# $TMPDIR pointed inside it so even a bare `mktemp -d` lands in the tree. The
# runner may then run phases concurrently, and a developer may run any phase
# alone (`bash scripts/smoke/phases/055-*.sh`), with the same guarantees.

if [ -n "${SMOKE_LIB_LOADED:-}" ]; then
	return 0
fi
SMOKE_LIB_LOADED=1

set -uo pipefail

SMOKE_LIB_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SMOKE_ROOT="$(cd "$SMOKE_LIB_DIR/../.." && pwd)"
SMOKE_PHASES_DIR="$SMOKE_LIB_DIR/phases"

# ---------------------------------------------------------------------------
# Constants the phases share.
# ---------------------------------------------------------------------------
USER_MSG="hello there"
# The dummy backend picks its canned reply from the prompt's length: 11
# characters select responses[2], whose opening words are these. The mapping
# is pinned by the dummy-backend tests.
EXPECT_REPLY="Happy to help"
# All canned demo replies end on one hand-off paragraph — the pair of commands
# that installs a real model. Because every reply closes with this sentence,
# it is the generic "stream finished" marker, whatever the prompt was. The
# backend tests keep it that way.
SETTLED_REPLY="Two commands away"
# The tier-independent word in the startup banner's title.
HEADER_MARK="Zeroth"
# Matches the banner title only, so prose that happens to name the product
# does not count as a header.
HEADER_TITLE_MARK="Zeroth (v"
# A finished turn's summary row (ERE; add ^ when it must open a row): the
# past-tense status verb, then " for {number}". Any turn that has settled
# matches, regardless of which verb it ended on — a turn lasting over 30s
# can change verbs mid-flight, so phases should not assume one. Where turns
# must be told apart, use SUMMARY_TURN1..3. The same pattern is repeated in
# scripts/live_smoke.sh, cursor_hide_check.sh and paste_mem.sh, and the app's
# turn tests keep all four in step.
SUMMARY_RE='(Worked|Generated|Pondered|Cooked|Brewed|Crunched|Conjured|Churned|Computed|Synthesized) for [0-9]'
# The verb a launch's first, second and third turns settle on, for phases that
# need to distinguish them on one screen. Each turn is under 30s, so the app
# walks the table one entry per turn.
SUMMARY_TURN1="Worked for"
SUMMARY_TURN2="Generated for"
SUMMARY_TURN3="Pondered for"
# How a slash-palette row opens (an anchored ERE): the selected row's arrow
# or the plain indent, then the slash. So "${PALETTE_ROW}fast" finds the
# /fast row wherever the selection happens to be.
PALETTE_ROW='^(→ |  )/'
# A full palette row, used to count listed commands: the opening above, a
# command name, then at least two spaces before the description. The stricter
# shape matters — the bare opening also matches wrapped reply prose such as
# `  /model picks the model to run.`, which would be miscounted as a command.
PALETTE_ENTRY="${PALETTE_ROW}[a-z0-9-]+ {2,}[^ /]"
# The dummy's pre-stream pause. The default is 3s; the suite shortens it so
# turns arrive quickly, and a phase that needs a visible pause overrides it.
SMOKE_STARTUP_MS="${SMOKE_STARTUP_MS:-50}"
# How long `launch` and `trust_hooks` wait for the first frame. A CAP, not a
# sleep: the wait returns the instant the frame matches, so a fast machine pays
# nothing. It is generous because a CI runner sharing four cores between four
# phases takes many times a laptop's first-frame time, and a too-tight cap
# fails every phase that phase 144's `-j 4` run collides with.
SMOKE_STARTUP_WAIT="${SMOKE_STARTUP_WAIT:-30}"
# Sampling cadence for every poll loop below.
SMOKE_POLL_INTERVAL="${SMOKE_POLL_INTERVAL:-0.03}"
# Gap between typed text and the Enter that submits it. Keys arriving in one
# burst read as a paste, Enter included — hence the deliberate pause.
SMOKE_TYPE_SETTLE="${SMOKE_TYPE_SETTLE:-0.04}"

# ---------------------------------------------------------------------------
# The suite declares its environment instead of inheriting the developer's
# (docs/design.md, "The smoke suite defines its own environment"). Every
# assertion targets the dummy backend's canned turns, so an inherited
# provider key, a leftover `ZEROTH_*` setting, `NO_COLOR`, a live display or
# a personal `OLLAMA_HOST` turns honest checks into noise that says nothing
# about the app. Safe to call repeatedly; each phase calls it before its
# first launch.
# ---------------------------------------------------------------------------
smoke_sanitize_env() {
	local name
	local -a doomed=()
	# Take a snapshot first: unsetting while walking the environment is not
	# something to rely on.
	while IFS= read -r name; do
		case "$name" in
		*API_KEY | ZEROTH_*) doomed+=("$name") ;;
		esac
	done < <(compgen -e)
	if [ "${#doomed[@]}" -gt 0 ]; then
		for name in "${doomed[@]}"; do
			unset "$name"
		done
	fi
	# A local server is selected by pointing the app at it
	# (docs/providers/local-models.md). The developer's own host — or LM
	# Studio's token, which does not end in API_KEY — would send the /model
	# phases at a server this suite never starts.
	unset OLLAMA_HOST LMSTUDIO_HOST LLAMACPP_HOST LM_API_TOKEN
	# Inside a herdr pane, every phase would report its agents to the real
	# herdr and flicker the developer's pane through a hundred states. The
	# herdr phase points its launches at a stub socket of its own.
	unset HERDR_ENV HERDR_PANE_ID HERDR_SOCKET_PATH HERDR_BIN_PATH
	# Colour is what many assertions read; NO_COLOR would silence all of it.
	unset NO_COLOR
	# Clipboard phases are deliberately headless: a display would select the
	# native arboard path, the OSC 52 fallback would never run, and the suite
	# would trample the developer's clipboard.
	unset DISPLAY WAYLAND_DISPLAY XAUTHORITY
	# No checking github.com for a newer release (docs/ops/update.md).
	export ZEROTH_UPDATE_CHECK=0
	# Chrome is asserted in English; the host locale may say otherwise.
	export ZEROTH_LANG=en
	# A spinner tip appears three seconds into a turn. Phases asserting on the
	# strip below the status line must not find one there. Phase 125 turns
	# tips back on for its own launches.
	export ZEROTH_TIPS=0
	# The repo's AGENTS.md heads every context the app assembles, and its text
	# would push the rows a Ctrl+D view asserts on off the screen. Off here;
	# phase 52 supplies its own temp project and re-enables it there.
	export ZEROTH_PROJECT_DOC_MAX_BYTES=0
	# Sessions default to auto mode, where the dummy's writes need no consent
	# and a real backend's commands go to the classifier — but the permission
	# phases are about the prompt itself. Manual, exported, and repeated in
	# every launch string; phase 64 unsets it to exercise the default.
	export ZEROTH_PERMISSION_MODE=manual
	# Without verbose output, reads/searches/listings collapse into one line,
	# while phases assert on the individual cells (`● Read(about.py)`, a
	# numbered peek, a `● Bash(ls …)` tail). On, exported, and repeated in
	# every launch string. Phase 146 disables it for its launches.
	export ZEROTH_VERBOSE=1
}

# ---------------------------------------------------------------------------
# Phase identity — the runner and the phases agree on it because both read it
# here. A file name gives the id (`055-permissions.sh` → 55, `107b-…` → 107b)
# and the slug; the first `# Phase N — title` comment gives the title. Tags
# come from an optional `# smoke: tags=serial` line; `serial` phases are run
# one at a time after the parallel pool, since a loaded machine would skew
# what they measure.
# ---------------------------------------------------------------------------
smoke_phase_id() { # file → "55" | "107b"
	local base head
	base="$(basename "$1" .sh)"
	base="${base%%-*}"
	# Drop zero padding, but keep one digit for an all-zero id.
	head="${base%%[!0]*}"
	base="${base#"$head"}"
	printf '%s' "${base:-0}"
}
smoke_phase_slug() { # file → "permissions"
	local base
	base="$(basename "$1" .sh)"
	printf '%s' "${base#*-}"
}
smoke_phase_title() { # file → what follows "# Phase N — " on the first such line
	# Alternation rather than a character class: in a byte-wise C locale a
	# class would match one byte of the three-byte em dash.
	# `p;}` rather than `p}`: BSD sed rejects the bare form ("bad flag in
	# substitute command"), and the reader would then hand back nothing —
	# every title silently gone, queries limited to the filename slug.
	sed -n -E '1,20{s/^# Phase [0-9]+[a-z]? (—|-) (.*)$/\2/p;}' "$1" | head -1
}
smoke_phase_tags() { # file → "serial" (space-separated tags, possibly empty)
	sed -n -E '1,20{s/^# smoke: tags=(.*)$/\1/p;}' "$1" | head -1 | tr ',' ' '
}

# ---------------------------------------------------------------------------
# Portability shims. CI is Linux and developers are on macOS, where GNU's
# `stat -c`, `sed -i` and `sha256sum` are absent — and a missing tool fails
# QUIETLY: an empty `stat -c%s` made `img_split + 1` equal 1, so the phase
# treated the whole file as its "after" half. Prefer these over the tools;
# scripts/smoke/selftest.sh pins them.
# ---------------------------------------------------------------------------
smoke_abs_path() { # PATH → absolute, keeping the caller's spelling of the tree
	# Logical (not physical) on purpose. With mbx, `target/` is a symlink into
	# the build cache; `zeroth update` decides checkout-vs-install from the
	# `target/…/debug` it sees in the path it was given. Resolving it made
	# phase 116 mistake the checkout's build for an installed release and
	# install over it. `pwd` only — `readlink -f` is GNU-specific and
	# `realpath` is GNU-flavoured on BSD.
	local target="$1" parent
	if [ -d "$target" ]; then
		(cd "$target" && pwd)
		return 0
	fi
	parent="$(cd "$(dirname "$target")" && pwd)" || return 1
	printf '%s/%s\n' "$parent" "$(basename "$target")"
}
smoke_real_path() { # PATH → absolute with every symlink resolved
	# The complement of the above, for paths the app resolves and compares:
	# work dirs, $HOME, temp roots. macOS's $TMPDIR is `/var/…` behind
	# `/private/var/…`, and two names for one directory never compare equal.
	# `pwd -P` handles the directory; the leaf is followed a hop at a time
	# with POSIX `readlink` (no `readlink -f`, no `realpath`).
	local target="$1" parent hops=0
	while [ -L "$target" ] && [ "$hops" -lt 32 ]; do
		target="$(readlink "$target")"
		hops=$((hops + 1))
	done
	if [ -d "$target" ]; then
		(cd "$target" && pwd -P)
		return 0
	fi
	parent="$(cd "$(dirname "$target")" && pwd -P)" || return 1
	printf '%s/%s\n' "$parent" "$(basename "$target")"
}
smoke_file_size() { # FILE → bytes
	# GNU is `stat -c%s`, BSD is `stat -f%z`.
	local result
	if result="$(stat -c%s "$1" 2>/dev/null)"; then
		printf '%s\n' "$result"
	else
		stat -f%z "$1"
	fi
}
smoke_file_mode() { # FILE → permission bits in octal, e.g. "640"
	# GNU is `stat -c %a`, BSD is `stat -f %Lp` (the low 12 bits).
	local result
	if result="$(stat -c %a "$1" 2>/dev/null)"; then
		printf '%s\n' "$result"
	else
		stat -f %Lp "$1"
	fi
}
smoke_sha256() { # stdin → hex sha256, no filename column
	# `sha256sum` exists on GNU and recent macOS; `shasum -a 256` on every
	# macOS. Both put the hash in the first field. Some assertions need the
	# exact hash the APP computes (a trust.json fingerprint, phase 83), so a
	# POSIX `cksum` would not do.
	if command -v sha256sum >/dev/null 2>&1; then
		sha256sum | cut -d' ' -f1
	else
		shasum -a 256 | cut -d' ' -f1
	fi
}
smoke_sed_in_place() { # SCRIPT FILE — rewrite FILE through a sed script
	# `sed -i` wants its backup suffix spelled differently on GNU and BSD;
	# writing to a temp file and moving it avoids the question (the same rule
	# as scripts/release/lib.sh).
	local script="$1" file="$2" scratch
	scratch="$(mktemp)" || return 1
	if sed -E "$script" "$file" >"$scratch"; then
		mv "$scratch" "$file"
	else
		rm -f "$scratch"
		return 1
	fi
}
smoke_now_ms() { # → epoch milliseconds as one integer, on both platforms
	# BSD `date` has no `%N`/`%3N`: it prints a literal "N" or nothing, which
	# turns a timing assertion into either a false pass or a red run. Python
	# is present on both CI images, and milliseconds keep the arithmetic in
	# plain integers.
	python3 -c 'import time; print(time.time_ns() // 1000000)'
}
smoke_braille_cells() { # [STRING] (or stdin) → count of U+2800–U+28FF cells
	# The old byte-wise `LC_ALL=C grep -oE $'\xe2[\xa0-\xa3][\x80-\xbf]'`
	# counted UTF-8 sequences, but BSD/toybox grep rejects a raw high-byte
	# bracket range and GNU PCRE `\x{2800}` is not portable either. Decode
	# explicitly instead: no locale, no regex engine, no silent zero.
	local text
	if [ "$#" -eq 0 ]; then
		text="$(cat)"
	else
		text="$1"
	fi
	printf '%s' "$text" | python3 -c 'import sys
t = sys.stdin.buffer.read().decode("utf-8", "replace")
print(sum(0x2800 <= ord(c) <= 0x28ff for c in t))'
}

# ---------------------------------------------------------------------------
# Per-phase bootstrap: call once, right after sourcing.
# ---------------------------------------------------------------------------
smoke_begin() {
	SMOKE_PHASE_FILE="${SMOKE_PHASE_FILE:-${BASH_SOURCE[1]:-$0}}"
	SMOKE_PHASE="$(smoke_phase_id "$SMOKE_PHASE_FILE")"
	SMOKE_PHASE_TITLE="$(smoke_phase_title "$SMOKE_PHASE_FILE")"
	SMOKE_PHASE_TITLE="${SMOKE_PHASE_TITLE:-$(smoke_phase_slug "$SMOKE_PHASE_FILE")}"
	SMOKE_FAILS=0
	# Hand-written checks may still set this; it is counted at exit.
	status=0
	SMOKE_T0="$(date +%s)"

	smoke_sanitize_env
	cd "$SMOKE_ROOT" || exit 2

	BIN="${SMOKE_BIN:-target/debug/zeroth}"
	if [ ! -x "$BIN" ]; then
		echo "FAIL: binary not found at $BIN (run: cargo build)" >&2
		exit 2
	fi
	# A phase that launches in a temp cwd (-c) needs the binary spelled
	# absolutely.
	BIN_ABS="$(smoke_abs_path "$BIN")"

	# The phase's whole fixture: config home, skills/agents roots, sessions,
	# work dirs, recordings, tmux socket. One `rm -rf` removes it all. Keep
	# the name SHORT — its paths end up in app rows (a background command's
	# notice headline names its script), and a wrapped row is a row a
	# single-line assertion cannot find.
	#
	# Canonical, not as `mktemp` spelled it: macOS `$TMPDIR` under `/var` is
	# really `/private/var`, and every work dir below inherits that prefix
	# while the app resolves the cwd it launched in. A phase planting an
	# absolute path (a rollout's `cwd`, a `HOME`) or comparing a row against
	# one would otherwise compare two names for the same directory. The tree
	# keeps the short name `mktemp` gave it, so paths still fit one row.
	SMOKE_TMP="$(smoke_real_path "$(mktemp -d "${TMPDIR:-/tmp}/smoke-${SMOKE_PHASE}.XXXXXX")")"
	export TMPDIR="$SMOKE_TMP"
	SMOKE_TMUX_SOCKET="$SMOKE_TMP/tmux.sock"
	# An isolated config home (~/.zeroth) keeps the dummy backend selected
	# whatever real key or model the developer saved there.
	SMOKE_CFG="$SMOKE_TMP/cfg"
	# ZEROTH_SKILLS_DIR REPLACES the skills root list, so an empty directory
	# yields a hermetic, skill-free session with the feature still enabled.
	# On a machine that HAS skills, their listing would otherwise head every
	# context and push asserted rows off screen.
	SMOKE_SKILLS="$SMOKE_TMP/skills"
	# Agent definitions are discovered the same way. Startup seeds the two
	# built-ins here, so the directory is not empty — it is KNOWN.
	SMOKE_AGENTS="$SMOKE_TMP/agents"
	# Every conversation records a rollout (docs/state/resume.md), now kept
	# under the config home. The suite states it anyway: these once fell back
	# to `$HOME/.zeroth/sessions` regardless of the config dir, leaving about
	# a hundred sessions in the developer's own /resume picker
	# (`scripts/smoke.sh --sweep-leaked` clears those).
	SMOKE_SESSIONS="$SMOKE_TMP/sessions"
	# HOME moves into the tree too, so neither the app, nor tmux, nor git can
	# read or write the developer's home: `~/.zeroth`, `~/.claude/skills`,
	# `~/.tmux.conf`, `~/.gitconfig` all resolve inside an empty directory
	# that dies with the phase. (The checkpoint store brings its own git
	# identity.) A phase testing HOME-relative behaviour sets its own.
	SMOKE_HOME="$SMOKE_TMP/home"
	# The real home remains reachable by name for the one kind of phase that
	# needs a conventional one: the checkpoint scope rules read `/tmp` as an
	# ancestor of HOME when HOME sits there, and phase 71 wants the home a
	# real user has. Nothing under it is ever written.
	SMOKE_REAL_HOME="${HOME:-/nonexistent}"
	mkdir -p "$SMOKE_CFG" "$SMOKE_SKILLS" "$SMOKE_AGENTS" "$SMOKE_SESSIONS" "$SMOKE_HOME"
	export HOME="$SMOKE_HOME"
	# Filesystem checkpoints stay OFF in the repo cwd — a restore does
	# `git reset --hard` plus `git clean` there. Only phases running in a
	# throwaway cwd turn them back on. Lifecycle hooks, the project config
	# layer and spinner tips are off for the same hermeticity, and permission
	# mode is manual (see the sanitizer).
	# The viewport is pinned to **inline**: every phase except the
	# full-screen pair (156, 164) reads the conversation from scrollback, and
	# a bare `zeroth` now opens the screen-owning mode
	# (docs/ui/full-screen.md, *Default decision*). Pinning it keeps one
	# launch string for the whole suite and prints nothing under `-p`, which
	# has no viewport.
	CFG_ENV="ZEROTH_CONFIG_DIR=$SMOKE_CFG ZEROTH_SESSIONS_DIR=$SMOKE_SESSIONS ZEROTH_CHECKPOINTS=0 ZEROTH_SKILLS_DIR=$SMOKE_SKILLS ZEROTH_AGENTS_DIR=$SMOKE_AGENTS ZEROTH_PROJECT_CONFIG=0 ZEROTH_UPDATE_CHECK=0 ZEROTH_TIPS=0 ZEROTH_PERMISSION_MODE=manual ZEROTH_VERBOSE=1"
	# Persistence seeds input history from a file at startup; /dev/null gives
	# each launch an EMPTY history, so the ↑/↓ and Ctrl+R checks are not
	# affected by anything submitted earlier.
	CFG_ENV_NOHIST="$CFG_ENV ZEROTH_HISTORY_FILE=/dev/null"
	APP="env $CFG_ENV_NOHIST ZEROTH_STARTUP_DELAY_MS=$SMOKE_STARTUP_MS $BIN"
	APP_ABS="env $CFG_ENV_NOHIST ZEROTH_STARTUP_DELAY_MS=$SMOKE_STARTUP_MS $BIN_ABS"
	# The permission-prompt phases share this launch string: a 2.5s
	# pre-stream pause is the window in which their mid-turn keys land (and
	# the config home is fresh, so no standing rule covers anything).
	APP_PERM="env $CFG_ENV_NOHIST ZEROTH_STARTUP_DELAY_MS=2500 $BIN"
	# Session-name prefix. The server is private, so names only need to be
	# readable; every phase's sessions are `${S}_something`.
	S="smoke"

	SMOKE_EXIT_HOOKS=()
	trap smoke_finish EXIT
	# Ctrl+C on a long phase is routine, and an untrapped signal kills bash
	# WITHOUT running its EXIT trap, stranding the private server and temp
	# tree. Turn both signals into an ordinary exit so cleanup still runs.
	trap 'exit 130' INT
	trap 'exit 143' TERM

	echo "==== Phase $SMOKE_PHASE: $SMOKE_PHASE_TITLE ===="
}

# smoke_skip REASON — the platform cannot exercise what this phase tests;
# say so instead of driving the app to a false FAIL. This exits 0, but
# `smoke_finish` sees the reason and exits 77, which the runner counts apart
# from a pass — "green on macOS" never quietly means "half the phases did
# nothing". The teardown still runs first.
#
# The one case it exists for: a phase whose fixture is the ABSENCE of a native
# clipboard (the OSC 52 fallback), which a GUI desktop cannot provide without
# overwriting the developer's real pasteboard.
smoke_skip() {
	SMOKE_SKIP_REASON="$1"
	echo "==== Phase $SMOKE_PHASE: skipping — $1 ===="
	exit 0
}

# Re-install the teardown trap after something replaced it. A phase that
# reaches for `trap … EXIT` instead of `smoke_on_exit` drops `smoke_finish`,
# taking the teardown and the verdict line with it; checking here keeps that
# slip from leaking a tmux server or reporting a false green.
smoke_reassert_trap() {
	if [ -z "$(trap -p EXIT | grep smoke_finish)" ]; then
		trap smoke_finish EXIT
	fi
	return 0
}

# Register a command to run during teardown (killing a stub server, say):
#   smoke_on_exit kill "$server_pid"
# Never use a bare `trap … EXIT` for this — it replaces the teardown.
smoke_on_exit() {
	SMOKE_EXIT_HOOKS+=("$*")
	smoke_reassert_trap
}

smoke_finish() {
	local code=$? elapsed hook
	trap - EXIT
	# $code is the last command's status, and a phase frequently ends on a
	# negative check, so non-zero is not by itself a failure. An abort bash
	# reports (unbound variable, syntax error) prints its own `file: line N:`
	# message, which the runner reads as a phase failure.
	if [ "${status:-0}" -ne 0 ] && [ "$SMOKE_FAILS" -eq 0 ]; then
		fail "status=1 was set without a fail() call"
	fi
	# The quotes matter: each hook is one complete command (`kill 123`,
	# `rm -rf a b`). Unquoted, it splits at spaces and each word is eval'd
	# separately — `kill` without a target, `123` run as a command — leaving
	# the stub server and temp dirs behind.
	if [ "${#SMOKE_EXIT_HOOKS[@]}" -gt 0 ]; then
		for hook in "${SMOKE_EXIT_HOOKS[@]}"; do
			eval "$hook" 2>/dev/null || true
		done
	fi
	# The private server, and every pane the phase opened with it. Its socket
	# file outlives `kill-server`, so the tree holding it goes too.
	tmux kill-server 2>/dev/null
	if [ -n "${SMOKE_KEEP:-}" ]; then
		echo "==== Phase $SMOKE_PHASE: kept $SMOKE_TMP (SMOKE_KEEP) ===="
	else
		rm -rf "$SMOKE_TMP" 2>/dev/null
	fi
	elapsed=$(($(date +%s) - SMOKE_T0))
	# The verdict must START a line: the runner looks for
	# `^(PASS|dropped|FAIL): Phase` to decide the phase reported anything. A
	# phase's last step is often `cat` of a file without a trailing newline
	# (permissions.json and friends), which would glue the verdict to `}` and
	# look like "printed no verdict".
	printf '\n'
	if [ "$code" -eq 130 ] || [ "$code" -eq 143 ]; then
		echo "ABORT: Phase $SMOKE_PHASE — $SMOKE_PHASE_TITLE (signal, ${elapsed}s)" >&2
		exit "$code"
	fi
	if [ "$SMOKE_FAILS" -eq 0 ]; then
		if [ -n "${SMOKE_SKIP_REASON:-}" ]; then
			echo "SKIP: Phase $SMOKE_PHASE — $SMOKE_PHASE_TITLE: $SMOKE_SKIP_REASON (${elapsed}s)"
			# A status of its own (77, automake's convention) lets the runner
			# separate "not applicable" from "passed" without parsing logs.
			exit 77
		fi
		echo "PASS: Phase $SMOKE_PHASE — $SMOKE_PHASE_TITLE (${elapsed}s)"
		exit 0
	fi
	echo "FAIL: Phase $SMOKE_PHASE — $SMOKE_PHASE_TITLE: $SMOKE_FAILS check(s) failed (${elapsed}s)" >&2
	exit 1
}

# Every `tmux …` in a phase talks to the phase's private socket, and the
# server reads no configuration file: a developer's `default-terminal` or
# status-line settings would change what the app paints. The suite states its
# environment rather than borrowing it (docs/design.md).
tmux() { command tmux -f /dev/null -S "$SMOKE_TMUX_SOCKET" "$@"; }

# ---------------------------------------------------------------------------
# Failure ledger and log structure.
# ---------------------------------------------------------------------------
# fail MESSAGE — record one failed check and carry on. A phase is a scenario;
# later checks usually explain more about what broke.
fail() {
	smoke_reassert_trap
	SMOKE_FAILS=$((SMOKE_FAILS + 1))
	echo "FAIL: Phase $SMOKE_PHASE — $*" >&2
}
# note TITLE — a section marker in the phase log.
note() { echo "==== Phase $SMOKE_PHASE: $* ===="; }
# dump TITLE CONTENT — a section marker above a captured pane.
dump() {
	note "$1"
	printf '%s\n' "$2"
}

# ---------------------------------------------------------------------------
# Driving the app.
# ---------------------------------------------------------------------------
# launch [-c DIR] [-w PATTERN | -n] [-e] SESSION COLS ROWS [COMMAND]
#   Start a tmux session of the given size running COMMAND (default $APP),
#   then wait for the composer prompt `❯` at the start of a row rather than
#   sleeping a fixed 0.4s and hoping. -w waits for another grep -E pattern;
#   -n skips the wait entirely (a shell pane, a --help run). -e dismisses
#   the startup recovery picker (docs/state/resume.md): a relaunch whose
#   config home still holds an unsettled session opens it over the
#   composer, and Escape leaves a fresh conversation. Phases that test
#   that picker itself (170) launch without -e.
launch() {
	local cwd="" needle='^❯' flag escape_picker=0
	while getopts ':c:w:ne' flag; do
		case "$flag" in
		c) cwd="$OPTARG" ;;
		w) needle="$OPTARG" ;;
		n) needle="" ;;
		e) escape_picker=1 ;;
		*) ;;
		esac
	done
	shift $((OPTIND - 1))
	OPTIND=1
	local sess="$1" cols="$2" rows="$3" cmd="${4:-$APP}"
	if [ -n "$cwd" ]; then
		tmux new-session -d -s "$sess" -x "$cols" -y "$rows" -c "$cwd" "$cmd"
	else
		tmux new-session -d -s "$sess" -x "$cols" -y "$rows" "$cmd"
	fi
	if [ -n "$needle" ]; then
		if ! wait_for "$SMOKE_STARTUP_WAIT" "$sess" -E "$needle"; then
			fail "the app never came up in session $sess (no '$needle' within ${SMOKE_STARTUP_WAIT}s)"
			return 1
		fi
	fi
	if [ "$escape_picker" = 1 ]; then
		local try composer_seen=0
		for try in $(seq 1 50); do
			local shot
			shot="$(pane "$sess" 2>/dev/null)"
			if printf '%s' "$shot" | grep -qF "R E S U M E"; then
				tmux send-keys -t "$sess" Escape
				break
			elif printf '%s' "$shot" | grep -qE '^❯'; then
				# The first frame paints the composer before the picker
				# overlay lands on it; two sightings 0.1s apart mean the
				# screen settled without a picker.
				composer_seen=$((composer_seen + 1))
				[ "$composer_seen" -ge 2 ] && break
			fi
			sleep 0.1
		done
		if ! wait_for "$SMOKE_STARTUP_WAIT" "$sess" -E '^❯'; then
			fail "the composer never came back in session $sess after dismissing the recovery picker"
			return 1
		fi
	fi
	return 0
}
# trust_hooks SESSION — answer the startup review's hooks page
# (docs/state/config-review.md). A phase loading a hooks.json meets that page
# on the first frame, in place of the composer, until its hooks are trusted:
# wait for it, press Enter to trust everything listed, wait for the composer.
# Launch such a phase with `launch -n` (or `-w` on the review) and call this
# next. A phase whose config home already trusts its hooks never sees it.
trust_hooks() {
	local sess="$1"
	if ! wait_for "$SMOKE_STARTUP_WAIT" "$sess" -F "Esc to continue without trusting"; then
		fail "the startup review never asked about the hooks in session $sess"
		return 1
	fi
	tmux send-keys -t "$sess" Enter
	if ! wait_for "$SMOKE_STARTUP_WAIT" "$sess" -E '^❯'; then
		fail "the composer never came back after the hooks review in session $sess"
		return 1
	fi
	return 0
}
# work_dir [NAME] — create and echo a short working directory for the app,
# under the phase's isolated HOME so the footer shows it as `~/{NAME}`.
#
# A phase whose assertions read the footer's STATS row — the `N shells` count,
# the context share or the model chain — must run in one (with
# `$APP_ABS`/`$BIN_ABS`, since $BIN may be relative to the repo). The stats row
# shares its width with the location row above it, and HOME is a temp tree, so
# the repo cwd no longer abbreviates to `~/…`; it renders absolute and the
# rows' fate depends on how deep the developer cloned. A 43-character checkout
# already clipped the count at 80 columns — phase 42 failed and phase 43's
# wait for the same text timed out silently, neither having anything to do
# with what they test. `~/work` is six columns anywhere.
work_dir() {
	local dir="$SMOKE_HOME/${1:-work}"
	mkdir -p "$dir"
	printf '%s' "$dir"
}

# keys SESSION KEY… — send tmux key names (Enter, Escape, C-o, M-Up, BSpace…).
keys() { tmux send-keys -t "$@"; }
# type_text SESSION TEXT — type literal text, no key-name interpretation.
type_text() { tmux send-keys -t "$1" -l "$2"; }
# submit SESSION TEXT — type a message and press Enter, pausing long enough
# that the Enter does not fall inside the paste-burst window.
submit() {
	tmux send-keys -t "$1" -l "$2"
	sleep "$SMOKE_TYPE_SETTLE"
	tmux send-keys -t "$1" Enter
}
# pane SESSION [capture-pane options] — the pane's text. `-e` keeps the SGR
# escapes; `-S`（可选任意 `-N`）返回应用自己整段会话历史（见 `full_history`），
# 不是 tmux 的 scrollback。
#
# 全屏模式跑在 alternate screen 上，终端自己没有 scrollback；`-S` 改为读
# **应用自己的滚动窗口**：从尾部向上翻最近若干页、再去掉相邻页的重叠，最后
# 回到底部跟随。这样相位仍能断言已经滚出当前屏的内容，而不依赖 tmux 的历史。
pane() {
	local sess="$1"
	shift
	if [ "${SMOKE_CAPTURE_FULL:-1}" = 1 ] && [[ " $* " == *" -S "* ]]; then
		full_history "$sess"
	else
		tmux capture-pane -t "$sess" -p "$@"
	fi
}

# full_history SESSION [MAX_PAGES] — 应用最近的会话窗口（从尾部逐页向上读，
# 最多 MAX_PAGES 页），读完后把视图恢复为跟随尾部。每页先切掉规则线以下的
# composer/footer，再把相邻页的重叠行去掉，因此 `-S` 的调用看到的是一份不
# 重复的历史。
full_history() {
	local sess="$1" max="${2:-24}" page prev="" i acc="" cut stale=0 new
	local -a pages=()
	# 流式中的页面每 0.1 s 都在变；翻页既读不到稳定历史，也会和尾部锚定
	# 打架。此时只返回当前屏，等回合结束再读历史。
	page="$(tmux capture-pane -t "$sess" -p)"
	# 运行中的实时区域：状态行（窄终端会截断成 `● Working… (12s · ↓ 90 tokens ·
	# esc …)`）、思考头 `● Thinking… · N toks`，或 `!` shell 的
	# `⎿ Running… (3s)`。任一出现都说明回合还在进行，翻页会和尾部锚定打架。
	if printf '%s\n' "$page" | grep -qE '^● [A-Z][a-z]+… \(|Thinking…|Running… \('; then
		printf '%s\n' "$page"
		return
	fi
	# 从**尾部**往上翻：`-S` 的调用几乎都是读最近的历史（最后一个回合、
	# 单元格、回执），从顶部向下翻要把整段会话翻完才能看到它们，在几十万行
	# 的 `!output` 上会把一次轮询拖成几分钟。翻到页数上限就停，最近的内容
	# 一定在。
	# C-End 是异步的：空闲会话在自动锚点（长答复首行）上，0.1 s 内不一定
	# 已经回尾；这时从锚点向上翻只会收集更旧的内容，最新的回执永远读不到。
	tmux send-keys -t "$sess" C-End
	sleep 0.6
	page="$(history_page "$sess")"
	pages=("$page")
	for ((i = 0; i < max; i++)); do
		prev="$page"
		tmux send-keys -t "$sess" PageUp
		sleep 0.1
		page="$(history_page "$sess")"
		[ "$page" = "$prev" ] && break
		# 小终端里 PageUp 一次只挪一行，中间的页可能整页为空（窗口停在段间
		# 空白），空页不算重复，继续翻。
		if [ -z "$page" ]; then
			continue
		fi
		pages=("$page" "${pages[@]}")
	done
	tmux send-keys -t "$sess" C-End
	sleep 0.15
	# 自顶向下拼接：每个较旧的页放在当前内容之前，去掉相邻页的重叠。
	for page in "${pages[@]}"; do
		if [ -z "$acc" ]; then
			acc="$page"
			continue
		fi
		# 全屏滚动时窗口顶部钉着当前提问的摘要行：它每页都重复，且会让
		# overlap_lines 以它为前缀而失配。它已经出现在 acc 里（最近一条
		# `❯ ` 行），比对前去掉。
		first_line="$(printf '%s\n' "$page" | head -1)"
		case "$first_line" in
		'❯ '*)
			last_prompt="$(printf '%s\n' "$acc" | grep '^❯ ' | tail -1)"
			if [ -n "$last_prompt" ] && [ "$first_line" = "$last_prompt" ]; then
				page="$(printf '%s\n' "$page" | tail -n +2)"
			fi
			;;
		esac
		new="$(comm -13 <(sort -u <<<"$acc") <(sort -u <<<"$page"))"
		if [ -z "$new" ]; then
			stale=$((stale + 1))
			[ "$stale" -ge 2 ] && break
		else
			stale=0
		fi
		cut="$(overlap_lines "$acc" "$page")"
		precut=0
		if [ "$cut" -eq 0 ]; then
			# 上一页的末尾可能是被窗口底边裁出的半行（表格行只画到一半）：
			# 它使后缀对不上，整页被当成新内容。去掉这行再试。
			acc_trimmed="$(printf '%s\n' "$acc" | sed '$d')"
			trim_cut="$(overlap_lines "$acc_trimmed" "$page")"
			if [ "$trim_cut" -gt 0 ]; then
				acc="$acc_trimmed"
				cut="$trim_cut"
			fi
		fi
		if [ "$cut" -eq 0 ] && [ "$(printf '%s\n' "$page" | wc -l)" -gt 1 ]; then
			# 页首常是窗口钉住的摘要行（或一页被窗口顶部裁出的半行）：它
			# 让整页前缀对不上 acc 的尾部，overlap 归零、整页重复。去掉页首
			# 再试一次；页首若已出现在 acc 里就一起丢掉。
			page_first="$(printf '%s\n' "$page" | head -1)"
			page_rest="$(printf '%s\n' "$page" | tail -n +2)"
			cut="$(overlap_lines "$acc" "$page_rest")"
			if [ "$cut" -gt 0 ]; then
				if printf '%s\n' "$acc" | grep -qxF -- "$page_first"; then
					page="$(printf '%s\n' "$page_rest" | awk -v cut="$cut" 'NR > cut')"
				else
					page="$(printf '%s\n%s' "$page_first" "$(printf '%s\n' "$page_rest" | awk -v cut="$cut" 'NR > cut')")"
				fi
				precut=1
			fi
		fi
		if [ "$precut" -eq 0 ]; then
			page="$(printf '%s\n' "$page" | awk -v cut="$cut" 'NR > cut')"
		fi
		acc="$(printf '%s\n%s' "$acc" "$page")"
	done
	printf '%s\n' "$acc"
}

# history_page SESSION — 当前屏的会话部分：框线（live region 的顶边）以上。
# 去掉全屏的滚动条 `▐`、滚动提示和行尾空白，相邻页的重叠比较才不会被这些
# 每页不同的 UI 标记打断。提示是右对齐的，可能和内容同处一行（4 行终端里
# 甚至只和 banner 同行），所以只剪掉提示本身，不能整行丢弃。单元格内部
# 的空行是内容（空源码行、单元格之间的分隔），必须保留；只丢掉页首页尾的
# 空白行，否则按行断言会把两个单元格连成一片。
#
# 实时区域（状态行、思考中、排队消息）在 composer 顶边**之上**，会被裁进
# “历史”。状态行每帧都在推进计时与 token，留着它每一页的尾部都不一样，
# overlap_lines 于是每页都失配、整页重复。尾部这些运行中的行也要丢掉。
history_page() {
	local sess="$1" first second
	# 翻页后立刻 capture 可能读到一帧正在写入的中间态（同一行的前半段），
	# 那一行会以残缺文本进入拼接结果、破坏 overlap。取两次，稳定了再用。
	first="$(tmux capture-pane -t "$sess" -p)"
	sleep 0.04
	second="$(tmux capture-pane -t "$sess" -p)"
	if [ "$first" != "$second" ]; then
		sleep 0.08
		second="$(tmux capture-pane -t "$sess" -p)"
	fi
	printf '%s\n' "$second" |
		sed 's/▐//g' |
		awk '
			# 规则线整行都是 `─`。不能写 `/^─{20,}$/`：mawk 在 byte-wise
			# C locale 下数不清多字节字符的量词（CI 容器正是这个环境），
			# 规则线认不出来，composer 和 footer 就会混进 `-S` 的“历史”。
			{ t = $0; if (gsub(/─/, "", t) >= 20 && t == "") exit }
			{
				if (sub(/[[:space:]]*(↓|↑) (Jump to latest message|[0-9]+ new) · Ctrl\+(End|Home)[[:space:]]*$/, "")) hinted = 1
				sub(/[[:space:]]+$/, "")
				lines[++n] = $0
			}
			END {
				# 状态行：`● Working… (12s · ↓ 90 tokens · esc …)` 一类。
				while (n > 0 && lines[n] ~ /^● [A-Z][a-z]+… \(/) n--
				while (n > 0 && lines[n] == "") n--
				# 从尾部**向上**翻页时，提示所在的最后一行是这一页最新的内容，
				# 且不在下一页（更旧的那页）里：丢掉它会留下一条缝，overlap
				# 反而整页失配。保留它（提示文本已剥掉），只清尾部空白。
				while (n > 0 && lines[n] == "") n--
				start = 1
				while (start <= n && lines[start] == "") start++
				for (i = start; i <= n; i++) print lines[i]
			}'
}

# overlap_lines OLD NEW — OLD 的尾部与 NEW 的头部最长重合多少行。
overlap_lines() {
	awk 'NR == FNR { old[++n] = $0; next } { new[++m] = $0 }
	     END {
	         k = 0
	         for (i = 1; i <= n && i <= m; i++) {
	             ok = 1
	             for (j = 1; j <= i; j++)
	                 if (old[n - i + j] != new[j]) { ok = 0; break }
	             if (ok) k = i
	         }
	         print k
	     }' <(printf '%s\n' "$1") <(printf '%s\n' "$2")
}

# ---------------------------------------------------------------------------
# Polling. The suite's rule: wait for the state, never sleep a fixed amount
# and hope — a fixed sleep races the 45ms-per-chunk stream on a fast machine
# and hangs on a slow one. Every timeout below is a CAP; a wait returns as
# soon as its condition holds.
# ---------------------------------------------------------------------------
# smoke_countdown SECONDS STEP → how many samples cover SECONDS, at least 1.
smoke_countdown() {
	awk -v total="$1" -v step="$2" 'BEGIN {
		n = int(total / step)
		if (n * step < total) n++
		if (n < 1) n = 1
		print n
	}'
}
smoke_ticks() { smoke_countdown "$1" "$SMOKE_POLL_INTERVAL"; }
# Split "capture opts -- grep opts" into the arrays SMOKE_CAP and SMOKE_GREP.
# The `--` is optional: without it, every argument is a grep option.
smoke_split_args() {
	SMOKE_CAP=()
	SMOKE_GREP=()
	local in_grep=0 arg
	for arg in "$@"; do
		if [ "$in_grep" -eq 0 ] && [ "$arg" = "--" ]; then
			in_grep=1
			continue
		fi
		if [ "$in_grep" -eq 1 ]; then
			SMOKE_GREP+=("$arg")
		else
			SMOKE_CAP+=("$arg")
		fi
	done
	if [ "$in_grep" -eq 0 ]; then
		SMOKE_GREP=(${SMOKE_CAP[@]+"${SMOKE_CAP[@]}"})
		SMOKE_CAP=()
	fi
}
# has CONTENT [grep options] PATTERN — does the captured text match?
#
# The content arrives as a here-string, never piped from printf: bash's
# printf writes a multi-line capture in several write()s, `grep -q` exits at
# its first match, and the writer's SIGPIPE then fails the pipeline under
# `pipefail` — an early match reported as a miss (and, in expect_lacks, a
# forbidden match let through).
has() {
	local content="$1"
	shift
	grep -q "$@" <<<"$content"
}
lacks() { ! has "$@"; }
# pane_has SESSION [capture opts --] [grep opts] PATTERN
pane_has() {
	local sess="$1"
	shift
	smoke_split_args "$@"
	pane "$sess" ${SMOKE_CAP[@]+"${SMOKE_CAP[@]}"} | grep -q "${SMOKE_GREP[@]}"
}
# poll SECONDS COMMAND [ARGS…] — rerun COMMAND until it succeeds (0) or the
# cap is reached (1).
poll() {
	local secs="$1" ticks tick
	shift
	ticks="$(smoke_ticks "$secs")"
	for ((tick = 0; tick < ticks; tick++)); do
		if "$@"; then
			return 0
		fi
		sleep "$SMOKE_POLL_INTERVAL"
	done
	return 1
}
# capture_step ARGS… — polling cadence for a pane capture. `-S` reads the app's
# whole window (C-End, PageUp pages, C-End again), tens of milliseconds per
# page; polling that every 30 ms starves the phase, so history waits step at
# 0.5 s while ordinary screen waits keep the fast cadence.
capture_step() {
	local arg
	for arg in "$@"; do
		[ "$arg" = "-S" ] && { printf '0.5\n'; return; }
	done
	printf '%s\n' "$SMOKE_POLL_INTERVAL"
}
# wait_for SECONDS SESSION [capture opts --] [grep opts] PATTERN — wait until
# the pane matches. Returns 1 on timeout.
wait_for() {
	local secs="$1" sess="$2" ticks tick step
	shift 2
	step="$(capture_step "$@")"
	ticks="$(smoke_countdown "$secs" "$step")"
	for ((tick = 0; tick < ticks; tick++)); do
		pane_has "$sess" "$@" && return 0
		sleep "$step"
	done
	return 1
}
# wait_pane SECONDS SESSION [capture opts --] [grep opts] PATTERN — like
# wait_for, but prints the final capture (matched or not) so the phase can
# assert on, and log, the frame that satisfied it.
wait_pane() {
	# The most common step in a phase: quietly confirm the teardown trap is
	# still installed (see the file header).
	smoke_reassert_trap
	local secs="$1" sess="$2" shot="" ticks tick step
	shift 2
	smoke_split_args "$@"
	step="$(capture_step "${SMOKE_CAP[@]+"${SMOKE_CAP[@]}"}")"
	ticks="$(smoke_countdown "$secs" "$step")"
	for ((tick = 0; tick < ticks; tick++)); do
		shot="$(pane "$sess" ${SMOKE_CAP[@]+"${SMOKE_CAP[@]}"})"
		if printf '%s\n' "$shot" | grep -q "${SMOKE_GREP[@]}"; then
			printf '%s\n' "$shot"
			return 0
		fi
		sleep "$step"
	done
	printf '%s\n' "$shot"
	return 1
}
# turn_is_idle SESSION — the current frame carries no "esc to interrupt"
# status clause. In full-screen the turn summary lives in the strip, not in
# the terminal scrollback, so this is the turn-end signal phases should wait
# on before reading history.
turn_is_idle() {
	# 运行中的状态行是 `● Working… (12s · ↓ 90 tokens · esc …)` 一类：动词
	# 后面是省略号加括号。思考阶段换成 `● Thinking… · N toks`，`!` shell
	# 换成 `⎿ Running… (3s)`——三种都算忙。窄终端连 `esc to` 都会截掉，
	# 所以认形状不认尾巴；回合结束后换成 `Pondered for 12s` 的回执行。
	! tmux capture-pane -t "$1" -p | grep -qE '^● [A-Z][a-z]+… \(|Thinking…|Running… \('
}
# wait_turn_idle SECONDS SESSION — wait until the running turn has stopped.
wait_turn_idle() {
	poll "$1" turn_is_idle "$2"
}

# wait_summaries SECONDS SESSION COUNT [capture opts] — wait until the pane
# holds COUNT committed turn summaries (rows opening with SUMMARY_RE), and
# print the capture: "the COUNTth turn settled", whatever verb it ended on.
# Returns 1 on timeout.
wait_summaries() {
	local secs="$1" sess="$2" want="$3" shot="" ticks tick step
	shift 3
	# 历史捕获要翻页：别按 50 ms 的普通轮询去翻 500 次。`-S` 时一秒一页，
	# 25 s 的上限最多 25 页。
	step="$SMOKE_POLL_INTERVAL"
	if [[ " $* " == *" -S "* ]]; then
		step=1.0
	fi
	ticks="$(smoke_countdown "$secs" "$step")"
	for ((tick = 0; tick < ticks; tick++)); do
		shot="$(pane "$sess" "$@")"
		if [ "$(printf '%s\n' "$shot" | grep -cE "^$SUMMARY_RE")" -ge "$want" ]; then
			printf '%s\n' "$shot"
			return 0
		fi
		sleep "$step"
	done
	printf '%s\n' "$shot"
	return 1
}
# wait_settled SECONDS SESSION [capture opts --] [grep opts] PATTERN — wait
# until the pane matches AND has stopped changing (two equal samples 0.2s
# apart), then print it: the settled layout after a reply, not a mid-stream
# frame.
wait_settled() {
	local secs="$1" sess="$2" before="" now="" ticks tick step
	shift 2
	smoke_split_args "$@"
	step="$(capture_step "${SMOKE_CAP[@]+"${SMOKE_CAP[@]}"}")"
	ticks="$(smoke_countdown "$secs" "$step")"
	for ((tick = 0; tick < ticks; tick++)); do
		now="$(pane "$sess" ${SMOKE_CAP[@]+"${SMOKE_CAP[@]}"})"
		if printf '%s\n' "$now" | grep -q "${SMOKE_GREP[@]}" && [ "$now" = "$before" ]; then
			printf '%s\n' "$now"
			return 0
		fi
		before="$now"
		sleep "$step"
	done
	printf '%s\n' "$now"
	return 1
}
# wait_file SECONDS FILE [grep opts] PATTERN — wait until FILE exists and
# matches.
wait_file() {
	local secs="$1" file="$2" ticks tick
	shift 2
	ticks="$(smoke_ticks "$secs")"
	for ((tick = 0; tick < ticks; tick++)); do
		if [ -f "$file" ] && grep -q "$@" "$file"; then
			return 0
		fi
		sleep "$SMOKE_POLL_INTERVAL"
	done
	return 1
}
# wait_gone SECONDS SESSION — wait for the session's app to exit.
wait_gone() {
	local secs="$1" sess="$2" ticks tick
	ticks="$(smoke_ticks "$secs")"
	for ((tick = 0; tick < ticks; tick++)); do
		if ! tmux has-session -t "$sess" 2>/dev/null; then
			return 0
		fi
		sleep "$SMOKE_POLL_INTERVAL"
	done
	return 1
}

# ---------------------------------------------------------------------------
# Assertions. Each records a failure and keeps going rather than aborting:
# the message is the diagnosis, the pane dump above it the evidence.
# ---------------------------------------------------------------------------
# expect_has CONTENT [grep opts] PATTERN MESSAGE
expect_has() {
	local content="$1" msg="${!#}"
	local -a checks=("${@:2:$#-2}")
	grep -q "${checks[@]}" <<<"$content" || fail "$msg"
}
# expect_lacks CONTENT [grep opts] PATTERN MESSAGE
expect_lacks() {
	local content="$1" msg="${!#}"
	local -a checks=("${@:2:$#-2}")
	if grep -q "${checks[@]}" <<<"$content"; then
		fail "$msg"
	fi
	return 0
}
# expect_eq ACTUAL EXPECTED MESSAGE
expect_eq() { [ "$1" = "$2" ] || fail "$3 (got '$1', expected '$2')"; }
# expect_ne ACTUAL UNWANTED MESSAGE
expect_ne() { [ "$1" != "$2" ] || fail "$3 (got '$1')"; }
# expect_file_has FILE [grep opts] PATTERN MESSAGE
expect_file_has() {
	local file="$1" msg="${!#}"
	local -a checks=("${@:2:$#-2}")
	grep -q "${checks[@]}" "$file" 2>/dev/null || fail "$msg"
}
# expect_file_lacks FILE [grep opts] PATTERN MESSAGE — a missing file lacks
# everything.
expect_file_lacks() {
	local file="$1" msg="${!#}"
	local -a checks=("${@:2:$#-2}")
	if grep -q "${checks[@]}" "$file" 2>/dev/null; then
		fail "$msg"
	fi
	return 0
}

# Exactly one input box on a captured screen means: one bare prompt row (the
# composer's `❯`; capture-pane trims trailing blanks, and echoed messages
# read `❯ text`), two horizontal rules (the box frame), one session footer.
# Stale phantom boxes add extras of each. (`(─)+` groups the multibyte rule
# character so the repeat applies to the whole UTF-8 sequence even in a
# byte-wise C locale.)
count_bare_prompts() { printf '%s\n' "$1" | grep -cE -e '^❯[[:space:]]*$'; }
count_rules() { printf '%s\n' "$1" | grep -cE -e '^(─)+$'; }
# count_footers PANE — how many frames carry the stub model's footer line.
# 页脚是两行后模型名带 ✻ 前缀且不再与工作目录同行，标记随之一并换掉。
count_footers() { printf '%s\n' "$1" | grep -cF -e '✻ dummy_model_name'; }
count_msg_lines() { printf '%s\n' "$1" | grep -cF -e "❯ $2"; }
# The committed turn summaries in a capture, whatever verbs they wear.
count_summaries() { printf '%s\n' "$1" | grep -cE -e "^$SUMMARY_RE"; }
