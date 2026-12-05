import { startLocalApi } from "./server.js";
import { builtComputerHelperPath } from "./agent/computer-control.js";
import { ampleFileStateRoot } from "./state-paths.js";
import { join } from "node:path";

// Opt in with AMPLEFILE_ENGINE=1: Chats run on the AmpleFile Engine, built by `npm run engine:build`,
// on the harness AMPLEFILE_ENGINE_HARNESS names (pi, codex, claudeAgent) or the first one ready.
const engine = process.env.AMPLEFILE_ENGINE === "1" ? await (await import("./engine/dev-engine.js")).startDevEngineChats() : undefined;
if (engine) console.log(`AmpleFile Engine listening on ${engine.origin}; Chats run on ${await (await import("./engine/engine-chats.js")).describeChatHarness(engine.chats)}`);

const api = await startLocalApi({
  appMode: "dev",
  ...(engine ? { engine: engine.chats } : {}),
  computerControl: { stateRoot: join(ampleFileStateRoot(), "assistant-tools"), helperAppPath: builtComputerHelperPath() },
});
console.log(`AmpleFile local API listening on ${api.origin}`);

// Ctrl-C stops what this run started: the Chats, the Computer Control helper, then the engine.
const stop = () => void api.close().catch(() => undefined).then(() => engine?.stop()).then(() => process.exit(0));
for (const signal of ["SIGINT", "SIGTERM"] as const) process.once(signal, stop);
if (engine) process.once("exit", () => void engine.stop());
