/**
 * Computer Control setup for Settings → Computer Control. It is machine-wide, so it names no Connected Folder.
 *
 *   GET  /api/computer-control         the last check's result; never starts the helper
 *   POST /api/computer-control/setup   { action }: look again, ask macOS, or restart the helper
 */
import { computerControlSetupActions, type ComputerControlSetupAction } from "../../shared/computer-control.js";
import { ampleFileAgentRoot, ampleFileAgentScopeId } from "../state-paths.js";
import { badRequest, readJsonBody, sendJson } from "./http.js";
import { runCapabilityMutation } from "./reservations.js";
import type { LocalApiRequest } from "./state.js";

export async function handleComputerControlRoutes({ state, req, res, url, method }: LocalApiRequest): Promise<boolean> {
  if (!url.pathname.startsWith("/api/computer-control")) return false;
  const computer = state.computerControl;
  const status = () => computer ? { ...computer.status(), ...(computer.sharing ? { computerSession: computer.sharing.status() } : {}) } : null;
  if (method === "GET" && url.pathname === "/api/computer-control") {
    sendJson(res, { available: Boolean(computer), status: status() });
    return true;
  }
  if (method === "POST" && url.pathname === "/api/computer-control/setup") {
    const body = await readJsonBody<{ action?: ComputerControlSetupAction | "share-screen" | "stop-sharing" }>(state, req);
    if (!computer) throw badRequest("Computer Control is unavailable in this host.");
    const stopped = new AbortController();
    const closed = () => { if (!res.writableEnded) stopped.abort(); };
    res.once("close", closed);
    try {
      const action = body.action;
      if (action === "stop-sharing" || action === "share-screen") {
        const service = computer.sharing;
        if (!service) throw badRequest("Screen sharing requires a Wayland desktop.");
        if (action === "stop-sharing") await service.stop();
        else await runCapabilityMutation(state, { id: ampleFileAgentScopeId, connectedFolderRoot: ampleFileAgentRoot() },
          "global", () => service.start(stopped.signal), { preserveClients: true });
        sendJson(res, { status: status() });
        return true;
      }
      if (!action || !computerControlSetupActions.includes(action)) throw badRequest("A Computer Control setup action is required.");
      const run = () => computer.setup(action, stopped.signal);
      // Looking never disturbs a Chat. Asking macOS or restarting the helper ends what Chats
      // had observed through it, so those wait for running work and rebuild idle Chats.
      if (action === "check") await run();
      else await runCapabilityMutation(state, { id: ampleFileAgentScopeId, connectedFolderRoot: ampleFileAgentRoot() }, "global", run);
      sendJson(res, { status: status() });
    } finally { res.off("close", closed); }
    return true;
  }
  return false;
}
