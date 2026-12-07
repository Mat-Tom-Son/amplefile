import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import test from "node:test";
import { WebSocketServer } from "ws";
import { EngineDisconnected, EngineRpc } from "../src/local/engine/engine-rpc.js";

test("a silent Engine socket fails outstanding work, while a responding idle socket stays usable", async t => {
  const server = new WebSocketServer({ port: 0, host: "127.0.0.1" });
  await once(server, "listening");
  t.after(() => server.close());
  const pong = Promise.withResolvers<void>();
  let answer = true;
  server.on("connection", socket => socket.on("message", data => {
    const request = JSON.parse(String(data));
    if (request._tag === "Ping" && answer) socket.send(JSON.stringify({ _tag: "Pong" }), () => pong.resolve());
    if (request.tag === "healthy") socket.send(JSON.stringify({ _tag: "Exit", requestId: request.id, exit: { _tag: "Success", value: true } }));
  }));
  t.mock.timers.enable({ apis: ["setInterval"] });
  const rpc = await EngineRpc.connect(`http://127.0.0.1:${(server.address() as AddressInfo).port}`, "test-token");
  t.after(() => rpc.close());
  t.mock.timers.tick(15_000);
  await pong.promise;
  assert.equal(await rpc.call("healthy"), true);
  answer = false;
  const lost = assert.rejects(rpc.call("never"), EngineDisconnected);
  t.mock.timers.tick(15_000);
  t.mock.timers.tick(15_000);
  await lost;
  assert.equal(rpc.connected, false);
});

test("the Engine authenticates project and history reads and receives admitted image bytes at the signed upload URL", async t => {
  const bytes = Buffer.from([0, 255, 1, 2]);
  const http = createServer(async (req, res) => {
    if (req.url === "/api/projects") {
      const valid = req.method === "GET" && req.headers.authorization === "Bearer token";
      res.writeHead(valid ? 200 : 403);
      res.end(JSON.stringify({ projects: [{ id: "existing", workspaceRoot: "/folder" }] }));
    } else if (req.url?.startsWith("/api/orchestration/")) {
      const url = new URL(req.url, "http://localhost");
      const valid = req.headers.authorization === "Bearer token" && req.headers["x-amplefile-engine-orchestration-protocol"] === "2"
        && url.searchParams.get("cursor") === "older#4/5" && url.pathname === "/api/orchestration/threads/thread/history";
      res.writeHead(valid ? 200 : 403);
      res.end(JSON.stringify({ items: [], nextCursor: null, hasMoreHistory: false }));
    } else {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const valid = req.method === "POST" && req.url === "/api/attachments/upload/test.sig" && !req.headers.authorization
        && req.headers["content-type"] === "image/png" && Buffer.concat(chunks).equals(bytes);
      res.writeHead(valid ? 204 : 400);
      res.end();
    }
  });
  const ws = new WebSocketServer({ server: http });
  ws.on("connection", socket => socket.on("message", data => {
    const request = JSON.parse(String(data));
    if (request.tag === "attachments.createUploadUrl" && request.payload.sizeBytes === bytes.length) {
      socket.send(JSON.stringify({ _tag: "Exit", requestId: request.id, exit: { _tag: "Success",
        value: { attachmentId: "pending-1", relativeUrl: "/api/attachments/upload/test.sig", expiresAt: Date.now() + 60_000 } } }));
    }
  }));
  http.listen(0, "127.0.0.1");
  await once(http, "listening");
  t.after(() => { ws.close(); http.close(); });
  const rpc = await EngineRpc.connect(`http://127.0.0.1:${(http.address() as AddressInfo).port}`, "token");
  t.after(() => rpc.close());
  assert.deepEqual(await rpc.projects(), [{ id: "existing", workspaceRoot: "/folder" }]);
  assert.deepEqual(await rpc.historyPage("thread", "older#4/5"), { items: [], nextCursor: null, hasMoreHistory: false });
  assert.deepEqual(await rpc.uploadPicture("picture.png", "image/png", bytes, new AbortController().signal),
    { id: "pending-1", type: "image", name: "picture.png", mimeType: "image/png", sizeBytes: 4 });
});
