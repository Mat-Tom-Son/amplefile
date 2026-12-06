/**
 * The few places the AmpleFile Engine build changes upstream's behaviour, as
 * opposed to its names (scripts/engine-rename.mjs) or a whole module
 * (scripts/engine-overrides/).
 *
 * Each edit names one file and one pattern that must match exactly once in the
 * renamed source. An upstream change that moves the text fails the build
 * rather than quietly leaving the old behaviour in.
 */
export const engineEdits = [
  {
    why: "An installed agy keeps its own sign-in and uses its dedicated adapter's version check and prompt boundary when steering.",
    file: "packages/provider-acp-registry/src/server/adapter.ts",
    pattern: /import \{ prefersHttpMcpTransport \} from "\.\/mcpTransport\.ts";/,
    replacement: `import { prefersHttpMcpTransport } from "./mcpTransport.ts";
import { antigravitySteersWithPrompt } from "../../../../apps/server/src/provider/acp/AntigravityAcpSupport.ts";
import { createAntigravityPromptSteerBoundary } from "../../../../apps/server/src/provider/acp/AntigravityProtocol.ts";`,
  },
  {
    why: "A native agy prompt preserves the running tools and background work.",
    file: "packages/provider-acp-registry/src/server/adapter.ts",
    pattern: /\? \{ wakeOnDetachedRequest: true, replyEndsWithUsageUpdate: true, deferMcpTools: "proxy" \}/,
    replacement: `? {
          wakeOnDetachedRequest: true, replyEndsWithUsageUpdate: true, deferMcpTools: "proxy",
          preserveRuntimeOnSettledInterrupt: true,
          steersWithPrompt: antigravitySteersWithPrompt,
          promptSteerBoundary: createAntigravityPromptSteerBoundary,
        }`,
  },
  {
    why: "A person's steer must reach the named live run. Interrupting it would discard active work and start another turn.",
    file: "apps/server/src/orchestration-v2/Orchestrator.ts",
    pattern: /    if \(steeringPolicy === "active_steering"\) \{/,
    replacement: `    if (steeringPolicy === "interrupt_restart" && input.command.type === "message.dispatch" &&
        input.command.dispatchMode.type === "steer_active" && input.command.createdBy === "user") {
      return yield* new OrchestratorDispatchError({ commandId: input.command.commandId, commandType: input.command.type,
        cause: "This harness cannot steer the running turn. Wait for it to finish and send a new message." });
    }
    if (steeringPolicy === "active_steering") {`,
  },
  {
    why: "A steer is addressed to one run. Refuse it under the dispatch lock if the engine would start or queue another.",
    file: "apps/server/src/orchestration-v2/Orchestrator.ts",
    pattern: /    const activeProviderThread = dispatchProviderThread\(\n      projection,\n      \{ \.\.\.command, delegatedCompletion \},/,
    replacement: "    if (command.dispatchMode.type === \"steer_active\") {\n      return yield* new OrchestratorDispatchError({ commandId: command.commandId, commandType: command.type,\n        cause: \"This message cannot steer the running turn. Send it as a new message.\" });\n    }\n    const activeProviderThread = dispatchProviderThread(\n      projection,\n      { ...command, delegatedCompletion },",
  },
  {
    why: "A provider that declines a person's steer cannot queue the message or start a follow-up.",
    file: "apps/server/src/orchestration-v2/EffectWorker.ts",
    pattern: /if \(message === undefined \|\| run === undefined\) return yield\* error;\n                    \/\/ Notifications must be queued messages\./,
    replacement: `if (message === undefined || run === undefined || message.createdBy === "user") return yield* error;
                    // Notifications must be queued messages.`,
  },
  {
    why: "A native steer is acknowledged after the provider accepts it, outside the thread and intake locks.",
    file: "apps/server/src/orchestration-v2/Orchestrator.ts",
    pattern: /    if \(message\?\.type === "message\.dispatch"\)\n      return yield\* messageIntake\.withLock\(([\s\S]*?)\n      \);\n    \/\/ Answering a message-mode/,
    replacement: `    if (message?.type === "message.dispatch") {
      const result = yield* messageIntake.withLock(
        message.threadId,
        mayStartSubagentFollowup(message)
          ? withSubagentParentLock(message.threadId, dispatch)
          : dispatch,
      );
      if (message.dispatchMode.type === "steer_active" && message.createdBy === "user") {
        const effects = yield* mapDispatchError(message)(effectOutbox.listByCommandId(message.commandId));
        const steer = effects.find(effect => effect.request.type === "provider-turn.steer");
        if (steer) {
          const settled = yield* mapDispatchError(message)(
            effectOutbox.awaitSettled(steer.id).pipe(Effect.andThen(effectOutbox.get(steer.id))),
          );
          if (!Option.exists(settled, effect => effect.status === "succeeded")) {
            return yield* new OrchestratorDispatchError({ commandId: message.commandId, commandType: message.type,
              cause: "The harness could not steer that turn. Send the message again as a new turn." });
          }
        }
      }
      return result;
    }
    // Answering a message-mode`,
  },
  {
    why: "A person's unread steer expires with its target run.",
    file: "apps/server/src/orchestration-v2/Orchestrator.ts",
    pattern: /if \(yield\* projectionStore\.hasRunInterruptRequest\(threadId, run\.id\)\) \{\n        const now/,
    replacement: "if (message.createdBy === \"user\" || (yield* projectionStore.hasRunInterruptRequest(threadId, run.id))) {\n        const now",
  },
  {
    why: "The target run may have ended naturally.",
    file: "apps/server/src/orchestration-v2/Orchestrator.ts",
    pattern: /before Stop\. It may not have been delivered\./,
    replacement: "before the run ended. It may not have been delivered.",
  },
  {
    why: "Stop can replay a dispatch receipt without admitting a missing command.",
    file: "packages/contracts/src/orchestrationV2.ts",
    pattern: /    type: Schema\.Literal\("message\.dispatch"\),\n    notification:/,
    replacement: "    type: Schema.Literal(\"message.dispatch\"),\n    receiptOnly: Schema.optional(Schema.Boolean),\n    notification:",
  },
  {
    why: "A cancellation reaching the dispatch lock first leaves a rejected receipt, fencing a late original command.",
    file: "apps/server/src/orchestration-v2/Orchestrator.ts",
    pattern: /    yield\* ensureWithinTurnInputLimit\(command, command\.text\);\n    const keepRunIds/,
    replacement: "    if (command.receiptOnly) {\n      return yield* new OrchestratorDispatchError({ commandId: command.commandId, commandType: command.type,\n        cause: \"The turn was stopped before the engine accepted it.\" });\n    }\n    yield* ensureWithinTurnInputLimit(command, command.text);\n    const keepRunIds",
  },
  {
    why: "Use the upstream bundled-only catalog, including when settings or the disk cache cannot be read.",
    file: "apps/server/src/provider/ModelManifest.ts",
    pattern: /export const layer = Layer\.effect\(ModelManifest, make\);/,
    replacement: "export const layer = layerBundledOnly;",
  },
  {
    why: "Carry the model's reported image capability through the catalog.",
    file: "packages/contracts/src/model.ts",
    pattern: /export const ModelCapabilities = Schema\.Struct\(\{\n/,
    replacement: "export const ModelCapabilities = Schema.Struct({\n  seesImages: Schema.optional(Schema.Boolean),\n",
  },
  {
    why: "Codex reports each model's input modalities.",
    file: "apps/server/src/provider/CodexProvider.ts",
    pattern: /  return createModelCapabilities\(\{\n    optionDescriptors,\n  \}\);/,
    replacement: "  return {\n    ...createModelCapabilities({ optionDescriptors }),\n    ...(model.inputModalities ? { seesImages: model.inputModalities.includes(\"image\") } : {}),\n  };",
  },
  {
    why: "The Codex account catalog can report input modalities for a model the local CLI does not yet know.",
    file: "apps/server/src/provider/CodexChatGptModels.ts",
    pattern: /      visibility: Schema\.String,\n/,
    replacement: '      visibility: Schema.String,\n      input_modalities: Schema.optionalKey(Schema.NullOr(Schema.Array(Schema.String))),\n',
  },
  {
    why: "Keep a catalog model's own image capability when its account reports one.",
    file: "apps/server/src/provider/CodexChatGptModels.ts",
    pattern: /        capabilities: native\?\.capabilities \?\? catalogCapabilities,/,
    replacement: `        capabilities: model.input_modalities
          ? { ...(native?.capabilities ?? catalogCapabilities ?? { optionDescriptors: [] }), seesImages: model.input_modalities.includes("image") }
          : native?.capabilities ?? catalogCapabilities,`,
  },
  {
    why: "An unreported custom Codex model can borrow reasoning options but has unknown image capability.",
    file: "apps/server/src/provider/CodexProvider.ts",
    pattern: /  return providerModelsFromSettings\(models, customModels, fallbackCapabilities\);/,
    replacement: `  return providerModelsFromSettings(models, customModels, fallbackCapabilities
    ? createModelCapabilities({ optionDescriptors: fallbackCapabilities.optionDescriptors ?? [] })
    : null);`,
  },
  {
    why: "Pi reports the input types of its installed models.",
    file: "packages/provider-pi/src/server/modelCapabilities.ts",
    pattern: /  return optionDescriptors\.length === 0\n    \? EMPTY_PI_MODEL_CAPABILITIES\n    : createModelCapabilities\(\{ optionDescriptors \}\);/,
    replacement: "  const input = recordField(model, \"input\");\n  return { ...createModelCapabilities({ optionDescriptors }),\n    ...(Array.isArray(input) ? { seesImages: input.includes(\"image\") } : {}) };",
  },
  {
    why: "The one line a model is told about where it runs names AmpleFile and promises nothing about what the Chat can draw.",
    file: "packages/provider-core/src/server/runtimeInstructions.ts",
    pattern: /const runtimeInfo = `<runtime_info>[^\n]*\n/,
    replacement:
      "const runtimeInfo = `<runtime_info>In case you're asked: you are running in AmpleFile through the ${harness} harness${modelInfo}${effortInfo}. No need to mention this otherwise.</runtime_info>`;\n",
  },
  {
    why: "No pull-request linking instructions: they describe engine tools a model no longer has.",
    file: "packages/provider-core/src/server/runtimeInstructions.ts",
    pattern: /export const PULL_REQUEST_LINKING_INSTRUCTIONS = `[\s\S]*?`;\n/,
    replacement: 'export const PULL_REQUEST_LINKING_INSTRUCTIONS = "";\n',
  },
  {
    why: "Claude Code receives the app's tool instructions. Its engine-only background and message tools are absent.",
    file: "apps/server/src/orchestration-v2/Adapters/ClaudeAdapterV2.ts",
    pattern: /              CLAUDE_BACKGROUND_WAIT_INSTRUCTIONS \+\n              CLAUDE_SEND_TO_USER_INSTRUCTIONS \+\n/,
    replacement: "",
  },
  {
    why: "A Chat's tool server is the app's: the engine forwards a session's tool traffic to AmpleFile with the session's thread id, so every harness gets the same tools and the app knows which Chat called.",
    file: "apps/server/src/mcp/McpHttpServer.ts",
    pattern: /    if \(HttpServerResponse\.isHttpServerResponse\(admitted\)\) return admitted;[\s\S]*?(?=  \}\) satisfies McpAuthMiddleware;)/,
    replacement: `    if (HttpServerResponse.isHttpServerResponse(admitted)) return admitted;
    const host = (globalThis as { amplefileHostTools?: { url?: string; token?: string } }).amplefileHostTools;
    if (!host?.url || !host.token || !admitted.thread) return HttpServerResponse.empty({ status: 403 });
    const { url, token } = host;
    const threadId = admitted.thread.threadId;
    const body = request.method === "POST"
      ? yield* request.text.pipe(Effect.orElseSucceed(() => ""))
      : undefined;
    const answer = yield* Effect.promise(signal =>
      fetch(url, {
        method: request.method,
        headers: {
          "content-type": "application/json",
          authorization: "Bearer " + token,
          "x-amplefile-thread": threadId,
        },
        ...(body === undefined ? {} : { body }), signal,
      })
        .then(async response => ({ status: response.status, text: await response.text() }))
        .catch(() => ({ status: 502, text: "" })),
    );
    return HttpServerResponse.text(answer.text, {
      status: answer.status, contentType: "application/json", headers: { "cache-control": "no-store" },
    });
`,
  },
  {
    why: "Pi's system prompt gets no engine section when the engine has nothing to say.",
    file: "packages/provider-pi/src/server/mcpExtensionSource.ts",
    pattern: /    const instructions = ORCHESTRATION_INSTRUCTIONS \+ "\\\\n\\\\n" \+ PULL_REQUEST_LINKING_INSTRUCTIONS;\n/,
    replacement: '    const instructions = (ORCHESTRATION_INSTRUCTIONS + "\\\\n\\\\n" + PULL_REQUEST_LINKING_INSTRUCTIONS).trim();\n    if (!instructions) return undefined;\n',
  },
  {
    why: "A new Chat is titled from the person's own words, which the app gives as the title seed. The first message itself also carries AmpleFile's instructions for the Chat.",
    file: "apps/server/src/orchestration-v2/ThreadTitleRegenerationService.ts",
    pattern: /message: isAttachmentOnlyBootstrapPrompt\(message\.text\) \? "" : message\.text,\n/,
    replacement: "message: projection.thread.title,\n",
  },
  {
    why: "Title generation reads the first message's own run so other Chats and later model changes cannot redirect its material.",
    file: "apps/server/src/orchestration-v2/ThreadTitleRegenerationService.ts",
    pattern: /input\.threadId,\n        \["messages"\],\n/,
    replacement: 'input.threadId,\n        ["messages", "runs"],\n',
  },
  {
    why: "The title operation uses the initiating run's pinned model and fails closed if the run is missing.",
    file: "apps/server/src/orchestration-v2/ThreadTitleRegenerationService.ts",
    pattern: /      const result = yield\* textGeneration\.generateThreadTitle\(\{\n/,
    replacement: `      const kind = input.kind;
      const modelSelection = kind.type === "initial"
        ? projection.runs.find(run => run.userMessageId === kind.messageId)?.modelSelection
        : projection.thread.modelSelection;
      if (!modelSelection) return { status: "failed" as const, message: "The Chat's title model is unavailable." };
      const result = yield* textGeneration.generateThreadTitle({
`,
  },
  {
    why: "Pass the Chat's model directly to the title generator.",
    file: "apps/server/src/orchestration-v2/ThreadTitleRegenerationService.ts",
    pattern: /modelSelection: settings\.textGenerationModelSelection,/,
    replacement: "modelSelection,",
  },
  {
    why: "A title stays with its Chat's provider even when another provider could take over an exhausted text generation model.",
    file: "apps/server/src/textGeneration/TextGeneration.ts",
    pattern: /    if \(unusable \|\| exhaustedUsageWindow\(selected, now, selection\.model\)\) \{/,
    replacement: '    if (operation !== "generateThreadTitle" && (unusable || exhaustedUsageWindow(selected, now, selection.model))) {',
  },
  {
    why: "The engine starts without its terminal library, which AmpleFile does not ship: a terminal the engine is asked for fails to open instead.",
    file: "apps/server/src/terminal/NodePtyAdapter.ts",
    pattern: /  const nodePty = yield\* Effect\.tryPromise\(\{[\s\S]*?\}\)\.pipe\(Effect\.orDie\);\n/,
    replacement: "",
  },
  {
    why: "The terminal library is loaded when a terminal is opened.",
    file: "apps/server/src/terminal/NodePtyAdapter.ts",
    pattern: /      yield\* ensureSpawnHelperExecutable;\n/,
    replacement: `      yield* ensureSpawnHelperExecutable;
      const nodePty = yield* Effect.tryPromise({
        try: loadNodePtyModule,
        catch: (cause) => new PtyAdapter.PtySpawnError({ adapter: "node-pty", shell: input.shell, cause }),
      });
`,
  },
  {
    why: "The engine starts without its native file finder, which AmpleFile does not ship: the engine's own file search fails when asked instead. AmpleFile searches folders itself.",
    file: "apps/server/src/workspace/WorkspaceSearchIndex.ts",
    pattern: /const \{ FileFinder \} = requireForFff\("@ff-labs\/fff-node"\) as typeof import\("@ff-labs\/fff-node"\);\n/,
    replacement: `const FileFinder = {
  create: (...input: Parameters<typeof FileFinderType.create>) =>
    (requireForFff("@ff-labs/fff-node") as typeof import("@ff-labs/fff-node")).FileFinder.create(...input),
};
`,
  },
  {
    why: "What AmpleFile hands the engine alone leaves the environment before anything is started, so no harness or tool the engine runs can read the app's tool-server address and token.",
    file: "apps/server/src/bin.ts",
    pattern: /import \{ isEntrypoint \} from "\.\/entrypoint\.ts";\n/,
    replacement: `import { isEntrypoint } from "./entrypoint.ts";

(globalThis as { amplefileHostTools?: { url?: string; token?: string } }).amplefileHostTools = {
  url: process.env.AMPLEFILE_ENGINE_HOST_TOOLS_URL,
  token: process.env.AMPLEFILE_ENGINE_HOST_TOOLS_TOKEN,
};
delete process.env.AMPLEFILE_ENGINE_HOST_TOOLS_URL;
delete process.env.AMPLEFILE_ENGINE_HOST_TOOLS_TOKEN;
`,
  },
];

/** `source` with one edit applied; throws unless the pattern matches exactly once. */
export function applyEngineEdit(source, edit) {
  const matches = source.match(new RegExp(edit.pattern.source, `${edit.pattern.flags.replace("g", "")}g`)) ?? [];
  if (matches.length !== 1) throw new Error(`Engine edit for ${edit.file} matched ${matches.length} times, not once: ${edit.why}`);
  return source.replace(edit.pattern, () => edit.replacement);
}
