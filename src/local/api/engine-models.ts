/**
 * Settings → AI Models and the composer's model picker, when Chats run on the
 * AmpleFile Engine.
 *
 * The window already knows how to offer models grouped by who provides them
 * and to save one for a Worker or the AmpleFile Agent. With the engine, the
 * providers are the harnesses on this Mac (Claude Code, Codex, Antigravity, Pi) and the
 * models are theirs, so these answers take the same shapes and every picker
 * works as it is. `harnesses` adds what only a harness has: whether it is
 * installed and signed in, and how to get it.
 */
import type { PiComposerState, PiModelSummary } from "../agent/pi-runtime-config.js";
import type { HarnessChoices, HarnessStatus } from "../engine/harness-choices.js";
import type { LocalApiState } from "./state.js";

/** The person's harness choices, when Chats run on the engine and they may choose. */
export function engineChoices(state: LocalApiState): HarnessChoices | undefined {
  return state.engine?.choices;
}

/** True when the name is a harness rather than one of Pi's model providers. */
export async function isHarness(choices: HarnessChoices, provider: string | undefined): Promise<boolean> {
  return Boolean(provider) && (await choices.list()).some(harness => harness.id === provider);
}

export interface EngineModelSettings {
  models: Array<PiModelSummary & { group: string }>;
  status: { ready: boolean; configured: boolean; provider: string | null; model: string | null; piVersion: null; projectTrusted: true; error: string | null };
  harnesses: HarnessStatus[];
  /** True when this scope has a choice of its own rather than following the default. */
  harnessOwnChoice: boolean;
}

/** Every installed harness's models, and the one chosen for a scope. */
export async function engineModelSettings(choices: HarnessChoices, scope: string, options: { check?: boolean } = {}): Promise<EngineModelSettings> {
  const harnesses = await choices.list(options);
  const chosen = await choices.chosen(scope).catch(() => undefined);
  const running = harnesses.find(harness => harness.id === chosen?.id);
  // Connected, as the window means it: someone chose. Until then the window offers the harnesses on this Mac.
  const configured = Boolean(await choices.saved(scope));
  return {
    models: harnesses.filter(harness => harness.installed).flatMap(harness => harness.models.map(model => ({
      provider: harness.id, providerName: harness.name, id: model.id, name: model.name,
      // The picker's heading for this model: the harness, and the provider it reaches the model through.
      group: model.group ? `${harness.name} · ${model.group}` : harness.name,
      configured: harness.id === chosen?.id && model.id === chosen.model,
      authConfigured: harness.ready, oauthSupported: false, reasoning: false, input: ["text", "image"], contextWindow: 0, maxTokens: 0,
    }))),
    status: {
      ready: Boolean(running?.ready), configured,
      provider: chosen?.id ?? null, model: chosen?.model ?? null, piVersion: null, projectTrusted: true,
      error: !chosen ? "No harness is ready on this Mac." : running?.ready ? null : running?.message ?? `${running?.name ?? chosen.id} is not ready on this Mac.`,
    },
    harnesses,
    harnessOwnChoice: await choices.hasOwn(scope),
  };
}

/** What a new Chat in this scope would run on, for the composer. */
export async function engineComposerState(choices: HarnessChoices, scope: string): Promise<PiComposerState> {
  const chosen = await choices.chosen(scope).catch(() => undefined);
  if (!chosen) return { thinkingLevel: "off", thinkingLevels: [] };
  const [harnesses, reasoning] = await Promise.all([choices.list(), choices.reasoning(chosen)]);
  const name = harnesses.find(harness => harness.id === chosen.id)?.models.find(model => model.id === chosen.model)?.name ?? chosen.model;
  return {
    model: { provider: chosen.id, id: chosen.model, name },
    thinkingLevel: chosen.thinking && reasoning?.levels.includes(chosen.thinking) ? chosen.thinking : reasoning?.initial ?? "off",
    thinkingLevels: reasoning?.levels ?? [],
  };
}
