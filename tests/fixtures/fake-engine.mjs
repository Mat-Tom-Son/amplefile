/**
 * A stand-in for the AmpleFile Engine's entry file: the two commands the
 * supervisor runs, and the frames the app's connection speaks. It records each
 * settings patch and the environment it was started with in FAKE_ENGINE_RECORD.
 */
import { appendFileSync, readFileSync, existsSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { WebSocketServer } from "ws";

const TOKEN = "fake-engine-token";
const args = process.argv.slice(2);
const record = entry => appendFileSync(process.env.FAKE_ENGINE_RECORD, `${JSON.stringify(entry)}\n`);

// A starting engine refuses the token command while it still owns its database, and says so where the token would be.
const refusedOnce = `${process.env.FAKE_ENGINE_RECORD}.token-refused`;
if (args[0] === "auth" && (process.env.FAKE_ENGINE_NO_TOKEN || (process.env.FAKE_ENGINE_WARMING_UP && !existsSync(refusedOnce)))) {
  writeFileSync(refusedOnce, "");
  record({ tokenRefused: true });
  process.stdout.write(process.env.FAKE_ENGINE_NO_TOKEN ? TOKEN : "ERROR: the server owns its database\n");
  process.exit(1);
} else if (args[0] === "auth") {
  process.stdout.write(`${TOKEN}\n`);
} else if (process.env.FAKE_ENGINE_FAILS) {
  process.stderr.write("the engine could not open its database\n");
  process.exit(3);
} else {
  const settings = JSON.parse(readFileSync(`${process.env.AMPLEFILE_ENGINE_HOME}/userdata/settings.json`, "utf8"));
  const project = settings.projectSettingsOverrides?.existing;
  const resumesThreads = project?.continueThreadsAfterServerUpdate ?? settings.continueThreadsAfterServerUpdate ?? true;
  record({ started: { args, project, resumesThreads, telemetry: process.env.AMPLEFILE_ENGINE_TELEMETRY_ENABLED, cliState: process.env.AMPLEFILE_CLI_STATE_DIR, home: process.env.AMPLEFILE_ENGINE_HOME, hostTools: process.env.AMPLEFILE_ENGINE_HOST_TOOLS_URL, hostToolsToken: process.env.AMPLEFILE_ENGINE_HOST_TOOLS_TOKEN } });
  let warmedUp = false;
  const http = createServer();
  const sockets = new WebSocketServer({ noServer: true });
  http.on("upgrade", (request, socket, head) => {
    if (process.env.FAKE_ENGINE_WARMING_UP && !warmedUp) {
      warmedUp = true;
      record({ refusedWhileWarmingUp: true });
      socket.end("HTTP/1.1 503 Service Unavailable\r\n\r\n");
      return;
    }
    if (request.headers.authorization !== `Bearer ${TOKEN}`) {
      socket.end("HTTP/1.1 401 Unauthorized\r\n\r\n");
      return;
    }
    sockets.handleUpgrade(request, socket, head, connection => {
      connection.on("message", data => {
        const frame = JSON.parse(String(data));
        if (frame._tag !== "Request") return;
        if (frame.tag === "server.updateSettings") record({ settings: frame.payload.patch });
        if (frame.tag === "test.count") {
          connection.send(JSON.stringify({ _tag: "Chunk", requestId: frame.id, values: [1, 2] }));
          connection.once("message", ack => {
            record({ acknowledged: JSON.parse(String(ack))._tag });
            connection.send(JSON.stringify({ _tag: "Exit", requestId: frame.id, exit: { _tag: "Success", value: "counted" } }));
          });
          return;
        }
        if (frame.tag === "test.never" || frame.tag === process.env.FAKE_ENGINE_STALLED_RPC) return;
        if (frame.tag === "test.fails") {
          connection.send(JSON.stringify({ _tag: "Exit", requestId: frame.id, exit: { _tag: "Failure", cause: [{ message: "no such thread" }] } }));
          return;
        }
        connection.send(JSON.stringify({ _tag: "Exit", requestId: frame.id, exit: { _tag: "Success", value: { tag: frame.tag } } }));
      });
    });
  });
  http.listen(Number(args[args.indexOf("--port") + 1]), "127.0.0.1");
  process.on("SIGTERM", () => { record({ stopped: true }); process.exit(0); });
}
