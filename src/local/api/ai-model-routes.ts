/**
 * Settings → AI Models and AI Providers routes: which harness model each scope
 * runs on, thinking level, Worker instructions, the image model, and the image
 * providers' API keys. A key goes in and is never sent back.
 *
 * Models and status are the engine's harnesses'; a route that needs them
 * answers 503 "The AmpleFile Engine is not running." while it is not.
 */

import { normalizeWorkerInstructions } from "../agent/worker-instructions.js";
import { chooseImageModel, listImageModels } from "../agent/image-generation-tool.js";
import { imageProviderList, imageProviderName, isImageProviderId } from "../agent/image-provider-keys.js";
import { normalizeImageModelChoice } from "../agent/image-model-preference.js";
import { ampleFileAgentRoot, ampleFileAgentScopeId } from "../state-paths.js";
import { getConnectedFolder } from "../connected-folder.js";
import { detachCachedClient } from "./conversation-clients.js";
import { engineChoices, engineComposerState, engineModelSettings, isHarness, type EngineModelSettings } from "./engine-models.js";
import { publishControlHint } from "./event-streams.js";
import { badRequest, errorMessage, httpError, readJsonBody, sendJson } from "./http.js";
import { globalCapabilityMutationKey } from "./reservations.js";
import type { LocalApiRequest, LocalApiState } from "./state.js";

export async function handleAiModelRoutes({ state, req, res, url, method }: LocalApiRequest): Promise<boolean> {
  // Settings → AI Models → Image Model: one choice for every Worker and the
  // AmpleFile Agent; null is Automatic. Image providers are machine-wide.
  if (method === "GET" && url.pathname === "/api/agent/image-models") {
    sendJson(res, await imageModelSettings(state));
    return true;
  }
  if (method === "POST" && url.pathname === "/api/agent/image-model") {
    const body = await readJsonBody<{ model?: unknown }>(state, req);
    if (body.model === null) {
      await state.imageModelPreference.set(null);
    } else {
      const model = normalizeImageModelChoice(body.model);
      if (!model) throw badRequest("Choose an image model, or null for Automatic.");
      const models = await listImageModels(state.imageKeys);
      if (!models.some((item) => item.provider === model.provider && item.id === model.id)) {
        throw badRequest("That image model's provider has no API key. Add one first, or choose another.");
      }
      await state.imageModelPreference.set(model);
    }
    publishControlHint(state, "models");
    sendJson(res, await imageModelSettings(state));
    return true;
  }
  if (method === "GET" && url.pathname === "/api/agent/models") {
    const connectedFolderId = url.searchParams.get("connectedFolderId");
    const scope = await modelScope(url.searchParams.get("scope"), connectedFolderId);
    const check = url.searchParams.get("check") === "1";
    const settings = await engineModelSettings(engineChoices(state), scope.id, { check });
    if (check) publishControlHint(state, "models");
    sendJson(res, settings);
    return true;
  }
  if (method === "GET" && url.pathname === "/api/agent/status") {
    const connectedFolderId = url.searchParams.get("connectedFolderId");
    const scope = await modelScope(url.searchParams.get("scope"), connectedFolderId);
    sendJson(res, { status: await safeAgentStatus(state, scope) });
    return true;
  }
  if (method === "GET" && url.pathname === "/api/agent/composer") {
    const connectedFolderId = url.searchParams.get("connectedFolderId");
    const scope = await modelScope(url.searchParams.get("scope"), connectedFolderId);
    sendJson(res, { composer: await engineComposerState(engineChoices(state), scope.id) });
    return true;
  }
  if (method === "GET" && url.pathname === "/api/agent/instructions") {
    const scope = await modelScope("connected-folder", url.searchParams.get("connectedFolderId"));
    sendJson(res, { instructions: await workerInstructions(state, scope.connectedFolderRoot) });
    return true;
  }
  if (method === "POST" && url.pathname === "/api/agent/instructions") {
    const body = await readJsonBody<{ connectedFolderId?: string; scope?: string; instructions?: unknown }>(state, req);
    const scope = await modelScope(body.scope, body.connectedFolderId);
    if (scope.id === ampleFileAgentScopeId) throw badRequest("Worker instructions require a Connected Folder.");
    if (typeof body.instructions !== "string") throw badRequest("Worker instructions must be text.");
    let instructions: string;
    try {
      instructions = normalizeWorkerInstructions(body.instructions);
    } catch (error) {
      throw badRequest(errorMessage(error));
    }
    await saveWorkerInstructions(state, scope, instructions);
    sendJson(res, { instructions });
    return true;
  }
  if (method === "POST" && url.pathname === "/api/agent/thinking") {
    const body = await readJsonBody<{ connectedFolderId?: string; scope?: string; level?: unknown }>(state, req);
    const scope = await modelScope(body.scope, body.connectedFolderId);
    if (typeof body.level !== "string" || !body.level.trim()) throw badRequest("A thinking level is required.");
    const choices = engineChoices(state);
    try {
      await choices.setThinking(scope.id, body.level.trim());
    } catch (error) {
      if ((error as { statusCode?: number }).statusCode === 409) throw httpError(409, errorMessage(error));
      throw badRequest(errorMessage(error));
    }
    publishControlHint(state, "models");
    sendJson(res, { composer: await engineComposerState(choices, scope.id) });
    return true;
  }
  if (method === "POST" && url.pathname === "/api/agent/configure") {
    const body = await readJsonBody<{ connectedFolderId?: string; scope?: string; provider?: string; model?: string; apiKey?: string }>(state, req);
    const scope = await modelScope(body.scope, body.connectedFolderId);
    if (!body.provider?.trim()) throw badRequest("A provider is required.");
    if (!body.model?.trim() && !body.apiKey?.trim()) throw badRequest("A model or API key is required.");
    if (body.model?.trim()) {
      // A Chat's model is a harness's model; choosing one enters no secret.
      const choices = engineChoices(state);
      if (body.apiKey?.trim() || !await isHarness(choices, body.provider)) {
        throw badRequest("Choose a model one of your AI agent apps offers. An image provider's key is saved on its own.");
      }
      try {
        await choices.choose(scope.id, { id: body.provider, model: body.model.trim() });
      } catch (error) {
        throw badRequest(errorMessage(error));
      }
      publishControlHint(state, "models");
      sendJson(res, await engineModelSettings(choices, scope.id));
      return true;
    }
    if (!isImageProviderId(body.provider)) throw badRequest(`Image providers are ${imageProviderList.map((item) => item.name).join(" and ")}.`);
    await state.imageKeys.set(body.provider, body.apiKey!);
    publishControlHint(state, "models");
    sendJson(res, { providers: await imageProviders(state) });
    return true;
  }
  // The composer can return this scope to the default.
  if (method === "POST" && url.pathname === "/api/agent/harness-default") {
    const body = await readJsonBody<{ connectedFolderId?: string; scope?: string; action?: unknown }>(state, req);
    const scope = await modelScope(body.scope, body.connectedFolderId);
    const choices = engineChoices(state);
    if (body.action !== "follow-default") throw badRequest("Choose follow-default to use the Default Model.");
    try {
      await choices.choose(scope.id, null);
    } catch (error) {
      throw badRequest(errorMessage(error));
    }
    // Other windows showing AI Models read the choice again.
    publishControlHint(state, "models");
    sendJson(res, await engineModelSettings(choices, scope.id));
    return true;
  }
  if (method === "GET" && url.pathname === "/api/agent/auth") {
    sendJson(res, { providers: await imageProviders(state) });
    return true;
  }
  if (method === "DELETE" && url.pathname === "/api/agent/auth") {
    const body = await readJsonBody<{ connectedFolderId?: string; scope?: string; provider?: string }>(state, req);
    await modelScope(body.scope, body.connectedFolderId);
    if (!isImageProviderId(body.provider)) throw badRequest("Choose an image provider.");
    await state.imageKeys.remove(body.provider);
    publishControlHint(state, "models");
    sendJson(res, { providers: await imageProviders(state) });
    return true;
  }
  return false;
}

/**
 * Worker instructions shape only later turns, so saving them never waits on or
 * interrupts work: idle Chats rebuild now, and a Chat that is mid-turn or
 * compacting (including the Worker that saved them, as Set up for me does)
 * rebuilds as soon as that work ends.
 */
export async function saveWorkerInstructions(
  state: LocalApiState,
  connectedFolder: { id: string; connectedFolderRoot: string },
  instructions: string,
): Promise<void> {
  if (state.capabilityMutations.has(globalCapabilityMutationKey) || state.capabilityMutations.has(connectedFolder.id)) {
    throw httpError(409, "Wait for the current capability change to finish.");
  }
  if (!state.workerInstructions) throw new Error("This runtime does not support Worker instructions.");
  await state.workerInstructions.setInstructions(connectedFolder.connectedFolderRoot, instructions);
  for (const [key, client] of [...state.clients]) {
    if (!key.startsWith(`${connectedFolder.id}:`)) continue;
    if (state.runningTurns.has(key) || state.compactingConversations.has(key)) {
      state.clientsToRefresh.add(key);
      continue;
    }
    await detachCachedClient(state, key, client)?.stop().catch(() => undefined);
  }
  publishControlHint(state, "models");
}

async function imageModelSettings(state: LocalApiState) {
  const summary = (model: { provider: "openai" | "google"; id: string; name: string }) => ({
    provider: model.provider, providerName: imageProviderName(model.provider), id: model.id, name: model.name,
  });
  const models = (await listImageModels(state.imageKeys)).map(summary);
  const automatic = await chooseImageModel(state.imageKeys).then(summary, () => null);
  const selected = await state.imageModelPreference.get();
  return {
    selected: selected ?? null,
    // A saved model whose provider's key was removed falls back to Automatic until it returns.
    selectedAvailable: selected ? models.some((item) => item.provider === selected.provider && item.id === selected.id) : true,
    automatic,
    models,
  };
}

/** The image providers and whether each has a key; never the key itself. */
async function imageProviders(state: LocalApiState): Promise<Array<{ id: string; name: string; configured: boolean }>> {
  return Promise.all(imageProviderList.map(async ({ id, name }) => ({ id, name, configured: Boolean(await state.imageKeys.get(id)) })));
}

/** A Connected Folder's Worker instructions; none where the host keeps none. */
export async function workerInstructions(state: LocalApiState, connectedFolderRoot: string): Promise<string> {
  return state.workerInstructions ? state.workerInstructions.getInstructions(connectedFolderRoot) : "";
}

async function safeAgentStatus(state: LocalApiState, scope: { id: string }): Promise<EngineModelSettings["status"]> {
  try {
    return (await engineModelSettings(engineChoices(state), scope.id)).status;
  } catch (error) {
    const saved = await state.engine?.choices?.saved(scope.id);
    return { ready: false, configured: Boolean(saved), provider: saved?.id ?? null, model: saved?.model ?? null, error: errorMessage(error) };
  }
}

interface ModelScope {
  id: string;
  connectedFolderRoot: string;
}

async function modelScope(scope: string | null | undefined, connectedFolderId?: string | null): Promise<ModelScope> {
  if (scope === "agent") {
    return { id: ampleFileAgentScopeId, connectedFolderRoot: ampleFileAgentRoot() };
  }
  if (scope && scope !== "connected-folder") throw badRequest("agent scope must be Connected Folder or management.");
  if (!connectedFolderId) throw badRequest("Connected Folder id is required.");
  const connectedFolder = await getConnectedFolder(connectedFolderId);
  return { id: connectedFolder.id, connectedFolderRoot: connectedFolder.connectedFolderRoot };
}
