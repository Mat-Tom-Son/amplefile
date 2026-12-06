import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { AmpleFileRequestStore } from "../src/local/requests/request-store.js";
import { startLocalApi } from "../src/local/server.js";
import { delegationIds, startFakeEngineChats, type ScriptedTurn, type SendFrame } from "./support/engine.js";

async function until(check: () => boolean) {
  for (let i = 0; i < 250; i++) {
    if (check()) return;
    await delay(20);
  }
  assert.fail("The delegated task did not reach its expected state.");
}

for (const agent of [false, true]) {
  test(`${agent ? "AmpleFile Agent" : "Worker"} delegation uses the owning Chat through admission, question, Stop and recovery`, async t => {
    const root = await mkdtemp(join(tmpdir(), "amplefile-delegate-"));
    const stateBase = join(root, "state");
    const started = Promise.withResolvers<{ script: ScriptedTurn; send: SendFrame; messageId: string }>();
    const chats = await startFakeEngineChats((messageId, send, script) => started.resolve({ messageId, send, script }));
    const api = await startLocalApi({ port: 0, stateBase, connectedFolderBase: join(root, "folders"), loadEnv: false, engine: chats.engine });
    t.after(async () => { await api.close(); await chats.close(); await rm(root, { recursive: true, force: true }); });
    const folder = agent ? undefined : (await api.actFacade.createConnectedFolder({ name: "Quotes" })).connectedFolder.id;
    if (folder) assert.match(folder, /^space-[a-f0-9]{16}$/);
    const input = { content: "Delegate a review.", newConversation: true, requestId: randomUUID() };
    const turn = folder ? await api.actFacade.sendMessage({ ...input, connectedFolder: folder }) : await api.actFacade.agentSend(input);
    const { script, send, messageId } = await started.promise;
    const rootRequest = api.requests.byTaskId(turn.taskId)!;
    assert.equal(rootRequest.owner.conversationId, turn.conversationId);
    assert.match(turn.conversationId, /^chat-[a-f0-9-]{36}$/);
    const assignment = { title: "Review", assignment: "Review the quotes.", harness: "codex", model: "gpt-6.2-astra" };
    const child = { ...assignment, ...delegationIds(), parentThreadId: script.threadId, parentMessageId: messageId };
    const nested = { ...assignment, ...delegationIds("review / " + "résumé".repeat(23)),
      parentThreadId: child.threadId, parentMessageId: child.messageId };
    const host = async (thread: string, method: string, params: unknown) => {
      const { url, token } = chats.engine.tools;
      return (await fetch(url, { method: "POST", headers: { "x-amplefile-thread": thread, authorization: "Bearer " + token },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "delegation/" + method, params }) })).json();
    };
    const reserve = (c: typeof child, parentTaskId?: string) => host(c.parentThreadId, "reserve", { ...c, parentTaskId });
    const refused = { ...child, parentMessageId: randomUUID() };
    for (let retry = 0; retry < 2; retry++) assert.match((await reserve(refused)).error.message, /different turn/);
    assert.equal(api.requests.children(rootRequest.requestId).length, 0);
    assert.deepEqual((await Promise.all([reserve(child), reserve(child)])).map(r => r.result.recorded), [true, true]);
    const [record] = api.requests.children(rootRequest.requestId);
    assert.equal(api.requests.children(rootRequest.requestId).length, 1);
    assert.deepEqual(record!.owner, rootRequest.owner);
    assert.equal(record!.parentTaskId, turn.taskId);
    assert.match(record!.turns[0]!.taskId, /^task-[a-f0-9-]{36}$/);
    assert.deepEqual((await reserve(nested, child.taskId)).result, { recorded: true });
    const nestedRecord = api.requests.byEngineTaskId(nested.taskId)!;
    assert.equal(nestedRecord.parentTaskId, record!.turns[0]!.taskId);
    assert.deepEqual(nestedRecord.owner, rootRequest.owner);
    assert.equal(api.requests.latestForConversation(turn.conversationId, { connectedFolderId: folder })?.requestId, rootRequest.requestId);

    const active = async (c: typeof child, wake: boolean) =>
      (await host(wake ? c.parentThreadId : c.threadId, "active", { taskIds: [c.taskId], wake })).result.recorded;
    assert.ok(await active(nested, false));
    assert.ok(await active(nested, true));
    const row = (c: typeof child) => ({ id: c.taskId, threadId: c.parentThreadId, childThreadId: c.threadId,
      title: c.title, origin: "app_owned", providerInstanceId: c.harness, model: c.model, status: "running" });
    send("subagent.updated", row(child));
    const requestId = "runtime-request:" + encodeURIComponent(nested.threadId) + ":user-input";
    let answered = false;
    let stopped = false;
    const rpc = chats.engine.rpc;
    const call = rpc.call.bind(rpc);
    rpc.call = async <T>(tag: string, args?: any): Promise<T> => {
      if (tag === "orchestration.dispatchCommand" && args.type === "runtime-request.respond") {
        assert.equal(args.threadId, nested.threadId);
        assert.equal(args.requestId, requestId);
        answered = true;
        return {} as T;
      }
      if (tag === "orchestration.dispatchCommand" && args.type === "thread.stop" && args.threadId === nested.threadId) {
        stopped = true;
        return {} as T;
      }
      const c = [child, nested].find(c => args?.threadId === c.threadId);
      if (tag === "orchestration.getThreadProjection" && c) return {
        thread: { id: c.threadId, forkedFrom: { nodeId: c.taskId }, lineage: { parentThreadId: c.parentThreadId, relationshipToParent: "subagent" } },
        runs: [], subagents: c === child ? [{ ...row(nested), status: stopped ? "cancelled" : "running" }] : [],
        providerTurns: [], runtimeRequests: c === nested && !answered ? [{ id: requestId, kind: "user_input", status: "pending", responseCapability: { type: "live" } }] : [],
        turnItems: c === nested ? [{ type: "user_input_request", requestId, questions: [{ id: "format", question: "Which format?", options: [] }] }] : [],
      } as T;
      return call(tag, args);
    };
    await until(() => api.requests.byEngineTaskId(nested.taskId)?.state === "waiting");
    const scope = folder ? "connected-folders/" + folder : "amplefile-agent";
    const url = new URL(`/api/${scope}/conversations/${turn.conversationId}/children`, api.origin);
    for (const c of [child, nested]) url.searchParams.append("child", c.taskId);
    const work = await (await fetch(url)).json();
    assert.equal(work.questions[0].requestId, requestId);
    const answer = await fetch(url, { method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify({ requestId, answers: { format: "PDF" } }) });
    assert.equal(answer.status, 200, await answer.text());
    await until(() => api.requests.byEngineTaskId(nested.taskId)?.engineChild?.status === "running");
    await api.actFacade.agentStop({ taskId: nestedRecord.turns[0]!.taskId });
    assert.ok(stopped);
    assert.equal(await active(nested, false), false);
    assert.ok(await active(child, false));
    await until(() => Boolean(api.requests.byEngineTaskId(nested.taskId)?.turns[0]?.settledAt));
    send("subagent.updated", { ...row(child), status: "completed", result: "Reviewed." });
    await until(() => Boolean(api.requests.byEngineTaskId(child.taskId)?.turns[0]?.settledAt));
    // A new T3 assignment can reuse the completed child's thread. Its node is derived from the new command.
    const followupCommand = encodeURIComponent(`command:mcp:${randomUUID()}:thread-send:${randomUUID()}`);
    const followup = { ...child, taskId: "node:delegated-task:" + followupCommand };
    assert.deepEqual((await reserve(followup)).result, { recorded: true });
    assert.equal(await active(child, false), false);
    assert.equal(await active(followup, false), true);
    const nextRecord = api.requests.latestForEngineThread(child.threadId, script.threadId, folder)!;
    assert.equal(nextRecord.engineChild?.taskId, followup.taskId);
    assert.notEqual(nextRecord.turns[0]!.taskId, record!.turns[0]!.taskId);
    assert.equal(nextRecord.parentTaskId, turn.taskId);
    send("subagent.updated", { ...row(followup), status: "completed", result: "Checked the total." });
    send("turn-item.updated", { id: randomUUID(), type: "assistant_message", text: "Review complete.", streaming: false });
    send("run.updated", { status: "completed" }, false);
    await until(() => Boolean(api.requests.byTaskId(turn.taskId)?.turns[0]?.settledAt));
    const reopened = await AmpleFileRequestStore.open({ rootPath: api.requests.rootPath });
    assert.equal(reopened.damagedRecordCount(), 0);
    assert.equal(reopened.byEngineTaskId(child.taskId)?.engineChild?.summary, "Reviewed.");
    assert.equal(reopened.byEngineTaskId(nested.taskId)?.engineChild?.status, "cancelled");
    assert.equal(reopened.latestForEngineThread(child.threadId, script.threadId, folder)?.engineChild?.summary, "Checked the total.");
    assert.equal(reopened.latestForEngineThread(nested.threadId, child.threadId, folder)?.requestId, nestedRecord.requestId);
  });
}

test("Stop reaches a delegated child after its parent's reply and drains its turn", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-stop-delegate-"));
  const ready = Promise.withResolvers<void>();
  const child = delegationIds();
  const chats = await startFakeEngineChats(async (_id, send, script) => {
    try {
      await script.reserveChild(child.taskId, child.threadId, "codex", "gpt-6.2-astra", "Review");
      send("subagent.updated", { id: child.taskId, childThreadId: child.threadId, threadId: script.threadId,
        title: "Review", origin: "app_owned", providerInstanceId: "codex", model: "gpt-6.2-astra", status: "running" });
      send("turn-item.updated", { id: randomUUID(), type: "assistant_message", text: "Review assigned.", streaming: false });
      send("run.updated", { status: "completed" }, false);
      ready.resolve();
    } catch (error) { ready.reject(error); }
  }, { answers: { "orchestration.getThreadProjection": { thread: {}, runs: [], providerTurns: [], turnItems: [] } } });
  const api = await startLocalApi({ port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "folders"),
    loadEnv: false, engine: chats.engine });
  t.after(async () => { await api.close(); await chats.close(); await rm(root, { recursive: true, force: true }); });
  const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Quotes" });
  const turn = await api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, newConversation: true, content: "Delegate a review." });
  await ready.promise;
  const record = api.requests.byEngineTaskId(child.taskId)!;
  await api.actFacade.abortTurn({ connectedFolder: connectedFolder.id, conversationId: turn.conversationId });
  await until(() => Boolean(api.requests.byTaskId(turn.taskId)?.turns[0]?.settledAt));
  assert.equal(api.requests.byEngineTaskId(child.taskId)?.engineChild?.status, "interrupted");
  assert.ok(chats.calls.some(({ payload }) => payload?.type === "thread.stop" && payload.threadId === record.engineChild!.parentThreadId));
});

for (const agent of [false, true]) {
  test(`a live question in the ${agent ? "AmpleFile Agent" : "Worker"} Chat settles wait and answers the same turn`, async t => {
    const root = await mkdtemp(join(tmpdir(), "amplefile-live-question-"));
    const fields = [
      { id: "day", question: "Which day?", options: [{ label: "Saturday", value: "sat" }] },
      { id: "projects", question: "Which projects?", multiSelect: true, required: true, minSelections: 2,
        options: [{ label: "Kitchen" }, { label: " Garden " }] },
      { id: "note", question: "What should I include?", options: [] },
    ];
    const launched = Promise.withResolvers<{ threadId: string; finish: () => void }>();
    const chats = await startFakeEngineChats((_id, send, script) => {
      send("runtime-request.updated", { id: "ask", kind: "user_input", status: "pending" });
      send("turn-item.updated", { type: "user_input_request", id: "item", requestId: "ask", questions: fields });
      launched.resolve({ threadId: script.threadId, finish: () => {
        send("turn-item.updated", { id: "reply", type: "assistant_message", text: "The checklist is ready." });
        send("run.updated", { status: "completed" });
      } });
    });
    const api = await startLocalApi({ port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "folders"), engine: chats.engine, loadEnv: false });
    t.after(async () => { await api.close(); await chats.close(); await rm(root, { recursive: true, force: true }); });
    const folder = agent ? undefined : (await api.actFacade.createConnectedFolder({ name: "Projects" })).connectedFolder.id;
    const message = { newConversation: true, content: "Plan the weekend work." };
    const turn = folder ? await api.actFacade.sendMessage({ ...message, connectedFolder: folder }) : await api.actFacade.agentSend(message);
    const status = () => folder ? api.actFacade.turnStatus({ connectedFolder: folder, taskId: turn.taskId }) : api.actFacade.agentTurnStatus({ taskId: turn.taskId });
    const chat = api.origin + "/api/" + (folder ? "connected-folders/" + folder : "amplefile-agent") + "/conversations/" + turn.conversationId;
    const { threadId, finish } = await launched.promise;
    await t.waitFor(async () => assert.equal((await status()).waitState, "waiting"));
    assert.equal((await status()).waitingForRuntimeAnswer, true);
    const work = await (await fetch(chat + "/work")).json();
    assert.deepEqual(work.work.runtimeQuestions, [{ requestId: "ask", questions: fields }]);
    assert.equal(work.work.label, "Question");
    const overview = await api.kernel.getOverview({ kind: "system" });
    assert.ok(overview.needsYou.some(item => item.ref?.taskId === turn.taskId && !item.ref.questionId));
    assert.equal(api.requests.byTaskId(turn.taskId)?.state, "working");
    if (folder) {
      const activity = await (await fetch(api.origin + "/api/connected-folders/activity")).json();
      assert.deepEqual(activity.questions, [{ connectedFolderId: folder, conversationId: turn.conversationId }]);
    }
    const answers = { day: "sat", projects: ["Garden", "Kitchen"], note: "Include the cost." };
    const answer = (taskId: string, values: unknown) => fetch(chat + "/runtime-questions", { method: "POST",
      headers: { "content-type": "application/json" }, body: JSON.stringify({ taskId, requestId: "ask", answers: values }) });
    assert.equal((await answer("another-task", answers)).status, 409);
    assert.equal((await answer(turn.taskId, { day: "sat" })).status, 409);
    const delivered = await answer(turn.taskId, answers);
    assert.equal(delivered.status, 200, await delivered.text());
    const responses = chats.calls.filter(call => call.payload?.type === "runtime-request.respond");
    assert.equal(responses.length, 1);
    const { commandId, ...command } = responses[0]!.payload;
    assert.equal(typeof commandId, "string");
    assert.deepEqual(command, { type: "runtime-request.respond", threadId, requestId: "ask", answers });
    await t.waitFor(async () => assert.equal((await status()).waitState, "running"));
    assert.equal((await answer(turn.taskId, answers)).status, 409);
    finish();
    await t.waitFor(async () => assert.equal((await status()).waitState, "settled"));
    assert.equal(api.requests.byTaskId(turn.taskId)?.turns.length, 1);
  });
}
