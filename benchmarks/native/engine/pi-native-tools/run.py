import json
import re
from pathlib import Path
import subprocess
import shutil
import sys
import tempfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
import time
import uuid

if len(sys.argv) not in (4, 5) or (len(sys.argv) == 5 and sys.argv[4] != "--managed"):
    raise SystemExit("Usage: run.py BIN_DIRECTORY_OR_MAC_APP PI_EXECUTABLE NEW_RECEIPT.json [--managed]")
binary = Path(sys.argv[1]).resolve(strict=True)
pi = Path(sys.argv[2]).absolute()
managed = len(sys.argv) == 5
engine = binary / "amplefile-engine"
command = binary / "amplefile"
if sys.platform == "darwin" and (binary / "Contents").is_dir():
    contents = binary / "Contents"
    engine = contents / "MacOS/amplefile-engine"
    # Run the exact installed command, including the separate smoke name.
    executable = contents / "MacOS/amplefile-cli"
    [command] = [path for path in (contents / "bin").iterdir() if path.samefile(executable)]
if managed:
    assert (binary / "node-runtime/bin/node").is_file()
    assert shutil.which("node", path="/usr/bin:/bin") is None
    assert shutil.which("npm", path="/usr/bin:/bin") is None
receipt = Path(sys.argv[3])
if receipt.exists():
    raise SystemExit("Choose a new receipt path.")
seen = []

class Model(BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        catalog = {tool["function"]["name"]: tool["function"] for tool in body.get("tools", [])}
        tools = list(catalog)
        # Automatic Chat names are separate, tool-free Pi launches.
        if not tools:
            return self.stream({"role":"assistant","content":"Pi fixture"}, "stop")
        if "orchestrator_capabilities" not in tools:
            self.send_error(400, "Fixture expected AmpleFile tools")
            return
        for required in ["chat_report", "recall", "job_start", "generate_image", "find_roots"]:
            assert required in tools, required
        messages = "\n".join(
            part["text"] if isinstance(part, dict) else part
            for row in body["messages"]
            for part in (row["content"] if isinstance(row["content"], list) else [row["content"]])
            if isinstance(part, str) or isinstance(part, dict) and part.get("type") == "text"
        )
        project = "Check folder resources." in messages
        assert ("folder_fixture" in catalog) == project
        assert ("folder-fixture" in messages) == project
        assert "global_fixture" in catalog and "global-fixture" in messages
        replies = [row for row in body["messages"] if row["role"] == "tool"]
        if not replies:
            parameters = catalog["orchestrator_capabilities"]["parameters"]
            assert "amplefileCall" in parameters["required"], parameters
            seen.append({"advertised":tools})
        call = re.search(r'Start amplefileCall at "([^"]+)"', messages)
        assert call, "Expected the Engine's MCP call identifier in the model instructions"
        calls = [("orchestrator_capabilities", {"amplefileCall": str(uuid.UUID(call[1]))}),
                 ("global_fixture", {})]
        if project:
            calls.append(("folder_fixture", {}))
        if replies:
            result = replies[-1]["content"]
            if isinstance(result, list):
                result = "\n".join(x["text"] for x in result if x["type"] == "text")
            tool = calls[len(replies)-1][0]
            if tool == "orchestrator_capabilities":
                result = json.loads(result)
                assert result["runtimeMode"] == "full-access" and result["inheritedProviderInstanceId"] == "pi"
            else:
                assert result == f"{tool} executed"
            seen.append({"tool": tool, "result": "scoped Pi tool reply reached model"})
        if len(replies) < len(calls):
            name, args = calls[len(replies)]
            delta = {"role":"assistant","tool_calls":[{"index":0,"id":f"fixture-{len(replies)}","type":"function","function":{"name":name,"arguments":json.dumps(args)}}]}
            finish = "tool_calls"
        else:
            delta = {"role":"assistant","content":"Verified native Pi tools."}
            finish = "stop"
        self.stream(delta, finish)

    def stream(self, delta, finish):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for delta, reason in [(delta, None), ({}, finish)]:
            chunk = {"id":"fixture","object":"chat.completion.chunk","created":1,"model":"local","choices":[{"index":0,"delta":delta,"finish_reason":reason}]}
            self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")

server = ThreadingHTTPServer(("127.0.0.1", 0), Model)
thread = Thread(target=server.serve_forever, daemon=True)
thread.start()
# The Mac host socket must fit inside the Darwin path limit.
parent = "/private/tmp" if sys.platform == "darwin" else None
with tempfile.TemporaryDirectory(prefix="amplefile-pi-proof-", dir=parent) as raw:
    fixture = Path(raw)
    dirs = {n: fixture / n for n in ("home", "config", "cache", "data", "state", "folder", "pi", "bin")}
    for path in dirs.values():
        path.mkdir(mode=0o700)
    if managed:
        shutil.copytree(pi.parent.parent, dirs["state"] / "engine/tools/pi", symlinks=True)
    else:
        node = Path(shutil.which("node") or "/missing-node").resolve(strict=True)
        (dirs["bin"]/"node").symlink_to(node)
        (dirs["bin"]/"pi").symlink_to(pi.resolve(strict=True))
    for scope, resource_dir in [("global", dirs["pi"]), ("folder", dirs["folder"]/".pi")]:
        name = f"{scope}-fixture"
        skill = resource_dir/"skills"/name/"SKILL.md"
        skill.parent.mkdir(parents=True)
        skill.write_text(f"---\nname: {name}\ndescription: Check {name} discovery.\n---\nUse the fixture tool.\n")
        extension = resource_dir/"extensions"/f"{scope}.ts"
        extension.parent.mkdir(parents=True)
        extension.write_text("""
export default function (pi) {
    const name = "SCOPE_fixture";
    pi.registerTool({
        name, label: name, description: "Check native discovery",
        parameters: {type:"object", properties:{}},
        async execute() {
            return {content:[{type:"text",text:name+" executed"}], details:{}};
        }
    });
}
""".replace("SCOPE", scope))
    (dirs["pi"]/"models.json").write_text(json.dumps({"providers":{"amplefile-local":{"api":"openai-completions","apiKey":"offline-fixture","baseUrl":f"http://127.0.0.1:{server.server_port}/v1","models":[{"id":"local","name":"Local fixture","reasoning":False,"input":["text"],"contextWindow":32768,"maxTokens":1024,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0}}]}}}))
    (dirs["pi"]/"settings.json").write_text('{"retry":{"enabled":false}}')
    env = {"HOME":str(dirs["home"]),"XDG_CONFIG_HOME":str(dirs["config"]),"XDG_DATA_HOME":str(dirs["data"]),"XDG_CACHE_HOME":str(dirs["cache"]),"PI_CODING_AGENT_DIR":str(dirs["pi"]),"PATH":f'{dirs["bin"]}:/usr/bin:/bin',"AMPLEFILE_DESKTOP_STATE_DIR":str(dirs["state"]),"AMPLEFILE_CLI_STATE_DIR":str(dirs["state"]),"LANG":"C.UTF-8"}
    env.update(PI_OFFLINE="1", AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1", AMPLEFILE_STATE_DIR=str(dirs["state"]))
    if sys.platform == "darwin":
        env.update(CFFIXED_USER_HOME=str(dirs["home"]), TMPDIR=str(fixture))
    def cli(*args):
        raw = subprocess.run([command, *args, "--json"], env=env, cwd=dirs["folder"], capture_output=True, text=True, timeout=85)
        if raw.returncode:
            raise RuntimeError(f"{args}: {raw.stdout} {raw.stderr}")
        return json.loads(raw.stdout)["data"]
    host = subprocess.Popen([engine, "--state-root", dirs["state"]], env=env, cwd=dirs["folder"])
    try:
        for _ in range(200):
            if (dirs["state"] / "native-host/session").is_file():
                break
            if host.poll() is not None:
                raise RuntimeError("Engine ended")
            time.sleep(.05)
        sibling = fixture/"sibling"
        sibling.mkdir()
        for folder, message in [(dirs["folder"], "Check folder resources."), (sibling, "Check global resources.")]:
            folder_id = cli("connected-folders","register","--path",str(folder))["connectedFolder"]["id"]
            cli("connected-folders","worker","model","--connected-folder",folder_id,"--provider","pi","--model","amplefile-local/local")
            turn = cli("chat","send","--connected-folder",folder_id,"--new","--message",message, "--request-id",str(uuid.uuid4()))
            result = cli("chat","wait","--connected-folder",folder_id,"--task",turn["taskId"],"--timeout","75")
            assert result["message"]["content"] == "Verified native Pi tools.", result
        assert not (dirs["pi"]/"trust.json").exists(), "Worker trust must not persist in Pi"
        assert [row["tool"] for row in seen if "tool" in row] == [
            "orchestrator_capabilities", "global_fixture", "folder_fixture",
            "orchestrator_capabilities", "global_fixture"
        ]
        proof = {"provider":"Pi","transport":"real native Engine, local scripted OpenAI-compatible peer","managedWithBundledNode":managed,"observations":seen}
    finally:
        host.terminate()
        host.wait(timeout=10)
server.shutdown()
thread.join()
with receipt.open("x") as out:
    json.dump(proof, out, indent=2)
    out.write("\n")
print(receipt.read_text())
