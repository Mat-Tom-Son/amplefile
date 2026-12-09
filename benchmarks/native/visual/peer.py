#!/usr/bin/python3
"""Local Pi protocol fixture used by both released and Rust Engines."""
from datetime import UTC, datetime
import json
import os
from pathlib import Path
import sys
from time import sleep
from uuid import uuid4

MODEL = {"id": "visual-model", "provider": "fixture", "name": "Field Notes Model",
         "contextWindow": 32768, "maxTokens": 1024, "input": ["text"], "reasoning": False,
         "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0}}
SUGGESTIONS = {"suggestions": ["Compare the north and south plots", "Review the Atlas field notes",
                               "Outline the next field visit"], "templateIds": ["weekly-tidy"]}
QUESTION = "Which plot should the next field visit prioritize?"
FOLLOW_UP = "Which plot should the team file first?"
SUGGESTION_MARKER = "More samples for the next visit.txt"
REFRESHED_SUGGESTION = "Review the new plot samples"


def emit(*frames):
    for frame in frames:
        print(json.dumps(frame), flush=True)


def reply(text):
    message = {"role": "assistant", "stopReason": "stop", "provider": "fixture", "model": MODEL["id"],
               "usage": {"input": 450, "output": 100, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 550},
               "content": [{"type": "text", "text": text}]}
    emit({"type": "message_update", "message": message,
          "assistantMessageEvent": {"type": "text_delta", "delta": text, "contentIndex": 0}},
         {"type": "message_end", "message": message},
         {"type": "agent_end", "messages": [message]}, {"type": "agent_settled"})


def new_session():
    # The 0.4.1 Pi adapter requires a durable sessionFile before dispatch.
    directory = Path(os.environ["XDG_DATA_HOME"]) / "visual-pi"
    directory.mkdir(exist_ok=True)
    identity = str(uuid4())
    file = directory / f"{identity}.jsonl"
    header = {"type": "session", "version": 3, "id": identity,
              "timestamp": datetime.now(UTC).isoformat(), "cwd": str(Path.cwd())}
    file.write_text(json.dumps(header) + "\n")
    return str(file)


def main():
    if "--version" in sys.argv:
        print("1.8.0")
        return
    if "--list-models" in sys.argv:
        print("provider model context max-out thinking images\nfixture visual-model 32K 1K no no")
        return
    last_text = ""
    session = None
    asking = False
    for line in sys.stdin:
        call = json.loads(line)
        method = call.get("type")
        if method == "new_session" or (method == "get_state" and session is None):
            session = new_session()
        elif method == "switch_session":
            session = call["sessionPath"]
        data = {
            "get_state": {"model": MODEL, "sessionFile": session, "isStreaming": asking},
            "new_session": {"cancelled": False},
            "switch_session": {"cancelled": False},
            "get_available_models": {"models": [MODEL]},
            "get_last_assistant_text": {"text": last_text},
            "set_model": MODEL,
        }.get(method, {})
        if "id" in call:
            emit({"type": "response", "id": call["id"], "command": method, "success": True, "data": data})
        if method == "extension_ui_response" and call.get("id") in ("field-priority", "field-filing"):
            record = Path(os.environ["XDG_DATA_HOME"]) / "visual-question-answers.jsonl"
            with record.open("a") as output:
                output.write(json.dumps(call) + "\n")
            if call["id"] == "field-priority":
                emit({"type": "extension_ui_request", "id": "field-filing", "method": "select",
                      "title": FOLLOW_UP, "message": FOLLOW_UP, "options": ["North Plot", "South Plot"]})
            else:
                asking = False
                last_text = "The fixture received both field visit answers."
                reply(last_text)
        if method != "prompt":
            continue
        message = call["message"]
        if "Suggest up to four short requests" in message or "templateIds" in message:
            if SUGGESTION_MARKER in message:
                sleep(1.5)
                last_text = json.dumps({"suggestions": [REFRESHED_SUGGESTION], "templateIds": ["screenshots"]})
            else:
                last_text = json.dumps(SUGGESTIONS)
            reply(last_text)
        elif "Prepare the next field visit" in message:
            asking = True
            emit({"type": "agent_start"},
                 {"type": "tool_execution_start", "toolCallId": "field-read", "toolName": "read",
                  "args": {"path": "Field notes.txt"}},
                 {"type": "tool_execution_end", "toolCallId": "field-read", "toolName": "read",
                  "result": {"content": [{"type": "text", "text": "Reviewed both plots."}]}},
                 {"type": "extension_ui_request", "id": "field-priority", "method": "select",
                  "title": QUESTION, "message": QUESTION, "options": ["North Plot", "South Plot"]})
        else:
            last_text = "Field Notes Review"
            reply(last_text)


if __name__ == "__main__":
    main()
