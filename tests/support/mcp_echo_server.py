#!/usr/bin/env python3
"""Minimal stdio MCP server used by the zeroth-mcp integration tests.

Speaks newline-delimited JSON-RPC 2.0 on stdio, enough of the MCP
protocol for a client handshake plus tools/list and tools/call:

- ``echo``   — read-only tool that returns its `text` argument.
- ``write``  — not read-only; appends its `text` argument back.
- ``boom``   — always fails with `isError: true`.

Run: ``python3 tests/support/mcp_echo_server.py``
"""

import json
import sys

TOOLS = [
    {
        "name": "echo",
        "description": "Echo the given text back.",
        "inputSchema": {
            "type": "object",
            "properties": {"text": {"type": "string"}},
            "required": ["text"],
        },
        "annotations": {"readOnlyHint": True},
    },
    {
        "name": "write",
        "description": "Write the given text (not read-only).",
        "inputSchema": {
            "type": "object",
            "properties": {"text": {"type": "string"}},
            "required": ["text"],
        },
        "annotations": {"readOnlyHint": False},
    },
    {
        "name": "boom",
        "description": "Always report an error.",
        "inputSchema": {"type": "object", "properties": {}},
    },
]


def reply(msg_id, result):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": msg_id, "result": result}) + "\n")
    sys.stdout.flush()


def reply_error(msg_id, code, message):
    sys.stdout.write(
        json.dumps(
            {"jsonrpc": "2.0", "id": msg_id, "error": {"code": code, "message": message}}
        )
        + "\n"
    )
    sys.stdout.flush()


def call_tool(name, args):
    if name == "echo":
        return {"content": [{"type": "text", "text": args.get("text", "")}]}
    if name == "write":
        return {"content": [{"type": "text", "text": f"wrote: {args.get('text', '')}"}]}
    if name == "boom":
        return {"content": [{"type": "text", "text": "it broke"}], "isError": True}
    return None


def main() -> int:
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        method = msg.get("method", "")
        msg_id = msg.get("id")
        if method == "initialize":
            reply(
                msg_id,
                {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "echo-fixture", "version": "0.1.0"},
                },
            )
        elif method == "notifications/initialized":
            continue
        elif method == "tools/list":
            reply(msg_id, {"tools": TOOLS})
        elif method == "tools/call":
            params = msg.get("params", {})
            result = call_tool(params.get("name", ""), params.get("arguments") or {})
            if result is None:
                reply_error(msg_id, -32602, f"unknown tool: {params.get('name')}")
            else:
                reply(msg_id, result)
        elif msg_id is not None:
            reply_error(msg_id, -32601, f"method not found: {method}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
