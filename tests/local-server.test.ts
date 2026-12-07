import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { request as httpRequest } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { reply, startFakeEngineChats } from "./support/engine.js";

import { appendMessage, createConversation, readConversationSummary } from "../src/local/agent/chat-store.js";
import { startLocalApi } from "../src/local/server.js";
import { defaultConnectedFolderAccent } from "../src/shared/connected-folder-appearance.js";
import { AmpleFileKernel } from "../src/local/amplefile-kernel.js";
import { AmpleFileRecentlyDeletedStore } from "../src/local/recently-deleted-store.js";

test("local API covers Connected Folder files and external restore points", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-api-test-"));
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
  });
  try {
    assert.ok(api.kernel instanceof AmpleFileKernel, "startLocalApi must expose its compatible default kernel");
    assert.deepEqual(await json(`${api.origin}/api/bootstrap`), {
      connectedFolders: [],
      agent: { configured: false },
      appearance: { version: 2, revision: 0, customizations: {} },
    });

    const created = await json(`${api.origin}/api/connected-folders`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name: "API Connected Folder" }),
    }) as { connectedFolder: { id: string } };

    const files = new FormData();
    files.set("targetFolderPath", "");
    files.set("relativePaths", JSON.stringify(["Notes/readme.md"]));
    files.append("files", new Blob(["# Hello\n"]), "readme.md");
    await ok(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/upload-local-files`, { method: "POST", body: files });
    const preview = await json(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/file?path=Notes%2Freadme.md`) as { text: string };
    assert.equal(preview.text, "# Hello\n");

    const checkpoint = await json(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/history/checkpoints`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ label: "API snapshot" }),
    }) as { checkpoint: { checkpointId: string; fileCount: number }; created: boolean };
    assert.equal(checkpoint.checkpoint.fileCount, 1);
    assert.equal(checkpoint.created, true);
    const duplicateCheckpoint = await json(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/history/checkpoints`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ label: "Same files" }),
    }) as { checkpoint: { checkpointId: string }; created: boolean };
    assert.equal(duplicateCheckpoint.checkpoint.checkpointId, checkpoint.checkpoint.checkpointId);
    assert.equal(duplicateCheckpoint.created, false);
  } finally {
    await api.close();
    await rm(sandbox, { recursive: true, force: true });
  }
});

test("file info hashes a file only when asked or small enough for History to keep versions of it", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-file-info-hash-"));
  const api = await startLocalApi({ port: 0, stateBase: join(sandbox, "state"), connectedFolderBase: join(sandbox, "content"), loadEnv: false });
  const previousCap = process.env.AMPLEFILE_HISTORY_MAX_FILE_BYTES;
  try {
    const created = await json(`${api.origin}/api/connected-folders`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name: "Info" }),
    }) as { connectedFolder: { id: string; connectedFolderRoot: string } };
    await writeFile(join(created.connectedFolder.connectedFolderRoot, "small.txt"), "small");
    await writeFile(join(created.connectedFolder.connectedFolderRoot, "large.bin"), "x".repeat(64));
    const info = (path: string, query = "") => json(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/file-info?path=${encodeURIComponent(path)}${query}`) as Promise<{ hashSha256: string | null; modifiedAt: string; sizeBytes: number }>;
    process.env.AMPLEFILE_HISTORY_MAX_FILE_BYTES = "16";
    assert.match((await info("small.txt")).hashSha256 ?? "", /^[0-9a-f]{64}$/, "a file History versions is hashed by default");
    const large = await info("large.bin");
    assert.equal(large.hashSha256, null, "a file too large for History is not read whole");
    assert.equal(large.sizeBytes, 64);
    assert.ok(large.modifiedAt);
    assert.match((await info("large.bin", "&hash=1")).hashSha256 ?? "", /^[0-9a-f]{64}$/, "a caller that asks gets the hash");
    assert.equal((await info("small.txt", "&hash=0")).hashSha256, null, "a caller that declines gets none");
  } finally {
    if (previousCap === undefined) delete process.env.AMPLEFILE_HISTORY_MAX_FILE_BYTES;
    else process.env.AMPLEFILE_HISTORY_MAX_FILE_BYTES = previousCap;
    await api.close();
    await rm(sandbox, { recursive: true, force: true });
  }
});

test("the local API answers only requests that name this computer or an allowed origin's host", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-host-check-"));
  const dev = await startLocalApi({ port: 0, stateBase: join(sandbox, "dev-state"), connectedFolderBase: join(sandbox, "dev-content"), loadEnv: false });
  const desktop = await startLocalApi({
    appMode: "desktop",
    port: 0,
    stateBase: join(sandbox, "desktop-state"),
    connectedFolderBase: join(sandbox, "desktop-content"),
    loadEnv: false,
    sessionToken: "session-token",
    allowedOrigins: ["amplefile-desktop://app"],
  });
  try {
    const status = (port: number, host: string | null, headers: Record<string, string> = {}) => new Promise<number>((resolveStatus, reject) => {
      const request = httpRequest({ host: "127.0.0.1", port, path: "/api/health", method: "GET", setHost: false, headers: { ...(host === null ? {} : { host }), ...headers } }, (response) => {
        response.resume();
        resolveStatus(response.statusCode ?? 0);
      });
      request.once("error", reject);
      request.end();
    });
    // The development API on its own port, by any loopback name.
    for (const host of [`127.0.0.1:${dev.port}`, `localhost:${dev.port}`, `LOCALHOST:${dev.port}`, `[::1]:${dev.port}`]) {
      assert.equal(await status(dev.port, host), 200, host);
    }
    // A proxy that keeps the development page's own host (Vite's rewrites it to the API's).
    assert.equal(await status(dev.port, "localhost:5173"), 200);
    assert.equal(await status(dev.port, "127.0.0.1:5173"), 200);
    // A rebound name, another port, or no Host at all is refused before any route runs.
    for (const host of [`attacker.example:${dev.port}`, "attacker.example", `127.0.0.1:${dev.port + 1}`, "localhost", "attacker.example:5173", `127.0.0.1.attacker.example:${dev.port}`]) {
      assert.equal(await status(dev.port, host), 403, host);
    }
    assert.ok([400, 403].includes(await status(dev.port, null)), "no Host (Node itself turns away an HTTP/1.1 request without one)");

    // The packaged app's token flow is unchanged, and a rebound name is refused even with the token.
    assert.equal(await status(desktop.port, `127.0.0.1:${desktop.port}`, { "x-amplefile-session": "session-token", origin: "amplefile-desktop://app" }), 200);
    assert.equal(await status(desktop.port, `127.0.0.1:${desktop.port}`), 401);
    assert.equal(await status(desktop.port, `attacker.example:${desktop.port}`, { "x-amplefile-session": "session-token" }), 403);
    // Every in-app caller uses the origin the API reports.
    assert.equal((await fetch(`${desktop.origin}/api/health`, { headers: { "x-amplefile-session": "session-token" } })).status, 200);
  } finally {
    await dev.close();
    await desktop.close();
    await rm(sandbox, { recursive: true, force: true });
  }
});

test("new Connected Folders start in colors no other Connected Folder uses", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-starting-colors-"));
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
  });
  try {
    const ids: string[] = [];
    for (const name of ["One", "Two", "Three", "Four", "Five", "Six"]) {
      const created = await json(`${api.origin}/api/connected-folders`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ name }),
      }) as { connectedFolder: { id: string } };
      ids.push(created.connectedFolder.id);
    }
    const linkedRoot = join(sandbox, "linked");
    await mkdir(linkedRoot);
    const linked = await json(`${api.origin}/api/connected-folders/local-folder`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ connectedFolderRoot: linkedRoot }),
    }) as { connectedFolder: { id: string } };
    ids.push(linked.connectedFolder.id);
    const boot = await json(`${api.origin}/api/bootstrap`) as {
      appearance: { customizations: Record<string, { primary?: { referenceHex: string } }> };
    };
    const colors = ids.map((id) => boot.appearance.customizations[id]?.primary?.referenceHex ?? defaultConnectedFolderAccent(id).hex);
    assert.equal(new Set(colors).size, ids.length, "created and registered Connected Folders all differ");
    for (const [id, customization] of Object.entries(boot.appearance.customizations)) {
      assert.notEqual(customization.primary?.referenceHex, defaultConnectedFolderAccent(id).hex, "a color its id already picks is not saved");
    }
  } finally {
    await api.close();
    await rm(sandbox, { recursive: true, force: true });
  }
});

test("uploads record additive restore points", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-additive-history-test-"));
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
  });
  try {
    const created = await json(`${api.origin}/api/connected-folders`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name: "Additive History Connected Folder" }),
    }) as { connectedFolder: { id: string } };

    const files = new FormData();
    files.set("targetFolderPath", "Dropped");
    files.set("relativePaths", JSON.stringify(["notes.md"]));
    files.append("files", new Blob(["dropped"]), "notes.md");
    const uploaded = await json(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/upload-local-files`, {
      method: "POST",
      body: files,
    }) as { uploaded: Array<{ path: string }>; safetyCheckpointId: string | null };
    assert.equal(uploaded.uploaded[0]?.path, "Dropped/notes.md");
    assert.ok(uploaded.safetyCheckpointId, "uploads must record a restore point");

    const checkpoints = await json(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/history/checkpoints`) as {
      checkpoints: Array<{ checkpointId: string; reason: string; deleteOnRestore: string[] }>;
    };
    const uploadCheckpoint = checkpoints.checkpoints.find((item) => item.checkpointId === uploaded.safetyCheckpointId);
    assert.equal(uploadCheckpoint?.reason, "pre_upload");
    assert.deepEqual(uploadCheckpoint?.deleteOnRestore, ["Dropped/notes.md"]);

    const restored = await json(
      `${api.origin}/api/connected-folders/${created.connectedFolder.id}/history/checkpoints/${uploaded.safetyCheckpointId}/restore`,
      { method: "POST" },
    ) as { restored: true; deletedFiles: string[] };
    assert.deepEqual(restored.deletedFiles, ["Dropped/notes.md"]);
    const missing = await fetch(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/file?path=Dropped%2Fnotes.md`);
    assert.equal(missing.ok, false, "restoring the upload checkpoint must remove the uploaded file");
  } finally {
    await api.close();
    await rm(sandbox, { recursive: true, force: true });
  }
});

test("desktop linked folders require the exact one-shot picker grant", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-desktop-grant-test-"));
  const linkedRoot = join(sandbox, "linked");
  const stateRoot = join(sandbox, "state");
  await mkdir(linkedRoot, { recursive: true });
  let available = true;
  const api = await startLocalApi({
    port: 0,
    appMode: "desktop",
    stateBase: stateRoot,
    sessionToken: "desktop-session",
    loadEnv: false,
    localFolderGrantProvider: {
      consumeLocalFolderGrant(input) {
        assert.deepEqual(input, { connectedFolderRoot: linkedRoot, grantId: "grant-1" });
        if (!available) return false;
        available = false;
        return true;
      },
    },
  });
  try {
    const headers = { "content-type": "application/json", "x-amplefile-session": "desktop-session" };
    const first = await fetch(`${api.origin}/api/connected-folders/local-folder`, {
      method: "POST",
      headers,
      body: JSON.stringify({ connectedFolderRoot: linkedRoot, folderGrantId: "grant-1" }),
    });
    assert.equal(first.status, 201, await first.text());
    const replay = await fetch(`${api.origin}/api/connected-folders/local-folder`, {
      method: "POST",
      headers,
      body: JSON.stringify({ connectedFolderRoot: linkedRoot, folderGrantId: "grant-1" }),
    });
    assert.equal(replay.status, 403);
  } finally {
    await api.close();
    await rm(sandbox, { recursive: true, force: true });
  }
});

test("chat streams snapshot running state and survive a throwing desktop activity observer", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-background-chat-test-"));
  const chats = await startFakeEngineChats();
  const activityCounts: number[] = [];
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
    engine: chats.engine,
    onAgentTurnActivity(activeTurns) {
      activityCounts.push(activeTurns);
      throw new Error("simulated desktop observer failure");
    },
  });
  const streamController = new AbortController();
  try {
    const created = await json(`${api.origin}/api/connected-folders`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name: "Background Connected Folder" }),
    }) as { connectedFolder: { id: string } };
    const createdConversation = await json(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/conversations`, {
      method: "POST",
    }) as { conversation: { id: string } };
    const conversationId = createdConversation.conversation.id;
    const streamResponse = await fetch(
      `${api.origin}/api/connected-folders/${created.connectedFolder.id}/conversations/${conversationId}/events`,
      { signal: streamController.signal },
    );
    assert.equal(streamResponse.ok, true);
    const streamEvents: TestStreamEvent[] = [];
    const pump = pumpSseEvents(streamResponse, streamEvents).catch((error: unknown) => {
      if (!(error instanceof DOMException && error.name === "AbortError")) throw error;
    });

    await waitFor(() => streamEvents.some((event) => event.type === "turn_state" && event.running === false));
    const firstPost = await fetch(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/conversations/${conversationId}/messages`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ content: "Finish this." }),
    });
    assert.equal(firstPost.status, 202, await firstPost.text());
    await waitFor(() => streamEvents.some((event) => event.type === "turn_state" && event.running === true));
    await waitFor(() => activityCounts.length >= 2 && activityCounts.at(-1) === 0);
    assert.deepEqual(activityCounts.slice(0, 2), [1, 0]);

    // If the observer exception escaped changeTurnCount, the running key would
    // remain stranded and this second turn would return 409.
    const secondPost = await fetch(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/conversations/${conversationId}/messages`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ content: "Finish this." }),
    });
    assert.equal(secondPost.status, 202, await secondPost.text());
    await waitFor(() => activityCounts.length >= 4 && activityCounts.at(-1) === 0);
    assert.deepEqual(activityCounts.slice(2, 4), [1, 0]);

    streamController.abort();
    await pump;
  } finally {
    streamController.abort();
    await api.close();
    await rm(sandbox, { recursive: true, force: true });
  }
});

test("automatic titles and later manual renames persist for Connected Folder and AmpleFile Agent Chats", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-chat-title-settlement-test-"));
  const stateBase = join(sandbox, "state");
  const connectedFolderBase = join(sandbox, "content");
  const chats = await startFakeEngineChats(reply("Completed the requested work."), { title: "Generated conversation title" });
  let api = await startLocalApi({ port: 0, stateBase, connectedFolderBase, loadEnv: false, engine: chats.engine });
  try {
    const created = await json(`${api.origin}/api/connected-folders`, {
      method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ name: "Title settlement" }),
    }) as { connectedFolder: { id: string } };
    const folderConversation = await json(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/conversations`, { method: "POST" }) as { conversation: { id: string } };
    const folderUrl = `${api.origin}/api/connected-folders/${created.connectedFolder.id}/conversations/${folderConversation.conversation.id}`;
    const folderAccepted = await json(`${folderUrl}/messages`, {
      method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ content: "Name this Worker Chat." }),
    }) as { taskId: string };
    await waitForAsync(async () => (await json(folderUrl) as { messages: Array<{ titleSource?: string; content: string }> }).messages
      .some((message) => message.titleSource === "generated" && message.content === "Generated conversation title"));
    await waitForAsync(async () => (await api.actFacade.turnStatus({ connectedFolder: created.connectedFolder.id, taskId: folderAccepted.taskId })).task.state !== "running");
    const folderRenamed = await json(folderUrl, {
      method: "PATCH", headers: { "content-type": "application/json" }, body: JSON.stringify({ title: "Folder manual title" }),
    }) as { conversation: { title: string } };
    assert.equal(folderRenamed.conversation.title, "Folder manual title");

    const ampleFileAgentAccepted = await json(`${api.origin}/api/amplefile-agent/messages`, {
      method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ content: "Name this AmpleFile Agent Chat.", newConversation: true }),
    }) as { conversationId: string; taskId: string };
    const ampleFileAgentUrl = `${api.origin}/api/amplefile-agent/conversations/${ampleFileAgentAccepted.conversationId}`;
    await waitForAsync(async () => (await json(ampleFileAgentUrl) as { messages: Array<{ titleSource?: string; content: string }> }).messages
      .some((message) => message.titleSource === "generated" && message.content === "Generated conversation title"));
    await waitForAsync(async () => (await api.actFacade.agentTurnStatus({ taskId: ampleFileAgentAccepted.taskId })).task.state !== "running");
    const ampleFileAgentRenamed = await json(`${ampleFileAgentUrl}/title`, {
      method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ title: "Management manual title" }),
    }) as { conversation: { title: string } };
    assert.equal(ampleFileAgentRenamed.conversation.title, "Management manual title");

    await api.close();
    api = await startLocalApi({ port: 0, stateBase, connectedFolderBase, loadEnv: false, engine: chats.engine });
    const folderList = await json(`${api.origin}/api/connected-folders/${created.connectedFolder.id}/conversations`) as { conversations: Array<{ id: string; title: string }> };
    assert.equal(folderList.conversations.find((item) => item.id === folderConversation.conversation.id)?.title, "Folder manual title");
    const ampleFileAgentList = await json(`${api.origin}/api/amplefile-agent/conversations`) as { conversations: Array<{ id: string; title: string }> };
    assert.equal(ampleFileAgentList.conversations.find((item) => item.id === ampleFileAgentAccepted.conversationId)?.title, "Management manual title");
  } finally {
    await api.close();
    await chats.close();
    await rm(sandbox, { recursive: true, force: true });
  }
});

test("Worker Chats delete only into Recently deleted, refuse while work is outstanding, and restore into their own Connected Folder", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-folder-chat-delete-test-"));
  const chats = await startFakeEngineChats();
  const held: Array<{ taskId: string; release: () => void }> = [];
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
    engine: chats.engine,
    beforeAgentPrompt: async (event) => {
      await new Promise<void>((release) => held.push({ taskId: event.taskId, release }));
    },
  });
  const addChat = async (connectedFolderRoot: string, title: string) => {
    const conversation = await createConversation(connectedFolderRoot, title);
    await appendMessage(connectedFolderRoot, conversation.id, {
      id: `message-${conversation.id}`, role: "user", content: `Notes for ${title}.`, createdAt: new Date().toISOString(),
    });
    return conversation.id;
  };
  try {
    const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Chat deletion" });
    const chatUrl = (conversationId: string) => `${api.origin}/api/connected-folders/${connectedFolder.id}/conversations/${conversationId}`;
    const listed = async () => (await json(`${api.origin}/api/connected-folders/${connectedFolder.id}/conversations`) as { conversations: Array<{ id: string; title: string }> }).conversations;

    // A running turn and an open question both hold the Chat in place.
    const sent = await api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, newConversation: true, content: "Hold on." });
    await waitFor(() => held.some((turn) => turn.taskId === sent.taskId));
    const whileRunning = await fetch(chatUrl(sent.conversationId), { method: "DELETE" });
    assert.equal(whileRunning.status, 409);
    assert.match((await whileRunning.json() as { error: string }).error, /Wait for the current turn to finish/);
    await api.actFacade.chatAsk({ connectedFolder: connectedFolder.id, taskId: sent.taskId, question: "Which quarter?", respondent: "person" });
    held.splice(0).forEach((turn) => turn.release());
    await waitForAsync(async () => (await api.actFacade.turnStatus({ connectedFolder: connectedFolder.id, taskId: sent.taskId })).task.state !== "running");
    const whileWaiting = await fetch(chatUrl(sent.conversationId), { method: "DELETE" });
    assert.equal(whileWaiting.status, 409);
    assert.match((await whileWaiting.json() as { error: string }).error, /Finish or stop this Chat's outstanding work before deleting it/);
    assert.ok(await readConversationSummary(connectedFolder.connectedFolderRoot, sent.conversationId), "a refused delete leaves the transcript in place");

    const missing = await fetch(chatUrl("no-such-chat"), { method: "DELETE" });
    assert.equal(missing.status, 404);

    // An idle Chat moves into Recently deleted under its title.
    const conversationId = await addChat(connectedFolder.connectedFolderRoot, "Quarterly notes");
    const removed = await json(chatUrl(conversationId), { method: "DELETE" }) as {
      deleted: { conversationId: string; recentlyDeleted: { entryId: string; restoreBy: string } };
    };
    assert.equal(removed.deleted.conversationId, conversationId);
    assert.ok(removed.deleted.recentlyDeleted.restoreBy);
    assert.equal(await readConversationSummary(connectedFolder.connectedFolderRoot, conversationId), null);
    assert.equal((await listed()).some((item) => item.id === conversationId), false);
    const entry = (await api.actFacade.recentlyDeletedList()).entries.find((item) => item.id === removed.deleted.recentlyDeleted.entryId);
    assert.equal(entry?.reason, "chats.delete");
    assert.equal(entry?.kind, "file");
    assert.equal(entry?.name, "Quarterly notes", "Recently deleted names a Chat by its title, never its transcript id");
    assert.equal(entry?.connectedFolderId, connectedFolder.id);
    assert.equal(entry?.connectedFolderName, "Chat deletion");
    assert.equal(entry?.originalPath, `.amplefile/conversations/${conversationId}.jsonl`);
    assert.equal(entry?.restorable, "in-place");
    const receipts = (await readFile(join(sandbox, "state", "cli", "receipts", "act.jsonl"), "utf8"))
      .trim().split("\n").map((line) => JSON.parse(line) as { command: string; outcome: string; detail?: string });
    assert.equal(receipts.find((receipt) => receipt.command === "chats.delete" && receipt.outcome === "ok")?.detail,
      `Connected Folder ${connectedFolder.id}; conversation ${conversationId}; trash ${removed.deleted.recentlyDeleted.entryId}`);

    // A restore never collision-renames a transcript into another identity.
    await createConversation(connectedFolder.connectedFolderRoot, "Replacement", conversationId);
    await assert.rejects(() => api.actFacade.recentlyDeletedRestore({ entry: removed.deleted.recentlyDeleted.entryId }), /identity already exists/);
    await rm(join(connectedFolder.connectedFolderRoot, ".amplefile", "conversations", `${conversationId}.jsonl`));
    const { restored } = await api.actFacade.recentlyDeletedRestore({ entry: removed.deleted.recentlyDeleted.entryId });
    assert.equal(restored.kind, "file");
    if (restored.kind !== "file" && restored.kind !== "folder") throw new Error("expected a file restore");
    assert.equal(restored.connectedFolder.id, connectedFolder.id);
    assert.equal(restored.path, `.amplefile/conversations/${conversationId}.jsonl`);
    assert.equal(restored.safetyCheckpointId, null, ".amplefile/ is outside History, so there is no restore point");
    assert.equal((await listed()).find((item) => item.id === conversationId)?.title, "Quarterly notes");

    // A Chat whose Connected Folder is gone has nowhere to go back to.
    const orphanId = await addChat(connectedFolder.connectedFolderRoot, "Orphaned notes");
    const orphan = await json(chatUrl(orphanId), { method: "DELETE" }) as { deleted: { recentlyDeleted: { entryId: string } } };
    const folderWhileWaiting = await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}`, { method: "DELETE" });
    assert.equal(folderWhileWaiting.status, 409, "the earlier waiting Chat still owns unfinished work in this Connected Folder");
    await api.actFacade.agentStop({ taskId: sent.taskId });
    await ok(`${api.origin}/api/connected-folders/${connectedFolder.id}`, { method: "DELETE" });
    const orphanEntry = (await api.actFacade.recentlyDeletedList()).entries.find((item) => item.id === orphan.deleted.recentlyDeleted.entryId);
    assert.equal(orphanEntry?.restorable, "blocked");
    await assert.rejects(() => api.actFacade.recentlyDeletedRestore({ entry: orphan.deleted.recentlyDeleted.entryId }), /no longer registered/);
  } finally {
    held.splice(0).forEach((turn) => turn.release());
    await api.close();
    await rm(sandbox, { recursive: true, force: true });
  }
});

test("restoring a Worker Chat reserves its identity against concurrent creation and CLI edits", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-chat-restore-fence-"));
  const recentlyDeleted = await AmpleFileRecentlyDeletedStore.open({ rootPath: join(sandbox, "recently-deleted") });
  const originalRestore = recentlyDeleted.restoreTree.bind(recentlyDeleted);
  let releaseRestore!: () => void;
  let enteredRestore!: () => void;
  const restoreEntered = new Promise<void>((resolve) => { enteredRestore = resolve; });
  const restoreHeld = new Promise<void>((resolve) => { releaseRestore = resolve; });
  recentlyDeleted.restoreTree = async (...args) => {
    enteredRestore();
    await restoreHeld;
    return originalRestore(...args);
  };
  const api = await startLocalApi({
    port: 0, stateBase: join(sandbox, "state"), connectedFolderBase: join(sandbox, "content"), loadEnv: false, recentlyDeletedStore: recentlyDeleted,
  });
  try {
    const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Restore fence" });
    const conversation = await createConversation(connectedFolder.connectedFolderRoot, "Saved chat");
    await appendMessage(connectedFolder.connectedFolderRoot, conversation.id, {
      id: "message-original", role: "user", content: "Keep this message.", createdAt: new Date().toISOString(),
    });
    const url = `${api.origin}/api/connected-folders/${connectedFolder.id}/conversations`;
    const { deleted } = await json(`${url}/${conversation.id}`, { method: "DELETE" }) as { deleted: { recentlyDeleted: { entryId: string } } };
    const restoring = api.actFacade.recentlyDeletedRestore({ entry: deleted.recentlyDeleted.entryId });
    await restoreEntered;
    try {
      const creating = await fetch(url, {
        method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ conversationId: conversation.id }),
      });
      assert.equal(creating.status, 409, "a restore must not race an optimistic Chat creation with the same id");
      for (const mutate of [
        () => api.actFacade.chatRename({ connectedFolder: connectedFolder.id, conversationId: conversation.id, title: "Other title" }),
        () => api.actFacade.chatSnooze({ connectedFolder: connectedFolder.id, conversationId: conversation.id, until: new Date(Date.now() + 60_000).toISOString() }),
        () => api.actFacade.chatArchive({ connectedFolder: connectedFolder.id, conversationId: conversation.id }),
        () => api.actFacade.chatResume({ connectedFolder: connectedFolder.id, conversationId: conversation.id }),
      ]) {
        await assert.rejects(mutate, (error: unknown) =>
          error instanceof Error && "code" in error && error.code === "conflict", "CLI edits share the identity reservation");
      }
    } finally {
      releaseRestore();
      await restoring;
    }
    assert.equal((await readConversationSummary(connectedFolder.connectedFolderRoot, conversation.id))?.title, "Saved chat");
    const renamed = await api.actFacade.chatRename({ connectedFolder: connectedFolder.id, conversationId: conversation.id, title: "Restored chat" });
    assert.equal(renamed.conversation.title, "Restored chat", "restoring releases the fence after its final write");
  } finally {
    releaseRestore();
    await api.close();
    await rm(sandbox, { recursive: true, force: true });
  }
});

async function json(url: string, init?: RequestInit): Promise<unknown> {
  const response = await fetch(url, init);
  const text = await response.text();
  assert.equal(response.ok, true, text);
  return JSON.parse(text) as unknown;
}

async function ok(url: string, init?: RequestInit): Promise<void> {
  const response = await fetch(url, init);
  const text = await response.text();
  assert.equal(response.ok, true, text);
}

interface TestStreamEvent {
  type?: string;
  running?: boolean;
  message?: string;
  request?: { id?: string; message?: string };
}

async function pumpSseEvents(response: Response, events: TestStreamEvent[]): Promise<void> {
  const reader = response.body?.getReader();
  assert.ok(reader);
  const decoder = new TextDecoder();
  let buffer = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return;
    buffer += decoder.decode(value, { stream: true });
    let boundary = buffer.indexOf("\n\n");
    while (boundary >= 0) {
      const frame = buffer.slice(0, boundary);
      buffer = buffer.slice(boundary + 2);
      const data = frame
        .split(/\r?\n/)
        .filter((line) => line.startsWith("data:"))
        .map((line) => line.slice(5).trimStart())
        .join("\n");
      if (data) events.push(JSON.parse(data) as TestStreamEvent);
      boundary = buffer.indexOf("\n\n");
    }
  }
}

async function waitFor(predicate: () => boolean, timeoutMs = 10_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!predicate()) {
    if (Date.now() >= deadline) throw new Error("Timed out waiting for background chat state.");
    await new Promise<void>((resolve) => setTimeout(resolve, 10));
  }
}

async function waitForAsync(predicate: () => Promise<boolean>, timeoutMs = 10_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!await predicate()) {
    if (Date.now() >= deadline) throw new Error("Timed out waiting for asynchronous server state.");
    await new Promise<void>((resolve) => setTimeout(resolve, 20));
  }
}
