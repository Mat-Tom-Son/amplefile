/**
 * Settings → AI Models: one table of what runs on which model.
 *
 *   GET /api/agent/model-defaults   the default, the AmpleFile Agent's choice, and every Connected Folder's
 *   PUT /api/agent/model-defaults   { target, choice }: set one of them; a null choice follows the default again
 *
 * The choices themselves are kept by the engine's harness choices; this only
 * lays them out for the window and names the Connected Folders.
 */
import { providerStatusLabel, type ModelChoice, type ModelDefaults, type ModelDefaultsTarget, type ModelDefaultsUnavailable } from "../../shared/model-defaults.js";
import { getConnectedFolder, listConnectedFolders } from "../connected-folder.js";
import type { HarnessChoices } from "../engine/harness-choices.js";
import { ampleFileAgentScopeId } from "../state-paths.js";
import { engineChoices } from "./engine-models.js";
import { publishControlHint } from "./event-streams.js";
import { badRequest, errorMessage, readJsonBody, sendJson } from "./http.js";
import type { LocalApiRequest } from "./state.js";

async function modelDefaults(choices: HarnessChoices, options: { check?: boolean } = {}): Promise<ModelDefaults> {
  const [harnesses, connectedFolders] = await Promise.all([choices.list(options), listConnectedFolders()]);
  const own = async (scope: string): Promise<ModelChoice | null> => {
    if (!await choices.hasOwn(scope)) return null;
    const choice = await choices.chosen(scope);
    return { provider: choice.id, model: choice.model };
  };
  const followed = await choices.chosen().catch(() => null);
  return {
    available: true,
    providers: harnesses.map(harness => ({ id: harness.id, name: harness.name, ready: harness.ready && harness.models.length > 0, status: providerStatusLabel(harness), models: harness.models })),
    default: followed ? { provider: followed.id, model: followed.model } : null,
    agent: { name: "AmpleFile Agent", own: await own(ampleFileAgentScopeId) },
    connectedFolders: await Promise.all(connectedFolders.map(async folder => ({ connectedFolderId: folder.id, name: folder.name, own: await own(folder.id) }))),
  };
}

async function targetScope(target: ModelDefaultsTarget | undefined): Promise<string | undefined> {
  if (target?.kind === "default") return undefined;
  if (target?.kind === "agent") return ampleFileAgentScopeId;
  if (target?.kind === "connected-folder" && typeof target.connectedFolderId === "string") return (await getConnectedFolder(target.connectedFolderId)).id;
  throw badRequest("Name the default, the AmpleFile Agent, or a Connected Folder.");
}

export async function handleModelDefaultsRoutes({ state, req, res, url, method }: LocalApiRequest): Promise<boolean> {
  if (url.pathname !== "/api/agent/model-defaults") return false;
  const choices = engineChoices(state);
  if (!choices) {
    if (method !== "GET") throw badRequest("Model defaults need the AmpleFile Engine.");
    sendJson(res, { available: false } satisfies ModelDefaultsUnavailable);
    return true;
  }
  if (method === "GET") {
    sendJson(res, await modelDefaults(choices, { check: url.searchParams.get("check") === "1" }));
    return true;
  }
  if (method === "PUT") {
    const body = await readJsonBody<{ target?: ModelDefaultsTarget; choice?: ModelChoice | null }>(state, req);
    const scope = await targetScope(body.target);
    const choice = body.choice;
    if (choice !== null && (typeof choice?.provider !== "string" || typeof choice.model !== "string")) throw badRequest("Choose a provider and model, or null to follow the default.");
    try {
      await choices.choose(scope, choice ? { id: choice.provider, model: choice.model } : null);
    } catch (error) {
      throw badRequest(errorMessage(error));
    }
    publishControlHint(state, "models");
    sendJson(res, await modelDefaults(choices));
    return true;
  }
  return false;
}
