/**
 * Which harness and model run a Connected Folder's Chats.
 *
 * AmpleFile bundles no harness: it uses the ones already on this computer, and the
 * AmpleFile Engine reports which are installed and signed in. A person picks a
 * harness and one of its models as the default, and may pick another for one
 * Connected Folder or for the AmpleFile Agent: each is a scope, named by its
 * id. The choices are kept in the engine's own folder, outside every Connected
 * Folder.
 */
import { harnessApps } from "../../shared/harness-setup.js";
import { copilotExecutable } from "./copilot.js";
import { piPrefix } from "./pi-install.js";
import { HarnessUpdates, providerMaintenance, type MaintenanceSnapshot } from "./harness-updates.js";
import type { AppUpdate } from "../../shared/harness-setup.js";
import { HarnessSetup } from "./harness-setup.js";
import { connectAiMessage, connectAiRequired, providerStatusLabel } from "../../shared/model-defaults.js";
import { mkdir, readFile, realpath, rename, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { EngineTimeout, type EngineConnection } from "./engine-rpc.js";

export interface EngineHarness {
  id: string;
  model: string;
  /** How deeply the model thinks, when the person chose a level. */
  thinking?: string;
}

/** How deeply a model can think: the engine's name for the setting, the levels the model offers, and the one it starts on. */
export interface Reasoning { id: string; levels: string[]; initial: string }

interface CatalogOption {
  id: string; type: string; role?: string; currentValue?: string;
  options?: { id: string; isDefault?: boolean }[];
}

interface ProviderSnapshot extends MaintenanceSnapshot {
  instanceId: string; installed: boolean; status: string; message?: string;
  auth?: { status: string }; version?: string;
  models: { slug: string; aliases?: string[]; name?: string; subProvider?: string;
    capabilities?: { seesImages?: boolean; optionDescriptors?: CatalogOption[] } | null }[];
  slashCommands?: { name: string; input?: { hint: string } }[];
}

function reasoningOf(descriptors: CatalogOption[] = []): Reasoning | null {
  const descriptor = descriptors.find(entry => entry.type === "select" && entry.role === "reasoning")
    ?? descriptors.find(entry => entry.type === "select" && ["reasoningEffort", "effort", "thinking"].includes(entry.id));
  if (!descriptor?.options || descriptor.options.length < 2) return null;
  const levels = descriptor.options.map(option => option.id);
  return { id: descriptor.id, levels, initial: descriptor.currentValue ?? descriptor.options.find(option => option.isDefault)?.id ?? levels[0]! };
}

/** What Settings shows for one harness. */
export interface HarnessStatus {
  update?: AppUpdate;
  id: string;
  name: string;
  installed: boolean;
  /** Installed, signed in and able to run a Chat now. */
  ready: boolean;
  /** Null when the harness cannot say. */
  signedIn: boolean | null;
  version: string | null;
  /** The harness's own words for what is wrong, when something is. */
  message: string | null;
  /** Where to read how to install it or sign in. */
  setupUrl: string;
  /** The command that installs it; empty when its setup page is the way. */
  installCommand: string;
  /** The command that signs in. */
  signInCommand: string;
  /** `group` is the provider a model comes through, when a harness reaches several. */
  models: Array<{ id: string; name: string; aliases?: string[]; group?: string; seesImages: boolean | null; reasoning: Reasoning | null }>;
  compaction: "unavailable" | "command" | "instructions";
}

/**
 * The harnesses AmpleFile knows how to point a person at, in the order it offers them and
 * picks one when the person has not: the ones most people already have come first.
 * The engine decides what is installed.
 */
const KNOWN: Record<string, Pick<HarnessStatus, "name" | "setupUrl" | "installCommand" | "signInCommand">> = harnessApps;
const ORDER = Object.keys(KNOWN);

/** One projection of the Engine's provider snapshot for Settings, the CLI and running Chats. */
export async function harnessCatalog(rpc: EngineConnection, check = false, timeoutMs?: number, instanceId?: string): Promise<HarnessStatus[]> {
  const { providers } = await rpc.call<{ providers: ProviderSnapshot[] }>(
    check ? "server.refreshProviders" : "server.getConfig", instanceId ? { instanceId } : {}, timeoutMs);
  return Promise.all(providers.filter(provider => Object.hasOwn(KNOWN, provider.instanceId))
    .sort((a, b) => ORDER.indexOf(a.instanceId) - ORDER.indexOf(b.instanceId))
    .map(async provider => {
      const { update, installedVersion } = await providerMaintenance(rpc, provider);
      const compact = provider.slashCommands?.find(command => command.name === "compact");
      return {
        id: provider.instanceId, update, ...KNOWN[provider.instanceId]!,
        ...(provider.setup?.documentationUrl ? { setupUrl: provider.setup.documentationUrl } : {}),
        installed: provider.installed === true || Boolean(installedVersion), ready: provider.status === "ready",
        signedIn: provider.auth?.status === "authenticated" ? true : provider.auth?.status === "unauthenticated" ? false : null,
        version: installedVersion ?? provider.version ?? null, message: provider.status === "ready" ? null : provider.message ?? null,
        compaction: !compact ? "unavailable" : compact.input && provider.instanceId === "pi" ? "instructions" : "command",
        models: provider.models.map(model => ({ id: model.slug, name: model.name ?? model.slug,
          seesImages: model.capabilities?.seesImages ?? null, reasoning: reasoningOf(model.capabilities?.optionDescriptors),
          ...(model.aliases ? { aliases: model.aliases } : {}), ...(model.subProvider ? { group: model.subProvider } : {}) })),
      };
    }));
}

export function catalogModel(catalog: HarnessStatus[], harness: Pick<EngineHarness, "id" | "model">) {
  return catalog.find(entry => entry.id === harness.id)?.models.find(model => model.id === harness.model || model.aliases?.includes(harness.model));
}

interface ChoicesFile { version: 1; default?: EngineHarness; scopes: Record<string, EngineHarness>; reasoning: Record<string, EngineHarness>; chats: Record<string, EngineHarness> }

function harness(value: unknown): EngineHarness | undefined {
  const candidate = value as { id?: unknown; model?: unknown; thinking?: unknown } | null;
  const thinking = candidate?.thinking;
  if (thinking !== undefined && (typeof thinking !== "string" || !thinking.trim())) return undefined;
  return candidate && typeof candidate.id === "string" && candidate.id.trim() && typeof candidate.model === "string" && candidate.model.trim()
    ? { id: candidate.id.trim(), model: candidate.model.trim(), ...(typeof thinking === "string" && thinking.trim() ? { thinking: thinking.trim() } : {}) }
    : undefined;
}

function hasReadyModel(entry: HarnessStatus): boolean { return providerStatusLabel(entry) === "Ready"; }

function firstReady(harnesses: HarnessStatus[]): EngineHarness {
  const ready = harnesses.find(hasReadyModel);
  if (!ready) throw Object.assign(new Error(connectAiMessage), { apiCode: connectAiRequired, statusCode: 409 });
  return { id: ready.id, model: ready.models[0]!.id };
}

/** An npm bin may be a JavaScript entry point or a native executable. Terminal
 * uses the Engine's Node for JavaScript without changing the person's PATH. */
async function terminalExecutable(executable: string, engineBin?: string, fallback?: string) {
  const target = await realpath(executable).catch(() => undefined);
  if (!target && fallback) return fallback;
  const words = engineBin && target && /\.[cm]?js$/i.test(target) ? [join(engineBin, "..", "node"), executable] : [executable];
  return words.map(word => "'" + word.replaceAll("'", "'\\''") + "'").join(" ");
}

export class HarnessChoices {
  readonly setup: HarnessSetup;
  readonly updates: HarnessUpdates;
  private checking?: Promise<HarnessStatus[]>;
  private writing: Promise<void> = Promise.resolve();

  constructor(
    private readonly rpc: EngineConnection,
    private readonly filePath: string,
    /** What runs Chats until the person chooses; without one, the first harness that is ready. */
    private readonly fallback?: EngineHarness,
    private readonly engineBin?: string,
  ) {
    this.setup = new HarnessSetup(rpc, dirname(filePath), undefined, engineBin);
    this.updates = new HarnessUpdates(rpc);
  }

  private async apps(check: boolean) {
    const apps = await this.setup.reconcileSignIns(harnessCatalog(this.rpc, check));
    const home = dirname(this.filePath);
    const copilot = apps.find(app => app.id === "copilot");
    if (copilot?.installed && copilot.version) {
      const command = await terminalExecutable(copilotExecutable(home, copilot.version), this.engineBin);
      copilot.signInCommand = command + " login";
    }
    const pi = apps.find(app => app.id === "pi");
    if (pi?.installed) pi.signInCommand = await terminalExecutable(join(piPrefix(home), "bin", "pi"), this.engineBin, pi.signInCommand);
    for (const app of apps) app.update = this.updates.state(app.id, app.update);
    return apps;
  }

  list(options: { check?: boolean } = {}): Promise<HarnessStatus[]> {
    if (!options.check) return this.apps(false);
    return this.checking ??= this.apps(true).finally(() => { this.checking = undefined; });
  }

  /** A cold snapshot can still be waiting for sign-in checks to finish. */
  private async readyCatalog(): Promise<HarnessStatus[]> {
    const snapshot = await this.list();
    if (snapshot.some(hasReadyModel)) return snapshot;
    try {
      return await this.list({ check: true });
    } catch (error) {
      if (!(error instanceof EngineTimeout)) throw error;
      return this.list();
    }
  }

  /** The composer and the next turn resolve against the same available models. */
  async chosen(scope?: string, chat?: string, catalog?: HarnessStatus[]): Promise<EngineHarness> {
    const file = await this.read();
    const ready = (catalog ?? await this.readyCatalog()).filter(hasReadyModel);
    const local = (chat && file.chats[chat]) || (scope && file.scopes[scope]);
    const choices = [local, file.default, this.fallback];
    const model = choices.find((choice): choice is EngineHarness => Boolean(choice && catalogModel(ready, choice))) ?? firstReady(ready);
    const preference = scope && file.reasoning[scope];
    return preference && preference.id === model.id && preference.model === model.model ? preference : model;
  }

  /** An Automation model belongs to the machine-local Chat, across client rebuilds. */
  async pinChat(chat: string, choice: EngineHarness): Promise<void> {
    await this.save(file => { file.chats[chat] = choice; });
  }

  /**
   * The choice a person made for a scope or as the default, or the one the app was started with.
   * Undefined until someone chooses: a Chat still runs on the first harness that is ready, and
   * the window offers the choice first.
   */
  async saved(scope?: string): Promise<EngineHarness | undefined> {
    const file = await this.read();
    return (scope ? file.scopes[scope] : undefined) ?? file.default ?? this.fallback;
  }

  /** The model saved for this scope alone. */
  async own(scope: string): Promise<EngineHarness | undefined> {
    return (await this.read()).scopes[scope];
  }

  /** A reasoning choice follows this scope and applies only to the model it was chosen for. */
  async setThinking(scope: string, level: string): Promise<EngineHarness> {
    const current = await this.chosen(scope);
    const reasoning = catalogModel(await this.list(), current)?.reasoning;
    if (!reasoning?.levels.includes(level)) throw new Error(`This model has no "${level}" reasoning level.`);
    const next = { id: current.id, model: current.model, thinking: level };
    await this.save(async file => {
      const ready = (await this.list()).filter(hasReadyModel);
      const now = [file.scopes[scope], file.default, this.fallback].find(choice => choice && catalogModel(ready, choice)) ?? firstReady(ready);
      if (current.id !== now.id || current.model !== now.model) {
        throw Object.assign(new Error("The model changed. Choose the reasoning level again for the current model."), { statusCode: 409 });
      }
      file.reasoning[scope] = next;
    });
    return next;
  }

  /**
   * Saves a choice for one scope, or the default when none is named. A scope's first
   * choice leaves the others where they were: with no default saved yet, what they were
   * running on becomes the default. `null` drops a scope's own choice so it follows the
   * default again.
   */
  async choose(scope: string | undefined, choice: EngineHarness | null): Promise<void> {
    const harnesses = choice ? await this.list() : [];
    if (choice) {
      const offered = harnesses.find(entry => entry.id === choice.id);
      if (!offered) throw new Error(`AmpleFile does not know a harness named ${choice.id}.`);
      if (!hasReadyModel(offered)) throw new Error(`${offered.name} is not ready on this computer${offered.message ? `: ${offered.message}` : "."}`);
      if (!offered.models.some(model => model.id === choice.model)) throw new Error(`${offered.name} has no model named ${choice.model}.`);
    } else if (!scope) {
      throw new Error("Choose a harness and model for the default.");
    }
    await this.save(file => {
      if (!scope) file.default = choice!;
      else if (choice) {
        file.default ??= this.fallback ?? firstReady(harnesses);
        file.scopes[scope] = choice;
      } else delete file.scopes[scope];
    });
  }

  private async save(change: (file: ChoicesFile) => void | Promise<void>): Promise<void> {
    const write = this.writing.then(async () => {
      const file = await this.read();
      await change(file);
      await mkdir(dirname(this.filePath), { recursive: true });
      const temporary = `${this.filePath}.${process.pid}.tmp`;
      await writeFile(temporary, `${JSON.stringify(file, null, 2)}\n`, { encoding: "utf8", mode: 0o600 });
      await rename(temporary, this.filePath);
    });
    this.writing = write.catch(() => undefined);
    await write;
  }

  private async read(): Promise<ChoicesFile> {
    try {
      const parsed = JSON.parse(await readFile(this.filePath, "utf8"));
      const choices = (value: unknown): Record<string, EngineHarness> => {
        if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error();
        return Object.fromEntries(Object.entries(value).map(([id, entry]) => {
          const choice = harness(entry);
          if (!choice) throw new Error();
          return [id, choice];
        }));
      };
      if (parsed.version !== 1 || (parsed.default !== undefined && !harness(parsed.default))) throw new Error();
      return { version: 1, default: harness(parsed.default), scopes: choices(parsed.scopes),
        reasoning: choices(parsed.reasoning), chats: choices(parsed.chats) };
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return { version: 1, scopes: {}, reasoning: {}, chats: {} };
      throw new Error(`AmpleFile could not read the saved model choices. Check or restore ${this.filePath}, then try again.`);
    }
  }
}
