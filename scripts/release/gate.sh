#!/usr/bin/env bash
# scripts/release/gate.sh — a release is built only from a commit whose CI
# passed.
#
#   scripts/release.sh gate [REPO] [COMMIT]           # COMMIT defaults to HEAD
#   scripts/release.sh gate --sha COMMIT --token-var CNB_TOKEN_FILE
#   scripts/release.sh gate --inspect CHECKS.json [RUNS.json]
#
# A push to main already runs CI (gate, smoke, macOS, the release tooling).
# The release workflow used to run those same jobs a second time for one
# commit. It now reads their result instead: `inspect` is the pure rule over
# the GitHub checks API's answer — the required jobs must each be `success`
# for this exact commit, and a release is refused when one failed, is still
# running, or has no run at all.
#
#   fmt · clippy · test · doc      required
#   clippy · test · doc (macOS)    required
#   smoke suite (tmux)             required
#   release tooling                required
#   clipboard (X11), clipboard (macOS pasteboard), smoke readers (BSD sed)
#                                  reported, not gating
#
# The `inspect` form reads a saved checks answer (a workflow-runs answer may
# be given beside it, so a job still queued is `pending`, not `missing`) and
# prints one `<name><TAB><state>` line per job. The remote form fetches those
# answers with curl; `--token-var NAME` reads the token from the file NAME
# holds (a workflow passes `CNB_TOKEN_FILE`, so the value never reaches a
# command line). See docs/ops/release.md.
set -euo pipefail
# shellcheck source-path=SCRIPTDIR
# shellcheck source=lib.sh
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/lib.sh"

api="${CNB_API_ENDPOINT:-${CNB_API_URL:-https://api.cnb.cool}}"
repo=""
ref=""
sha=""
inspect=""
runs=""
token_var=""
while [ $# -gt 0 ]; do
	case "$1" in
	--inspect)
		inspect="$2"
		shift 2
		;;
	--runs)
		runs="$2"
		shift 2
		;;
	--sha)
		sha="$2"
		shift 2
		;;
	--token-var)
		token_var="$2"
		shift 2
		;;
	-h | --help)
		sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//'
		exit 0
		;;
	-*) die "gate: unknown option $1" ;;
	*)
		if [ -z "$repo" ]; then
			repo="$1"
		elif [ -z "$ref" ]; then
			ref="$1"
		else
			die "gate: unexpected argument $1"
		fi
		shift
		;;
	esac
done

# The pure rule: one `<name><TAB><state>` line per gate job, `state` one of
# `success | failure | pending | missing`.
#
# A job may appear more than once in the answer (a workflow re-run, a
# previous attempt): the latest attempt is its state — a failed run re-run
# green passes; a success re-run still running does not. A required job with no check at all is `missing` — except while a
# workflow run for the commit is itself queued/in progress, when it is
# `pending`: its job simply has not been created yet.
inspect() {
	python3 - "$1" "${2:-}" <<'PY'
import json
import sys

CHECKS_PATH, RUNS_PATH = sys.argv[1], sys.argv[2]
REQUIRED = [
    "fmt · clippy · test · doc",
    "clippy · test · doc (macOS)",
    "smoke suite (tmux)",
    "release tooling",
]
REPORTED = ["smoke readers (BSD sed)", "clipboard (X11)", "clipboard (macOS pasteboard)"]
SUCCESS = {"success", "skipped", "neutral"}


def load(path):
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)


def named(data):
    """Every check in either shape the API answers with."""
    if isinstance(data, list):
        return data
    for key in ("check_runs", "workflow_runs"):
        if key in data:
            return data[key]
    return []


def state_of(check):
    if (check.get("status") or "completed") != "completed":
        return "pending"
    return "success" if (check.get("conclusion") or "") in SUCCESS else "failure"


def pick(states):
    # The latest attempt is the job's state: a failed run re-run green is a
    # pass, and a success re-run that is still going is not proof any more.
    for wanted in ("success", "pending", "failure"):
        if wanted in states:
            return wanted
    return ""


checks = named(load(CHECKS_PATH))
by_name = {}
for check in checks:
    name = check.get("name", "")
    by_name.setdefault(name, []).append(state_of(check))

delayed = []
if RUNS_PATH:
    delayed = [
        run.get("name", "")
        for run in named(load(RUNS_PATH))
        if (run.get("status") or "") != "completed"
    ]

for name in REQUIRED:
    state = pick(by_name.get(name, []))
    if not state:
        state = "pending" if delayed else "missing"
    print(f"{name}\t{state}")
for name in REPORTED:
    if name in by_name:
        print(f"reported\t{name}\t{pick(by_name[name])}")
PY
}

# 把 CNB 的构建历史记录转成 inspect 能读的 <name><TAB><state> 行。
# 状态映射在 python 里完成，和 inspect 一样：纯规则要能在没有 curl 的 fixture
# 测试里单独验证。
cnb_checks() {
	python3 - "$1" <<'PY'
import json, sys
with open(sys.argv[1], encoding='utf-8') as f:
    data = json.load(f)
if isinstance(data, dict):
    data = data.get('builds') or data.get('list') or data.get('data') or []
SUCCESS = {'success', 'successful', 'passed', 'skipped', 'neutral'}
RUNNING = {'running', 'queued', 'in_progress', 'pending', 'waiting'}
def state(run):
    status = str(run.get('status') or '').lower()
    outcome = str(run.get('conclusion') or run.get('result') or '').lower()
    if status in RUNNING:
        return 'pending'
    if status == 'success' or outcome in SUCCESS:
        return 'success'
    return 'failure'
for run in data:
    name = run.get('name') or run.get('title') or ''
    if name:
        print(f'{name}\t{state(run)}')
PY
}

# 把 inspect 产生的行读成结论：required 必须 success，reported 只提示。
decide() {
	local rows="$1" tab failed=0 waiting=0 first second third
	tab="$(printf '\t')"
	while IFS="$tab" read -r first second third; do
		[ -n "$first" ] || continue
		if [ "$first" = reported ]; then
			case "$third" in
			success) ok "$second (reported)" ;;
			*) warn "$second (reported): $(printf '%s' "$third" | tr '[:upper:]' '[:lower:]')" ;;
			esac
			continue
		fi
		[ -n "$second" ] || continue
		case "$second" in
		success) ok "$first" ;;
		pending) warn "$first: still running"; waiting=1 ;;
		missing) fail "$first: no CI evidence"; failed=1 ;;
		*) fail "$first: $(printf '%s' "$second" | tr '[:upper:]' '[:lower:]')"; failed=1 ;;
		esac
	done <<<"$rows"
	if [ "$waiting" -eq 1 ]; then
		fail "CI for this commit has not finished — wait for it rather than build on it"
		failed=1
	fi
	[ "$failed" -eq 0 ] || die "release gate: required checks did not pass"
}

if [ -n "$inspect" ]; then
	[ -f "$inspect" ] || die "gate --inspect: no file at $inspect"
	if [ -n "$runs" ] && [ ! -f "$runs" ]; then
		die "gate --runs: no file at $runs"
	fi
	rows="$(inspect "$inspect" "$runs")"
	decide "$rows"
	ok "release gate passed"
	exit
fi

[ -n "$repo" ] || repo="$(repo_slug)"
if [ -z "$sha" ]; then
	sha="$ref"
fi
if [ -z "$sha" ]; then
	sha="$(git -C "$RELEASE_ROOT" rev-parse HEAD 2>/dev/null)" ||
		die "gate: not in a git checkout — give a COMMIT"
fi

if [ -n "$token_var" ]; then
	token_file="${!token_var:-}"
	if [ -z "$token_file" ] || [ ! -f "$token_file" ]; then
		die "gate: \$$token_var does not name a file holding the token"
	fi
	token="$(cat "$token_file")"
fi
[ -n "$token" ] || token="${CNB_TOKEN:-}"
[ -n "$token" ] || die "gate: no CNB token — set CNB_TOKEN, or --token-var NAME naming the file that holds it"
command -v curl >/dev/null 2>&1 || die "gate: curl is not installed"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
printf 'header = "Authorization: Bearer %s"\n' "$token" >"$work/curlrc"
chmod 600 "$work/curlrc"
curl -fsS --config "$work/curlrc" -H 'Accept: application/json' \
	"$api/$repo/-/build/logs?sha=$sha&page=1&page_size=100" >"$work/builds" ||
	die "gate: could not read CNB build history for $repo@$sha"

cnb_checks "$work/builds" >"$work/checks" || die "gate: malformed build history"
runs_file="$work/runs"
printf '[]\n' >"$runs_file"
rows="$(inspect "$work/checks" "$runs_file")"
decide "$rows"
ok "release gate passed"
