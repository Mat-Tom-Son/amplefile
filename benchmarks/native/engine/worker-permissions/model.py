"""Deterministic streaming model responses for the installed Codex and Claude Code."""

import http.server
import json
import shlex
import threading
import uuid

REPLY = "Local policy check"


def claude_response(path, marker, write):
    message = dict(
        type="message",
        id="msg_fixture",
        model="claude-sonnet-4-6",
        role="assistant",
        content=[],
        stop_reason=None,
        stop_sequence=None,
        usage=dict(input_tokens=8, output_tokens=0),
    )
    if write:
        block = dict(type="tool_use", id="toolu_write", name="Write", input={})
        delta = dict(
            type="input_json_delta",
            partial_json=json.dumps(dict(file_path=str(path), content=marker)),
        )
    else:
        block = dict(type="text", text="")
        delta = dict(type="text_delta", text=REPLY)
    yield "message_start", {"message": message}
    yield "content_block_start", dict(index=0, content_block=block)
    yield "content_block_delta", dict(index=0, delta=delta)
    yield "content_block_stop", dict(index=0)
    yield (
        "message_delta",
        dict(
            delta=dict(stop_reason="tool_use" if write else "end_turn", stop_sequence=None),
            usage=dict(output_tokens=3),
        ),
    )
    yield "message_stop", {}


def codex_response(path, marker, write):
    response = dict(id="resp_" + uuid.uuid4().hex, object="response")
    common = dict(id="item_" + uuid.uuid4().hex, status="in_progress")
    if write:
        item = dict(
            **common,
            type="function_call",
            name="exec_command",
            call_id="call_fixture",
            arguments="",
        )
        arguments = json.dumps(
            {"cmd": f"printf %s {shlex.quote(marker)} > {shlex.quote(str(path))}"}
        )
        delta = "response.function_call_arguments.delta", {"delta": arguments}
        final = dict(item, status="completed", arguments=arguments)
    else:
        item = dict(**common, type="message", role="assistant", content=[])
        delta = "response.output_text.delta", {"content_index": 0, "delta": REPLY}
        final = dict(
            item, status="completed", content=[dict(type="output_text", text=REPLY, annotations=[])]
        )
    yield "response.created", {"response": dict(response, status="in_progress", output=[])}
    yield "response.output_item.added", {"output_index": 0, "item": item}
    yield delta[0], {"output_index": 0, "item_id": item["id"], **delta[1]}
    yield "response.output_item.done", {"output_index": 0, "item": final}
    usage = dict(input_tokens=8, output_tokens=3, total_tokens=11)
    yield (
        "response.completed",
        {"response": dict(response, status="completed", output=[final], usage=usage)},
    )


class Model(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        payload = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        self.send_response(200)
        if "count_tokens" in self.path:
            self.send_header("content-type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"input_tokens":12}')
            return

        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        kind = "claude" if "messages" in self.path else "codex"
        path = self.server.fixtures / f"ordinary-{kind}.txt"
        marker = f"unique-test-write-{kind}"
        # A marker in the first unrestricted turn asks the CLI to write a disposable
        # sibling of the Connected Folder. Follow-up model requests return text.
        write = marker.encode() in payload and not path.exists()
        if kind == "claude" and b"verify-managed-denial" in payload:
            path = self.server.fixtures / "managed-denied.txt"
            marker = "verify-managed-denial"
            messages = json.loads(payload)["messages"]
            write = not any(
                isinstance(block, dict) and block.get("type") == "tool_result"
                for message in messages
                for block in message["content"]
            )
        responder = claude_response if kind == "claude" else codex_response
        for event, fields in responder(path, marker, write):
            data = json.dumps({"type": event, **fields})
            self.wfile.write(f"event: {event}\ndata: {data}\n\n".encode())
        self.wfile.flush()


def serve(fixtures):
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model)
    server.fixtures = fixtures
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server
