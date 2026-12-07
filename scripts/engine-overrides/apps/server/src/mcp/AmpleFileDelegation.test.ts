// Provider resolution and command dispatch through the pinned orchestrator, with no installed harness.
import assert from "node:assert/strict";
import test from "node:test";
import { createServer } from "node:http";
import { randomUUID } from "node:crypto";
import * as NodeCrypto from "@effect/platform-node/NodeCrypto";
import * as NodeServices from "@effect/platform-node/NodeServices";
import { CommandId, EnvironmentId, MessageId, NodeId, ProjectId, ProviderDriverKind, ProviderInstanceId, RunId, ThreadId,
  type OrchestrationV2ServerCommand, type OrchestrationV2ThreadProjection, type ServerProvider } from "@t3tools/contracts";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import { addClaudeLedgerUsage, claudeLedgerDelta, claudeModelLedger, normalizeClaudeTurnTokenUsage } from "../provider/ClaudeTurnTokenUsage.ts";
import { OrchestratorV2 } from "../orchestration-v2/Orchestrator.ts";
import { userFacingDispatchErrorMessage } from "../orchestration-v2/UserFacingErrors.ts";
import { CodexProviderCapabilitiesV2 } from "../orchestration-v2/Adapters/CodexAdapterV2.ts";
import * as Replay from "../orchestration-v2/testkit/ProviderReplayHarness.ts";
import { layerFromAdapters } from "../orchestration-v2/ProviderAdapterRegistry.ts";
import type { ProviderAdapterV2 } from "@t3tools/provider-core/server/ProviderAdapter";
import * as ServerSettings from "../serverSettings.ts";
import { ThreadManagementService } from "../orchestration-v2/ThreadManagementService.ts";
import { ThreadLaunchService } from "../orchestration-v2/ThreadLaunchService.ts";
import { ProviderAdapterRegistryV2 } from "../orchestration-v2/ProviderAdapterRegistry.ts";
import { ProviderRegistry } from "../provider/ProviderRegistry.ts";
import { ProjectService } from "../project/ProjectService.ts";
import { ScheduledTaskService } from "../scheduledTasks/ScheduledTaskService.ts";
import { SecretRequests } from "../secrets/SecretRequests.ts";
import { RemoteDelegation } from "../peer/RemoteDelegation.ts";
import { GitVcsDriver } from "../vcs/GitVcsDriver.ts";
import * as Orchestrator from "./OrchestratorMcpService.ts";
import type { McpThreadInvocationScope } from "./McpInvocationContext.ts";

test("Claude can delegate to a Ready Codex model in its own folder, and capabilities omit unavailable apps", async () => {
  const workspaceRoot = "/work/quotes";
  const threadId = ThreadId.make(randomUUID());
  const projectId = ProjectId.make("quotes");
  const sessionId = randomUUID();
  const clientRequestId = randomUUID();
  const command = encodeURIComponent(`command:mcp:${sessionId}:delegate-task:${clientRequestId}`);
  const childThreadId = ThreadId.make("thread:delegated-task:" + command);
  const provider = (name: string, slug: string, ready: boolean): ServerProvider => ({
    instanceId: ProviderInstanceId.make(name), driver: ProviderDriverKind.make(name), enabled: true, installed: ready,
    status: ready ? "ready" : "disabled", auth: { status: ready ? "authenticated" : "unknown" },
    version: null, checkedAt: "2026-10-01T00:00:00.000Z", skills: [], slashCommands: [],
    models: [{ slug, name: slug, isCustom: false, capabilities: null }],
  });
  const claude = provider("claudeAgent", "opus", true);
  const codex = provider("codex", "gpt-6.2-astra", true);
  const providers = [claude, codex, provider("pi", "other", false)];
  const modelSelection = { instanceId: claude.instanceId, model: "opus" };
  const target = { providerInstanceId: codex.instanceId, model: "gpt-6.2-astra" };
  const task = { id: NodeId.make("node:delegated-task:" + command), threadId, origin: "app_owned", childThreadId, ...target, status: "running", result: null };
  const commands: OrchestrationV2ServerCommand[] = [];
  const scope: McpThreadInvocationScope = { environmentId: EnvironmentId.make("local"), requestNamespace: sessionId, issuedAt: 1,
    capabilities: new Set(["orchestration"]), client: undefined, thread: { threadId, providerSessionId: sessionId, providerInstanceId: claude.instanceId } };
  const dependencies = Layer.mergeAll(NodeServices.layer, NodeCrypto.layer, ServerSettings.layerTest(),
    Layer.mock(ProviderRegistry)({ getProviders: Effect.succeed(providers), refreshWorkspaceSnapshot: () => Effect.succeed(providers) }),
    Layer.mock(ProviderAdapterRegistryV2)({ list: () => Effect.succeed(providers.map(p => p.instanceId)),
      get: id => Effect.succeed({ instanceId: id } as never) }),
    Layer.mock(ProjectService)({ workspaceScanDirectory: cwd => Effect.succeed(cwd), getById: () => Effect.succeedSome({ id: projectId, workspaceRoot } as never) }),
    Layer.mock(ThreadManagementService)({ assertProviderInstanceEnabled: () => Effect.void, isProviderInstanceEnabledForProject: () => Effect.succeed(true), hasReceipt: () => Effect.succeed(false),
      getThreadRecords: id => Effect.succeed({ thread: { id, projectId, title: "Quotes",
        modelSelection: id !== threadId && commands[0] && "modelSelection" in commands[0] ? commands[0].modelSelection : modelSelection, runtimeMode: "full-access",
        interactionMode: "default" }, runs: id !== threadId ? [] : [{ id: RunId.make("parent-run"), ordinal: 1, status: "running",
        rootNodeId: NodeId.make("root"), providerInstanceId: claude.instanceId, modelSelection }],
        subagents: id === threadId && commands.length ? [task] : [], providerThreads: [], providerTurns: [], contextTransfers: [],
        messages: [], runtimeRequests: [], turnItems: [] } as unknown as OrchestrationV2ThreadProjection),
      dispatch: command => Effect.sync(() => {
        commands.push(command);
        return { sequence: 1, storedEvents: [{ event: { type: "subagent.updated", payload: task } }] } as never;
      }),
    }),
    Layer.mock(SecretRequests)({}), Layer.mock(RemoteDelegation)({}), Layer.mock(ScheduledTaskService)({}),
    Layer.mock(ThreadLaunchService)({}), Layer.mock(GitVcsDriver)({}));
  await Effect.runPromise(Effect.gen(function* () {
    const service = yield* Orchestrator.OrchestratorMcpService;
    const capabilities = yield* service.capabilities(scope);
    assert.deepEqual(capabilities.providers.map(p => [p.providerInstanceId, p.models.map(m => m.id)]),
      [["claudeAgent", ["opus"]], ["codex", ["gpt-6.2-astra"]]]);
    assert.equal(capabilities.features.scheduledTasks, false);
    const result = yield* service.delegateTask(scope, { target, task: "Read the quotes.", mode: "async", clientRequestId });
    assert.equal(result.model, target.model);
    assert.deepEqual(commands[0] && "modelSelection" in commands[0] && commands[0].modelSelection, { instanceId: codex.instanceId, model: target.model });
    assert.ok(commands[0] && !("workspaceStrategy" in commands[0]));
  }).pipe(Effect.provide(Orchestrator.layer.pipe(Layer.provide(dependencies)))));
});

test("a Claude delegate bills only the USD growth of its own turn, including steering", () => {
  const snapshot = (inputTokens: number, costUSD?: number) => claudeModelLedger({ opus: { inputTokens, outputTokens: 2, costUSD } });
  const baseline = snapshot(4, 10);
  const steered = snapshot(7, 11);
  const final = snapshot(15, 11.5);
  const ledger = addClaudeLedgerUsage(claudeLedgerDelta(baseline, steered), claudeLedgerDelta(steered, final));
  const usage = normalizeClaudeTurnTokenUsage({ subtype: "success", usage: { input_tokens: 11, output_tokens: 0 } },
    false, "completed", [], { ledger });
  assert.equal(usage.amountUsd, 1.5);
  assert.equal(claudeLedgerDelta(undefined, final), undefined);
  assert.equal(claudeLedgerDelta(baseline, snapshot(15))?.amountUsd, undefined);
  assert.equal(claudeLedgerDelta(baseline, snapshot(15, 3))?.amountUsd, undefined);
});

test("a pre-commit host refusal is retryable and a committed delegate replays its receipt", async t => {
  const threadId = ThreadId.make(randomUUID());
  const messageId = MessageId.make(randomUUID());
  const commandId = CommandId.make(`command:mcp:${randomUUID()}:delegate-task:${randomUUID()}`);
  const reservations: Array<{ parentMessageId: string; parentTaskId?: string; taskId: string; threadId: string }> = [];
  let admit = false;
  const host = createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += chunk;
    const { method, params } = JSON.parse(body);
    assert.equal(method, "delegation/reserve");
    reservations.push(params);
    res.setHeader("content-type", "application/json");
    res.end(JSON.stringify(admit ? { result: { recorded: true } } : { error: { message: "The owning Chat is unavailable." } }));
  });
  await new Promise<void>(done => host.listen(0, "127.0.0.1", done));
  const address = host.address();
  assert.ok(address && typeof address === "object");
  const globals = globalThis as { amplefileHostTools?: { url: string; token: string } };
  globals.amplefileHostTools = { url: "http://127.0.0.1:" + address.port, token: "test" };
  t.after(() => { delete globals.amplefileHostTools; host.closeAllConnections(); host.close(); });
  const instanceId = ProviderInstanceId.make("codex");
  const adapter = { instanceId, driver: ProviderDriverKind.make("codex"),
    getCapabilities: () => Effect.succeed(CodexProviderCapabilitiesV2),
    planSelectionTransition: () => Effect.succeed({ type: "apply_on_next_turn" }),
    openSession: () => Effect.die("No provider launch is needed for admission"),
  } as ProviderAdapterV2["Service"];
  const modelSelection = { instanceId, model: "gpt-6.2-astra" };
  const layer = Replay.layerWithRegistry({ name: "amplefile-delegation-receipt" }, layerFromAdapters([adapter]), { runEffectWorker: false });
  await Effect.runPromise(Effect.gen(function* () {
    const engine = yield* OrchestratorV2;
    yield* engine.dispatch({ type: "thread.create", commandId: CommandId.make(randomUUID()), threadId,
      projectId: ProjectId.make(randomUUID()), title: "Quotes", modelSelection, runtimeMode: "full-access", interactionMode: "default",
      branch: null, worktreePath: null, createdBy: "user", creationSource: "web" });
    yield* engine.dispatch({ type: "message.dispatch", commandId: CommandId.make(randomUUID()), threadId, messageId,
      text: "Delegate a review", attachments: [], dispatchMode: { type: "start_immediately" }, createdBy: "user", creationSource: "web" });
    const [run] = (yield* engine.getThreadProjection(threadId)).runs;
    const command = { type: "delegated_task.request", commandId, parentThreadId: threadId,
      parentRunId: run!.id, parentNodeId: run!.rootNodeId!, task: "Review the quotes", modelSelection,
      runtimeMode: "full-access", interactionMode: "default", createdBy: "agent", creationSource: "mcp" } as const;
    for (let i = 0; i < 2; i++) {
      const refusal = yield* Effect.flip(engine.dispatch(command));
      assert.equal(userFacingDispatchErrorMessage(refusal), "The owning Chat is unavailable.");
    }
    assert.equal((yield* engine.getThreadProjection(threadId)).subagents.length, 0);
    admit = true;
    const accepted = yield* engine.dispatch(command);
    const replay = yield* engine.dispatch(command);
    assert.equal(replay.replayed, true);
    assert.equal(replay.sequence, accepted.sequence);
    assert.equal(reservations.length, 3);
    assert.deepEqual(reservations, Array(3).fill(reservations[0]));
    assert.equal(reservations[0]!.parentMessageId, messageId);
    assert.equal(reservations[0]!.threadId, "thread:delegated-task:" + encodeURIComponent(commandId));
    assert.equal(reservations[0]!.taskId, "node:delegated-task:" + encodeURIComponent(commandId));
    assert.equal((yield* engine.getThreadProjection(threadId)).subagents.length, 1);
    const childThread = ThreadId.make(reservations[0]!.threadId);
    const [childRun] = (yield* engine.getThreadProjection(childThread)).runs;
    yield* engine.dispatch({ ...command, commandId: CommandId.make(`command:mcp:${randomUUID()}:delegate-task:${randomUUID()}`),
      parentThreadId: childThread, parentRunId: childRun!.id, parentNodeId: childRun!.rootNodeId! });
    assert.equal(reservations[3]!.parentTaskId, reservations[0]!.taskId);
    assert.equal(reservations[3]!.parentMessageId, childRun!.userMessageId);
    const invalid = { ...command, commandId: CommandId.make(randomUUID()), parentNodeId: NodeId.make(randomUUID()) };
    yield* Effect.flip(engine.dispatch(invalid));
    assert.equal((yield* Effect.flip(engine.dispatch(invalid)))._tag, "OrchestratorCommandPreviouslyRejectedError");
  }).pipe(Effect.provide(layer)));
});
