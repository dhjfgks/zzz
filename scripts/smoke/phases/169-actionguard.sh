#!/usr/bin/env bash
# Phase 169 — the action guard continues a promised-but-not-acted turn, yields
# to a mid-turn steer, and stays silent when Esc cancels the same turn.

. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
smoke_begin

# A real backend behind a stub chat-completions server (docs/architecture/
# unfinished-replies.md). Three scenes:
#
#   1. fix smoke169 stall — the model reads one file, then answers with
#      "现在直接修…" and no edit. The guard must ask once more with the
#      `No action yet` note; the next request carries it and the turn recovers.
#   2. fix smoke169 steer — the same promise, but the user steers "先别改，
#      解释一下" while it streams. The guard must deliver that message instead
#      of the synthetic note; the next request's last message is the steer.
#   3. fix smoke169 esc — the same promise, then Esc. The guard must send
#      nothing: no continuation, no note, no delivered steer.
#
# The stub logs every request with the scene it answered and whether the guard
# note / the steer was present.
guard_sess="${S}_actionguard"
guard_dir="$(work_dir actionguard)"
guard_log="$SMOKE_TMP/actionguard.log"
guard_target="$guard_dir/guard-target.rs"
guard_port="$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')"
printf 'fn guard_fixture() {}\n// SMOKE169 TOOL RESULT\n' >"$guard_target"

python3 - "$guard_port" "$guard_log" "$guard_target" <<'PY' &
import json, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, LOG, TARGET = int(sys.argv[1]), sys.argv[2], sys.argv[3]
write_lock = threading.Lock()
TITLE_SYSTEM = "Summarize the conversation topic"
NOTE = "without an `edit`"
STEER = "先别改"

def as_text(message):
    content = message.get("content")
    if isinstance(content, list):
        return " ".join(p.get("text", "") for p in content if isinstance(p, dict))
    return content or ""

def delta(**fields):
    return {"choices": [{"delta": fields}]}

def done(reason):
    return {"choices": [{"delta": {}, "finish_reason": reason}]}

def is_title_call(messages):
    return bool(messages) and messages[0].get("role") == "system" \
        and TITLE_SYSTEM in as_text(messages[0])

class Stub(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        self.wire(200, b'{"object":"list","data":[{"id":"stub-model"}]}', "application/json")

    def sse(self, frames):
        return ("".join("data: %s\n\n" % json.dumps(f) for f in frames)
                + "data: [DONE]\n\n").encode()

    def wire(self, status, data, kind):
        self.send_response(status)
        self.send_header("content-type", kind)
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
        self.wfile.flush()

    def begin_stream(self):
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("transfer-encoding", "chunked")
        self.end_headers()

    def chunk(self, payload):
        self.wfile.write(b"%x\r\n%s\r\n" % (len(payload), payload))
        self.wfile.flush()

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length") or 0)).decode())
        messages = body.get("messages", [])
        if is_title_call(messages):
            self.wire(200, self.sse([delta(content="Action guard demo"), done("stop")]),
                      "text/event-stream")
            return

        transcript = "\n".join(as_text(m) for m in messages)
        # The session carries earlier scenes too: only the newest prompt and
        # what follows it belong to this request.
        scene, at = "", -1
        for name in ("stall", "steer", "esc", "queue"):
            found = transcript.rfind("smoke169 " + name)
            if found > at:
                at, scene = found, name
        tail = transcript[at:] if at >= 0 else transcript
        note = NOTE in tail
        steered = STEER in tail
        tool_done = "SMOKE169 TOOL RESULT" in tail
        first = "smoke169 first" in tail
        middle = "smoke169 middle" in tail
        third = "smoke169 third" in tail
        with write_lock, open(LOG, "a") as sink:
            sink.write(json.dumps({
                "scene": scene,
                "tool_done": tool_done,
                "note": note,
                "steer": steered,
                "first": first,
                "middle": middle,
                "third": third,
                "last": as_text(messages[-1]) if messages else "",
            }) + "\n")

        if not tool_done:
            args = json.dumps({"path": TARGET})
            self.wire(200, self.sse([
                delta(role="assistant", tool_calls=[{
                    "index": 0,
                    "id": "call_169_1",
                    "type": "function",
                    "function": {"name": "read", "arguments": args},
                }]),
                done("tool_calls"),
            ]), "text/event-stream")
            return

        if note or steered:
            answer = "smoke169 recovered after " + ("note" if note else "steer")
            self.wire(200, self.sse([delta(content=answer), done("stop")]),
                      "text/event-stream")
            return

        if scene == "queue" and (first or third):
            self.wire(200, self.sse([delta(content="smoke169 recovered after queue"), done("stop")]),
                      "text/event-stream")
            return

        # The promise: split into two chunks so the user has time to steer (or
        # press Esc, or manage /queue) while the turn is visibly streaming.
        self.begin_stream()
        try:
            self.chunk(("data: %s\n\n" % json.dumps(
                delta(content="现在直接修 smoke169 now fixing — "))).encode())
            time.sleep(8 if scene in ("esc", "queue") else 0.8)
            self.chunk(("data: %s\n\n" % json.dumps(
                delta(content="先看一处就改。"))).encode())
            self.chunk(("data: %s\n\n" % json.dumps(done("stop"))).encode())
            self.chunk(b"data: [DONE]\n\n")
            self.wfile.write(b"0\r\n\r\n")
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            # Esc dropped the connection mid-promise; that is the point.
            pass

    def log_message(self, *_ignored):
        return

ThreadingHTTPServer(("127.0.0.1", PORT), Stub).serve_forever()
PY
stub_pid=$!
smoke_on_exit kill "$stub_pid"

guard_ready() {
	python3 -c "import socket, sys; s = socket.socket(); s.settimeout(0.2); sys.exit(0 if s.connect_ex(('127.0.0.1', $guard_port)) == 0 else 1)"
}
poll 5 guard_ready || fail "the stub server never started listening"

guard_cfg="$SMOKE_TMP/providers169.toml"
cat >"$guard_cfg" <<EOF
[providers.stub]
name = "Stub"

[providers.stub.kwargs]
api_base = "http://127.0.0.1:$guard_port/v1"
EOF
guard_app="env NO_PROXY=127.0.0.1 no_proxy=127.0.0.1 $CFG_ENV_NOHIST ZEROTH_PERMISSIONS=0 ZEROTH_PROVIDERS_FILE=$guard_cfg ZEROTH_PROVIDER=stub ZEROTH_MODEL=stub-model STUB_API_KEY=stand-in $BIN_ABS"

scene_count() {
	python3 - "$guard_log" "$1" <<'PY'
import json, sys
rows = [json.loads(line) for line in open(sys.argv[1]) if line.strip()]
print(sum(1 for row in rows if row.get("scene") == sys.argv[2]))
PY
}
scene_flag() {
	python3 - "$guard_log" "$1" "$2" <<'PY'
import json, sys
rows = [json.loads(line) for line in open(sys.argv[1]) if line.strip()]
print(sum(1 for row in rows if row.get("scene") == sys.argv[2] and row.get(sys.argv[3])))
PY
}

launch -c "$guard_dir" "$guard_sess" 100 34 "$guard_app"

# ---- 1. a promise with no edit is continued -------------------------------
submit "$guard_sess" "fix smoke169 stall"
stall_pane="$(wait_pane 30 "$guard_sess" -F "smoke169 recovered after note")" ||
	fail "the stalled turn never recovered from the No action yet continuation"
stall_pane="$(wait_summaries 10 "$guard_sess" 1 -S -200)" || fail "the stalled turn never settled"
dump "a promised edit, continued by the guard" "$stall_pane"

note "a promise with no edit earns one continuation carrying the No action yet note"
expect_eq "$(scene_count stall)" "3" "expected tool, promise, and continued requests for the stall scene"
expect_eq "$(scene_flag stall note)" "1" "the continued request did not carry the No action yet note"
expect_lacks "$stall_pane" -F "No action yet" "the continuation leaked into the inline view"
keys "$guard_sess" C-o
stall_transcript="$(wait_pane 5 "$guard_sess" -F "No action yet")" ||
	fail "the Ctrl+O transcript does not show the No action yet continuation"
dump "the Ctrl+O transcript of the continued turn" "$stall_transcript"
stall_flat="$(printf '%s' "$stall_transcript" | tr '\n' ' ' | tr -s ' ')"
expect_has "$stall_flat" -F "without an \`edit\`" \
	"the transcript does not show the note the model read"
keys "$guard_sess" C-o
wait_for 5 "$guard_sess" -F "stub-model" || fail "Ctrl+O did not return to the conversation"

# ---- 2. a steer during the promise replaces the synthetic note ------------
submit "$guard_sess" "fix smoke169 steer"
wait_pane 30 "$guard_sess" -F "smoke169 now fixing" ||
	fail "the steer scene never started its promised reply"
type_text "$guard_sess" "先别改，解释一下"
keys "$guard_sess" Enter
steer_pane="$(wait_pane 30 "$guard_sess" -F "smoke169 recovered after steer")" ||
	fail "the steered turn never recovered"
steer_pane="$(wait_summaries 10 "$guard_sess" 2 -S -260)" || fail "the steered turn never settled"
dump "a steer at a promised completion, delivered in-turn" "$steer_pane"

note "a pending steer is delivered instead of the No action yet note"
expect_eq "$(scene_flag steer steer)" "1" "the continued request did not carry the user's steer"
expect_eq "$(scene_flag steer note)" "0" "the synthetic note was added even though the user steered"
expect_has "$steer_pane" -F "❯ 先别改，解释一下" "the steer never became a user bubble"

# ---- 3. Esc during the promise sends no guard continuation ----------------
submit "$guard_sess" "fix smoke169 esc"
wait_pane 30 "$guard_sess" -F "smoke169 now fixing" ||
	fail "the Esc scene never started its promised reply"
keys "$guard_sess" Escape
esc_pane="$(wait_pane 15 "$guard_sess" -F "Conversation interrupted")" ||
	fail "Esc did not interrupt the promised turn"
dump "Esc during the promise" "$esc_pane"

note "Esc cancels the turn before the guard can continue it"
expect_eq "$(scene_flag esc note)" "0" "the guard continued a turn the user cancelled"
expect_lacks "$esc_pane" -F "No action yet" "a cancelled turn showed the guard note"

# ---- 4. /queue cancels the middle steer; the rest reach the model ----------
submit "$guard_sess" "fix smoke169 queue"
wait_pane 30 "$guard_sess" -F "smoke169 now fixing" ||
	fail "the queue scene never started its promised reply"
submit "$guard_sess" "smoke169 first"
submit "$guard_sess" "smoke169 middle"
submit "$guard_sess" "smoke169 third"
submit "$guard_sess" "/queue"
wait_pane 10 "$guard_sess" -F "Pending messages" ||
	fail "/queue did not open the pending-message manager"
keys "$guard_sess" Down
keys "$guard_sess" x
keys "$guard_sess" Escape
wait_pane 30 "$guard_sess" -F "smoke169 recovered after queue" ||
	fail "the queue-managed turn never recovered"
queue_pane="$(pane "$guard_sess" -S -300)"
dump "three steers, the middle cancelled from /queue" "$queue_pane"

note "/queue cancels the middle steer; the other two still reach the model"
expect_eq "$(scene_flag queue first)" "1" "the first steer was not delivered"
expect_eq "$(scene_flag queue middle)" "0" "the cancelled middle steer reached the model"
expect_eq "$(scene_flag queue third)" "1" "the third steer was not delivered"
expect_has "$queue_pane" -F "❯ smoke169 first" "the first steer never became a user bubble"
expect_has "$queue_pane" -F "❯ smoke169 third" "the third steer never became a user bubble"
expect_lacks "$queue_pane" -F "❯ smoke169 middle" "the cancelled middle steer became a user bubble"

tmux kill-session -t "$guard_sess" 2>/dev/null
