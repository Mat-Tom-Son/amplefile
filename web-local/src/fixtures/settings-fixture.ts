import { version as packageVersion } from "../../../package.json";
import type {
  AutomationDetailResponse,
  AutomationDetailView,
  AutomationHistoryResponse,
  AutomationProposalsResponse,
  AutomationsResponse,
  AutomationConnectedFolderRef,
} from "../../../src/shared/automation-settings-view";
import type { RecentlyDeletedResponse } from "../components/modals/RecentlyDeletedPane";
import { harnessApps, type AppSetupState, type HarnessApp, type ManagedApp, type SetupRequest } from "../../../src/shared/harness-setup";
import type { AgentHarness } from "../types";
import type { DesktopUpdateStatus } from "../../../src/shared/desktop-ipc";

/**
 * Sample Settings data for the browser preview (`?fixture=connected-folder`): the
 * pages that read from the desktop bridge or the local API — Recently Deleted,
 * Automations, and About — show this instead, so the preview looks
 * like the shipped Mac app. Nothing here is a real address, account, or secret.
 */

/** The release the preview stands in for: the version in the root package.json. */
export const fixtureAppVersion: string = packageVersion;

/** The release the preview offers as an update: the next patch after `fixtureAppVersion`. */
export const fixtureAvailableVersion: string = fixtureAppVersion.replace(/(\d+)$/, (patch) => String(Number(patch) + 1));

/** The update phases the preview can show with `&update=<phase>`. */
export const fixtureUpdatePhases = ["not_available", "available", "downloading", "ready", "installing", "error"] as const satisfies readonly DesktopUpdateStatus["phase"][];
type FixtureUpdatePhase = typeof fixtureUpdatePhases[number];

/** The `&update=` phase in a preview URL's query, or null when it names none of them. */
export function fixtureUpdatePhaseFromQuery(search: string): FixtureUpdatePhase | null {
  const requested = new URLSearchParams(search).get("update");
  return fixtureUpdatePhases.find((phase) => phase === requested) ?? null;
}

/**
 * About → Updates and the sidebar's update indicator as the Mac app shows
 * them in each phase. Without a phase: after a check found nothing newer.
 * The messages are the ones the desktop updater writes.
 */
export function buildFixtureUpdateStatus(phase: FixtureUpdatePhase = "not_available"): DesktopUpdateStatus {
  const base: DesktopUpdateStatus = {
    supported: true,
    phase,
    currentVersion: fixtureAppVersion,
    availableVersion: fixtureAvailableVersion,
    progressPercent: null,
    checkedAt: "2026-11-04T08:15:00.000Z",
    message: "",
    error: null,
  };
  switch (phase) {
    case "not_available": return { ...base, availableVersion: null, message: `AmpleFile ${fixtureAppVersion} is up to date.` };
    case "available": return { ...base, message: `AmpleFile ${fixtureAvailableVersion} is available.` };
    case "downloading": return { ...base, progressPercent: 42, message: "Downloading update..." };
    case "ready": return { ...base, progressPercent: 100, message: `AmpleFile ${fixtureAvailableVersion} is ready to install.` };
    case "installing": return { ...base, progressPercent: 100, message: "Restarting to install update..." };
    case "error": return { ...base, message: "Update download failed.", error: "The network connection was lost." };
  }
}

const days = 24 * 60 * 60 * 1_000;
const keptUntil = (deletedAt: string, retentionDays = 30) => new Date(Date.parse(deletedAt) + retentionDays * days).toISOString();

/**
 * Settings → Recently Deleted with one item of each common kind: a Chat, a
 * file too large for History, an Everywhere Skill, and a deleted Connected
 * Folder held because part of its folder could not be read.
 */
export function buildFixtureRecentlyDeleted(): RecentlyDeletedResponse {
  const chatDeletedAt = "2026-11-03T21:14:00.000Z";
  const fileDeletedAt = "2026-11-01T16:42:00.000Z";
  const connectedFolderDeletedAt = "2026-10-02T14:20:00.000Z";
  return {
    retentionDays: 30,
    damaged: [],
    entries: [
      {
        id: "trash-20261103211400-6f1c2a9d",
        kind: "file",
        reason: "chats.delete",
        connectedFolderId: "fixture-home",
        connectedFolderName: "Home projects",
        originalPath: ".amplefile/conversations/chat-3b8e0f52-1c7a-4d2e-9a61-5f0c8e7b2d14.jsonl",
        name: "Paint color shortlist",
        sizeBytes: 38_912,
        deletedAt: chatDeletedAt,
        restoreBy: keptUntil(chatDeletedAt),
        receiptId: null,
        restorable: "in-place",
      },
      {
        id: "trash-20261101164200-a24d7e10",
        kind: "file",
        reason: "files.delete",
        connectedFolderId: "fixture-home",
        connectedFolderName: "Home projects",
        originalPath: "Kitchen refresh/walkthrough.mov",
        name: "walkthrough.mov",
        sizeBytes: 1_718_000_000,
        deletedAt: fileDeletedAt,
        restoreBy: keptUntil(fileDeletedAt),
        receiptId: null,
        uncovered: [{ path: "Kitchen refresh/walkthrough.mov", reason: "too_large" }],
        restorable: "in-place",
      },
      {
        id: "trash-20261002142000-d83a6b05",
        kind: "connected-folder",
        reason: "connected-folders.delete",
        connectedFolderId: "space-4f2a9c1e7b3d6a05",
        connectedFolderName: "Old client notes",
        originalPath: "/Users/you/Library/Application Support/AmpleFile/spaces/Old client notes",
        name: "Old client notes",
        sizeBytes: 248_000_000,
        sizeApproximate: true,
        deletedAt: connectedFolderDeletedAt,
        restoreBy: keptUntil(connectedFolderDeletedAt),
        receiptId: null,
        held: { reason: "unreadable", noticedAt: keptUntil(connectedFolderDeletedAt) },
        restorable: "in-place",
      },
    ],
  };
}

const home: AutomationConnectedFolderRef = { connectedFolderId: "fixture-home", connectedFolderName: "Home projects" };
const trip: AutomationConnectedFolderRef = { connectedFolderId: "fixture-trip", connectedFolderName: "Japan trip" };

/**
 * Settings → Automations, matching the Connected Folder Automations tab's sample
 * (`buildFixtureFolderAutomations`): "Send kitchen ideas to the trip folder"
 * is on and watches Home projects, and "Budget check-in" is off and has not
 * run. One file the AmpleFile Agent wrote is ready to turn on.
 */
interface FixtureAutomationReads {
  list: () => Promise<AutomationsResponse>;
  proposals: () => Promise<AutomationProposalsResponse>;
  show: (automationId: string) => Promise<AutomationDetailResponse>;
  history: (automationId: string) => Promise<AutomationHistoryResponse>;
}

export function createFixtureAutomationReads(): FixtureAutomationReads {
  const kitchenToTrip: AutomationDetailView = {
    automationId: "fixture-kitchen-to-trip",
    title: "Send kitchen ideas to the trip folder",
    health: "enabled",
    trigger: {
      kind: "files-changed",
      connectedFolderId: "fixture-home",
      watch: { kind: "tree", path: "Kitchen refresh", recursive: true, extensions: [".md"] },
      debounceSeconds: 10,
      cooldownMinutes: 30,
    },
    fileWatch: { state: "watching", lastObservedAt: "2026-11-04T08:02:00.000Z", lastTriggeredAt: "2026-11-03T17:44:50.000Z" },
    stepCount: 1,
    connectedFolders: [home, trip],
    lastRun: { runId: "run-20261103174500-kitchen", outcome: "succeeded", startedAt: "2026-11-03T17:45:00.000Z", finishedAt: "2026-11-03T17:45:02.000Z" },
    createdAt: "2026-10-14T16:20:00.000Z",
    steps: [{
      id: "copy-ideas",
      kind: "files",
      fromConnectedFolder: home,
      toConnectedFolder: trip,
      to: "Shopping/Kitchen ideas",
      source: { kind: "tree", path: "Kitchen refresh", recursive: true, extensions: [".md"] },
    }],
  };
  const budgetCheckIn: AutomationDetailView = {
    automationId: "fixture-budget-check-in",
    title: "Budget check-in",
    health: "disabled",
    trigger: { kind: "interval", intervalMinutes: 30 },
    stepCount: 1,
    connectedFolders: [home],
    createdAt: "2026-10-08T15:30:00.000Z",
    steps: [{
      id: "check-in",
      kind: "chat",
      connectedFolder: home,
      message: "Open Kitchen refresh/budget.xlsx and tell me in three lines whether anything is over budget.",
    }],
  };
  const details: Record<string, AutomationDetailView> = {
    [kitchenToTrip.automationId]: kitchenToTrip,
    [budgetCheckIn.automationId]: budgetCheckIn,
  };
  const summary = ({ createdAt: _createdAt, createdBy: _createdBy, steps: _steps, completedAt: _completedAt, ...rest }: AutomationDetailView) => rest;
  const list: AutomationsResponse = {
    automations: [summary(kitchenToTrip), summary(budgetCheckIn)],
    status: { storeDamaged: false, journalDamaged: false, activeRunCount: 0 },
  };
  // A failed run repeats its failed hop's reason, as the run journal does.
  const driveUnavailable = "The Japan trip folder was not available. Google Drive for desktop may have been signed out or still starting.";
  const histories: Record<string, AutomationHistoryResponse> = {
    [kitchenToTrip.automationId]: {
      truncated: false,
      damagedLineCount: 0,
      runs: [
        {
          runId: "run-20261103174500-kitchen",
          outcome: "succeeded",
          startedAt: "2026-11-03T17:45:00.000Z",
          finishedAt: "2026-11-03T17:45:02.000Z",
          cause: "Folder changed · 2 file(s)",
          hops: [{ hopId: "copy-ideas", kind: "files", outcome: "succeeded", connectedFolderName: "Japan trip", evidence: [{ label: "Files", value: "2" }, { label: "Bytes", value: "7360" }] }],
        },
        {
          runId: "run-20261029191200-kitchen",
          outcome: "failed",
          startedAt: "2026-10-29T19:12:00.000Z",
          finishedAt: "2026-10-29T19:12:01.000Z",
          cause: "Folder changed · 1 file(s)",
          detail: driveUnavailable,
          hops: [{ hopId: "copy-ideas", kind: "files", outcome: "failed", connectedFolderName: "Japan trip", detail: driveUnavailable }],
        },
        {
          runId: "run-20261021150300-kitchen",
          outcome: "succeeded",
          startedAt: "2026-10-21T15:03:00.000Z",
          finishedAt: "2026-10-21T15:03:01.000Z",
          cause: "Run Now",
          hops: [{ hopId: "copy-ideas", kind: "files", outcome: "succeeded", connectedFolderName: "Japan trip", evidence: [{ label: "Files", value: "3" }, { label: "Bytes", value: "11904" }] }],
        },
      ],
    },
    [budgetCheckIn.automationId]: { runs: [], truncated: false, damagedLineCount: 0 },
  };
  const proposals: AutomationProposalsResponse = {
    truncated: false,
    proposals: [{
      valid: true,
      path: "/Users/you/Library/Application Support/AmpleFile/management/pack-for-japan.amplefile-automation.json",
      fileName: "pack-for-japan.amplefile-automation.json",
      automationId: "pack-for-japan",
      digest: "sha256:5d1c8a0e3b7f4296a1e0c4b8d2f6a9e3c7b1d5f8a2e6c0b4d8f2a6e0c4b8d2f6",
      title: "Remind me to pack for Japan",
      trigger: { kind: "at", at: "2026-11-20T17:00:00.000Z", ifMissed: "run" },
    }],
  };
  const missing = () => new Error("This automation no longer exists.");
  // The same objects every time, so the pane's polling never re-renders for nothing.
  return {
    list: async () => list,
    proposals: async () => proposals,
    show: async (automationId) => {
      const automation = details[automationId];
      if (!automation) throw missing();
      return { automation };
    },
    history: async (automationId) => {
      const history = histories[automationId];
      if (!history) throw missing();
      return history;
    },
  };
}

/** The AI agent apps the browser preview shows: two ready, one signed out, one not installed. */
export function fixtureAiReady(): boolean {
  return fixtureHarnesses().some(app => app.ready);
}

let defaultModel = { provider: "claudeAgent", id: "claude-sonnet-5-5", name: "Claude Sonnet 5.5" };
export function fixtureDefaultModel() { return defaultModel; }
export function setFixtureDefaultModel(provider: string, id: string) {
  const model = fixtureHarnesses().find(app => app.id === provider && app.ready)?.models.find(item => item.id === id);
  if (model) defaultModel = { provider, id, name: model.name };
}

interface FixtureSetup { updating?: number; updated?: boolean; installed?: boolean; ready?: boolean; started: number; state?: AppSetupState }
const setups = new WeakMap<Window, Map<HarnessApp, FixtureSetup>>();
function fixtureOperations() {
  const map = setups.get(window) ?? new Map<HarnessApp, FixtureSetup>();
  setups.set(window, map);
  return map;
}

export function changeFixtureSetup(app: ManagedApp, request: SetupRequest) {
  const map = fixtureOperations();
  const entry = map.get(app) ?? { started: 0 };
  if (request.action === "cancel" || request.action === "submitCode") {
    if (request.id !== entry.state?.id) return;
    if (request.action === "submitCode") entry.ready = true;
    entry.state = undefined;
  } else if (!entry.state) {
    entry.started = Date.now();
    entry.state = { action: request.action, phase: "working", id: crypto.randomUUID() };
  }
  map.set(app, entry);
}

export function changeFixtureUpdate(app: HarnessApp, cancelId?: string) {
  const map = fixtureOperations();
  const entry = map.get(app) ?? { started: 0 };
  if (cancelId === undefined) entry.updating ??= Date.now();
  else if ((app === "codex" || app === "antigravity") && String(entry.updating) === cancelId) entry.updating = undefined;
  map.set(app, entry);
}

export function fixtureHarnesses(): AgentHarness[] {
  const none = typeof window !== "undefined" && new URLSearchParams(window.location.search).get("ai") === "none";
  const map = typeof window !== "undefined" ? fixtureOperations() : undefined;
  const models: Record<string, Array<[string, string]>> = {
    claudeAgent: [["claude-opus-5-5", "Claude Opus 5.5"], ["claude-sonnet-5-5", "Claude Sonnet 5.5"], ["claude-haiku-5-5", "Claude Haiku 5.5"]],
    codex: [["gpt-5.5", "GPT-5.5"], ["gpt-5.5-mini", "GPT-5.5 Mini"]],
    antigravity: [["gemini-pro", "Gemini Pro"]],
    copilot: [["gpt-5.5", "GPT-5.5"]],
    pi: [["claude-sonnet-5-5", "Claude Sonnet 5.5"]],
  };
  return Object.entries(harnessApps).map(([id, app]) => {
    const entry = map?.get(id as ManagedApp);
    if (entry?.updating && Date.now() - entry.updating >= 3000) { entry.updated = true; entry.updating = undefined; }
    const setup = entry?.state;
    if (entry && setup) {
      const elapsed = Date.now() - entry.started;
      if (setup.action === "install") {
        if (id !== "copilot" && id !== "pi") setup.percent = Math.min(100, Math.floor(elapsed / 100));
        if (elapsed >= 10_000) { entry.installed = true; entry.state = undefined; }
      } else if (id === "antigravity") setup.phase = "code";
      else if (elapsed >= 5000) { entry.ready = true; entry.state = undefined; }
    }
    const installed = entry?.installed ?? (none ? id === "antigravity" : id === "claudeAgent" || id === "codex");
    const ready = entry?.ready ?? (installed && !none && (id === "codex" || id === "claudeAgent"));
    const offer = typeof window !== "undefined" && new URLSearchParams(window.location.search).get("appUpdates")?.split(",").includes(id);
    const update = installed && offer && !entry?.updated ? { phase: entry?.updating ? "working" as const : "available" as const, version: "3.1.4",
      cancelId: entry?.updating && (id === "codex" || id === "antigravity") ? String(entry.updating) : undefined } : undefined;
    return { id, ...app, installed, ready, update, signedIn: installed ? ready : null, setup: entry?.state && { ...entry.state },
      version: installed ? ({ claudeAgent: "2.4.1", codex: "0.61.0", antigravity: "1.3.0" }[id] ?? null) : null,
      message: null, models: (models[id] ?? []).map(([id, name]) => ({ id, name })) };
  });
}
