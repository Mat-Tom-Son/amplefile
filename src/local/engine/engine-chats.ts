/**
 * The AmpleFile Engine set up to run Chats: the app's tool server started, the
 * engine started knowing where it is, one connection open, and the harness to
 * use chosen.
 */
import { mkdir, symlink } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import type { EngineChats } from "./engine-conversation-client.js";
import { configuredManagedInstances } from "./harness-setup.js";
import { HarnessChoices, harnessCatalog } from "./harness-choices.js";
import { EngineDisconnected, EngineTimeout, type EngineConnection, type EngineRpc, type EngineStream, type EngineTurnConnection } from "./engine-rpc.js";
import { startEngine, type EngineLaunch, type RunningEngine } from "./engine-supervisor.js";
import { childToolOwner } from "./child-work.js";
import { startHostToolServer } from "./host-tools.js";

interface EngineChatsLaunch extends Omit<EngineLaunch, "hostTools"> {
  /** The harness (`claudeAgent`, `codex`, `antigravity`, `pi`) that runs Chats until the person chooses one in Settings. Defaults to the first one ready. */
  harness?: string;
  /** Defaults to the harness's first model. */
  model?: string;
  /** Where the engine's troubles are reported. */
  warn?: (message: string) => void;
}

export interface RunningEngineChats {
  chats: EngineChats;
  stop(): Promise<void>;
}

// Pi keeps its sign-in beside its extensions, so it stays in its own folder and is told not to look for them.
const piWithoutPersonalSetup = "--no-extensions --no-skills --no-prompt-templates";

/**
 * Codex and Claude Code set to run a Chat without the person's own setup, keeping their sign-in.
 * Codex gets a home of its own that holds only a link to the person's sign-in. Claude Code keeps
 * its home, where its sign-in lives, and is told to read only the folder's own settings and to
 * use no tool server but the Chat's.
 */
async function withoutPersonalSetup(engineHome: string): Promise<Record<string, unknown>> {
  const codexHome = join(engineHome, "codex-home");
  await mkdir(codexHome, { recursive: true, mode: 0o700 });
  await symlink(join(process.env.CODEX_HOME ?? join(homedir(), ".codex"), "auth.json"), join(codexHome, "auth.json")).catch(() => undefined);
  return {
    codex: { driver: "codex", config: { homePath: codexHome } },
    claudeAgent: { driver: "claudeAgent", config: { idleCompaction: "off", launchArgs: "--setting-sources project,local --strict-mcp-config" } },
  };
}

/** One line saying what runs Chats now, for a log. */
export async function describeChatHarness(chats: EngineChats): Promise<string> {
  const chosen = await chats.choices?.chosen().catch(() => undefined) ?? chats.harness;
  if (!chosen) return "no harness yet; none is ready on this Mac";
  const name = (await chats.choices?.list().catch(() => []))?.find(entry => entry.id === chosen.id)?.name ?? chosen.id;
  return `${name} with ${chosen.model}`;
}

/** How long a failed start is remembered, so a broken engine is not started again for every request. */
const RESTART_PAUSE_MS = 10_000;

/**
 * The app's standing line to the engine. It opens a connection when one is
 * needed, opens another when that one has closed, and starts the engine again
 * when the process itself has ended. A request in flight when the engine goes
 * fails with the reason; the next one finds a running engine.
 */
export class EngineLink implements EngineConnection {
  private engine: RunningEngine | undefined;
  private engineEnded = true;
  private configured = false;
  private rpc: EngineRpc | undefined;
  private opening: Promise<EngineRpc> | undefined;
  private failed: { at: number; error: unknown } | undefined;
  private closed = false;

  constructor(
    private readonly start: () => Promise<RunningEngine>,
    /** What a freshly started engine is told before anything else is asked of it. */
    private readonly configure: (rpc: EngineRpc) => Promise<void>,
    private readonly warn: (message: string) => void = console.warn,
  ) {}

  private open(): Promise<EngineRpc> {
    if (this.closed) return Promise.reject(new Error("AmpleFile is closing."));
    if (this.opening) return this.opening;
    if (!this.engineEnded && this.rpc?.connected) return Promise.resolve(this.rpc);
    return this.opening = (async () => {
      if (this.failed && Date.now() - this.failed.at < RESTART_PAUSE_MS) throw this.failed.error;
      try {
        if (this.engineEnded) {
          if (this.engine) this.warn("The AmpleFile Engine stopped; starting it again.");
          const engine = await this.start();
          this.engine = engine;
          this.configured = false;
          this.engineEnded = false;
          void engine.exited.then(() => { if (this.engine === engine) this.engineEnded = true; });
        }
        if (this.closed) throw new Error("AmpleFile is closing.");
        const rpc = await this.engine!.connect();
        if (this.closed) { rpc.close(); throw new Error("AmpleFile is closing."); }
        // close() can disconnect a pending setup. All callers still await opening.
        this.rpc = rpc;
        if (!this.configured) {
          try {
            await this.configure(rpc);
            this.configured = true;
          } catch (error) {
            this.rpc = undefined;
            if (!this.closed) rpc.close();
            throw error;
          }
        }
        this.failed = undefined;
        return rpc;
      } catch (error) {
        if (this.engineEnded) this.failed = { at: Date.now(), error };
        throw error;
      }
    })().finally(() => { this.opening = undefined; });
  }

  /** Starts the engine and opens the first connection, so a start that fails is known now. */
  async ready(): Promise<void> {
    await this.open();
  }

  async bindTurn(): Promise<EngineTurnConnection> {
    const rpc = await this.open();
    const owner = this.engine;
    return { rpc, reconnect: async () => {
      while (this.engine === owner && !this.engineEnded) {
        if (!this.closed) {
          try {
            const connection = await this.open();
            if (this.engine === owner) return connection;
          } catch { /* The socket can be unavailable while the original process still runs. */ }
        }
        await new Promise(resolve => setTimeout(resolve, 250));
      }
      throw new Error("The AmpleFile Engine stopped during this turn.");
    } };
  }

  async call<Result = unknown>(tag: string, payload: unknown = {}, timeoutMs?: number): Promise<Result> {
    return (await this.open()).call<Result>(tag, payload, timeoutMs);
  }

  async projects() { return (await this.open()).projects(); }

  async historyPage(threadId: string, cursor: string) {
    return (await this.open()).historyPage(threadId, cursor);
  }

  async uploadPicture(...args: Parameters<EngineRpc["uploadPicture"]>) {
    return (await this.open()).uploadPicture(...args);
  }

  stream(tag: string, payload: unknown, onValue: (value: unknown) => void): EngineStream {
    let inner: EngineStream | undefined;
    let cancelled = false;
    const done = this.open().then(rpc => {
      // Cancelled before the connection opened: the request is never made, and nobody waits for it.
      if (cancelled) return;
      inner = rpc.stream(tag, payload, onValue);
      return inner.done;
    });
    return { done, cancel: () => { cancelled = true; inner?.cancel(); } };
  }

  async close(): Promise<void> {
    this.closed = true;
    this.rpc?.close();
    await this.opening?.catch(() => undefined);
    await this.engine?.stop();
  }
}

/** The desktop readiness proof authenticates the process. The replayed ready
 * event is emitted after runtime activation, when project and thread reads are safe. */
async function waitForRuntimeReady(rpc: EngineConnection, timeoutMs: number): Promise<void> {
  let resolveReady!: () => void;
  let rejectReady!: (error: Error) => void;
  const ready = new Promise<void>((resolve, reject) => { resolveReady = resolve; rejectReady = reject; });
  const stream = rpc.stream("subscribeServerLifecycle", {}, event => {
    if ((event as { type?: string }).type === "ready") resolveReady();
  });
  const timer = setTimeout(() => rejectReady(new EngineTimeout()), timeoutMs);
  try {
    await Promise.race([ready, stream.done.then(() => { throw new EngineDisconnected(); })]);
  } finally {
    clearTimeout(timer);
    stream.cancel();
  }
}

export async function startEngineChats(launch: EngineChatsLaunch): Promise<RunningEngineChats> {
  const { harness: wanted, model: wantedModel, warn = console.warn, ...engineLaunch } = launch;
  const tools = await startHostToolServer(id => childToolOwner(link, id));
  const link: EngineLink = new EngineLink(
    () => startEngine({ ...engineLaunch, hostTools: { url: tools.url, token: tools.token } }),
    async rpc => {
      await waitForRuntimeReady(rpc, engineLaunch.readyTimeoutMs ?? 30_000);
      await rpc.call("server.updateSettings", { patch: { providerInstances: {
        // Antigravity speaks the Agent Client Protocol; the engine runs its command line as that kind of harness.
        antigravity: { driver: "acpRegistry", displayName: "Antigravity", enabled: true, config: { source: "local", commandPath: "agy", commandArgs: ["acp"] } },
        ...await withoutPersonalSetup(engineLaunch.home),
        ...await configuredManagedInstances(rpc, engineLaunch.home),
        pi: { driver: "pi", enabled: true, config: { launchArgs: piWithoutPersonalSetup } },
      } } }, engineLaunch.readyTimeoutMs ?? 30_000);
    },
    warn,
  );
  const stop = async () => { await link.close(); await tools.close(); };
  const choicesFile = join(engineLaunch.home, "harness-choices.json");
  try {
    if (!wanted) {
      // With no harness named, a start that fails is not the end: the line starts the engine again
      // when it is next needed, and Settings says what went wrong meanwhile.
      void link.ready().catch(error => warn(`The AmpleFile Engine did not start; it is started again when it is next needed: ${error instanceof Error ? error.message : String(error)}`));
      return { chats: { rpc: link, tools, choices: new HarnessChoices(link, choicesFile) }, stop };
    }
    // A harness asked for by name must be ready, so a start that cannot give it fails now.
    await link.ready();
    const timeout = engineLaunch.readyTimeoutMs ?? 30_000;
    const harness = (await harnessCatalog(link, true, timeout, wanted)).find(entry => entry.id === wanted);
    if (!harness?.ready) throw new Error(`The ${harness?.name ?? wanted} harness is not ready${harness?.message ? `: ${harness.message}` : "."}`);
    const model = wantedModel ?? harness.models[0]?.id;
    if (!model || !harness.models.some(entry => entry.id === model || entry.aliases?.includes(model))) {
      throw new Error(`${harness.name} does not offer ${model ?? "a model"}. Check its models in Settings → AI Models.`);
    }
    return { chats: { rpc: link, tools, choices: new HarnessChoices(link, choicesFile, { id: harness.id, model }) }, stop };
  } catch (error) {
    await stop();
    throw error;
  }
}
