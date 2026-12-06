import { closeApiAndEngine, closeOnSignal } from "./server-shutdown.js";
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
}).catch(async error => { await engine.stop(); throw error; });
console.log(`AmpleFile local API listening on ${api.origin}`);

closeOnSignal(() => closeApiAndEngine(api.close, engine.stop), 0);
