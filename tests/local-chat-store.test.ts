import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, stat, utimes, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test, { after } from "node:test";

import {
  appendMessage,
  conversationNeedsGeneratedTitle,
  conversationsDir,
  createConversation,
  listConversations,
  markConversationTitleAttempted,
  readConversation,
  renameConversation,
  setGeneratedConversationTitle,
  updateConversationLifecycle,
  type ChatMessage,
} from "../src/local/agent/chat-store.js";
import { configureAmpleFileStateRoot } from "../src/local/state-paths.js";

const chatStateRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-state-"));
configureAmpleFileStateRoot(chatStateRoot);
after(async () => {
  configureAmpleFileStateRoot(undefined);
  await rm(chatStateRoot, { recursive: true, force: true });
});

function message(id: string, content: string): ChatMessage {
  return {
    id,
    role: "user",
    content,
    createdAt: `2026-01-01T00:00:${id.padStart(2, "0")}Z`,
  };
}

test("chat store appends messages without rewriting the conversation log", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-append-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));

  await Promise.all(
    Array.from({ length: 20 }, (_, index) => appendMessage(connectedFolderRoot, "chat-concurrent", message(String(index), `message ${index}`))),
  );

  const messages = await readConversation(connectedFolderRoot, "chat-concurrent");
  assert.equal(messages.length, 20);
  assert.deepEqual(new Set(messages.map((item) => item.id)), new Set(Array.from({ length: 20 }, (_, index) => String(index))));
});

test("chat store rejects unsafe conversation ids", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-safe-id-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));

  await assert.rejects(
    () => appendMessage(connectedFolderRoot, "../outside", message("1", "escape attempt")),
    /Invalid conversation id/,
  );
  await assert.rejects(
    () => readConversation(connectedFolderRoot, "nested/chat"),
    /Invalid conversation id/,
  );
});

test("chat store skips malformed JSONL lines without deleting the transcript", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-malformed-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));

  const dir = conversationsDir(connectedFolderRoot);
  await mkdir(dir, { recursive: true });
  const path = join(dir, "chat-malformed.jsonl");
  const systemLine = JSON.stringify({ id: "system", role: "system", content: "Project chat", createdAt: "2026-01-01T00:00:00Z" });
  const userLine = JSON.stringify(message("1", "valid user message"));
  const original = `${systemLine}\nnot json\n${userLine}\n{"id":"bad","role":"unknown","content":"bad","createdAt":"2026-01-01T00:00:02Z"}\n`;
  await writeFile(path, original, "utf8");

  assert.deepEqual(await readConversation(connectedFolderRoot, "chat-malformed"), [
    { id: "system", role: "system", content: "Project chat", createdAt: "2026-01-01T00:00:00Z" },
    message("1", "valid user message"),
  ]);

  const summaries = await listConversations(connectedFolderRoot);
  assert.equal(summaries.length, 1);
  assert.equal(summaries[0]?.id, "chat-malformed");
  assert.equal(summaries[0]?.title, "New Chat");
  assert.equal(await readFile(path, "utf8"), original);
});

test("chat store keeps new appends readable after an unterminated malformed line", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-unterminated-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));

  const dir = conversationsDir(connectedFolderRoot);
  await mkdir(dir, { recursive: true });
  await writeFile(join(dir, "chat-unterminated.jsonl"), "truncated", "utf8");

  await appendMessage(connectedFolderRoot, "chat-unterminated", message("2", "after corruption"));

  assert.deepEqual(await readConversation(connectedFolderRoot, "chat-unterminated"), [
    message("2", "after corruption"),
  ]);
});

test("chat store preserves interrupted assistant output and completed activity", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-interruption-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));

  const assistantMessage: ChatMessage = {
    id: "assistant-interrupted-1",
    role: "assistant",
    content: "I inspected the manuscript and found",
    createdAt: "2026-01-01T00:00:01Z",
    interruption: {
      reason: "provider_error",
      message: "Provider returned an error while streaming.",
      retryAttempts: 3,
      provider: "openrouter",
      model: "z-ai/glm-5.2",
      activities: [{
        message: "Read complete",
        detail: "manuscript/chapter-one.md",
        toolName: "read",
        phase: "complete",
      }],
    },
  };

  await appendMessage(connectedFolderRoot, "chat-interrupted", assistantMessage);

  assert.deepEqual(await readConversation(connectedFolderRoot, "chat-interrupted"), [assistantMessage]);
});

test("chat store keeps the saved-reply mark only when it is exactly true", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-partial-response-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));
  const interruption = { reason: "cancelled" as const, message: "The agent was stopped before it completed this response.", retryAttempts: 0, provider: null, model: null, activities: [] };
  const kept: ChatMessage = { id: "assistant-partial-1", role: "assistant", content: "I moved the first two", createdAt: "2026-01-01T00:00:01Z", interruption: { ...interruption, partialResponse: true } };
  const placeholder: ChatMessage = { id: "assistant-partial-2", role: "assistant", content: "The agent was stopped before it completed a response.", createdAt: "2026-01-01T00:00:02Z", interruption };
  const malformed = { id: "assistant-partial-3", role: "assistant", content: "Stopped.", createdAt: "2026-01-01T00:00:03Z", interruption: { ...interruption, partialResponse: "yes" } } as unknown as ChatMessage;
  for (const message of [kept, placeholder, malformed]) await appendMessage(connectedFolderRoot, "chat-partial", message);
  const [readKept, readPlaceholder, readMalformed] = await readConversation(connectedFolderRoot, "chat-partial");
  assert.equal(readKept!.interruption?.partialResponse, true);
  assert.deepEqual(readPlaceholder, placeholder, "a record without the mark, as older builds wrote, reads back unchanged");
  assert.equal(readMalformed!.interruption?.reason, "cancelled", "a malformed mark keeps the interruption itself");
  assert.equal("partialResponse" in readMalformed!.interruption!, false, "and claims no saved reply");
});

test("chat store preserves bounded thinking and tool trails on successful replies", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-work-trail-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));

  const assistantMessage: ChatMessage = {
    id: "assistant-work-trail-1",
    role: "assistant",
    content: "The file is ready.",
    createdAt: "2026-01-01T00:00:01Z",
    workTrail: [
      { kind: "thinking", text: "I should inspect the requested file.", phase: "complete" },
      { kind: "tool", text: "Read complete", detail: "notes.md", toolName: "read", phase: "complete" },
    ],
  };

  await appendMessage(connectedFolderRoot, "chat-work-trail", assistantMessage);
  assert.deepEqual(await readConversation(connectedFolderRoot, "chat-work-trail"), [assistantMessage]);

  await appendMessage(connectedFolderRoot, "chat-invalid-work-trail", {
    ...assistantMessage,
    id: "assistant-invalid-work-trail",
    workTrail: [{ kind: "thinking", text: "x".repeat(32_001), phase: "complete" }],
  });
  const [sanitized] = await readConversation(connectedFolderRoot, "chat-invalid-work-trail");
  assert.equal(sanitized?.workTrail, undefined);

  // Reasoning a model keeps hidden has no text, so its duration is what the
  // trail keeps; without a duration the empty entry is not a trail at all.
  const timedTrail: ChatMessage["workTrail"] = [
    { kind: "thinking", text: "", phase: "complete", durationMs: 2_600 },
    { kind: "tool", text: "Read complete", detail: "notes.md", toolName: "read", phase: "complete" },
  ];
  await appendMessage(connectedFolderRoot, "chat-timed-work-trail", { ...assistantMessage, id: "assistant-timed-work-trail", workTrail: timedTrail });
  const [timed] = await readConversation(connectedFolderRoot, "chat-timed-work-trail");
  assert.deepEqual(timed?.workTrail, timedTrail);

  await appendMessage(connectedFolderRoot, "chat-untimed-hidden-thinking", {
    ...assistantMessage,
    id: "assistant-untimed-hidden-thinking",
    workTrail: [{ kind: "thinking", text: "", phase: "complete" }],
  });
  const [untimed] = await readConversation(connectedFolderRoot, "chat-untimed-hidden-thinking");
  assert.equal(untimed?.workTrail, undefined);
});

test("generated title persists after the first successful turn without overriding later manual renames", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-generated-title-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));

  const created = await createConversation(connectedFolderRoot);
  await appendMessage(connectedFolderRoot, created.id, message("1", "Review the launch checklist and identify missing owners."));
  const generated = await setGeneratedConversationTitle(connectedFolderRoot, created.id, "Review the launch checklist");
  assert.equal(generated.title, "Review the launch checklist");
  assert.equal(
    (await readConversation(connectedFolderRoot, created.id)).filter((item) => item.titleSource === "generated").length,
    1,
  );

  await setGeneratedConversationTitle(connectedFolderRoot, created.id, "A different generated title");
  const renamed = await renameConversation(connectedFolderRoot, created.id, "Launch owner review");
  await setGeneratedConversationTitle(connectedFolderRoot, created.id, "A third generated title");
  assert.equal(renamed.title, "Launch owner review");
  assert.equal((await listConversations(connectedFolderRoot))[0]?.title, "Launch owner review");
});

test("a failed first title request stays New Chat and is not repeated", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-title-attempt-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));

  const created = await createConversation(connectedFolderRoot);
  await appendMessage(connectedFolderRoot, created.id, message("1", "Please give this conversation a useful title."));
  assert.equal(conversationNeedsGeneratedTitle(await readConversation(connectedFolderRoot, created.id)), true);

  const attempted = await markConversationTitleAttempted(connectedFolderRoot, created.id);
  assert.equal(attempted.title, "New Chat");
  const transcript = await readConversation(connectedFolderRoot, created.id);
  assert.equal(transcript.filter((item) => item.titleSource === "attempted").length, 1);
  assert.equal(conversationNeedsGeneratedTitle(transcript), false);

  await markConversationTitleAttempted(connectedFolderRoot, created.id);
  assert.equal((await readConversation(connectedFolderRoot, created.id)).filter((item) => item.titleSource === "attempted").length, 1);
});

test("chat store persists archive and snooze state as append-only lifecycle events", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-lifecycle-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));

  await appendMessage(connectedFolderRoot, "chat-lifecycle", message("1", "Review the launch checklist."));
  const before = (await listConversations(connectedFolderRoot))[0]!;
  const archived = await updateConversationLifecycle(connectedFolderRoot, "chat-lifecycle", { archived: true });
  assert.ok(archived.archivedAt);
  assert.equal(archived.snoozedUntil, null);
  assert.equal(archived.updatedAt, before.updatedAt, "lifecycle bookkeeping must not make a Chat look newly active");

  const restored = await updateConversationLifecycle(connectedFolderRoot, "chat-lifecycle", { archived: false });
  assert.equal(restored.archivedAt, null);
  const snoozedUntil = new Date(Date.now() + 60 * 60 * 1_000).toISOString();
  const snoozed = await updateConversationLifecycle(connectedFolderRoot, "chat-lifecycle", { snoozedUntil });
  assert.equal(snoozed.snoozedUntil, snoozedUntil);
  assert.equal(snoozed.updatedAt, before.updatedAt);

  const resumed = await updateConversationLifecycle(connectedFolderRoot, "chat-lifecycle", { snoozedUntil: null });
  assert.equal(resumed.snoozedUntil, null);
  const lifecycleEvents = (await readConversation(connectedFolderRoot, "chat-lifecycle"))
    .filter((item) => item.kind === "conversation_lifecycle");
  assert.deepEqual(lifecycleEvents.map((item) => item.lifecycle), [
    { archived: true, snoozedUntil: null },
    { archived: false },
    { snoozedUntil },
    { snoozedUntil: null },
  ]);
});

test("chat store rejects past snoozes and snoozing archived Chats", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-lifecycle-invalid-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));

  await appendMessage(connectedFolderRoot, "chat-lifecycle-invalid", message("1", "Keep this for later."));
  await assert.rejects(
    () => updateConversationLifecycle(connectedFolderRoot, "chat-lifecycle-invalid", { snoozedUntil: "2020-01-01T00:00:00.000Z" }),
    /future snooze time/,
  );
  await updateConversationLifecycle(connectedFolderRoot, "chat-lifecycle-invalid", { archived: true });
  await assert.rejects(
    () => updateConversationLifecycle(connectedFolderRoot, "chat-lifecycle-invalid", { snoozedUntil: new Date(Date.now() + 3_600_000).toISOString() }),
    /Unarchive this Chat/,
  );
});

test("chat listing reuses cached summaries and rebuilds them when a transcript changes", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-index-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));
  await appendMessage(connectedFolderRoot, "chat-indexed", message("1", "Give this Chat a compact cache title."));
  await setGeneratedConversationTitle(connectedFolderRoot, "chat-indexed", "alpha");

  assert.equal((await listConversations(connectedFolderRoot))[0]?.title, "alpha");

  // Same size, same mtime, different bytes. The filesystem change identity
  // still moves, so an external rewrite must invalidate the derived cache.
  const transcript = join(conversationsDir(connectedFolderRoot), "chat-indexed.jsonl");
  const before = await stat(transcript);
  await writeFile(transcript, (await readFile(transcript, "utf8")).replace("alpha", "bravo"), "utf8");
  await utimes(transcript, before.atime, before.mtime);
  assert.equal((await stat(transcript)).size, before.size, "rewrite must preserve size for this assertion to mean anything");
  assert.equal((await listConversations(connectedFolderRoot))[0]?.title, "bravo", "a metadata-preserving rewrite invalidates the cached summary");

  // Appending moves both size and mtime, so the summary must be rebuilt.
  await appendMessage(connectedFolderRoot, "chat-indexed", message("2", "charlie"));
  assert.equal((await listConversations(connectedFolderRoot))[0]?.title, "bravo", "a later append keeps the updated title");
});

test("listing a Connected Folder never deletes a Chat that is still being started", async (t) => {
  const connectedFolderRoot = await mkdtemp(join(tmpdir(), "amplefile-chat-store-new-chat-survives-"));
  t.after(() => rm(connectedFolderRoot, { recursive: true, force: true }));

  // A Chat exists from the moment it is created; its first user message lands
  // a moment later, once the turn is reserved. Whoever lists Chats in that
  // window — the rail, an automation chat hop's sibling Connected Folder, a handoff into
  // another Connected Folder — must not make that turn fail as "Conversation not found."
  const created = await createConversation(connectedFolderRoot);
  const transcript = join(conversationsDir(connectedFolderRoot), `${created.id}.jsonl`);
  assert.deepEqual(await listConversations(connectedFolderRoot), [], "a Chat with no message yet is not listed");
  assert.ok((await stat(transcript).catch(() => null)), "listing left the started Chat in place");

  await appendMessage(connectedFolderRoot, created.id, message("1", "Review the rain plan."));
  const listed = await listConversations(connectedFolderRoot);
  assert.deepEqual(listed.map((entry) => entry.id), [created.id], "the Chat is listed once it carries a message");

  // Housekeeping still reclaims a Chat somebody opened and walked away from.
  const abandoned = await createConversation(connectedFolderRoot);
  const abandonedTranscript = join(conversationsDir(connectedFolderRoot), `${abandoned.id}.jsonl`);
  const longAgo = new Date(Date.now() - 10 * 60_000);
  await utimes(abandonedTranscript, longAgo, longAgo);
  assert.deepEqual(
    (await listConversations(connectedFolderRoot)).map((entry) => entry.id),
    [created.id],
    "an abandoned Chat is never listed",
  );
  assert.equal(await stat(abandonedTranscript).catch(() => null), null, "an abandoned Chat is reclaimed");
});
