#!/usr/bin/python3
"""Local Claude stream peer for a structured person question."""
import json
import os
from pathlib import Path
import sys


def emit(message):
    print(json.dumps(message), flush=True)


if "--version" in sys.argv:
    print("2.0.0")
    raise SystemExit
if "auth" in sys.argv:
    emit({"loggedIn": True})
    raise SystemExit

for line in sys.stdin:
    message = json.loads(line)
    if message["type"] == "control_request":
        request = message["request"]
        response = ({"mode": request["mode"]} if request["subtype"] == "set_permission_mode"
                    else {"models": [{"value": "smoke-model", "displayName": "Fixture Model"}]})
        emit({"type": "control_response", "response": {
            "request_id": message["request_id"], "subtype": "success", "response": response,
        }})
        if request["subtype"] != "set_permission_mode":
            break
    elif message["type"] == "user":
        emit({"type": "system", "subtype": "init", "session_id": "questions-fixture"})
        emit({"type": "control_request", "request_id": "select-sources", "request": {
            "subtype": "can_use_tool", "tool_name": "AskUserQuestion",
            "input": {"questions": [{
                "header": "Source material", "question": "Which sources should I use?",
                "multiSelect": not os.environ.get("AMPLEFILE_SINGLE_CHOICE"),
                "minSelections": 2,
                "options": [
                    {"label": "Annual report", "description": "Audited numbers", "preview": "annual.pdf"},
                    {"label": "Workshop notes", "description": "Planning notes", "preview": "notes.txt"},
                ],
            }]},
        }})
    elif message["type"] == "control_response":
        answer = message["response"]["response"]["updatedInput"]["answers"]
        Path("answer.json").write_text(json.dumps(answer))
        emit({"type": "result", "subtype": "success", "is_error": False,
              "session_id": "questions-fixture", "result": "I will use both sources."})
        break
