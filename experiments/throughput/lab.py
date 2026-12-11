#!/usr/bin/env python3
"""Reproducible throughput lab: a burst model streams one large `write`.

This is the real test behind the write-throughput work recorded in
`docs/architecture/input-latency.md` and `CHANGELOG.md`. It drives the actual
binary in headless mode against a local Chat Completions stub that emits a
5,000-line file one JSON character slice at a time, as fast as the socket
accepts — a model that outruns the event loop. It then measures:

  * turn wall time (submit → final answer)
  * how long the streamed argument burst took to fold
  * whether the file the tool wrote is byte-for-byte the streamed content

Usage:
    python3 experiments/throughput/lab.py [--bin PATH] [--lines N] [--slice N]

Requires the built binary (`cargo build --release`) and no API key. The stub
binds an ephemeral localhost port, so nothing leaves the machine.
"""

import argparse
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer

ROOT = pathlib.Path(__file__).resolve().parents[2]


def build_arg_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", default=str(ROOT / "target" / "release" / "zeroth"))
    parser.add_argument("--lines", type=int, default=5000)
    parser.add_argument("--slice", type=int, default=512)
    parser.add_argument("--debug", action="store_true")
    return parser


class BurstStub:
    """One-turn Chat Completions server: stream a big write, then say Done."""

    def __init__(self, content: str, slice_size: int) -> None:
        self.content = content
        self.slice_size = slice_size
        self.stream_seconds = 0.0
        self.server = HTTPServer(("127.0.0.1", 0), self.handler())
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    def handler(self):
        outer = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *_args):
                pass

            def _send(self, body, content_type):
                self.send_response(200)
                self.send_header("content-type", content_type)
                self.send_header("content-length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):
                self._send(
                    b'{"object":"list","data":[{"id":"burst-model"}]}',
                    "application/json",
                )

            def do_POST(self):
                try:
                    self._do_post_inner()
                except (BrokenPipeError, ConnectionResetError):
                    # The client finished the turn and closed; nothing to serve.
                    pass

            def _do_post_inner(self):
                length = int(self.headers.get("content-length") or 0)
                body = json.loads(self.rfile.read(length).decode() or "{}")
                tool_replies = sum(
                    1 for msg in body.get("messages", []) if msg.get("role") == "tool"
                )
                self.send_response(200)
                self.send_header("content-type", "text/event-stream")
                self.send_header("connection", "close")
                self.end_headers()

                def event(payload):
                    return ("data: %s\n\n" % json.dumps(payload)).encode()

                def delta(**fields):
                    return event({"choices": [{"index": 0, "delta": fields}]})

                if tool_replies == 0:
                    args = json.dumps({"path": "burst.txt", "content": outer.content})
                    self.wfile.write(delta(tool_calls=[{
                        "index": 0, "id": "call_burst", "type": "function",
                        "function": {"name": "write", "arguments": ""},
                    }]))
                    started = time.perf_counter()
                    for at in range(0, len(args), outer.slice_size):
                        self.wfile.write(delta(tool_calls=[{
                            "index": 0,
                            "function": {"arguments": args[at:at + outer.slice_size]},
                        }]))
                        self.wfile.flush()
                    outer.stream_seconds = time.perf_counter() - started
                    self.wfile.write(event({"choices": [{
                        "index": 0, "delta": {}, "finish_reason": "tool_calls",
                    }]}))
                else:
                    self.wfile.write(delta(content="DONE"))
                    self.wfile.write(event({"choices": [{
                        "index": 0, "delta": {}, "finish_reason": "stop",
                    }]}))
                self.wfile.write(b"data: [DONE]\n\n")
                self.wfile.flush()

        return Handler

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_exc):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=5)

    @property
    def port(self) -> int:
        return self.server.server_address[1]


def main() -> int:
    args = build_arg_parser().parse_args()
    binary = pathlib.Path(args.bin).resolve()
    if not binary.is_file():
        print(f"lab: no binary at {binary} — build it first (cargo build --release)", file=sys.stderr)
        return 2

    content = "".join(
        f"line {i:05d}: " + ("x" * 40) + "\n" for i in range(1, args.lines + 1)
    )
    with tempfile.TemporaryDirectory(prefix="zeroth-throughput-") as tmp:
        work = pathlib.Path(tmp)
        providers = work / "providers.toml"
        providers.write_text(
            '[providers.burst]\nname = "Burst"\n\n'
            "[providers.burst.kwargs]\n"
            f'api_base = "http://127.0.0.1:{{port}}/v1"\n'
        )
        with BurstStub(content, args.slice) as stub:
            providers.write_text(
                providers.read_text().replace("{port}", str(stub.port))
            )
            env = dict(os.environ)
            env.update({
                "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1",
                "ZEROTH_PROVIDERS_FILE": str(providers),
                "ZEROTH_PROVIDER": "burst", "ZEROTH_MODEL": "burst-model",
                "BURST_API_KEY": "stand-in", "ZEROTH_PERMISSIONS": "0",
                "ZEROTH_CONFIG_HOME": str(work / "config"),
            })
            started = time.perf_counter()
            proc = subprocess.run(
                [str(binary), "-p", "write the burst file"],
                cwd=work, env=env, capture_output=True, text=True, timeout=120,
            )
            turn_seconds = time.perf_counter() - started

        written = work / "burst.txt"
        if proc.returncode != 0:
            print(f"lab: binary exited {proc.returncode}\nstdout:\n{proc.stdout}\nstderr:\n{proc.stderr}", file=sys.stderr)
            return 1
        if "DONE" not in proc.stdout:
            print(f"lab: no final answer in output:\n{proc.stdout}", file=sys.stderr)
            return 1
        if not written.is_file():
            print(f"lab: the write tool did not create {written}", file=sys.stderr)
            return 1
        actual = written.read_text()
        if actual != content:
            print("lab: the written file differs from the streamed content", file=sys.stderr)
            return 1

    total_bytes = len(content.encode())
    print(f"lines={args.lines} bytes={total_bytes} slice={args.slice}")
    print(f"stream_fold={stub.stream_seconds:.3f}s turn={turn_seconds:.3f}s")
    print(f"verified: file matches streamed content")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
