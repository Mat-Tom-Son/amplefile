import { startLocalApi } from "./server.js";
import { builtComputerHelperPath } from "./computer-control/index.js";
import { loadLocalEnvironmentFile, localDevelopmentServices } from "./server-dev-options.js";
import { fileURLToPath } from "node:url";
import { startDevEngineChats } from "./engine/dev-engine.js";

// Chats run on the AmpleFile Engine `npm run engine:build` built, on the harness
// AMPLEFILE_ENGINE_HARNESS names (pi, codex, claudeAgent) or the one chosen in Settings.
loadLocalEnvironmentFile(fileURLToPath(new URL("../../.env", import.meta.url)));
const options = await localDevelopmentServices();
const engine = await startDevEngineChats(options.engineHome).catch((error: unknown) => {
  console.error(error instanceof Error ? error.message : String(error));
  process.exit(1);
});

const api = await startLocalApi({
  ...options.api,
  loadEnv: false,
  engine: engine.chats,
  computerControl: { stateRoot: options.computerControlRoot, helperAppPath: builtComputerHelperPath() },
});
console.log(`AmpleFile local API listening on ${api.origin}`);

// Ctrl-C stops what this run started: the Chats, the Computer Control helper, then the engine.
const stop = () => void api.close().catch(() => undefined).then(() => engine.stop()).then(() => process.exit(0));
for (const signal of ["SIGINT", "SIGTERM"] as const) process.once(signal, stop);
process.once("exit", () => void engine.stop());
