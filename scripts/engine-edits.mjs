/**
 * The few places the AmpleFile Engine build changes upstream's behaviour, as
 * opposed to its names (scripts/engine-rename.mjs) or a whole module
 * (scripts/engine-overrides/).
 *
 * Each edit names one file and one pattern that must match exactly once in the
 * renamed source. An upstream change that moves the text fails the build
 * rather than quietly leaving the old behaviour in.
 */
import { harnessApps } from "../src/shared/harness-setup.ts";

const registrySupport = "packages/provider-acp-registry/src/server/AcpRegistrySupport.ts";

export const engineEdits = [
  {
    why: "A deferred search result tells the caller how to request its omitted schema.",
    file: "apps/server/src/mcp/McpToolExposure.ts",
    pattern: /const compact: ListedTool = \{ name: tool\.name, description: tool\.description \};/,
    replacement: 'const compact: ListedTool = { name: tool.name, description: tool.description.slice(0, 200) + " Search the exact tool name " + tool.name + " for its input schema." };',
  },
  {
    why: "An exact search returns the requested schema alone, including one larger than the broad search budget.",
    file: "apps/server/src/mcp/McpToolExposure.ts",
    pattern: /const results: Array<ListedTool> = \[\];/,
    replacement: `const exact = found.find(tool => tool.name.toLowerCase() === query.trim().toLowerCase());
        if (exact) return [{ name: exact.name, description: exact.description, inputSchema: exact.inputSchema }];
        const results: Array<ListedTool> = [];`,
  },
  {
    why: "Pi accepts the MCP JSON Schema on versions without Type.Unsafe.",
    file: "packages/provider-pi/src/server/mcpExtensionSource.ts",
    pattern: /return Type\.Object\(\{\}, \{ additionalProperties: true \}\);/,
    replacement: 'return schema ? { ...schema, type: schema.type ?? "object", properties: schema.properties ?? {} } : Type.Object({}, { additionalProperties: true });',
  },
  {
    why: "The desktop can ask for bounded Info suggestions through the Engine's authenticated RPC.",
    file: "packages/contracts/src/rpc.ts",
    pattern: /^import /,
    replacement: 'import { FolderSuggestionsRpc } from "./folderSuggestions.ts";\nexport { FolderSuggestionsOutput } from "./folderSuggestions.ts";\nimport ',
  },
  {
    why: "Register the suggestions method in the same RPC group as other provider operations.",
    file: "packages/contracts/src/rpc.ts",
    pattern: /  WsServerListTextGeneratorModelsRpc,/,
    replacement: "  FolderSuggestionsRpc,\n  WsServerListTextGeneratorModelsRpc,",
  },
  {
    why: "Generating suggestions uses a model under the same authority as sending a message.",
    file: "apps/server/src/auth/RpcAuthorization.ts",
    pattern: /  \.\.\.CLIENT_GUARDED_RPC_SCOPES,/,
    replacement: '  ...CLIENT_GUARDED_RPC_SCOPES,\n  "server.generateFolderSuggestions": AuthOrchestrationOperateScope,',
  },
  {
    why: "Attribute the suggestions RPC to the server's provider operations.",
    file: "apps/server/src/observability/RpcInstrumentation.ts",
    pattern: /  \[WS_METHODS.serverListTextGeneratorModels\]: "server",/,
    replacement: '  "server.generateFolderSuggestions": "server",\n  [WS_METHODS.serverListTextGeneratorModels]: "server",',
  },
  {
    why: "Providers with a structured text runner can write folder suggestions.",
    file: "packages/provider-core/src/server/textGeneration.ts",
    pattern: /export interface ProviderTextGeneration \{/,
    replacement: `export interface ProviderTextGeneration {
  readonly generateFolderSuggestions?: (
    input: { cwd: string; prompt: string; modelSelection: ModelSelection },
  ) => Effect.Effect<typeof import("@t3tools/contracts").FolderSuggestionsOutput.Type, TextGenerationError>;`,
  },
  {
    why: "Run suggestions through each provider's ordinary one-off text generator and output decoder.",
    file: "packages/provider-core/src/server/textGenerationOperations.ts",
    pattern: /import \{ type ChatAttachment,/,
    replacement: "import { FolderSuggestionsOutput, type ChatAttachment,",
  },
  {
    why: "Supply the bounded suggestions schema without starting a thread.",
    file: "packages/provider-core/src/server/textGenerationOperations.ts",
    pattern: /    generateTranscriptionPostProcessing,/,
    replacement: `    generateFolderSuggestions: (input) => run({
      ...input, operation: "generateFolderSuggestions", outputSchema: FolderSuggestionsOutput,
    }),
    generateTranscriptionPostProcessing,`,
  },
  {
    why: "Codex labels its ephemeral suggestions call as background text generation.",
    file: "apps/server/src/textGeneration/CodexTextGeneration.ts",
    pattern: /  generateThreadTitle: "thread_title",/,
    replacement: '  generateFolderSuggestions: "folder_suggestions",\n  generateThreadTitle: "thread_title",',
  },
  {
    why: "A Codex suggestions call always sends the selected model even if its catalog changes.",
    file: "apps/server/src/textGeneration/CodexTextGeneration.ts",
    pattern: /      const model =\n        matchedModel \?\?/,
    replacement: '      const model = operation === "generateFolderSuggestions" ? requestedModel :\n        matchedModel ??',
  },
  {
    why: "Managed Codex suggestions use the same signed-in runtime as title generation.",
    file: "apps/server/src/provider/Drivers/CodexManagedProvider.ts",
    pattern: /    generateThreadTitle: \(value\) =>/,
    replacement: `    generateFolderSuggestions: (value) =>
      protect("generateFolderSuggestions", nativeGeneration.generateFolderSuggestions!(value)),
    generateThreadTitle: (value) =>`,
  },
  {
    why: "Keep the structured generator's operation names valid for every adapter that shares it.",
    file: "packages/provider-opencode/src/server/textGeneration.ts",
    pattern: /  "generateTranscriptionPostProcessing",/,
    replacement: '  "generateFolderSuggestions",\n  "generateTranscriptionPostProcessing",',
  },
  {
    why: "A registry provider unable to select the exact suggestions model must decline before prompting.",
    file: "packages/provider-acp-registry/src/server/textGeneration.ts",
    pattern: /        if \(modelOption !== undefined\) \{/,
    replacement: `        if (request.operation === "generateFolderSuggestions") {
          const offered = modelOption ? flattenSelectChoices(modelOption.options).some(choice => choice.value === model)
            : modelState?.currentModelId === model || modelState?.availableModels.some(choice => choice.modelId === model);
          if (!offered && !(isCustomModel && (modelOption || modelState))) return yield* new TextGenerationError({
            operation: request.operation, detail: "The chosen model is unavailable for suggestions.",
          });
        }
        if (modelOption !== undefined) {`,
  },
  {
    why: "Claude reuses its background working directory for Info, as it does for titles.",
    file: "apps/server/src/textGeneration/ClaudeTextGeneration.ts",
    pattern: /      operation === "generateThreadTitle"\n/,
    replacement: '      (operation === "generateThreadTitle" || operation === "generateFolderSuggestions")\n',
  },
  {
    why: "Bind the text-only suggestions operation alongside the Engine's other provider RPCs.",
    file: "apps/server/src/ws.ts",
    pattern: /import \* as TextGenerators from/,
    replacement: 'import { makeFolderSuggestions } from "./textGeneration/FolderSuggestions.ts";\nimport * as TextGenerators from',
  },
  {
    why: "Resolve the suggestions runner once when the RPC handlers are bound.",
    file: "apps/server/src/ws.ts",
    pattern: /      const textGenerators = yield\* TextGenerators.TextGenerators;/,
    replacement: "      const generateFolderSuggestions = yield* makeFolderSuggestions;\n      const textGenerators = yield* TextGenerators.TextGenerators;",
  },
  {
    why: "Info calls the provider directly without starting an orchestration thread.",
    file: "apps/server/src/ws.ts",
    pattern: /        \[WS_METHODS.serverListTextGeneratorModels\]:/,
    replacement: '        "server.generateFolderSuggestions": generateFolderSuggestions,\n        [WS_METHODS.serverListTextGeneratorModels]:',
  },
  {
    why: "Use the production provider installation gate in the Engine's RPC test layer.",
    file: "apps/server/src/ws.test.ts",
    pattern: /import \* as TextGenerators from/,
    replacement: 'import { layer as suggestionGate } from "./provider/ProviderInstallationGate.ts";\nimport * as TextGenerators from',
  },
  {
    why: "Supply the provider gate when upstream tests bind the full RPC group.",
    file: "apps/server/src/ws.test.ts",
    pattern: /  Layer.mock\(TextGenerators.TextGenerators\)\(\{\}\),/,
    replacement: "  suggestionGate,\n  Layer.mock(TextGenerators.TextGenerators)({}),",
  },
  {
    why: "A refreshed login shell can add installed providers, but its npm must never displace the Engine’s npm.",
    file: "apps/server/src/os-jank.ts",
    pattern: /    env\.PATH = mergedPath;/,
    replacement: "    env.PATH = mergePathEntries(env.AMPLEFILE_ENGINE_TOOL_PATH, mergedPath, platform);",
  },
  {
    why: "An offered registry package can be unprepared just like a binary.",
    file: registrySupport,
    pattern: /readonly distribution: "binary";\n    }\n  \| \{\n      readonly status: "ready";/,
    replacement: 'readonly distribution: AcpRegistryDistributionKind;\n    }\n  | {\n      readonly status: "ready";',
  },
  {
    why: "Copilot is offered before Install. Only a prepared package can be probed for sign-in and models.",
    file: registrySupport,
    pattern: /      const available =\n        \(yield\* resolveExecutable\(runner, environment \?\? hostEnvironment\)\) !== undefined;/,
    replacement: `      const manager = yield* resolveExecutable(runner, environment ?? hostEnvironment);
      const available = manager !== undefined;
      if (agentId === "github-copilot-cli" && manager && distribution.kind === "npx") {
        const installed = yield* preparedCopilot(agent, distribution.packageName!, manager);
        if (Option.isNone(installed)) {
          return { status: "unprepared", agentId, version: agent.version, distribution: distribution.kind } as const;
        }
        return { status: "ready", agentId, version: installed.value.agentVersion, latestVersion: agent.version,
          distribution: distribution.kind, launchIdentity: launchIdentity + installed.value.agentVersion, documentationUrl } as const;
      }`,
  },
  {
    why: "Select the newest verified registry installation using the same version ordering as provider updates.",
    file: registrySupport,
    pattern: /import \* as HostProcess from/,
    replacement: 'import { compareSemverVersions } from "@t3tools/shared/semver";\nimport * as HostProcess from',
  },
  {
    why: "Keep a prepared Copilot available while the registry offers a newer version or the app moves.",
    file: registrySupport,
    pattern: /  const ensureGlobalPackage = Effect.fn/,
    replacement: `  const preparedCopilot = Effect.fn("AcpRegistryCatalog.preparedCopilot")(function* (
    agent: AcpRegistryAgent, packageSpec: string, managerPath: string,
  ) {
    const current = yield* readPackageReceipt(agent, "npx", packageSpec, managerPath);
    if (Option.isSome(current)) return current;
    // A receipt is keyed by the npm path. Revalidate earlier receipts against their versioned
    // prefix and package manifest; never execute the manager named in an old receipt.
    const files = yield* fileSystem.readDirectory(packageReceiptsDirectory).pipe(Effect.orElseSucceed(() => [] as string[]));
    let best = Option.none<AcpRegistryPackageInstallReceipt>();
    for (const file of files.filter(name => name.startsWith(agent.id + "-") && name.endsWith(".json"))) {
      const entry = yield* fileSystem.readFileString(path.join(packageReceiptsDirectory, file)).pipe(
        Effect.map(decodePackageInstallReceipt), Effect.orElseSucceed(() => Option.none<AcpRegistryPackageInstallReceipt>()));
      if (Option.isNone(entry)) continue;
      const prior = entry.value;
      if (prior.agentId !== agent.id || prior.distribution !== "npx" ||
          parseNpxPackageSpec(prior.packageSpec).name !== parseNpxPackageSpec(packageSpec).name) continue;
      const verified = yield* readPackageReceipt({ ...agent, version: prior.agentVersion }, "npx", prior.packageSpec, prior.managerPath);
      if (Option.isSome(verified) && (Option.isNone(best) ||
          compareSemverVersions(prior.agentVersion, best.value.agentVersion) > 0)) best = verified;
    }
    return best;
  });

  const ensureGlobalPackage = Effect.fn`,
  },
  {
    why: "Report the registry version separately from the installed Copilot version.",
    file: registrySupport,
    pattern: /readonly launchIdentity\?: string;/,
    replacement: "readonly latestVersion?: string;\n      readonly launchIdentity?: string;",
  },
  {
    why: "Only Install may fetch a missing Copilot package, even if the registry changes between inspection and launch.",
    file: registrySupport,
    pattern: /    const receipt = yield\* readPackageReceipt\(agent, distribution, packageSpec, managerPath\);\n    if \(Option.isSome\(receipt\) && distribution === "npx"\) return receipt.value;/,
    replacement: `    const receipt = yield* readPackageReceipt(agent, distribution, packageSpec, managerPath);
    if (Option.isSome(receipt) && distribution === "npx") return receipt.value;
    if (agent.id === "github-copilot-cli" && !preparing) {
      const previous = yield* preparedCopilot(agent, packageSpec, managerPath);
      if (Option.isSome(previous)) return previous.value;
      return yield* new AcpRegistryError({ reason: "install_failed", detail: "Install GitHub Copilot in Settings." });
    }`,
  },
  {
    why: "Distinguish explicit registry preparation from resolving a provider for a Chat.",
    file: registrySupport,
    pattern: /    environment: NodeJS\.ProcessEnv,\n  \) \{\n    const managerName = packageManagerFor\(distribution\)!;/,
    replacement: '    environment: NodeJS.ProcessEnv,\n    preparing = false,\n  ) {\n    const managerName = packageManagerFor(distribution)!;',
  },
  {
    why: "The registry preparation RPC owns the npm install.",
    file: registrySupport,
    pattern: /ensureGlobalPackage\(agent, distribution.kind, distribution.packageName!, hostEnvironment\)/,
    replacement: "ensureGlobalPackage(agent, distribution.kind, distribution.packageName!, hostEnvironment, true)",
  },
  {
    why: "Use the Engine maintenance runner for a registry update into a new versioned prefix.",
    file: "packages/provider-acp-registry/src/server/driver.ts",
    pattern: /resolveMaintenance: \(\) => Effect.succeed\(MAINTENANCE\),/,
    replacement: `resolveMaintenance: () => effectiveConfig.agentId !== "github-copilot-cli" ? Effect.succeed(MAINTENANCE)
        : catalog.inspect(effectiveConfig, processEnvironment).pipe(
          Effect.map(inspection => inspection.status === "ready" && inspection.latestVersion ? {
            ...MAINTENANCE, latestVersion: inspection.latestVersion,
            managedUpdate: { lockKey: "github-copilot-cli-registry",
              run: () => catalog.prepare({ agentId: effectiveConfig.agentId }).pipe(Effect.asVoid) },
          } : MAINTENANCE),
          Effect.orElseSucceed(() => MAINTENANCE),
        ),`,
  },
  {
    why: "Project the registry advisory from the same installed version used by Chats.",
    file: "packages/provider-acp-registry/src/server/driver.ts",
    pattern: /import \{ makeManualOnlyProviderMaintenanceCapabilities \}/,
    replacement: "import { createProviderVersionAdvisory, makeManualOnlyProviderMaintenanceCapabilities }",
  },
  {
    why: "Publish a registry update only for an installed Copilot with a newer release.",
    file: "packages/provider-acp-registry/src/server/driver.ts",
    pattern: /  return baseSnapshot\(\{\n    \.\.\.input,\n    \.\.\.\(input.inspection/,
    replacement: `  const snapshot = baseSnapshot({
    ...input,
    ...(input.inspection`,
  },
  {
    why: "Use the same version comparison for registry and package maintenance.",
    file: "packages/provider-acp-registry/src/server/driver.ts",
    pattern: /\n}\n\nexport const checkAcpRegistryProviderStatus/,
    replacement: `
  if (input.inspection.status !== "ready" || !input.inspection.latestVersion) return snapshot;
  const advisory = createProviderVersionAdvisory({ driver: DRIVER_KIND, currentVersion: snapshot.version,
    latestVersion: input.inspection.latestVersion, checkedAt: snapshot.checkedAt });
  return { ...snapshot, versionAdvisory: { ...advisory, canUpdate: true, message: null } };
}

export const checkAcpRegistryProviderStatus`,
  },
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
    why: "Keep the upstream native-versus-delegated guidance and the ACP and Codex delivery paths. Remove instructions for absent tools.",
    file: "packages/provider-core/src/server/orchestrationInstructions.ts",
    pattern: /, a separate checkout \([^)]+\)/,
    replacement: "",
  },
  {
    why: "Children always share the parent's folder.",
    file: "packages/provider-core/src/server/orchestrationInstructions.ts",
    pattern: / Set .*? for a separate checkout\./,
    replacement: "",
  },
  {
    why: "Use only the delegation section of the upstream instructions.",
    file: "packages/provider-core/src/server/orchestrationInstructions.ts",
    pattern: /  } Workflow only when asked\.[\s\S]*?(?=\n- Call )/,
    replacement: "  }",
  },
  {
    why: "Only same-folder child threads can be addressed from this Chat.",
    file: "packages/provider-core/src/server/orchestrationInstructions.ts",
    pattern: /  `- .*?_thread_launch[\s\S]*?(?=\n\];)/,
    replacement: '  "Use amplefile_engine_thread_send to message or steer your child, amplefile_engine_thread_read to read it, and amplefile_engine_pending_request to read or answer its question.",',
  },
  {
    why: "Browser and device instructions belong to AmpleFile's tools.",
    file: "packages/provider-core/src/server/orchestrationInstructions.ts",
    pattern: /export const AMPLEFILE_ENGINE_CODE_BROWSER_TOOL_INSTRUCTIONS[\s\S]*?(?=\/\/ ACP only:)/,
    replacement: `export const AMPLEFILE_ENGINE_CODE_BROWSER_TOOL_INSTRUCTIONS = "";
export const AMPLEFILE_ENGINE_CODE_DEVICE_TOOL_INSTRUCTIONS = "";
export const AMPLEFILE_ENGINE_CODE_DEVICE_TOOL_INSTRUCTIONS_WITH_TOOL_SEARCH = "";
const AMPLEFILE_ENGINE_CODE_ACP_DEFERRED_PROXY_INSTRUCTIONS = "For a tool not declared directly, call tool_search to get its schema and tool_call({ name, arguments }) to run it.";

`,
  },
  {
    why: "Use the authenticated engine transport for Chat sessions only.",
    file: "apps/server/src/mcp/McpHttpServer.ts",
    pattern: /    if \(yield\* isUndefinedNotification\(request\)\)/,
    replacement: "    if (!admitted.thread) return HttpServerResponse.empty({ status: 403 });\n    if (yield* isUndefinedNotification(request))",
  },
  {
    why: "Register the Chat's host tool source alongside the engine's delegation toolkits.",
    file: "apps/server/src/mcp/McpHttpServer.ts",
    pattern: /export const layerTools = Layer.mergeAll\([\s\S]*?\n\);/,
    replacement: `import { chatTools, hostTools, localChildren } from "./AmpleFileChatTools.ts";
export const layerTools = Layer.mergeAll(
  layerOrchestratorToolkit, layerThreadToolkit, hostTools, localChildren,
);`,
  },
  {
    why: "The Chat session offers tools. Linked-environment event subscriptions belong to the upstream app.",
    file: "apps/server/src/mcp/McpHttpServer.ts",
    pattern: /Layer.mergeAll\(layerTools, layerToolSearch, layerMilestoneEvents\)/,
    replacement: "Layer.mergeAll(layerTools, layerToolSearch)",
  },
  {
    why: "Advertise local tools with only their supported target fields. The dispatch path also checks decoded inputs.",
    file: "apps/server/src/mcp/advertisedJsonSchema.ts",
    pattern: /export const advertisedJsonSchema = \(tool: Tool.Any\) =>\n  compact\(Tool.getJsonSchema\(tool\), false\) as ReturnType<typeof Tool.getJsonSchema>;/,
    replacement: `export const advertisedJsonSchema = (tool: Tool.Any) => {
  const schema = compact(Tool.getJsonSchema(tool), false);
  const properties = Predicate.isObject(schema) ? schema.properties : undefined;
  if (Predicate.isObject(properties)) {
    delete properties.environmentId;
    if (tool.name === "delegate_task") {
      delete properties.isolation;
      const target = properties.target;
      if (Predicate.isObject(target) && Predicate.isObject(target.properties)) {
        delete target.properties.environmentId;
        delete target.properties.projectId;
      }
    }
  }
  return schema as ReturnType<typeof Tool.getJsonSchema>;
};`,
  },
  {
    why: "Register only tools whose domains AmpleFile exposes to a Chat.",
    file: "apps/server/src/mcp/McpHttpServer.ts",
    pattern: /      const tool = tools\[options.tool.name\];/,
    replacement: "      if (!chatTools.has(options.tool.name)) return Effect.void;\n      const tool = tools[options.tool.name];",
  },
  {
    why: "Deferred search includes the current Chat's host tools.",
    file: "apps/server/src/mcp/McpToolExposure.ts",
    pattern: /readonly mode\?: McpToolExposureMode \| undefined/g,
    replacement: "readonly extraTools?: ReadonlyArray<SearchableTool>; readonly mode?: McpToolExposureMode | undefined",
  },
  {
    why: "Rank host and engine schemas together with the upstream search rules.",
    file: "apps/server/src/mcp/McpToolExposure.ts",
    pattern: /const found = tools\(\)/,
    replacement: "const found = [...tools(), ...(options?.extraTools ?? [])]",
  },
  {
    why: "Read the caller's dynamic tool list for deferred search.",
    file: "apps/server/src/mcp/toolkits/toolSearch/handlers.ts",
    pattern: /import \* as Effect/,
    replacement: 'import { hostToolList } from "../../AmpleFileChatTools.ts";\nimport * as Effect',
  },
  {
    why: "An unavailable host leaves the engine's own deferred tools discoverable.",
    file: "apps/server/src/mcp/toolkits/toolSearch/handlers.ts",
    pattern: /          mode: scope.toolExposure,/,
    replacement: '          extraTools: (yield* hostToolList.pipe(Effect.orElseSucceed(() => []))).map(tool => ({ ...tool, description: tool.description ?? "" })),\n          mode: scope.toolExposure,',
  },
  {
    why: "Capabilities and delegation read only the Ready AI agent apps on this Mac.",
    file: "apps/server/src/mcp/OrchestratorMcpService.ts",
    pattern: /const loadProviders = providerRegistry.getProviders;/,
    replacement: `const readyProviders = (providers: ReadonlyArray<ServerProvider>) => readyChatProviders(providers, ${JSON.stringify(Object.keys(harnessApps))});
  const loadProviders = providerRegistry.getProviders.pipe(Effect.map(readyProviders));`,
  },
  {
    why: "The settings catalog also defines which Ready apps a Chat can delegate to.",
    file: "apps/server/src/mcp/OrchestratorMcpService.ts",
    pattern: /import \* as Clock from "effect\/Clock";/,
    replacement: 'import { readyChatProviders } from "./AmpleFileProviders.ts";\nimport * as Clock from "effect/Clock";',
  },
  {
    why: "A health recheck resolves against the same local provider catalogue.",
    file: "apps/server/src/mcp/OrchestratorMcpService.ts",
    pattern: /resolveTarget\(\{ \.\.\.input, providers: withWorkspaceModels\(providers, input.cwd\) \}\)/,
    replacement: "resolveTarget({ ...input, providers: withWorkspaceModels(readyProviders(providers), input.cwd) })",
  },
  {
    why: "Carry the per-turn charge when a harness reports dollars for the work.",
    file: "packages/contracts/src/providerRuntime.ts",
    pattern: /const TurnTokenUsageCommonFields = \{/,
    replacement: "const TurnTokenUsageCommonFields = {\n  amountUsd: Schema.optional(Schema.Number.check(Schema.isFinite(), Schema.isGreaterThanOrEqualTo(0))),",
  },
  {
    why: "Retain Claude’s per-model dollar meter beside its process-wide token meters.",
    file: "apps/server/src/provider/ClaudeTurnTokenUsage.ts",
    pattern: /  \{ readonly input: number; readonly output: number \}\n>;/,
    replacement: "  { readonly input: number; readonly output: number; readonly amountUsd?: number }\n>;",
  },
  {
    why: "A Claude ledger observation may have a charge for this interval.",
    file: "apps/server/src/provider/ClaudeTurnTokenUsage.ts",
    pattern: /export interface ClaudeLedgerUsage \{/,
    replacement: "export interface ClaudeLedgerUsage {\n  readonly amountUsd?: number;",
  },
  {
    why: "Read only finite, nonnegative dollar meters supplied by the SDK.",
    file: "apps/server/src/provider/ClaudeTurnTokenUsage.ts",
    pattern: /const ledger = new Map<string, \{ readonly input: number; readonly output: number \}>\(\);/,
    replacement: "const ledger = new Map<string, { input: number; output: number; amountUsd?: number }>();",
  },
  {
    why: "Keep an unreported amount unknown.",
    file: "apps/server/src/provider/ClaudeTurnTokenUsage.ts",
    pattern: /ledger.set\(model, \{ input: input \+ cacheRead \+ cacheWrite, output \}\);/,
    replacement: `const amount = fields.costUSD;
    ledger.set(model, { input: input + cacheRead + cacheWrite, output,
      ...(typeof amount === "number" && Number.isFinite(amount) && amount >= 0 ? { amountUsd: amount } : {}) });`,
  },
  {
    why: "Attribute only dollar growth between the same two SDK ledger snapshots as the tokens.",
    file: "apps/server/src/provider/ClaudeTurnTokenUsage.ts",
    pattern: /  return \{ inputTokens, outputTokens \};/,
    replacement: `  let amountUsd = 0;
  for (const [model, after] of current) {
    const before = previous.get(model);
    const base = before === undefined ? 0 : before.amountUsd;
    if (after.amountUsd === undefined || base === undefined || after.amountUsd < base) return { inputTokens, outputTokens };
    amountUsd += after.amountUsd - base;
  }
  return { inputTokens, outputTokens, amountUsd };`,
  },
  {
    why: "Combine charges from the interrupted and resumed segments of a steered Claude turn.",
    file: "apps/server/src/provider/ClaudeTurnTokenUsage.ts",
    pattern: /        outputTokens: left.outputTokens \+ right.outputTokens,/,
    replacement: "        outputTokens: left.outputTokens + right.outputTokens,\n        ...(left.amountUsd !== undefined && right.amountUsd !== undefined ? { amountUsd: left.amountUsd + right.amountUsd } : {}),",
  },
  {
    why: "A turn starts with no spend from earlier steering segments.",
    file: "apps/server/src/orchestration-v2/Adapters/ClaudeAdapterV2.ts",
    pattern: /steeredLedgerUsage: \{ inputTokens: 0, outputTokens: 0 \},/,
    replacement: "steeredLedgerUsage: { inputTokens: 0, outputTokens: 0, amountUsd: 0 },",
  },
  {
    why: "Expose the measured charge through the same provider turn as the usage counts.",
    file: "apps/server/src/provider/ClaudeTurnTokenUsage.ts",
    pattern: /  const observedFields = \{/,
    replacement: "  const observedFields = {\n    ...(observed.ledger?.amountUsd !== undefined ? { amountUsd: observed.ledger.amountUsd } : {}),",
  },
  {
    why: "Read a known subagent edge even after it leaves the recent transcript window.",
    file: "packages/contracts/src/orchestrationV2.ts",
    pattern: /export const OrchestrationV2GetThreadProjectionInput = Schema.Struct\(\{\n  threadId: ThreadId,/,
    replacement: "export const OrchestrationV2GetThreadProjectionInput = Schema.Struct({\n  threadId: ThreadId,\n  childTaskId: Schema.optional(NodeId),",
  },
  {
    why: "A child view pages earlier work with the upstream bounded snapshot cursor.",
    file: "packages/contracts/src/orchestrationV2.ts",
    pattern: /    input: OrchestrationV2GetThreadProjectionInput,\n    output: OrchestrationV2ThreadProjection,/,
    replacement: "    input: OrchestrationV2GetThreadProjectionInput,\n    output: OrchestrationV2ThreadProjection.mapFields(fields => ({ ...fields, historyCursor: Schema.optional(Schema.NullOr(Schema.String)) })),",
  },
  {
    why: "Include the requested historical edge using the indexed, thread-scoped record query.",
    file: "apps/server/src/ws.ts",
    pattern: /                  Effect.map\(\n                    \(snapshot\) =>\n                      buildBoundedThreadProjection\(\{\n                        projection: projectThreadProjectionForWire\(snapshot.projection\),\n                        snapshotSequence: snapshot.snapshotSequence,\n                      \}\)\.projection,\n                  \),/,
    replacement: `                  Effect.map(snapshot => {
                    const bounded = buildBoundedThreadProjection({
                      projection: projectThreadProjectionForWire(snapshot.projection), snapshotSequence: snapshot.snapshotSequence,
                    });
                    return { ...bounded.projection, historyCursor: bounded.hasMoreHistory ? bounded.historyCursor : null };
                  }),
                  Effect.flatMap(projection => input.childTaskId === undefined ? Effect.succeed(projection) :
                    threadManagement.getThreadRecords(input.threadId, ["subagents"], { subagentIds: [input.childTaskId] }).pipe(
                      Effect.map(({ subagents }) => ({ ...projection, subagents })),
                    )),`,
  },
  {
    why: "Describe only the capabilities offered in AmpleFile.",
    file: "apps/server/src/mcp/OrchestratorMcpService.ts",
    pattern: /batchThreadCreation: true,([\s\S]*?)maxBatchThreads: 20,/,
    replacement: "batchThreadCreation: false,\n          threadManagement: false,\n          incrementalThreadRead: true,\n          scheduledTasks: false,\n          maxBatchThreads: 0,",
  },
  {
    why: "A delegated task and a follow-up each enter the parent’s durable request before the engine commits their effects.",
    file: "apps/server/src/orchestration-v2/Orchestrator.ts",
    pattern: /^import /,
    replacement: 'import { DelegationReservationError, delegatedRunTaskId, reserveChild } from "./AmpleFileDelegation.ts";\nimport ',
  },
  {
    why: "A host reservation refusal precedes the commit. Recheck it on retry, including a follow-up wrapped by message dispatch.",
    file: "apps/server/src/orchestration-v2/Orchestrator.ts",
    pattern: /          const ceiling = runtimePolicyCeilingCause\(cause\);/,
    replacement: `          let underlying: unknown = cause;
          while (isOrchestratorDispatchError(underlying)) underlying = underlying.cause;
          if (underlying instanceof DelegationReservationError) return yield* cause;
          const ceiling = runtimePolicyCeilingCause(cause);`,
  },
  {
    why: "Claude sends user-visible replies through the Chat transcript.",
    file: "apps/server/src/orchestration-v2/Adapters/ClaudeAdapterV2.ts",
    pattern: /              CLAUDE_SEND_TO_USER_INSTRUCTIONS \+\n/,
    replacement: "",
  },
  {
    why: "A recovered outbox cannot run a delegated turn without its live owning Chat.",
    file: "apps/server/src/orchestration-v2/ProviderTurnStartService.ts",
    pattern: /^import /,
    replacement: 'import { checkChildRun, delegatedRunTaskId } from "./AmpleFileDelegation.ts";\nimport ',
  },
  {
    why: "Recheck the durable task owner before provider start, including a queued question or completion wake.",
    file: "apps/server/src/orchestration-v2/ProviderTurnStartService.ts",
    pattern: /      const checkpointScope = projection.checkpointScopes.find\(/,
    replacement: `      const source = message?.notification?.source;
      const wake = message?.delegatedCompletion?.taskIds ?? (source?.kind === "delegated_task" ? source.taskIds : undefined);
      const childId = delegatedRunTaskId(projection.thread, run);
      if (wake?.length || childId) {
        yield* checkChildRun(threadId, wake?.length ? wake : [childId!], Boolean(wake?.length)).pipe(
          Effect.mapError(cause => new ProviderTurnStartError({ runId, cause })),
        );
      }
      const checkpointScope = projection.checkpointScopes.find(`,
  },
  {
    why: "Admit a new delegation with its exact parent run and task identities.",
    file: "apps/server/src/orchestration-v2/Orchestrator.ts",
    pattern: /      const taskNode: OrchestrationV2ExecutionNode = \{\n        id: taskNodeId,/,
    replacement: `      yield* reserveChild(task, parentRun.userMessageId, delegatedRunTaskId(parentProjection.thread, parentRun)).pipe(mapDispatchError(command));
      const taskNode: OrchestrationV2ExecutionNode = {
        id: taskNodeId,`,
  },
  {
    why: "A send to a finished child is a new delegated task in the same child thread.",
    file: "apps/server/src/orchestration-v2/Orchestrator.ts",
    pattern: /    const node: OrchestrationV2ExecutionNode = \{\n      id: taskId,\n      threadId: parentThreadId,/,
    replacement: `    yield* reserveChild(task, owner.userMessageId, delegatedRunTaskId(parent.thread, owner)).pipe(mapDispatchError(command));
    const node: OrchestrationV2ExecutionNode = {
      id: taskId,
      threadId: parentThreadId,`,
  },
  {
    why: "Guard the decoded target, including a target sent as JSON text, before any launch effect.",
    file: "apps/server/src/mcp/OrchestratorMcpService.ts",
    pattern: /      const title = firstLineTitle\(input.title\);\n      const environmentId =/,
    replacement: '      if (input.isolation === "worktree" || input.target?.environmentId !== undefined || input.target?.projectId !== undefined) return yield* failure("invalid_request", "A child Chat works in its parent’s folder on this Mac.");\n      const title = firstLineTitle(input.title);\n      const environmentId =',
  },
  {
    why: "Only shared-folder delegates reach the launch. Remove upstream's worktree preparation.",
    file: "apps/server/src/mcp/OrchestratorMcpService.ts",
    pattern: /      let workspaceStrategy: OrchestrationV2ThreadLaunchWorkspaceStrategy \| undefined;[\s\S]*?(?=      const parentNodeId = parentRun.rootNodeId;)/,
    replacement: "",
  },
  {
    why: "The engine inherits the parent's folder for a delegate.",
    file: "apps/server/src/mcp/OrchestratorMcpService.ts",
    pattern: /              \.\.\.\(workspaceStrategy === undefined \? \{\} : \{ workspaceStrategy \}\),\n/,
    replacement: "",
  },
  {
    why: "A delegate shares the Chat's folder.",
    file: "apps/server/src/mcp/toolkits/orchestrator/tools.ts",
    pattern: /Separate checkout or PR per child: \`isolation:'worktree'\`\./,
    replacement: "The child works in the same folder.",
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
