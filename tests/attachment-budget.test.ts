import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { prepareAttachmentContext } from "../src/local/agent/attachment-budget.js";
import { buildTurnContextMessage } from "../src/local/agent/chat-turn.js";
import { estimateTokens, type LoadedConversationContextAttachment } from "../src/local/conversation-context.js";

const render = (attachment: LoadedConversationContextAttachment) => buildTurnContextMessage({ contextAttachments: [attachment] });

test("attachment admission follows the room the Chat has left, for text and for image bodies", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-context-capacity-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const where = { cwd: root, conversationId: "capacity", stateRoot: root };
  const text = "a".repeat(400_000);
  const big: LoadedConversationContextAttachment[] = [{
    sourcePath: "large.txt", sourceFileName: "large.txt", sourceSizeBytes: text.length,
    mode: "full_original_text", includedInPrompt: true, reason: null, estimatedTokens: estimateTokens(text),
    budgetTokens: 200_000, provenance: [], warnings: [], userLabel: "Full text", detail: "", text,
  }];
  assert.equal((await prepareAttachmentContext(big, 200_000, render, where)).attachments[0]!.includedInPrompt, true);
  // The same file, prepared for a roomy model, meets a Chat that is nearly full.
  const crowded = (await prepareAttachmentContext(big, 10_000, render, where)).attachments;
  assert.equal(crowded[0]!.includedInPrompt, false);
  assert.equal(crowded[0]!.sourcePath, "large.txt");
  assert.match(crowded[0]!.reason!, /Read the file with tools/);
  assert.equal(big[0]!.includedInPrompt, true, "admission does not mutate prepared input");
});

test("a tight budget keeps every file reference and leaves image bodies out", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-context-images-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const where = { cwd: root, conversationId: "images", stateRoot: root };
  const attachment: LoadedConversationContextAttachment = {
    sourcePath: "image.png", sourceFileName: "image.png", sourceSizeBytes: 100,
    mode: "image", includedInPrompt: true, reason: null, estimatedTokens: 500,
    budgetTokens: 1000, provenance: [], warnings: [], userLabel: "Image", detail: "", text: null,
    image: { bytes: Buffer.from([0]), mimeType: "image/png", width: 600, height: 600, originalWidth: 600, originalHeight: 600 },
  };
  const limited = (await prepareAttachmentContext([attachment, { ...attachment, sourcePath: "second.png" }], 600, render, where)).attachments;
  assert.equal(limited.length, 2);
  assert.equal(limited.filter((item) => item.image).length, 0, "reference overhead is reserved before admitting image bodies");
  const admitted = (await prepareAttachmentContext([attachment], 1000, render, where)).attachments;
  assert.deepEqual(admitted[0]!.image?.bytes, Buffer.from([0]));
});

test("reference overflow preserves every selected path in a body-free ordinary manifest", async (t) => {
  const { readFile, readdir, stat } = await import("node:fs/promises");
  const { createHash } = await import("node:crypto");
  const root = await mkdtemp(join(tmpdir(), "amplefile-reference-overflow-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const attachments: LoadedConversationContextAttachment[] = Array.from({ length: 75 }, (_, index) => ({
    sourcePath: `selected/${index}.txt`, sourceFileName: `${index}.txt`, sourceSizeBytes: 4096,
    mode: "full_original_text", includedInPrompt: true, reason: null, estimatedTokens: 2000,
    budgetTokens: 2000, provenance: ["SHOULD_NOT_COPY_PROVENANCE"], warnings: ["SHOULD_NOT_COPY_WARNINGS"], userLabel: "Text", detail: "", text: "SHOULD_NOT_COPY_BODY",
  }));
  const result = await prepareAttachmentContext(attachments, 100, render, { cwd: join(root, "folder"), conversationId: "selected-turn", taskId: "task-1", stateRoot: root });
  assert.deepEqual(result.attachments, []);
  assert.equal(result.referenceManifest?.count, 75);
  assert.ok(result.referenceManifest!.path.startsWith(join(root, "attachment-artifacts")));
  const text = await readFile(result.referenceManifest!.path, "utf8");
  const manifest = JSON.parse(text);
  assert.equal(manifest.owner.conversationId, "selected-turn"); assert.equal(manifest.owner.taskId, "task-1");
  assert.equal(manifest.references.length, 75); assert.equal(manifest.references.at(-1).path, "selected/74.txt");
  assert.deepEqual(manifest.references.map((item: { path: string }) => item.path), attachments.map((item) => item.sourcePath));
  assert.equal(result.referenceManifest!.sha256, createHash("sha256").update(text).digest("hex"));
  assert.doesNotMatch(text, /SHOULD_NOT_COPY/);
  assert.equal((await stat(result.referenceManifest!.path)).mode & 0o777, 0o600);
  assert.match(manifest.retention, /until deliberately removed/);
  const prompt = buildTurnContextMessage({ attachmentReferenceManifest: result.referenceManifest });
  assert.match(prompt, /75 attachment paths/); assert.ok(prompt.includes(result.referenceManifest!.path));
  assert.match(prompt, /Read the manifest.*in ranges/); assert.doesNotMatch(prompt, /selected\/74.txt/);
  const second = await prepareAttachmentContext(attachments, 0, render, { cwd: root, conversationId: "other-turn", stateRoot: root });
  assert.notEqual(second.referenceManifest!.path, result.referenceManifest!.path);
  assert.equal((await readdir(join(root, "attachment-artifacts"))).length, 2, "another turn never overwrites or cleans the first manifest");
  assert.equal(await readFile(result.referenceManifest!.path, "utf8"), text);
});

test("fitting attachment references stay inline without creating artifacts and session fallback is explicit", async (t) => {
  const { access, readFile } = await import("node:fs/promises");
  const root = await mkdtemp(join(tmpdir(), "amplefile-reference-inline-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const attachment: LoadedConversationContextAttachment = { sourcePath: "one.txt", sourceFileName: "one.txt", sourceSizeBytes: 4,
    mode: "full_original_text", includedInPrompt: true, reason: null, estimatedTokens: 2, budgetTokens: 1000,
    provenance: [], warnings: [], userLabel: "Text", detail: "", text: "text" };
  const inline = await prepareAttachmentContext([attachment], 1000, render, { cwd: root, conversationId: "inline", stateRoot: root });
  assert.equal(inline.attachments[0]!.text, "text"); assert.equal(inline.referenceManifest, undefined);
  await assert.rejects(access(join(root, "attachment-artifacts")), { code: "ENOENT" });
  const overflow = await prepareAttachmentContext([attachment], 0, render, { cwd: root, conversationId: "overflow", stateRoot: root });
  assert.ok(overflow.referenceManifest!.path.startsWith(join(root, "attachment-artifacts")));
  assert.equal(JSON.parse(await readFile(overflow.referenceManifest!.path, "utf8")).references[0].path, "one.txt");
  const empty = await prepareAttachmentContext([], 0, render, { cwd: root, conversationId: "empty", stateRoot: root });
  assert.deepEqual(empty, { attachments: [] });
});
