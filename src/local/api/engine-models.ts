/**
 * Settings → AI Providers and the composer's model picker.
 *
 * Chats run on the harnesses on this computer (Claude Code, Codex, Antigravity, GitHub Copilot, Pi),
 * and the models offered are theirs, grouped by harness. `harnesses` says
 * whether each is installed and signed in, and how to get it.
 */
import { providerStatusLabel } from "../../shared/model-defaults.js";
import { catalogModel, type HarnessChoices, type HarnessStatus } from "../engine/harness-choices.js";
import { EngineStartError } from "../engine/engine-supervisor.js";
import type { LocalApiState } from "./state.js";

/** A model a harness offers, as the pickers list it. */
interface EngineModelSummary {
  provider: string;
  providerName: string;
  id: string;
  name: string;
  /** The picker's heading: the harness, and the provider it reaches the model through. */
  group: string;
  /** True for the model chosen for the scope asked about. */
  configured: boolean;
  authConfigured: boolean;
}

/** What a new Chat would run on, for the composer. */
interface EngineComposerState {
  model?: { provider: string; id: string; name: string };
  thinkingLevel: string;
  thinkingLevels: string[];
}

/** The person's harness choices. Refuses, as every engine-backed route does, while the engine is not running. */
export function engineChoices(state: LocalApiState): HarnessChoices {
  const choices = state.engine?.choices;
  if (!choices) throw engineNotRunning();
  return choices;
}

/** The one answer for a route reached while the AmpleFile Engine is not running: 503. */
export function engineNotRunning(): Error {
  return Object.assign(new EngineStartError("The AmpleFile Engine is not running."), { statusCode: 503 });
}

export interface EngineModelSettings {
  models: EngineModelSummary[];
  status: { ready: boolean; configured: boolean; provider: string | null; model: string | null; error: string | null };
  harnesses: HarnessStatus[];
  /** True when this scope has a choice of its own rather than following the default. */
  harnessOwnChoice: boolean;
}

/** Every installed harness's models, and the one chosen for a scope. */
export async function engineModelSettings(choices: HarnessChoices, scope: string, options: { check?: boolean } = {}): Promise<EngineModelSettings> {
  const harnesses = await choices.list(options);
  const chosen = await choices.chosen(scope, undefined, harnesses).catch(() => undefined);
  const running = harnesses.find(harness => harness.id === chosen?.id);
  // Connected, as the window means it: someone chose. Until then the window offers the harnesses on this computer.
  const configured = Boolean(await choices.saved(scope));
  return {
    models: harnesses.filter(harness => harness.installed).flatMap(harness => harness.models.map(model => ({
      provider: harness.id, providerName: harness.name, id: model.id, name: model.name,
      group: model.group ? `${harness.name} · ${model.group}` : harness.name,
      configured: harness.id === chosen?.id && model.id === chosen.model,
      authConfigured: providerStatusLabel(harness) === "Ready",
    }))),
    status: {
      ready: Boolean(running?.ready), configured,
      provider: chosen?.id ?? null, model: chosen?.model ?? null,
      error: !chosen ? "No harness is ready on this computer." : running?.ready ? null : running?.message ?? `${running?.name ?? chosen.id} is not ready on this computer.`,
    },
    harnesses,
    harnessOwnChoice: Boolean(await choices.own(scope)),
  };
}

/** What a new Chat in this scope would run on, for the composer. */
export async function engineComposerState(choices: HarnessChoices, scope: string): Promise<EngineComposerState> {
  const harnesses = await choices.list();
  const chosen = await choices.chosen(scope, undefined, harnesses).catch(() => undefined);
  if (!chosen) return { thinkingLevel: "off", thinkingLevels: [] };
  const model = catalogModel(harnesses, chosen);
  const name = model?.name ?? chosen.model;
  const reasoning = model?.reasoning;
  return {
    model: { provider: chosen.id, id: chosen.model, name },
    thinkingLevel: chosen.thinking && reasoning?.levels.includes(chosen.thinking) ? chosen.thinking : reasoning?.initial ?? "off",
    thinkingLevels: reasoning?.levels ?? [],
  };
}
