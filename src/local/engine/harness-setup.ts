import { execFile } from "node:child_process";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { promisify } from "node:util";
import type { AppSetupState, ManagedApp, SetupAction, SetupRequest } from "../../shared/harness-setup.js";
import { providerStatusLabel } from "../../shared/model-defaults.js";
import type { HarnessStatus } from "./harness-choices.js";
import { copilotInstance } from "./copilot.js";
import { installPi, piInstance } from "./pi-install.js";
import { EngineCallError, type EngineConnection, type EngineStream } from "./engine-rpc.js";

type Provider = { instanceId: string; installed: boolean; status: string; auth?: { status: string }; models: unknown[]; setup?: { canInstall?: boolean } };
function nextAction(provider: Provider): SetupAction | undefined {
  if (!provider.installed) return "install";
  if (provider.status !== "ready" || provider.auth?.status === "unauthenticated" || !provider.models.length) return "signIn";
}
type Settings = { providerInstances: Record<string, { driver: string; enabled?: boolean; config?: { setupMode?: string } }> };
type SetupEvent = {
  phase: string; operationId?: string | null; flowId?: string | null;
  totalBytes?: number | null; downloadedBytes?: number; installedVersion?: string | null;
  authorizationUrl?: string | null; interaction?: { type: string; url?: string; id: string } | null;
};
interface Operation {
  state: AppSetupState;
  rpc: EngineConnection;
  engineId?: string;
  interactionId?: string;
  submittedInteractionId?: string;
  verifying?: boolean;
  browserOpened?: boolean;
  cancelled?: boolean;
  abort?: AbortController;
  stream?: EngineStream;
  settled?: () => void;
}

function managedInstance(app: "codex" | "antigravity", home: string) {
  return { driver: app, enabled: true, config: app === "codex"
    ? { setupMode: "managed", homePath: join(home, "codex-managed") }
    : {} };
}

/** The existing drivers keep using a person's CLI sign-in until setup is requested. */
export async function configuredManagedInstances(rpc: EngineConnection, home: string) {
  const { providerInstances } = await rpc.call<Settings>("server.getSettings");
  return {
    ...(providerInstances.codex?.config?.setupMode === "managed" ? { codex: managedInstance("codex", home) } : {}),
    ...(providerInstances.antigravity?.driver === "antigravity" && providerInstances.antigravity.enabled !== false
      ? { antigravity: managedInstance("antigravity", home) } : {}),
  };
}

const method = (action: SetupAction) => action === "install" ? "provider.install" : "provider.auth";
const openBrowser = promisify(execFile);
const browserOpener = process.platform === "linux" ? "/usr/bin/xdg-open" : "/usr/bin/open";

/** Owns each user-initiated operation across all windows, including while Settings is closed. */
export class HarnessSetup {
  private readonly operations = new Map<ManagedApp, Operation>();

  constructor(private readonly rpc: EngineConnection, private readonly home: string,
    private readonly openUrl: (url: string) => Promise<unknown> = url => openBrowser(browserOpener, [url]),
    private readonly engineBin?: string) {}

  state(app: ManagedApp) { return this.operations.get(app)?.state; }

  /** A Ready catalog can arrive before the final flow event. Only settle sign-ins
   * already underway when this read began, so a stale read cannot settle a retry. */
  async reconcileSignIns(catalog: Promise<HarnessStatus[]>): Promise<HarnessStatus[]> {
    const pending = [...this.operations].filter(([, op]) => op.engineId && op.state.action === "signIn");
    const apps = await catalog;
    for (const [app, op] of pending) {
      if (apps.some(entry => entry.id === app && providerStatusLabel(entry) === "Ready")) this.finish(app, op);
    }
    return apps;
  }

  async act(app: ManagedApp, request: SetupRequest, settled?: () => void): Promise<void> {
    const current = this.operations.get(app);
    if (request.action === "install" || request.action === "signIn") {
      if ((app === "copilot" || app === "pi") && request.action === "signIn") throw new Error("Invalid setup action.");
      if (current && current.state.phase !== "failed") return;
      const operation: Operation = { state: { id: randomUUID(), action: request.action, phase: "working" }, rpc: this.rpc, settled };
      this.operations.set(app, operation);
      void this.start(app, operation).catch(() => this.failed(app, operation));
      return;
    }
    if (!current || !("id" in request) || request.id !== current.state.id) return;
    if (request.action === "cancel") {
      if (app === "copilot" || app === "pi") {
        current.abort?.abort();
        current.cancelled = true;
        current.stream?.cancel();
        return;
      }
      // Hold the row until a late start has returned its id and been cancelled.
      if (!current.engineId) { current.cancelled = true; return; }
      try { await this.cancelEngine(app, current); }
      catch (error) { if (!await this.signInCompleted(app, current)) throw error; }
      this.finish(app, current);
    } else if (request.action === "submitCode" && app === "antigravity" && current.state.phase === "code" && current.interactionId) {
      const interactionId = current.interactionId;
      current.submittedInteractionId = interactionId;
      current.state = { ...current.state, phase: "working" };
      try {
        const answer = await current.rpc.call<SetupEvent>("provider.auth.respond", { instanceId: app, flowId: current.engineId,
          interactionId, response: { type: "credentials", values: { code: request.code } } });
        await this.receive(app, current, answer);
      } catch (error) {
        if (await this.signInCompleted(app, current)) return;
        // A rejected code can be corrected. A transport failure leaves delivery
        // uncertain: the subscription or a subsequent Ready check settles it.
        if (error instanceof EngineCallError && current.state.phase !== "failed" && !current.verifying && current.interactionId === interactionId) {
          current.submittedInteractionId = undefined;
          current.state = { ...current.state, phase: "code" };
        }
        throw error;
      }
    }
  }

  /** A response or cancel can race a successful sign-in whose final event is still in flight. */
  private async signInCompleted(app: ManagedApp, op: Operation): Promise<boolean> {
    if (this.operations.get(app) !== op) return true;
    if (op.state.action !== "signIn") return false;
    const config = await op.rpc.call<{ providers: Provider[] }>("server.getConfig").catch(() => undefined);
    if (this.operations.get(app) !== op) return true;
    const provider = config?.providers.find(entry => entry.instanceId === app);
    if (!provider || nextAction(provider)) return false;
    this.finish(app, op);
    return true;
  }

  private async start(app: ManagedApp, op: Operation) {
    const rpc = (await this.rpc.bindTurn?.())?.rpc ?? this.rpc;
    op.rpc = rpc;
    const snapshot = async (refresh = false) => (await rpc.call<{ providers: Provider[] }>(
      refresh ? "server.refreshProviders" : "server.getConfig", refresh ? { instanceId: app } : {},
    )).providers.find(provider => provider.instanceId === app);
    let provider = await snapshot(true);
    if (!provider) throw new Error("Unknown provider");
    const action = op.state.action;
    if (nextAction(provider) !== action) return this.finish(app, op);
    if (app === "pi") {
      if (op.cancelled) return this.finish(app, op);
      if (!this.engineBin) throw new Error("The Engine npm is unavailable.");
      op.abort = new AbortController();
      await installPi(this.home, this.engineBin, op.abort.signal);
      // Recreate the Pi driver so its cached maintenance resolver sees the installed prefix.
      await rpc.call("server.updateSettings", { patch: {}, providerInstanceMutation: {
        operation: "upsert", instanceId: app, instance: await piInstance(this.home),
      } });
      await snapshot(true);
      return this.finish(app, op);
    }
    if (app === "copilot") {
      if (op.cancelled) return this.finish(app, op);
      // Registry preparation is one interruptible RPC. It reports completion, without byte counts.
      const prepare = rpc.stream("server.prepareAcpRegistryAgent", { agentId: copilotInstance.config.agentId }, () => {});
      op.stream = prepare;
      try {
        await prepare.done;
      } catch {
        return this.finish(app, op, !op.cancelled);
      }
      if (!op.cancelled) await snapshot(true);
      return this.finish(app, op);
    }
    if (!provider.setup?.canInstall) {
      if (op.cancelled) return this.finish(app, op);
      await rpc.call("server.updateSettings", { patch: {}, providerInstanceMutation: {
        operation: "upsert", instanceId: app, instance: managedInstance(app, this.home),
      } });
      // Settings are durable before the registry has replaced its driver.
      const deadline = Date.now() + 30_000;
      while (!(provider = await snapshot())?.setup?.canInstall) {
        if (op.cancelled) return this.finish(app, op);
        if (Date.now() >= deadline) throw new Error("Provider unavailable");
        await delay(200);
      }
      // The new driver's first snapshot may still be awaiting its local executable check.
      provider = await snapshot(true);
      if (!provider?.setup?.canInstall) throw new Error("Provider unavailable");
    }
    if (op.cancelled) return this.finish(app, op);
    if (nextAction(provider) !== action) return this.finish(app, op);
    const started = await rpc.call<SetupEvent>(method(action) + ".start", { instanceId: app,
      ...(action === "signIn" && app === "codex" ? { methodId: "chatgpt", callbackMode: "server" } : {}) });
    op.engineId = started.operationId ?? started.flowId ?? undefined;
    if (op.cancelled) {
      if (op.engineId) await this.cancelEngine(app, op);
      return this.finish(app, op);
    }
    await this.receive(app, op, started);
    if (this.operations.get(app) !== op || op.state.phase === "failed") return;
    const stream = rpc.stream(method(action) + ".subscribe", { instanceId: app }, async value => {
      try { await this.receive(app, op, value as SetupEvent); }
      catch { await this.failed(app, op); }
    });
    op.stream = stream;
    const disconnected = () => { if (op.stream === stream) this.finish(app, op, true); };
    void stream.done.then(disconnected, disconnected);
  }

  private async receive(app: ManagedApp, op: Operation, event: SetupEvent) {
    if (this.operations.get(app) !== op || op.state.phase === "failed") return;
    if ((event.operationId ?? event.flowId ?? undefined) !== op.engineId) return;
    if (event.phase === "succeeded" || event.phase === "cancelled" || (event.phase === "idle" && event.installedVersion)) return this.finish(app, op);
    if (event.phase === "failed" || !op.engineId) return this.finish(app, op, true);
    if (op.state.action === "install") {
      const percent = event.phase === "downloading" && event.totalBytes && typeof event.downloadedBytes === "number"
        ? Math.max(0, Math.min(100, Math.floor(100 * event.downloadedBytes / event.totalBytes))) : undefined;
      op.state = { ...op.state, percent };
      return;
    }
    if (event.phase === "verifying") op.verifying = true;
    const interaction = event.interaction;
    op.interactionId = interaction?.id;
    const needsCode = !op.verifying && app === "antigravity" && interaction?.type === "credentials"
      && interaction.id !== op.submittedInteractionId;
    op.state = { ...op.state, phase: needsCode ? "code" : "working" };
    const url = interaction?.url ?? event.authorizationUrl;
    if (url && !op.browserOpened) {
      const address = new URL(url);
      if (address.origin !== (app === "codex" ? "https://auth.openai.com" : "https://accounts.google.com") ||
          address.username || address.password) throw new Error("Unexpected sign-in address");
      op.browserOpened = true;
      // xdg-open may remain alive for the browser's lifetime. The Engine
      // waits for the stream acknowledgement before sending its next state.
      void this.openUrl(url).catch(() => {
        if (!op.submittedInteractionId && !op.verifying) return this.failed(app, op);
      });
    }
  }

  private async failed(app: ManagedApp, op: Operation) {
    if (this.operations.get(app) !== op) return;
    // Stop listening before cancelling a browser flow whose page could not be opened.
    // Its cancellation event would otherwise replace the failure the person needs to retry.
    const stream = op.stream;
    op.stream = undefined;
    stream?.cancel();
    if (op.engineId) await this.cancelEngine(app, op).catch(() => undefined);
    this.finish(app, op, !op.cancelled);
  }

  private cancelEngine(app: ManagedApp, op: Operation) {
    const field = op.state.action === "install" ? "operationId" : "flowId";
    return op.rpc.call(method(op.state.action) + ".cancel", { instanceId: app, [field]: op.engineId });
  }

  private finish(app: ManagedApp, op: Operation, failed = false) {
    if (this.operations.get(app) !== op) return;
    if (failed) op.state = { ...op.state, phase: "failed" };
    else this.operations.delete(app);
    op.stream?.cancel();
    op.stream = undefined;
    op.settled?.();
    op.settled = undefined;
  }
}
