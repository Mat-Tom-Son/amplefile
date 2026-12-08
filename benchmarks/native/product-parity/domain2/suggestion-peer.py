#!/usr/bin/python3
"""A private Claude protocol peer for the Info recommendation journey."""
import json
import os
from pathlib import Path
import sys

args = sys.argv[1:]
if args and args[0] == "--version":
    print("2.0.0")
elif args and args[0] == "auth":
    print(json.dumps({"loggedIn": True}))
elif "--no-session-persistence" in args:
    prompt = sys.stdin.read()
    assert "templateIds" in prompt and "weekly-tidy" in prompt and "screenshots" in prompt
    assert "notes.txt" in prompt
    reply = {"suggestions": ["Review project notes"], "templateIds": ["weekly-tidy", "screenshots"]}
    # The Engine may close the peer as soon as it reads the result.
    (Path(os.environ["HOME"]) / "template-response").write_text("sent")
    print(json.dumps({"type": "result", "result": json.dumps(reply)}), flush=True)
else:
    for line in sys.stdin:
        request = json.loads(line)
        if request["type"] != "control_request":
            continue
        print(json.dumps({
            "type": "control_response", "response": {
                "request_id": request["request_id"], "subtype": "success",
                "response": {"models": [{"value": "smoke-model", "displayName": "Fixture Model"}]},
            },
        }), flush=True)
        break
