#!/usr/bin/python3
"""Fixture Pi peer that exercises the real product MCP listener."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import traceback


def diagnostic(kind, value, trace):
    with Path("fixture-error.log").open("a") as report:
        traceback.print_exception(kind, value, trace, file=report)


sys.excepthook = diagnostic


def emit(event):
    print(json.dumps(event), flush=True)


def envelope(transport, params, method="tools/call"):
    return json.dumps({
        "jsonrpc": "2.0", "id": transport, "method": method, "params": params,
    }) + "\n"


def mcp(transport, params, method="tools/call", discard=False):
    result = subprocess.run(
        [os.environ["AMPLEFILE_TOOL_SERVER"], "--harness-tools"],
        input=envelope(transport, params, method),
        text=True, stdout=subprocess.DEVNULL if discard else subprocess.PIPE,
        timeout=12, check=True,
    )
    if discard:
        return None
    response = json.loads(result.stdout)
    assert response["id"] == transport, response
    return response["result"]


for line in sys.stdin:
    message = json.loads(line)
    kind = message["type"]
    if kind == "get_state":
        emit({"id": "probe", "type": "response", "success": True, "data": {}})
    elif kind == "get_available_models":
        emit({"id": "models", "type": "response", "success": True, "data": {
            "models": [{"provider": "fixture", "id": "small", "name": "Fixture"}],
        }})
    elif kind == "prompt":
        prompt = message["message"]
        reply = "Fixture complete"
        if prompt.endswith("Check the lost reply"):
            call = re.search(r'Start amplefileCall at "([a-f0-9-]+)"', prompt).group(1)
            assert "Host environment at the start of this turn (host-owned):" in prompt
            standing = Path(sys.argv[sys.argv.index("--append-system-prompt") + 1]).read_text()
            assert "Remember what lasts:" in standing
            assert 'connected-folders worker instructions --connected-folder <id> --append "<line>" --json' in standing
            tools = mcp(1, {}, method="tools/list")["tools"]
            assert all("amplefileCall" in tool["inputSchema"]["required"] for tool in tools)
            params = {"name": "chat_handoff", "arguments": {
                "amplefileCall": call, "connectedFolder": os.environ["AF_CALL_TEST_DEST"],
                "message": "Prepare a result",
            }}
            mcp(2, params, discard=True)
            replay = mcp(700, params)
            assert not replay["isError"], replay
            assert replay["structuredContent"]["taskId"] == call, replay
            reordered = dict(reversed(tuple(params["arguments"].items())))
            assert replay == mcp(701, {"name": "chat_handoff", "arguments": reordered})
            params["arguments"]["message"] = "Attempt another handoff with the same call"
            conflict = mcp(702, params)
            assert conflict["isError"], conflict
            assert "belongs to a different tool or arguments" in conflict["content"][0]["text"]
            params["arguments"]["amplefileCall"] = "00000000-0000-4000-8000-000000000001"
            foreign = mcp(703, params)
            assert foreign["isError"], foreign
            assert "does not belong to the running turn" in foreign["content"][0]["text"]
            Path("mcp-receipt.json").write_text(json.dumps(replay["structuredContent"]))
            reply = "Retrieved the first handoff receipt"
        elif "Choose a short descriptive title" in prompt or "title" in prompt.lower():
            reply = '{"title":"Fixture Chat"}'
        emit({"type": "agent_end", "messages": [{
            "role": "assistant", "stopReason": "stop", "content": [{"type": "text", "text": reply}],
        }]})
        emit({"type": "agent_settled"})
        break
