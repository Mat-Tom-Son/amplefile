#!/usr/bin/python3
"""A disposable Pi protocol peer that launches the product CLI after an RPM swap."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import time


def emit(message):
    print(json.dumps(message), flush=True)


model = {"provider": "fixture", "id": "small", "name": "Small"}
for line in sys.stdin:
    request = json.loads(line)
    kind = request["type"]
    if kind == "get_available_models":
        emit({"type": "response", "id": request["id"], "success": True,
              "data": {"models": [model]}})
    elif kind == "get_state":
        emit({"type": "response", "id": request["id"], "success": True,
              "data": {"model": model, "thinkingLevel": "medium"}})
    elif kind == "prompt":
        emit({"type": "response", "id": request["id"], "command": "prompt",
              "success": True, "data": {"disposition": "started"}})
        Path("worker-accepted").touch()
        for _ in range(900):
            if Path("worker-continue").exists():
                break
            time.sleep(0.2)
        else:
            raise SystemExit("The DNF upgrade did not reach the fixture gate.")
        command = shutil.which("amplefile")
        result = json.loads(subprocess.check_output(["amplefile", "version", "--json"], text=True))
        proof = Path("helper-version.json")
        staging = proof.with_suffix(".tmp")
        staging.write_text(json.dumps({"executable": command, "result": result}))
        staging.rename(proof)
        emit({"type": "agent_end", "messages": [{"role": "assistant", "stopReason": "stop",
                                                "content": [{"type": "text", "text": "CLI helper ran."}]}]})
        emit({"type": "agent_settled"})
        break
