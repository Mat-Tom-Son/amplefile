/**
 * Computer Control setup for the window (Settings → Computer Control and the
 * welcome). It is machine-wide, so it names no Connected Folder.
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
  if (method === "GET" && url.pathname === "/api/computer-control") {
    sendJson(res, { available: Boolean(computer), status: computer?.status() ?? null });
    return true;
  }
  if (method === "POST" && url.pathname === "/api/computer-control/setup") {
    const body = await readJsonBody<{ action?: ComputerControlSetupAction }>(state, req);
    if (!computerControlSetupActions.includes(body.action!)) throw badRequest("A Computer Control setup action is required.");
    if (!computer) throw badRequest("Computer Control is unavailable in this host.");
    const stopped = new AbortController();
    const closed = () => { if (!res.writableEnded) stopped.abort(); };
    res.once("close", closed);
    try {
      const run = () => computer.setup(body.action!, stopped.signal);
      // Looking never disturbs a Chat. Asking macOS or restarting the helper ends what Chats
      // had observed through it, so those wait for running work and rebuild idle Chats.
      const status = body.action === "check" || body.action === "start-check"
        ? await run()
        : await runCapabilityMutation(state, { id: ampleFileAgentScopeId, connectedFolderRoot: ampleFileAgentRoot() }, "global", run);
      sendJson(res, { status });
    } finally { res.off("close", closed); }
    return true;
  }
  return false;
}
