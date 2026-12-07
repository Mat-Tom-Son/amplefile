import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { appendMessage, conversationTranscriptRevision, listConversationSnapshots } from "../src/local/agent/chat-store.js";
import { chatTranscriptPage } from "../src/local/api/chat-routes.js";
import { startLocalApi } from "../src/local/server.js";

/** A Worker Chat's transcript route answers "unchanged" to a reader that already shows its revision. */
test("a Worker transcript is sent again only when its revision changed", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-transcript-revision-"));
  const api = await startLocalApi({ port: 0, stateBase: join(sandbox, "state"), connectedFolderBase: join(sandbox, "content"), loadEnv: false });
  t.after(async () => { await api.close(); await rm(sandbox, { recursive: true, force: true }); });
  const get = async (path: string) => {
    const response = await fetch(`${api.origin}${path}`);
    return { status: response.status, body: await response.json() as { messages?: Array<{ id: string }>; unchanged?: boolean; transcriptRevision?: string | null } };
  };
  const created = await fetch(`${api.origin}/api/connected-folders`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ name: "Notes" }) });
  const { connectedFolder } = await created.json() as { connectedFolder: { id: string; connectedFolderRoot: string } };
  const root = connectedFolder.connectedFolderRoot;
  const stamp = "2026-12-03T12:00:00Z";
  await appendMessage(root, "chat-one", { id: "first", role: "user", content: "Hello", createdAt: stamp });
  const route = `/api/connected-folders/${connectedFolder.id}/conversations/chat-one`;

  const first = await get(route);
  assert.equal(first.status, 200);
  assert.deepEqual(first.body.messages?.map((message) => message.id), ["first"]);
  const revision = first.body.transcriptRevision!;
  assert.ok(revision);
  // The same identity the Chat list and the AmpleFile Agent popover use.
  assert.equal(revision, await conversationTranscriptRevision(root, "chat-one"));
  assert.equal((await listConversationSnapshots(root)).find(({ summary }) => summary.id === "chat-one")?.identity, revision);

  const unchanged = await get(`${route}?revision=${encodeURIComponent(revision)}`);
  assert.deepEqual(unchanged.body, { unchanged: true, transcriptRevision: revision }, "nothing new: no messages sent");

  await appendMessage(root, "chat-one", { id: "second", role: "assistant", content: "Hi", createdAt: stamp });
  const changed = await get(`${route}?revision=${encodeURIComponent(revision)}`);
  assert.equal(changed.body.unchanged, undefined);
  assert.deepEqual(changed.body.messages?.map((message) => message.id), ["first", "second"]);
  assert.notEqual(changed.body.transcriptRevision, revision);

  // A transcript an editor or sync tool rewrote whole is a new revision too.
  const path = join(root, ".amplefile", "conversations", "chat-one.jsonl");
  await writeFile(path, `${JSON.stringify({ id: "only", role: "user", content: "Rewritten", createdAt: stamp })}\n`);
  const rewritten = await get(`${route}?revision=${encodeURIComponent(changed.body.transcriptRevision!)}`);
  assert.deepEqual(rewritten.body.messages?.map((message) => message.id), ["only"]);

  const missing = await get(`/api/connected-folders/${connectedFolder.id}/conversations/chat-none?revision=${encodeURIComponent(revision)}`);
  assert.deepEqual(missing.body, { messages: [], transcriptRevision: null }, "no transcript has no revision to match");
});

test("portable pages keep complete UTF-8 records and resolve only the selected captured edit", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-chat-pages-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const stamp = "2026-12-03T12:00:00Z";
  const messages = Array.from({ length: 106 }, (_, i) => ({ id: String(i), role: "user", content: i === 54 ? "🍎".repeat(80_000) : String(i), createdAt: stamp }));
  const path = join(root, ".amplefile", "conversations", "long.jsonl");
  await appendMessage(root, "long", { ...messages[0]!, role: "user" });
  const edit = { path: "notes.md", diff: "-old\n+new", truncated: false };
  const reply = { id: "reply", role: "assistant", content: "Done", createdAt: stamp, workTrail: [{ kind: "tool", text: "Edited", toolName: "edit", phase: "complete", edit }] };
  await writeFile(path, [...messages.map(m => JSON.stringify(m)), "{broken", JSON.stringify(reply)].join("\r\n"));
  const read = (params: URLSearchParams) => chatTranscriptPage(root, "long", new URL("http://local/chat?" + params));
  const latest = await read(new URLSearchParams({ page: "latest" }));
  assert.ok("messages" in latest && latest.messages && latest.before && latest.transcriptRevision);
  assert.deepEqual(latest.messages.map(m => m.id), [...messages.slice(-49).map(m => m.id), "reply"]);
  assert.ok(!JSON.stringify(latest).includes("+new"), "opening a Chat does not transfer the diff");
  const row = latest.messages.at(-1)!.workTrail![0]!;
  assert.ok("editDetail" in row);
  const detail = new URLSearchParams(row.editDetail.query);
  assert.deepEqual(await read(detail), { edit });
  const cursor = new URLSearchParams({ page: String(latest.before), at: latest.transcriptRevision });
  const middle = await read(cursor);
  assert.ok("messages" in middle && middle.messages && middle.before);
  assert.deepEqual(middle.messages.map(m => m.id), messages.slice(7, 57).map(m => m.id));
  assert.equal(middle.messages.find(m => m.id === "54")?.content, messages[54]!.content);
  const first = await read(new URLSearchParams({ page: String(middle.before), at: latest.transcriptRevision }));
  assert.ok("messages" in first && first.messages);
  assert.deepEqual(first.messages.map(m => m.id), messages.slice(0, 7).map(m => m.id));
  assert.equal(first.before, null);

  await appendMessage(root, "long", { ...messages[0]!, id: "later", role: "user" });
  assert.deepEqual(await read(detail), { edit }, "appending a message leaves captured evidence readable");
  await assert.rejects(read(cursor), /Chat changed/);
  await writeFile(path, JSON.stringify({ ...reply, id: "replaced" }));
  await assert.rejects(read(detail), /changed or was removed/);
});
