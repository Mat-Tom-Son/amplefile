import { harnessApps, type AppUpdate, type HarnessApp } from "../../shared/harness-setup.js";
import type { EngineConnection } from "./engine-rpc.js";

/** T3's provider settings use the advisory to offer an action and updateState to follow it. */
export interface MaintenanceSnapshot {
  instanceId: string;
  driver?: string;
  installed: boolean;
  enabled?: boolean;
  setup?: { canInstall?: boolean; documentationUrl?: string };
  message?: string;
  versionAdvisory?: { status: string; latestVersion?: string | null; canUpdate: boolean; canInstallVersion?: boolean };
  compatibilityAdvisory?: { status: string; latestVersionStatus?: string; recommendedVersion?: string | null };
  updateState?: { status: string; message?: string | null };
}

function recommendation(provider: MaintenanceSnapshot) {
  const compatibility = provider.compatibilityAdvisory;
  if (compatibility && ["unsupported", "broken", "graceful"].includes(compatibility.status) &&
      provider.versionAdvisory?.canInstallVersion) return compatibility.recommendedVersion ?? undefined;
}

function projectUpdate(provider: MaintenanceSnapshot): AppUpdate | undefined {
  if (!provider.installed || provider.enabled === false) return;
  const advisory = provider.versionAdvisory;
  const target = recommendation(provider);
  const version = target ?? advisory?.latestVersion ?? undefined;
  const state = provider.updateState;
  if (state?.status === "queued" || (state?.status === "running" && state.message === "Waiting for running provider work to finish.")) return { phase: "waiting", version };
  if (state?.status === "running") return { phase: "working", version, progress: state.message ?? undefined };
  const name = Object.hasOwn(harnessApps, provider.instanceId) ? harnessApps[provider.instanceId as HarnessApp].name : undefined;
  const required = name && provider.message?.includes(`Update ${name} to `);
  const failed = state?.status === "failed" || state?.status === "unchanged";
  if (!target) {
    if (!advisory?.canUpdate || ["broken", "unsupported"].includes(provider.compatibilityAdvisory?.latestVersionStatus ?? "")) return;
    // A failed registry lookup can leave the latest version unknown. The person can retry
    // that installation while T3 still recognizes its installer.
    if (advisory.status !== "behind_latest" && !required && !(failed && advisory.status === "unknown")) return;
  }
  return { phase: failed ? "failed" : "available", version };
}

interface VendorInstallation {
  phase: string;
  source?: string;
  operationId: string | null;
  version: string | null;
  installedVersion: string | null;
  downloadedBytes: number;
  totalBytes: number | null;
}

/** Managed Codex and Antigravity have verified vendor downloads. T3 checks for releases when a
 * client subscribes. Each sidebar poll reads its current value and releases the stream. */
async function vendorInstallation(rpc: EngineConnection, provider: MaintenanceSnapshot) {
  if (provider.instanceId !== "codex" && provider.instanceId !== "antigravity") return;
  if (provider.driver !== provider.instanceId || !provider.setup?.canInstall || provider.enabled === false) return;
  let receive!: (value?: VendorInstallation) => void;
  const first = new Promise<VendorInstallation | undefined>(resolve => { receive = resolve; });
  const stream = rpc.stream("provider.install.subscribe", { instanceId: provider.instanceId }, value => receive(value as VendorInstallation));
  const timer = setTimeout(receive, 5000);
  void stream.done.then(() => receive(), () => receive());
  try { return await first; }
  finally { clearTimeout(timer); stream.cancel(); }
}

function downloadUpdate(installation: VendorInstallation): AppUpdate | undefined {
  if (!installation.version || installation.version === installation.installedVersion) return;
  const version = installation.version;
  if (["downloading", "extracting", "verifying"].includes(installation.phase)) {
    const progress = installation.phase === "downloading" && installation.totalBytes
      ? Math.min(100, Math.floor(100 * installation.downloadedBytes / installation.totalBytes)) + "%" : undefined;
    return { phase: "working", version, progress, cancelId: installation.operationId ?? undefined };
  }
  return { phase: installation.phase === "failed" ? "failed" : "available", version };
}

export async function providerMaintenance(rpc: EngineConnection, provider: MaintenanceSnapshot) {
  const installation = await vendorInstallation(rpc, provider);
  if (installation?.installedVersion && installation.source !== "local") {
    return { installedVersion: installation.installedVersion, update: downloadUpdate(installation), vendorDownload: true };
  }
  return { update: projectUpdate(provider), vendorDownload: false };
}

/** The Engine owns queuing, installation locks, progress and version verification. Keep the
 * request alive without a timeout while the person navigates away or closes Settings. */
export class HarnessUpdates {
  private readonly pending = new Set<string>();
  private readonly refused = new Map<string, string | undefined>();

  constructor(private readonly rpc: EngineConnection) {}

  state(app: string, update?: AppUpdate): AppUpdate | undefined {
    if (update?.phase === "working" || update?.phase === "waiting") return update;
    if (this.pending.has(app)) return { ...update, phase: "working" };
    if (update && this.refused.has(app) && this.refused.get(app) === update.version) return { ...update, phase: "failed" };
    this.refused.delete(app);
    return update;
  }

  async start(app: HarnessApp, changed: () => void, cancelId?: string) {
    if (cancelId === undefined && this.pending.has(app)) return;
    const rpc = (await this.rpc.bindTurn?.())?.rpc ?? this.rpc;
    const { providers } = await rpc.call<{ providers: MaintenanceSnapshot[] }>("server.getConfig");
    const provider = providers.find(row => row.instanceId === app);
    if (!provider) throw new Error("Unknown AI agent app.");
    const { update: offer, vendorDownload } = await providerMaintenance(rpc, provider);
    if (cancelId !== undefined) {
      if (!offer?.cancelId || offer.cancelId !== cancelId) throw new Error("No matching update.");
      await rpc.call("provider.install.cancel", { instanceId: app, operationId: cancelId });
      changed();
      return;
    }
    if (!offer) throw new Error("No update is available.");
    if (this.pending.has(app) || offer.phase === "working" || offer.phase === "waiting") return;
    this.pending.add(app);
    this.refused.delete(app);
    const payload = { provider: provider.driver, instanceId: app, targetVersion: recommendation(provider) };
    const run = async () => {
      try {
        if (vendorDownload) await rpc.call("provider.install.start", { instanceId: app });
        else await rpc.stream("server.updateProvider", payload, () => {}).done;
      }
      catch { this.refused.set(app, offer.version); }
      finally { this.pending.delete(app); changed(); }
    };
    void run();
    changed();
  }
}
