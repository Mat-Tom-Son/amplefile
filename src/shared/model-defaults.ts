/** Settings → AI Models: which AI provider and model each part of AmpleFile runs on. */

export interface ModelChoice { provider: string; model: string }

/** One thing that runs on a model: the AmpleFile Agent, or a Connected Folder's Worker. */
export interface ModelDefaultsRow {
  /** Names the Connected Folder; absent for the AmpleFile Agent. */
  connectedFolderId?: string;
  name: string;
  /** Its own choice, or null while it follows the default. */
  own: ModelChoice | null;
}

interface ModelDefaultsProvider {
  id: string;
  name: string;
  ready: boolean;
  /** Why it cannot run a Chat now, in a word or two. */
  status: string;
  models: Array<{ id: string; name: string; group?: string }>;
}

export interface ModelDefaults {
  providers: ModelDefaultsProvider[];
  /** What everything without its own choice runs on; null until a provider is ready. */
  default: ModelChoice | null;
  agent: ModelDefaultsRow;
  connectedFolders: ModelDefaultsRow[];
}

/** The AI agent apps whose Chats make pictures with the app's own tool, under its own sign-in. */
export const providersThatMakePictures: readonly string[] = ["codex"];

/** Whose choice a change sets: the default, the AmpleFile Agent's, or one Connected Folder's. */
export type ModelDefaultsTarget = { kind: "default" } | { kind: "agent" } | { kind: "connected-folder"; connectedFolderId: string };

/** The word Settings shows for a provider that cannot run a Chat now. */
export function providerStatusLabel(provider: { installed: boolean; ready: boolean; signedIn: boolean | null; models: unknown[] }): string {
  if (!provider.installed) return "Not Installed";
  if (provider.signedIn === false) return "Sign In Needed";
  return provider.ready && provider.models.length ? "Ready" : "Not Ready";
}

/** The same refusal reaches a Worker, the AmpleFile Agent and CLI callers. */
export const connectAiRequired = "connect_ai_required";
export const connectAiMessage = "Connect Your AI. Install an AI agent app and sign in under Settings → AI Providers.";
