/**
 * Settings → AI Models and AI Providers routes: which harness model each scope
 * runs on, thinking level, Worker instructions, the image model, and the image
 * providers' API keys. A key goes in and is never sent back.
 *
 * Models and status are the engine's harnesses'; a route that needs them
 * answers 503 "The AmpleFile Engine is not running." while it is not.
 */

import { providerStatusLabel } from "../../shared/model-defaults.js";
import { isHarnessApp, isManagedApp, usesHarnessTerminal, type SetupRequest } from "../../shared/harness-setup.js";
import { normalizeWorkerInstructions } from "../agent/worker-instructions.js";
import { chooseImageRoute, codexImageModel, listImageModels } from "../agent/image-generation-tool.js";
import { codexReady } from "../engine/codex-pictures.js";
import { imageProviderList, imageProviderName, isImageProviderId } from "../agent/image-provider-keys.js";
import { normalizeImageModelChoice } from "../agent/image-model-preference.js";
import { ampleFileAgentRoot, ampleFileAgentScopeId } from "../state-paths.js";
import { getConnectedFolder } from "../connected-folder.js";
import { detachCachedClient } from "./conversation-clients.js";
import { engineChoices, engineComposerState, engineModelSettings, type EngineModelSettings } from "./engine-models.js";
import { publishControlHint } from "./event-streams.js";
import { badRequest, errorMessage, httpError, readJsonBody, sendJson } from "./http.js";
import { globalCapabilityMutationKey } from "./reservations.js";
import type { LocalApiRequest, LocalApiState } from "./state.js";

export async function handleAiModelRoutes({ state, req, res, url, method }: LocalApiRequest): Promise<boolean> {
  if (url.pathname === "/api/agent/apps" && method === "GET") {
    const choices = engineChoices(state);
    const harnesses = await choices.list({ check: url.searchParams.get("check") === "1" });
    // Publish external Terminal setup and model changes once, even with several setup windows polling.
    const availability = JSON.stringify(harnesses.map(app => [app.id, app.installed, app.ready, app.signedIn, app.models.map(model => model.id)]));
    if (state.appAvailability !== undefined && state.appAvailability !== availability) publishControlHint(state, "models");
    state.appAvailability = availability;
    sendJson(res, { harnesses: harnesses.map(app => {
      const setup = isManagedApp(app.id) ? choices.setup.state(app.id) : undefined;
      // A manual installation or sign-in can resolve a failed attempt outside the window.
      if (setup?.phase === "failed" && (providerStatusLabel(app) === "Ready" || setup.action !== (app.installed ? "signIn" : "install"))) return app;
      return { ...app, setup };
    }) });
    return true;
  }
  if (url.pathname === "/api/agent/apps/update" && method === "POST") {
    const { app, cancelId } = await readJsonBody<{ app?: unknown; cancelId?: unknown }>(state, req);
    if (!isHarnessApp(app)) throw badRequest("Unknown AI agent app.");
    if (cancelId !== undefined && (typeof cancelId !== "string" || !cancelId)) throw badRequest("Invalid update operation.");
    const choices = engineChoices(state);
    try { await choices.updates.start(app, () => publishControlHint(state, "models"), cancelId); }
    catch { throw badRequest("Update failed."); }
    sendJson(res, {});
    return true;
  }
  if (url.pathname === "/api/agent/apps/setup" && method === "POST") {
    const { app, action, id, code } = await readJsonBody<Record<string, unknown>>(state, req, 24_576);
    if (!isManagedApp(app)) throw badRequest("Unknown AI agent app.");
    let request: SetupRequest;
    if ((action === "install" || action === "signIn") && !usesHarnessTerminal(app, action)) request = { action };
    else if (action === "cancel" && typeof id === "string") request = { action, id };
    else if (action === "submitCode" && app === "antigravity" && typeof id === "string" && typeof code === "string" && code.trim() && code.length <= 16_384) {
      request = { action, id, code: code.trim() };
    } else throw badRequest("Invalid setup action.");
    const choices = engineChoices(state);
    // Engine response details and one-time sign-in data stay out of HTTP errors.
    try { await choices.setup.act(app, request, () => publishControlHint(state, "models")); }
    catch { throw badRequest("Setup request failed."); }
    sendJson(res, {});
    return true;
  }
  // Settings → AI Models → Image Model: one choice for every Worker and the
  // AmpleFile Agent; null is Automatic. Image providers are machine-wide, and
  // Codex is a choice while it is Ready.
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
      const { models } = await imageModelSettings(state);
      if (!models.some((item) => item.provider === model.provider && item.id === model.id)) {
        throw badRequest(model.provider === codexImageModel.provider
          ? "Codex is not ready. Sign in to Codex in AI Providers first, or choose another."
          : "That image model's provider has no API key. Add one first, or choose another.");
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
    const body = await readJsonBody<{ provider?: string; apiKey?: string }>(state, req);
    if (typeof body.apiKey !== "string" || !body.apiKey.trim()) throw badRequest("Enter an image provider API key.");
    if (!isImageProviderId(body.provider)) throw badRequest(`Image providers are ${imageProviderList.map((item) => item.name).join(" and ")}.`);
    await state.imageKeys.set(body.provider, body.apiKey);
    publishControlHint(state, "models");
    sendJson(res, { providers: await imageProviders(state) });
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

/** Codex is Ready on this Mac; false while the Engine is not running. */
async function codexPicturesReady(state: LocalApiState): Promise<boolean> {
  const choices = state.engine?.choices;
  return choices ? codexReady(await choices.list().catch(() => [])) : false;
}

async function imageModelSettings(state: LocalApiState) {
  const summary = (model: { provider: "openai" | "google"; id: string; name: string }) => ({
    provider: model.provider, providerName: imageProviderName(model.provider), id: model.id, name: model.name,
  });
  const codex = { ...codexImageModel, providerName: "Codex" };
  const ready = await codexPicturesReady(state);
  const models = [...(ready ? [codex] : []), ...(await listImageModels(state.imageKeys)).map(summary)];
  const automatic = await chooseImageRoute(state.imageKeys, async () => ready)
    .then(route => route.kind === "codex" ? codex : summary(route.model), () => null);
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
  const configured = await state.imageKeys.configured();
  return imageProviderList.map(({ id, name }) => ({ id, name, configured: configured.includes(id) }));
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
