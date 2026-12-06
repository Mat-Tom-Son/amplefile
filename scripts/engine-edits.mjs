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
    why: "A model is offered none of the engine's own tools: no thread, delegate, preview-browser, HTML or settings tools. AmpleFile's tools come from the app.",
    file: "apps/server/src/mcp/McpHttpServer.ts",
    pattern: /if \(method !== "tools\/list"\) return true;\n/,
    replacement: 'if (method !== "tools/list") return true;\n      return false;\n',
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
    why: "With no linking instructions, the runtime line stands alone.",
    file: "packages/provider-core/src/server/runtimeInstructions.ts",
    pattern: /: `\$\{runtimeInfo\}\\n\\n\$\{PULL_REQUEST_LINKING_INSTRUCTIONS\}`;\n/,
    replacement: ": runtimeInfo;\n",
  },
  {
    why: "Claude Code is not told to wait on background work with an engine tool it no longer has.",
    file: "apps/server/src/orchestration-v2/Adapters/ClaudeAdapterV2.ts",
    pattern: /const CLAUDE_BACKGROUND_WAIT_INSTRUCTIONS = `[\s\S]*?`;\n/,
    replacement: 'const CLAUDE_BACKGROUND_WAIT_INSTRUCTIONS = "";\n',
  },
  {
    why: "Claude Code is not told to send mid-turn text with an engine tool it no longer has.",
    file: "apps/server/src/orchestration-v2/Adapters/ClaudeAdapterV2.ts",
    pattern: /const CLAUDE_SEND_TO_USER_INSTRUCTIONS = `[\s\S]*?`;\n/,
    replacement: 'const CLAUDE_SEND_TO_USER_INSTRUCTIONS = "";\n',
  },
  {
    why: "A Chat's tool server is the app's: the engine forwards a session's tool traffic to AmpleFile with the session's thread id, so every harness gets the same tools and the app knows which Chat called.",
    file: "apps/server/src/mcp/McpHttpServer.ts",
    pattern: /    if \(HttpServerResponse\.isHttpServerResponse\(admitted\)\) return admitted;\n/,
    replacement: `    if (HttpServerResponse.isHttpServerResponse(admitted)) return admitted;
    const host = (globalThis as { amplefileHostTools?: { url?: string; token?: string } }).amplefileHostTools;
    const hostTools = host?.url;
    if (hostTools !== undefined && admitted.thread !== undefined) {
      const threadId = admitted.thread.threadId;
      const body =
        request.method === "POST"
          ? yield* request.text.pipe(Effect.orElseSucceed(() => ""))
          : undefined;
      const answer = yield* Effect.promise((signal) =>
        fetch(hostTools, {
          method: request.method,
          headers: {
            "content-type": "application/json",
            authorization: "Bearer " + (host?.token ?? ""),
            "x-amplefile-thread": threadId,
          },
          ...(body === undefined ? {} : { body }),
          signal,
        })
          .then(async (response) => ({ status: response.status, text: await response.text() }))
          .catch(() => ({ status: 502, text: "" })),
      );
      return HttpServerResponse.text(answer.text, {
        status: answer.status,
        contentType: "application/json",
        headers: { "cache-control": "no-store" },
      });
    }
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
    why: "What AmpleFile hands the engine alone leaves the environment before anything is started, so no harness or tool the engine runs can read the app's tool-server address and token. And the engine follows the app: AmpleFile holds the engine's standard input open, so when the app is gone, however it went, the engine stops itself.",
    file: "apps/server/src/bin.ts",
    pattern: /import \{ isEntrypoint \} from "\.\/entrypoint\.ts";\n/,
    replacement: `import { isEntrypoint } from "./entrypoint.ts";

(globalThis as { amplefileHostTools?: { url?: string; token?: string } }).amplefileHostTools = {
  url: process.env.AMPLEFILE_ENGINE_HOST_TOOLS_URL,
  token: process.env.AMPLEFILE_ENGINE_HOST_TOOLS_TOKEN,
};
delete process.env.AMPLEFILE_ENGINE_HOST_TOOLS_URL;
delete process.env.AMPLEFILE_ENGINE_HOST_TOOLS_TOKEN;
if (process.env.AMPLEFILE_ENGINE_FOLLOWS_APP === "1") {
  delete process.env.AMPLEFILE_ENGINE_FOLLOWS_APP;
  const stop = () => process.kill(process.pid, "SIGTERM");
  process.stdin.on("end", stop).on("error", stop).resume();
}
`,
  },
  {
    why: "The engine uses the model list it was built with and never fetches a newer one from upstream's repository.",
    file: "apps/server/src/provider/ModelManifest.ts",
    pattern: /    lastAttemptMs = now;\n    const fetched = yield\* httpClient\.get\(MODEL_MANIFEST_URL\)\.pipe\(\n/,
    replacement: "    return manifest;\n    lastAttemptMs = now;\n    const fetched = yield* httpClient.get(MODEL_MANIFEST_URL).pipe(\n",
  },
  {
    why: "Usage reporting has nowhere to go. AmpleFile also starts the engine with reporting off.",
    file: "apps/server/src/telemetry/AnalyticsService.ts",
    pattern: /const enabledAtStartup = Option\.getOrElse\(telemetryConfig\.enabled, \(\) => enabledByDefault\);\n/,
    replacement: "const enabledAtStartup = false as boolean;\n",
  },
];

/** `source` with one edit applied; throws unless the pattern matches exactly once. */
export function applyEngineEdit(source, edit) {
  const matches = source.match(new RegExp(edit.pattern.source, `${edit.pattern.flags.replace("g", "")}g`)) ?? [];
  if (matches.length !== 1) throw new Error(`Engine edit for ${edit.file} matched ${matches.length} times, not once: ${edit.why}`);
  return source.replace(edit.pattern, () => edit.replacement);
}
