#!/usr/bin/python3
"""A Pi JSON-RPC peer with controlled settlement, no network or credentials."""
import json
import os
from pathlib import Path
import sys
import threading
import time

state = Path(os.environ["HOME"]) / "peer"
state.mkdir(exist_ok=True)
model = {"id": "chat-fixture", "provider": "fixture", "name": "Fixture Model",
         "contextWindow": 200000, "input": ["text"]}
if os.environ.get("AMPLEFILE_FIXTURE_REASONING") == "1":
    model.update(thinkingLevels=["low", "high"], defaultThinkingLevel="low")
lock = threading.Lock()
held = threading.Event()


def emit(*frames):
    with lock:
        for frame in frames:
            print(json.dumps(frame), flush=True)


def complete(text):
    emit({"type": "message_end", "message": {
        "role": "assistant", "provider": "fixture", "model": model["id"],
        "usage": {"input": 12200, "output": 100, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 12300},
    }}, {"type": "agent_end", "messages": [{"role": "assistant", "stopReason": "stop",
        "content": [{"type": "text", "text": text}]}]}, {"type": "agent_settled"})


def wait(path):
    while not held.wait(.04):
        if path.exists():
            path.unlink()
            complete("The first reply is finished.")
            return


if "--version" in sys.argv:
    print("0.62.0")
    raise SystemExit

def pause(name):
    barrier = state / f"pause-{name}"
    if barrier.exists():
        (state / f"{name}-entered").touch()
        while barrier.exists():
            time.sleep(.01)


for line in sys.stdin:
    call = json.loads(line)
    method = call.get("type")
    if method == "get_state":
        data = {"model": model}
    elif method == "get_available_models":
        # The host test starts a competing turn while this admission resolves its model.
        pause("catalog")
        data = {"models": [model]}
        if os.environ.get("AMPLEFILE_CUSTOMIZE_JOURNEY") == "1":
            data["models"].append(dict(model, id="chat-secondary", name="Second Fixture Model"))
    else:
        data = {}
    if method in ("steer", "compact", "abort"):
        pause(method)
    if method in ("prompt", "steer", "compact", "abort"):
        with (state / "calls.jsonl").open("a") as log:
            log.write(json.dumps(call) + "\n")
    if "id" in call:
        emit({"type": "response", "id": call["id"], "command": method, "success": True, "data": data})
    if method == "prompt":
        message = call["message"]
        if os.environ.get("AMPLEFILE_TOUR_SUGGESTIONS") == "1" and "Suggest up to four short requests" in message:
            reply = json.dumps({"suggestions": ["Outline the cedar delivery"], "templateIds": []})
            emit({"type": "message_end", "message": {
                "role": "assistant", "stopReason": "stop",
                "content": [{"type": "text", "text": reply}],
            }}, {"type": "agent_end"})
        elif os.environ.get("AMPLEFILE_WORK_JOURNEY") == "1":
            folder = Path.cwd().name
            if message.endswith("Use the latest figures"):
                phase = "answer-"
            elif "The following delegated tasks or background jobs settled" in message:
                phase = "continuation-"
            else:
                phase = ""
            (state / f"{folder}-{phase}entered").touch()
            threading.Thread(target=wait, args=(state / f"{folder}-{phase}release",), daemon=True).start()
        elif message.endswith("fixture waiting"):
            threading.Thread(target=wait, args=(state / "settle",), daemon=True).start()
        elif message.endswith("fixture sidebar question"):
            emit({"type": "extension_ui_request", "id": "sidebar-question", "method": "confirm",
                  "message": "Continue the sidebar fixture?"})
        elif message.endswith("fixture failure"):
            emit({"type": "message_end", "message": {
                "role": "assistant", "stopReason": "error", "errorMessage": "HTTP 401 Authentication required",
            }}, {"type": "agent_settled"})
        elif "Review the live steps fixture" in message:
            pause("first-step")
            emit({"type": "tool_execution_start", "toolCallId": "fixture-read",
                  "toolName": "read", "args": {"path": "Parity note.txt"}},
                 {"type": "tool_execution_end", "toolCallId": "fixture-read", "toolName": "read"},
                 {"type": "tool_execution_start", "toolCallId": "fixture-command",
                  "toolName": "bash", "args": {"command": "printf 'Read the outline' "}},
                 {"type": "tool_execution_end", "toolCallId": "fixture-command", "toolName": "bash"})
            threading.Thread(target=wait, args=(state / "settle",), daemon=True).start()
        else:
            if message.endswith(("@Research \ngather", "Review the saved activity")):
                emit({"type": "message_update", "assistantMessageEvent": {"type": "thinking_start"}},
                     {"type": "message_update", "assistantMessageEvent": {
                         "type": "thinking_delta", "delta": "Check the outline before revising."}},
                     {"type": "message_update", "assistantMessageEvent": {"type": "thinking_end"}})
                Path("ideas.md").write_text("Workshop draft\n")
                Path("notes.md").write_text("Published notes\n")
                Path("discard.txt").unlink(missing_ok=True)
                files = [f"extra-{i:02}.txt" for i in range(1, 7)]
                for path in files:
                    Path(path).write_text("Additional notes\n")
                for index, (tool, extra) in enumerate([
                    ("read", {"args": {"path": "ideas.md"}}),
                    ("bash", {"args": {"command": "printf 'Read the Workshop notes' "}}),
                    ("edit", {"args": {"path": "ideas.md"},
                              "result": {"details": {"diff": "- Draft\n+ Workshop draft"}}}),
                    ("write", {"args": {"path": "notes.md"}}),
                    *(("write", {"args": {"path": path}}) for path in files),
                ]):
                    for phase in ("start", "end"):
                        emit({"type": f"tool_execution_{phase}", "toolCallId": str(index),
                              "toolName": tool, **extra})
            complete("A reply from the fixture.")
    if method == "steer":
        held.set()
        complete("The steered reply is finished.")
    if method == "abort":
        held.set()
        emit({"type": "agent_settled", "aborted": True})
