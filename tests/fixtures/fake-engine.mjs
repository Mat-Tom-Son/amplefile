/**
 * A stand-in for the AmpleFile Engine's entry file: desktop bootstrap, and the frames the app's connection speaks. It records each
 * settings patch and the environment it was started with in FAKE_ENGINE_RECORD.
 */
import { appendFileSync, readFileSync } from "node:fs";
import { createHmac } from "node:crypto";
import { createServer } from "node:http";
import { WebSocketServer } from "ws";

const TOKEN = "fake-engine-token";
const args = process.argv.slice(2);
const record = entry => appendFileSync(process.env.FAKE_ENGINE_RECORD, `${JSON.stringify(entry)}\n`);

if (process.env.FAKE_ENGINE_FAILS) {
  process.stderr.write("the engine could not open its database\n");
  process.exit(3);
} else {
  const envelope = JSON.parse(readFileSync(Number(args[args.indexOf("--bootstrap-fd") + 1]), "utf8"));
  const settings = JSON.parse(readFileSync(`${process.env.AMPLEFILE_ENGINE_HOME}/userdata/settings.json`, "utf8"));
  const project = settings.projectSettingsOverrides?.existing;
  const resumesThreads = project?.continueThreadsAfterServerUpdate ?? settings.continueThreadsAfterServerUpdate ?? true;
  record({ started: { path: process.env.PATH, mode: envelope.mode, host: envelope.host, tailscale: envelope.tailscaleServeEnabled, updates: settings.enableProviderUpdateChecks, project, resumesThreads, telemetry: process.env.AMPLEFILE_ENGINE_TELEMETRY_ENABLED, cliState: process.env.AMPLEFILE_CLI_STATE_DIR, home: process.env.AMPLEFILE_ENGINE_HOME, hostTools: process.env.AMPLEFILE_ENGINE_HOST_TOOLS_URL, hostToolsToken: process.env.AMPLEFILE_ENGINE_HOST_TOOLS_TOKEN } });
  let warmedUp = false;
  let accessToken;
  let exchangeCount = 0;
  const http = createServer(async (request, response) => {
    const url = new URL(request.url, "http://localhost");
    if (url.pathname === "/.well-known/t3/desktop-readiness") {
      const secret = process.env.FAKE_ENGINE_WRONG_LAUNCH ? "different launch" : envelope.desktopReadinessSecret;
      response.end(createHmac("sha256", secret).update("amplefile_engine-desktop-readiness:" + url.searchParams.get("challenge")).digest("hex"));
      return;
    }
    if (url.pathname !== "/oauth/token" || request.method !== "POST") { response.writeHead(404).end(); return; }
    record({ exchange: true });
    if (process.env.FAKE_ENGINE_WARMING_UP && !warmedUp) { warmedUp = true; response.writeHead(503).end(); return; }
    let body = "";
    for await (const chunk of request) body += chunk;
    const form = new URLSearchParams(body);
    const expected = createHmac("sha256", envelope.desktopBootstrapSecret)
      .update("amplefile_engine-desktop-bootstrap:" + Math.floor(Date.now() / 43_200_000)).digest("hex");
    if (form.get("subject_token") !== expected || form.get("grant_type") !== "urn:ietf:params:oauth:grant-type:token-exchange" ||
        form.get("subject_token_type") !== "urn:t3:params:oauth:token-type:environment-bootstrap" ||
        form.get("requested_token_type") !== "urn:ietf:params:oauth:token-type:access_token" || process.env.FAKE_ENGINE_NO_TOKEN) {
      response.writeHead(401).end(TOKEN); return;
    }
    accessToken = TOKEN + ++exchangeCount;
    response.end(JSON.stringify({ token_type: "Bearer", access_token: accessToken, expires_in: process.env.FAKE_ENGINE_SHORT_SESSION ? 1 : 3600 }));
  });
  const sockets = new WebSocketServer({ noServer: true });
  http.on("upgrade", (request, socket, head) => {
    if (!accessToken || request.headers.authorization !== `Bearer ${accessToken}`) {
      socket.end("HTTP/1.1 401 Unauthorized\r\n\r\n");
      return;
    }
    sockets.handleUpgrade(request, socket, head, connection => {
      let ready = false;
      connection.on("message", data => {
        const frame = JSON.parse(String(data));
        if (frame._tag !== "Request") return;
        if (frame.tag === "subscribeServerLifecycle") {
          const lifecycle = type => connection.send(JSON.stringify({ _tag: "Chunk", requestId: frame.id, values: [{ type }] }));
          lifecycle("welcome");
          setImmediate(() => { ready = true; lifecycle("ready"); });
          return;
        }
        if (frame.tag === "server.getSettings") {
          connection.send(JSON.stringify({ _tag: "Exit", requestId: frame.id, exit: { _tag: "Success", value: { providerInstances: {} } } }));
          return;
        }
        if (frame.tag === "server.updateSettings") {
          if (!ready) throw new Error("Settings arrived before runtime activation.");
          record({ settings: frame.payload.patch });
        }
        if (frame.tag === "server.getConfig" && ready) {
          connection.send(JSON.stringify({ _tag: "Exit", requestId: frame.id, exit: { _tag: "Success",
            value: { providers: [{ instanceId: "codex", status: "ready", installed: true, models: [{ slug: "cold-model" }] }] } } }));
          return;
        }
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
  http.listen(envelope.port, envelope.host);
  process.on("SIGTERM", () => { record({ stopped: true }); process.exit(0); });
}
