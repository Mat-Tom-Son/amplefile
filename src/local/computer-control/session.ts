/**
 * One Chat's use of the computer: the roots it found, the observations it can
 * come back to by state id, and the checked actions it takes. The helper and
 * the scheduler of the one physical computer are shared; everything else here
 * belongs to the Chat and ends with `close`.
 */
import { randomUUID } from "node:crypto";
import type { HostToolResult } from "../engine/host-tools.js";
import { canRetryInForeground, outcomeAfterCheck, outcomeAfterObservedValues, prepareAction, type ActionState, type PreparedAction } from "./actions.js";
import type { ComputerHelper } from "./helper.js";
import { noteAfterAct, noteFromLook, noteRegionKeyForRef, renderNote } from "./note.js";
import { foldToBudget, graftScopedOutline, nodeByRef, outlineNodeLabel, outlineNodePath, rankedTextMatch, searchOutline, searchOutlineRanked, type LookResponse, type Outline, type OutlineNode, type OutlineSearchMatch } from "./outline.js";
import { createStoredOutputs, UI_TEXT_PAGE_CHARS } from "./output.js";
import { SavedStates, type CurrentCapture, type CurrentTarget, type ImageMode, type OperationState, type ResourceScheduler } from "./state.js";
import { toFiniteNumber, type ActOutcome, type ActParams, type ActRequest, type DeliveryPolicy, type ExpandUiParams, type FindParams, type FramePoints, type HelperActPerformed, type HelperActResult, type HelperApp, type HelperRoot, type InspectUiParams, type ObserveParams, type PermissionStatus, type ReadTextParams, type RootDelta, type SearchUiParams, type UiAction, type UiCondition, type WaitForParams, type WindowRequest } from "./types.js";
import { changesBetween, renderChanges, stabilizeRefs } from "./view.js";

/** What an action, or a batch of them, did. */
interface Execution {
  outcome?: ActOutcome;
  performed?: HelperActPerformed;
  error?: { code?: string; message?: string };
  rootDelta?: RootDelta[];
  steps?: Execution[];
  actionCount?: number;
  stoppedAt?: number;
  verification?: { status: "verified" | "preexisting" | "failed" | "unverified"; timeoutMs: number };
}

interface ResolvedTarget extends CurrentTarget {
  windowRef: string;
}

interface WindowRefRecord {
  ref: string;
  appName: string;
  bundleId?: string;
  pid: number;
  windowId?: number;
  nativeWindowRef?: string;
}

interface RootLine {
  app: string;
  pid: number;
  kind: string;
  windowTitle: string;
  windowId?: number;
  windowRef: string;
  nativeWindowRef?: string;
  framePoints: FramePoints;
  isMinimized: boolean;
  isOnscreen: boolean;
  isMain: boolean;
  isFocused: boolean;
  isModal: boolean;
  sheetCount?: number;
  pairing?: { confidence: "exact" | "high" | "low"; score: number };
  zOrder: number;
  score: number;
}

interface CaptureResult {
  target: ResolvedTarget;
  capture: CurrentCapture;
  look: LookResponse;
  outline: Outline;
}

type Condition = { text?: string; role?: string; value?: string; scopeRef?: string; scopeExact: boolean; gone: boolean; timeoutMs: number };

const CURRENT_TARGET_GONE_ERROR = "The current controlled window is no longer available. Call find_roots and observe_ui to choose a new target window.";
const COMMAND_TIMEOUT_MS = 15_000;
const LOOK_TIMEOUT_MS = 33_000;
/** How long to let the interface settle after an action without a postcondition. */
const ACTION_SETTLE_MS = 280;
const AX_ACTION_SETTLE_MS = 120;
const AUTO_IMAGE_MAX_DIMENSION = 900;
const EXPLICIT_IMAGE_MAX_DIMENSION = 1_600;
const PERMISSION_CACHE_MS = 2_000;

export interface ComputerSession {
  execute(tool: string, params: any, signal?: AbortSignal): Promise<HostToolResult>;
  close(): Promise<void>;
}

export type ComputerSessionHelper = Pick<ComputerHelper, "ensureProtocol" | "checkPermissions" | "listRoots" | "listApps" | "look" | "act" | "readText" | "waitFor">;

export function createComputerSession(helper: ComputerSessionHelper, scheduler: ResourceScheduler, options: { onHumanTakeover?: () => void; linuxAccessibility?: boolean } = {}): ComputerSession {
  const outputs = createStoredOutputs();
  const lifetime = new AbortController();
  const operations = new Set<Promise<unknown>>();
  let closed = false;
  const windowRefs = new Map<string, WindowRefRecord>();
  const windowRefByIdentity = new Map<string, string>();
  let nextRootRefIndex = 1;
  let permissionStatus: PermissionStatus | undefined;
  let lastPermissionCheckAt = 0;
  let helperPid: number | undefined;
  const savedStates = new SavedStates();

  const operationState = (): OperationState => savedStates.current();
  const desktopResourceKey = (target: Pick<CurrentTarget, "pid">) => `desktop-pid:${target.pid}`;

  function persistOperation(state: OperationState): void {
    if (!state.currentTarget || !state.currentCapture || !state.currentLook || !state.currentOutline) return;
    const resourceKey = state.resourceKey ?? desktopResourceKey(state.currentTarget);
    savedStates.save(state, resourceKey, state.epoch ?? scheduler.epoch(resourceKey));
  }

  function forgetEverything(): void {
    savedStates.clear();
    outputs.clearStoredOutputs();
    windowRefs.clear();
    windowRefByIdentity.clear();
  }

  async function close(): Promise<void> {
    if (closed) return;
    closed = true;
    lifetime.abort();
    await Promise.allSettled([...operations]);
    forgetEverything();
  }

  async function sleep(ms: number, signal?: AbortSignal): Promise<void> {
    if (ms <= 0) return;
    signal?.throwIfAborted();
    await new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => { signal?.removeEventListener("abort", onAbort); resolve(); }, ms);
      const onAbort = () => { clearTimeout(timer); reject(new Error("Operation aborted.")); };
      signal?.addEventListener("abort", onAbort, { once: true });
    });
  }

  async function withWindowWriteLock<T>(target: CurrentTarget, work: () => Promise<T>): Promise<T> {
    const state = operationState();
    const key = desktopResourceKey(target);
    return await scheduler.write(key, state.epoch ?? scheduler.epoch(key), async (nextEpoch) => {
      state.resourceKey = key;
      state.epoch = nextEpoch;
      return await work();
    });
  }

  /** Reads at the epoch the operation's observation was taken at; a newer write makes it stale. */
  async function readAtObservation<T>(work: () => Promise<T>): Promise<T> {
    const state = operationState();
    if (!state.resourceKey || state.epoch === undefined) throw new Error("The observation has no live resource identity. Observe again.");
    return await scheduler.readAt(state.resourceKey, state.epoch, work);
  }

  // Readiness

  async function ensureReady(signal?: AbortSignal): Promise<void> {
    const diagnostics = await helper.ensureProtocol(signal);
    if (helperPid && diagnostics.pid && helperPid !== diagnostics.pid) {
      forgetEverything();
      helperPid = diagnostics.pid;
      throw new Error("The computer helper restarted. Old roots and observations are no longer valid; find and observe the target again.");
    }
    helperPid = diagnostics.pid;
    const now = Date.now();
    if (permissionStatus?.accessibility && (options.linuxAccessibility || permissionStatus.screenRecording) && now - lastPermissionCheckAt < PERMISSION_CACHE_MS) return;
    permissionStatus = await helper.checkPermissions(signal);
    lastPermissionCheckAt = now;
    if (options.linuxAccessibility && !permissionStatus.accessibility) throw new Error("Enable Linux accessibility and check Computer Control in Settings.");
    if (!permissionStatus.accessibility || (!options.linuxAccessibility && !permissionStatus.screenRecording)) {
      // Setup is the window's, never a turn's: the person allows AmpleFile Computer in Settings → Computer Control.
      throw new Error("Computer Control is not set up on this Mac. Ask the person to open Settings → Computer Control and allow AmpleFile Computer in Accessibility and Screen Recording.");
    }
  }

  // Roots

  function trimOrUndefined(value: unknown): string | undefined {
    if (typeof value !== "string") return undefined;
    const trimmed = value.trim();
    return trimmed.length > 0 ? trimmed : undefined;
  }

  function normalizeText(value: string | undefined): string {
    return (value ?? "").trim().toLowerCase();
  }

  function scoreWindow(window: HelperRoot): number {
    let score = 0;
    if (window.isModal) score += 180;
    if (window.isFocused) score += 100;
    if (window.isMain) score += 80;
    if (!window.isMinimized) score += 40;
    if (window.isOnscreen) score += 20;
    if (window.windowId && window.windowId > 0) score += 10;
    if (window.title.trim().length > 0) score += 2;
    return score;
  }

  function windowRecordIdentity(record: Pick<WindowRefRecord, "pid" | "windowId" | "nativeWindowRef">): string {
    // A sheet can share its parent window's CG id. The helper retains a distinct AX ref for each.
    return record.nativeWindowRef ? `pid:${record.pid}|ref:${record.nativeWindowRef}` : `pid:${record.pid}|id:${record.windowId}`;
  }

  /** The Chat's stable @r ref for a root, minted the first time it is seen. */
  function storeWindowRef(app: HelperApp, window: HelperRoot): WindowRefRecord {
    const record = {
      appName: app.appName, bundleId: app.bundleId, pid: app.pid,
      windowId: window.windowId, nativeWindowRef: window.windowRef,
    };
    const identity = windowRecordIdentity(record);
    const ref = windowRefByIdentity.get(identity) ?? `@r${nextRootRefIndex++}`;
    const stored = { ...record, ref };
    windowRefByIdentity.set(identity, ref);
    windowRefs.set(ref, stored);
    return stored;
  }

  function toResolvedTarget(app: HelperApp, window: HelperRoot): ResolvedTarget {
    return {
      appName: app.appName,
      bundleId: app.bundleId,
      pid: app.pid,
      windowTitle: window.title || "(untitled)",
      windowId: typeof window.windowId === "number" ? window.windowId : 0,
      nativeWindowRef: window.windowRef,
      windowRef: storeWindowRef(app, window).ref,
    };
  }

  function nativeWindowRequest(target: Pick<CurrentTarget, "pid" | "windowId" | "nativeWindowRef">): WindowRequest {
    return { pid: target.pid, windowId: target.windowId, ...(target.nativeWindowRef ? { windowRef: target.nativeWindowRef } : {}) };
  }

  function matchesRoot(record: Pick<WindowRefRecord, "pid" | "windowId" | "nativeWindowRef">, root: HelperRoot): boolean {
    if (root.pid !== record.pid) return false;
    if (record.nativeWindowRef) return root.windowRef === record.nativeWindowRef;
    return Boolean(record.windowId && root.windowId === record.windowId);
  }

  async function resolveRootRef(ref: string, signal?: AbortSignal): Promise<ResolvedTarget> {
    const record = windowRefs.get(ref);
    if (!record) throw new Error(`Root ref '${ref}' is not available in this Chat. Call find_roots first.`);
    const windows = await helper.listRoots({ pid: record.pid }, signal);
    const match = windows.find(window => matchesRoot(record, window));
    if (!match) throw new Error(`Root ref '${ref}' is stale. Call find_roots again and choose a current window.`);
    return toResolvedTarget(record, match);
  }

  async function resolveCurrentTarget(signal?: AbortSignal): Promise<ResolvedTarget> {
    const ref = operationState().currentTarget?.windowRef;
    if (!ref) throw new Error(CURRENT_TARGET_GONE_ERROR);
    return resolveRootRef(ref, signal);
  }

  function rootLine(app: HelperApp, window: HelperRoot): RootLine {
    const sheetCount = window.metadata.sheetCount;
    const pairing = window.metadata.pairing as { confidence?: unknown; score?: unknown } | undefined;
    return {
      app: app.appName,
      pid: app.pid,
      kind: window.kind,
      windowTitle: window.title || "(untitled)",
      windowId: window.windowId,
      windowRef: storeWindowRef(app, window).ref,
      nativeWindowRef: window.windowRef,
      framePoints: window.framePoints,
      isMinimized: window.isMinimized,
      isOnscreen: window.isOnscreen,
      isMain: window.isMain,
      isFocused: window.isFocused,
      isModal: window.isModal,
      ...(typeof sheetCount === "number" && Number.isFinite(sheetCount) ? { sheetCount: Math.max(0, Math.trunc(sheetCount)) } : {}),
      ...(pairing && (pairing.confidence === "exact" || pairing.confidence === "high" || pairing.confidence === "low")
        ? { pairing: { confidence: pairing.confidence, score: typeof pairing.score === "number" && Number.isFinite(pairing.score) ? pairing.score : Number.NEGATIVE_INFINITY } }
        : {}),
      zOrder: window.zOrder,
      score: scoreWindow(window),
    };
  }

  function formatRootLine(window: RootLine): string {
    const flags = [
      window.isFocused && "focused", window.isMain && "main", window.isModal && "modal", window.sheetCount && `sheets=${window.sheetCount}`,
      window.isOnscreen && "onscreen", window.isMinimized && "minimized",
    ].filter(Boolean).join(", ");
    const frame = `${Math.round(window.framePoints.x)},${Math.round(window.framePoints.y)} ${Math.round(window.framePoints.w)}x${Math.round(window.framePoints.h)}`;
    const id = window.windowId ? `windowId ${window.windowId}` : window.nativeWindowRef ? `nativeRootRef ${window.nativeWindowRef}` : "unstable root id";
    const pairing = window.pairing ? `, pairing ${window.pairing.confidence}/${Math.round(window.pairing.score)}` : "";
    return `- ${window.windowRef} ${window.kind} ${window.app} pid ${window.pid} — ${window.windowTitle || "(untitled)"} (z ${window.zOrder}, ${id}, frame ${frame}${pairing}${flags ? `, ${flags}` : ""})`;
  }

  async function findRoots(params: FindParams, signal?: AbortSignal): Promise<HostToolResult> {
    const query = {
      text: trimOrUndefined(params.text),
      app: trimOrUndefined(params.app),
      bundleId: trimOrUndefined(params.bundleId),
      pid: Number.isFinite(params.pid) ? Math.trunc(params.pid!) : undefined,
      kind: params.kind,
    };
    let roots: RootLine[];
    if (!query.app && !query.bundleId && query.pid === undefined) {
      roots = (await helper.listRoots({}, signal)).filter((window) => window.pid)
        .map((window) => rootLine({ appName: window.appName ?? "Unknown App", bundleId: window.bundleId, pid: window.pid! }, window));
    } else {
      const apps = (await helper.listApps(signal)).filter((app) =>
        (query.pid === undefined || app.pid === query.pid)
        && (!query.bundleId || normalizeText(app.bundleId) === normalizeText(query.bundleId))
        && (!query.app || normalizeText(app.appName) === normalizeText(query.app)));
      const perApp = await Promise.all(apps.map(async (app) => ({ app, windows: await helper.listRoots({ pid: app.pid }, signal) })));
      roots = perApp.flatMap(({ app, windows }) => windows.map((window) => rootLine(app, window)));
    }
    roots.sort((a, b) => b.score - a.score || a.app.localeCompare(b.app) || a.windowTitle.localeCompare(b.windowTitle));
    const ranked = roots.filter((root) => !query.kind || root.kind === query.kind)
      .map((root, order) => ({ root, order, match: query.text ? rankedTextMatch([root.app, root.windowTitle], query.text) : { score: 1 } }))
      .filter((entry) => entry.match)
      .sort((a, b) => b.match!.score - a.match!.score || Number(b.root.isFocused) - Number(a.root.isFocused) || a.root.zOrder - b.root.zOrder || a.order - b.order);
    const windows = ranked.slice(0, 12).map((entry) => entry.root);
    const total = ranked.length;
    const text = windows.length
      ? `Found ${total} matching root${total === 1 ? "" : "s"}; returned ${windows.length}${total > windows.length ? ". Refine the filters for additional roots" : ""}. Use @r refs with observe_ui({ root: "@rN" }).\n${windows.map(formatRootLine).join("\n")}`
      : query.text || query.app || query.bundleId || query.pid !== undefined || query.kind ? "No roots matched the supplied filters." : "No roots are currently visible.";
    return { content: [{ type: "text", text }] };
  }

  // Observation

  function validateStateId(stateId?: string): CurrentCapture {
    const state = operationState();
    if (!state.currentCapture) throw new Error("No observation state is available. Call observe_ui first.");
    if (stateId && state.currentCapture.stateId !== stateId) {
      throw new Error(`Stale state '${stateId}'. The active operation state is '${state.currentCapture.stateId}'. Observe the root again and retry.`);
    }
    const stateTarget = state.currentStateTarget;
    if (stateTarget && state.currentTarget && (stateTarget.pid !== state.currentTarget.pid || stateTarget.windowId !== state.currentTarget.windowId)) {
      throw new Error("The latest state belongs to a different window. Call observe_ui for the target window and retry.");
    }
    return state.currentCapture;
  }

  function currentOutlineOrThrow(stateId?: string): Outline {
    validateStateId(stateId);
    const outline = operationState().currentOutline;
    if (!outline) throw new Error("No observation outline is available. Call observe_ui first.");
    return outline;
  }

  function currentLookOrThrow(): LookResponse {
    const state = operationState();
    if (!state.currentLook || !state.currentCapture) throw new Error("No current look. Call observe_ui first, then act using refs or coordinates from that look.");
    return state.currentLook;
  }

  function outlineNodeByRef(ref: string): OutlineNode {
    const state = operationState();
    const node = state.currentOutline ? nodeByRef(state.currentOutline, ref) : undefined;
    if (!node) {
      const windowHint = state.currentTarget?.windowRef ? `({ root: "${state.currentTarget.windowRef}" })` : "";
      throw new Error(`Outline ref '${ref}' is stale or not available for the latest state. Call observe_ui${windowHint} again and choose a current @e ref.`);
    }
    return node;
  }

  function wireRefForNode(node: OutlineNode): string {
    if (node.pictureOnly || !node.wireRef) {
      throw new Error(`Outline ref '${node.ref}' is pictureOnly and has no semantic element. It can be clicked by coordinates, but semantic-only actions are not available.`);
    }
    return node.wireRef;
  }

  function outlineNodeCenter(node: OutlineNode): { x: number; y: number } {
    if (!node.rect) throw new Error(`Outline ref '${node.ref}' has no full-look coordinates after scoped expansion. Re-observe for coordinates.`);
    return { x: node.rect.x + node.rect.w / 2, y: node.rect.y + node.rect.h / 2 };
  }

  function ensurePointIsInLookImage(x: number, y: number, look: LookResponse, label = "Coordinates"): void {
    if (!look.image?.jpegBase64) throw new Error(`${label} require an image-bearing root. This look is outline-only; use an @e ref with a semantic action or observe an image-bearing root.`);
    if (!Number.isFinite(x) || !Number.isFinite(y)) throw new Error(`${label} must be finite numbers.`);
    if (x < 0 || y < 0 || x >= look.image.width || y >= look.image.height) {
      throw new Error(`${label} (${Math.round(x)},${Math.round(y)}) are outside the latest look image bounds (${look.image.width}x${look.image.height}). Call observe_ui again and retry.`);
    }
  }

  function formatOutlineNodeLabel(node: OutlineNode): string {
    const label = outlineNodeLabel(node) || "(unlabeled)";
    const identifier = node.identifier ? ` id=${JSON.stringify(node.identifier)}` : "";
    const capabilities = [
      node.canSetValue && "setValue", node.canPress && "press", node.canFocus && "focus", node.canScroll && "scroll",
      (node.canIncrement || node.canDecrement) && "adjust", node.pictureOnly && "pictureOnly",
    ].filter(Boolean);
    return `${node.ref} ${node.role}${node.subrole ? `/${node.subrole}` : ""}${identifier} ${JSON.stringify(label)}${capabilities.length ? ` [${capabilities.join(",")}]` : ""}`;
  }

  /** Why a picture goes with the outline: asked for, or the outline alone is too thin to act on. */
  function imageReason(outline: Outline, imageMode: ImageMode): string | undefined {
    if (imageMode === "never") return undefined;
    if (imageMode === "always") return "An image was requested explicitly for visual verification.";
    const labeled = outline.nodes.filter((node) => outlineNodeLabel(node)).length;
    if (outline.nodes.length < 3) return "Only a few outline nodes were found, so the look image is attached for context.";
    if (labeled * 3 < outline.nodes.length) return "Most outline nodes are unlabeled, so the look image is attached for context.";
    return undefined;
  }

  async function performLook(target: ResolvedTarget, request: { readText: "auto" | "always" | "never"; baseLookId?: string; scopeRef?: string; maxDimension: number; includeImage: boolean }, signal?: AbortSignal): Promise<LookResponse> {
    if ((!Number.isFinite(target.windowId) || target.windowId <= 0) && !target.nativeWindowRef) {
      throw new Error(`Observing '${target.windowTitle}' needs a stable root id. Call find_roots and select a root with a stable id.`);
    }
    return await helper.look({ target: nativeWindowRequest(target), ...request }, { timeoutMs: LOOK_TIMEOUT_MS, ...(signal ? { signal } : {}) });
  }

  function noteWindowForTarget(target: CurrentTarget, look?: LookResponse) {
    const pairing = look?.window.metadata?.pairing;
    const record = pairing && typeof pairing === "object" ? pairing as { confidence?: "exact" | "high" | "low"; score?: number } : undefined;
    return { windowRef: target.windowRef, title: target.windowTitle, pairing: record?.confidence, pairingScore: record?.score };
  }

  /** Observes the target and makes the result the operation's current state. */
  async function captureCurrentTarget(signal: AbortSignal | undefined, readText: "auto" | "always" | "never", maxDimension: number, targetOverride?: ResolvedTarget, includeImage = true): Promise<CaptureResult> {
    const state = operationState();
    const baseOutline = state.currentOutline;
    const baseTarget = state.currentTarget;
    const target = targetOverride ?? await resolveCurrentTarget(signal);
    const look = await performLook(target, { maxDimension, readText, includeImage }, signal);
    look.outline = stabilizeRefs(baseTarget?.windowRef === target.windowRef ? baseOutline : undefined, look.outline);
    const capture = { stateId: randomUUID(), width: look.image?.width ?? 0, height: look.image?.height ?? 0, scaleFactor: look.window.scaleFactor, timestamp: Date.now() };
    state.currentTarget = target;
    state.currentCapture = capture;
    state.currentStateTarget = { pid: target.pid, windowId: target.windowId, windowRef: target.windowRef };
    state.currentLook = look;
    state.currentOutline = look.outline;
    state.currentNote = noteFromLook(state.currentNote, look.outline, noteWindowForTarget(target, look));
    state.resourceKey = desktopResourceKey(target);
    state.epoch ??= scheduler.epoch(state.resourceKey);
    return { target, capture, look, outline: look.outline };
  }

  function rootDeltaLines(execution: Execution): string[] {
    return (execution.rootDelta ?? []).map((delta) => {
      const quotedTitle = delta.title ? ` ${JSON.stringify(delta.title)}` : "";
      const ref = delta.ref ? ` (${delta.ref.startsWith("@") ? delta.ref : `@${delta.ref}`})` : "";
      const sheetCount = typeof delta.metadata?.sheetCount === "number" && Number.isFinite(delta.metadata.sheetCount) ? Math.max(0, Math.trunc(delta.metadata.sheetCount)) : undefined;
      const flags = [delta.isModal && "modal", sheetCount && `sheets=${sheetCount}`].filter(Boolean).join(", ");
      const suffix = `${quotedTitle}${flags ? ` (${flags})` : ""}${ref}`;
      if (delta.change === "appeared") return `New root: ${delta.kind}${suffix}`;
      if (delta.change === "closed") return `Root closed: ${delta.kind}${suffix}`;
      return `Root focused: ${delta.kind}${suffix}`;
    });
  }

  /** What an action batch did, when it is anything but a plain success. */
  function outcomeLines(execution: Execution): string[] {
    const lines: string[] = [];
    if (execution.outcome && execution.outcome !== "worked") {
      const stopped = execution.stoppedAt !== undefined ? ` (stopped at action ${execution.stoppedAt + 1} of ${execution.actionCount ?? execution.stoppedAt + 1})` : "";
      lines.push(`Outcome: ${execution.outcome === "didnt" ? "did not work" : "uncertain"}${stopped}.`);
    }
    if (execution.stoppedAt !== undefined && execution.steps) {
      const prefix = execution.steps.slice(0, execution.stoppedAt);
      if (prefix.length) lines.push(`Earlier actions: ${prefix.map((step, i) => `${i + 1} ${step.outcome === "worked" ? "worked" : "outcome uncertain"}`).join(", ")}. Do not repeat them automatically.`);
    }
    const error = execution.error ?? execution.steps?.find((step) => step.error)?.error;
    if (error?.message) lines.push(error.message);
    if (execution.verification) lines.push(`Postcondition: ${execution.verification.status}.`);
    return lines;
  }

  function observationResult(summary: string, result: CaptureResult, imageMode: ImageMode, options: { execution?: Execution; base?: { stateId: string; outline: Outline } } = {}): HostToolResult {
    const state = operationState();
    const reason = imageReason(result.outline, imageMode);
    const transition = options.base ? changesBetween(options.base.outline, result.outline) : undefined;
    const useDiff = Boolean(transition && !transition.useFullView);
    const folded = foldToBudget(result.outline);
    const renderedNote = renderNote(state.currentNote);
    const stateId = result.capture.stateId;
    const extra = options.execution ? [...rootDeltaLines(options.execution), ...outcomeLines(options.execution)].join("\n") : "";
    // The model echoes this stateId into follow-up tools.
    const outlineText = useDiff
      ? `Changes (${transition!.changedNodeCount}, ${options.base!.stateId} → ${stateId}):\n${renderChanges(transition!.changes) || "(no element changes)"}\nUse stateId ${stateId} for subsequent actions and queries.`
      : `Outline (${folded.nodeCount} nodes, stateId ${stateId}${transition?.reason ? `, full view: ${transition.reason}` : ""}${folded.truncated ? ", folded output truncated" : ""}):\n${folded.text}`;
    const text = [summary + (extra ? `\n${extra}` : ""), renderedNote, outlineText, reason].filter(Boolean).join("\n\n");
    const content: HostToolResult["content"] = [{ type: "text", text }];
    if (reason && result.look.image?.jpegBase64) content.push({ type: "image", data: result.look.image.jpegBase64, mimeType: result.look.image.mimeType });
    return { content };
  }

  async function observe(params: ObserveParams, signal?: AbortSignal): Promise<HostToolResult> {
    const root = typeof params.root === "string" ? params.root.trim() : "";
    if (!/^@r\d+$/.test(root)) throw new Error("observe_ui.root must be an exact @r ref issued by find_roots. An unrelated foreground app is never adopted implicitly.");
    const state = operationState();
    const mode = params.mode ?? "fused";
    const imageMode: ImageMode = mode === "semantic" ? "never" : mode === "visual" ? "always" : "auto";
    state.currentImageMode = imageMode;
    const requested = await resolveRootRef(root, signal);
    const resourceKey = desktopResourceKey(requested);
    const { value: result } = await scheduler.read(resourceKey, async (epoch) => {
      state.resourceKey = resourceKey;
      state.epoch = epoch;
      return await captureCurrentTarget(signal, imageMode, imageMode === "always" ? EXPLICIT_IMAGE_MAX_DIMENSION : AUTO_IMAGE_MAX_DIMENSION, requested, imageMode !== "never");
    });
    return observationResult(`Observed ${mode} ${result.target.windowRef} ${result.target.appName} — ${result.target.windowTitle}. Returned the latest outline state.`, result, imageMode);
  }

  async function searchUi(params: SearchUiParams, signal?: AbortSignal): Promise<HostToolResult> {
    const state = operationState();
    let outline = currentOutlineOrThrow(params.stateId);
    const text = trimOrUndefined(params.text);
    const role = trimOrUndefined(params.role);
    const capability = trimOrUndefined(params.capability);
    if (!text && !role && !capability) throw new Error("search_ui requires text, role, or capability. Use observe_ui for a bounded overview.");
    const limit = 12;
    let ranked = searchOutlineRanked(outline, text, role, capability, limit);
    let escalated = false;
    const look = state.currentLook;
    // Nothing actionable matched in the outline: read the window's text once and search again.
    const nothingActionable = ranked.matches.length === 0 || ranked.matches.every(matchIsNonActionableStatic);
    if (nothingActionable && look && look.readText?.requested !== "never" && !look.readText?.executed && state.lastSearchOcrEscalatedLookId !== look.lookId) {
      state.lastSearchOcrEscalatedLookId = look.lookId;
      const target = await resolveCurrentTarget(signal);
      // Keep the picture: matches found only in recognized text are clicked by coordinates.
      outline = (await readAtObservation(() => captureCurrentTarget(signal, "always", AUTO_IMAGE_MAX_DIMENSION, target))).outline;
      ranked = searchOutlineRanked(outline, text, role, capability, limit);
      escalated = true;
    }
    const lines = ranked.matches.map((match) => `${match.ref} ${match.role || "Unknown"} ${JSON.stringify(match.label || "(unlabeled)")} [${match.matchReason}${match.matchReason === "fuzzy" ? ` ${match.score?.toFixed(2)}` : ""}]\n  path: ${match.path}`);
    const noteHeader = renderNote(state.currentNote);
    const more = ranked.totalMatches > ranked.matches.length ? ` Refine the query to inspect ${ranked.totalMatches - ranked.matches.length} additional matches.` : "";
    const escalation = escalated ? " Text recognition was run for this search after the outline had no matches." : "";
    return { content: [{ type: "text", text: `${noteHeader ? `${noteHeader}\n\n` : ""}Found ${ranked.totalMatches} outline match${ranked.totalMatches === 1 ? "" : "es"}; returned ${ranked.matches.length}.${more}${escalation}\n${lines.join("\n")}` }] };
  }

  function matchIsNonActionableStatic(match: OutlineSearchMatch): boolean {
    const node = match.node;
    return !node.canPress && !node.canFocus && !node.canSetValue && node.actions.length === 0 && !node.pictureOnly;
  }

  async function expandUi(params: ExpandUiParams, signal?: AbortSignal): Promise<HostToolResult> {
    const state = operationState();
    const outline = currentOutlineOrThrow(params.stateId);
    const ref = trimOrUndefined(params.ref);
    if (!ref) throw new Error("expand_ui.ref is required.");
    let target = nodeByRef(outline, ref);
    if (!target) throw new Error(`Outline ref '${ref}' is not available in the current outline.`);
    const depth = Math.max(1, Math.min(8, Math.trunc(toFiniteNumber(params.depth, 3))));
    const regionKey = noteRegionKeyForRef(outline, ref);
    const regionChanged = Boolean(regionKey && state.currentNote?.regions.some((region) => region.key === regionKey && region.status === "changed"));
    // A cut-off subtree, or one that changed since it was seen, is observed again on its own.
    if (target.truncated || regionChanged) {
      const window = await resolveCurrentTarget(signal);
      const scopeRef = wireRefForNode(target);
      const scoped = await readAtObservation(() => performLook(window, { readText: "auto", baseLookId: outline.lookId, scopeRef, maxDimension: 1, includeImage: false }, signal));
      target = graftScopedOutline(outline, target.ref, scoped.outline);
      outline.lookId = scoped.lookId;
      state.currentOutline = outline;
      state.currentLook = { ...scoped, image: state.currentLook?.image, outline };
      persistOperation(state);
    }
    const folded = foldToBudget(outline, { maxDepth: depth, maxNodes: 150 }, [target.ref]);
    return { content: [{ type: "text", text: `${formatOutlineNodeLabel(target)}\npath: ${outlineNodePath(target)}\n\n${folded.text}` }] };
  }

  function inspectUi(params: InspectUiParams): HostToolResult {
    const outline = currentOutlineOrThrow(params.stateId);
    const ref = trimOrUndefined(params.ref);
    if (!ref) throw new Error("inspect_ui.ref is required.");
    const target = nodeByRef(outline, ref);
    if (!target) throw new Error(`Outline ref '${ref}' is not available in the current outline.`);
    const list = (items: Array<string | false | undefined>) => items.filter(Boolean).join(",") || "none";
    const fields = [
      formatOutlineNodeLabel(target),
      `path: ${outlineNodePath(target)}`,
      `rect: ${JSON.stringify(target.rect)}`,
      `actions: ${target.actions.join(",") || "none"}`,
      `capabilities: ${list([target.canPress && "press", target.canFocus && "focus", target.canSetValue && "setValue", target.canScroll && "scroll", target.canIncrement && "increment", target.canDecrement && "decrement", target.isTextInput && "textInput"])}`,
      `annotations: ${list([target.offscreen && "offscreen", target.pictureOnly && "pictureOnly", target.truncated && "truncated", target.scrollExtent && `scrollable ${target.scrollExtent.seen}/${target.scrollExtent.total}`])}`,
    ];
    return { content: [{ type: "text", text: fields.join("\n") }] };
  }

  async function readText(params: ReadTextParams, signal?: AbortSignal): Promise<HostToolResult> {
    const ref = trimOrUndefined(params.ref);
    if (ref?.startsWith("@o")) {
      const page = outputs.readStoredOutput(ref, params.offset);
      if (!page) throw new Error(`Output ref '${ref}' is unavailable or was evicted. Rerun the focused query.`);
      const suffix = page.hasMore
        ? `\n\ncontinue: read_text({ ref: "${ref}", offset: ${page.offset + page.limit} })`
        : page.complete ? "" : "\n\ncontinuation storage limit reached; rerun a more focused query for the remainder";
      return { content: [{ type: "text", text: `${page.text || "(empty output page)"}${suffix}` }] };
    }
    validateStateId(params.stateId);
    if (!ref) throw new Error("read_text requires ref. Call observe_ui or inspect_ui and use a text-bearing outline ref.");
    const node = outlineNodeByRef(ref);
    const lookId = operationState().currentOutline!.lookId;
    const raw = await readAtObservation(() => helper.readText({
      lookId,
      elementRef: wireRefForNode(node),
      offset: Math.max(0, Math.trunc(toFiniteNumber(params.offset, 0))),
      limit: UI_TEXT_PAGE_CHARS,
    }, { timeoutMs: COMMAND_TIMEOUT_MS, ...(signal ? { signal } : {}) }));
    return { content: [{ type: "text", text: raw.text || "(empty text slice)" }] };
  }

  // Conditions

  function validateCondition(params: UiCondition): Condition {
    const text = trimOrUndefined(params.text);
    const role = trimOrUndefined(params.role);
    const value = trimOrUndefined(params.value);
    const ref = trimOrUndefined(params.ref);
    const scope = trimOrUndefined(params.scopeRef);
    if (ref && scope) throw new Error("A UI condition accepts ref or scopeRef, not both.");
    const scopeRef = ref ?? scope;
    if (!text && !role && !value) throw new Error("A UI condition requires text, role, or value.");
    if (role && !text && !value && !scopeRef) throw new Error("A role-only UI condition requires ref or scopeRef.");
    if (value && !ref) throw new Error("A value UI condition requires an exact ref.");
    return { text, role, value, scopeRef, scopeExact: Boolean(ref), gone: params.until === "absent", timeoutMs: Math.max(100, Math.min(60_000, Math.trunc(toFiniteNumber(params.timeoutMs, 10_000)))) };
  }

  const normalizedRole = (value: string) => value.toLowerCase().replace(/^ax/, "").replace(/[ _-]+/g, "");

  /** The helper matches roles exactly, so a role the model normalized is given back in the outline's own spelling. */
  function platformRole(outline: Outline, role: string | undefined): string | undefined {
    if (!role) return undefined;
    return outline.nodes.find((node) => normalizedRole(node.role) === normalizedRole(role))?.role ?? role;
  }

  function nodeWithinScope(node: OutlineNode, condition: Condition): boolean {
    if (!condition.scopeRef) return true;
    if (condition.scopeExact) return node.ref === condition.scopeRef;
    for (let current: OutlineNode | undefined = node; current; current = current.parent) if (current.ref === condition.scopeRef) return true;
    return false;
  }

  function outlineConditionPresent(outline: Outline, condition: Condition): boolean {
    return searchOutline(outline, condition.text, undefined, undefined, outline.nodes.length).some((match) =>
      (!condition.role || normalizedRole(match.node.role) === normalizedRole(condition.role))
      && nodeWithinScope(match.node, condition)
      && (!condition.value || normalizeText(match.node.value) === normalizeText(condition.value)));
  }

  function conditionScopeNode(outline: Outline, condition: Condition): OutlineNode | undefined {
    const scopeNode = condition.scopeRef ? nodeByRef(outline, condition.scopeRef) : undefined;
    if (condition.scopeRef && !scopeNode) throw new Error(`Condition scope ref '${condition.scopeRef}' is unavailable in this state.`);
    return scopeNode;
  }

  async function helperWaitFor(target: ResolvedTarget, outline: Outline, condition: Condition, signal?: AbortSignal) {
    const scopeNode = conditionScopeNode(outline, condition);
    return await helper.waitFor({
      ...nativeWindowRequest(target),
      lookId: outline.lookId,
      text: condition.text,
      role: platformRole(outline, condition.role),
      value: condition.value,
      scopeRef: scopeNode ? wireRefForNode(scopeNode) : undefined,
      scopeExact: condition.scopeExact,
      gone: condition.gone,
      timeoutMs: condition.timeoutMs,
    }, { timeoutMs: condition.timeoutMs + 2_000, ...(signal ? { signal } : {}) });
  }

  async function waitFor(params: WaitForParams, signal?: AbortSignal): Promise<HostToolResult> {
    const condition = validateCondition(params);
    const state = operationState();
    const base = { stateId: validateStateId(params.stateId).stateId, outline: state.currentOutline! };
    const target = await resolveCurrentTarget(signal);
    const raw = await helperWaitFor(target, base.outline, condition, signal);
    const refreshed = await readAtObservation(() => captureCurrentTarget(signal, "auto", AUTO_IMAGE_MAX_DIMENSION));
    const transition = changesBetween(base.outline, refreshed.outline);
    const message = raw.found ? (raw.gone ? "Condition disappeared." : "Condition appeared.")
      : raw.complete === false ? "Could not confirm the condition: part of the window could not be read, or it is larger than the scan limit. Check the observation below."
      : `Timed out after ${condition.timeoutMs}ms waiting for condition.`;
    const view = transition.useFullView ? foldToBudget(refreshed.outline).text : `${renderChanges(transition.changes) || "(no element changes)"}\nUse stateId ${refreshed.capture.stateId} for subsequent actions and queries.`;
    return { content: [{ type: "text", text: `${message}\n${view}` }] };
  }

  // Actions

  function modelRefForRootDelta(delta: RootDelta): string | undefined {
    if (!delta.ref) return undefined;
    if (delta.ref.startsWith("@r")) return delta.ref;
    for (const record of windowRefs.values()) if (record.pid === delta.pid && record.nativeWindowRef === delta.ref) return record.ref;
    const ref = `@r${nextRootRefIndex++}`;
    const current = operationState().currentTarget;
    const record: WindowRefRecord = {
      ref,
      appName: current?.pid === delta.pid ? current.appName : "Unknown App",
      bundleId: current?.pid === delta.pid ? current.bundleId : undefined,
      pid: delta.pid,
      nativeWindowRef: delta.ref,
    };
    windowRefs.set(ref, record);
    windowRefByIdentity.set(windowRecordIdentity(record), ref);
    return ref;
  }

  function executionFromAct(result: HelperActResult): Execution {
    return {
      outcome: result.outcome,
      performed: result.performed,
      error: result.error,
      stoppedAt: result.stoppedAt,
      rootDelta: result.rootDelta?.map((delta) => ({ ...delta, ref: modelRefForRootDelta(delta) })),
    };
  }

  function actRequest(target: ResolvedTarget, action: PreparedAction, policy: DeliveryPolicy): ActRequest {
    const delivery = policy === "foreground" ? "hid" as const : "pid" as const;
    return { lookId: currentLookOrThrow().lookId, pid: target.pid, target: action.target, policy, action: action.action, params: { ...action.params, delivery } } as ActRequest;
  }

  /**
   * Background first: the Accessibility API or events posted to the app, which
   * leave the person's own pointer and focus alone. Actions that need the key
   * window go to the foreground directly, and typing that visibly changed
   * nothing, or an action the helper says needs the foreground, is retried
   * there once.
   */
  async function helperAct(target: ResolvedTarget, action: PreparedAction, signal?: AbortSignal): Promise<Execution> {
    const textTimeout = "text" in action.params ? action.params.text.length * 25 + 4_000 : 0;
    const options = { timeoutMs: Math.max(COMMAND_TIMEOUT_MS, textTimeout), ...(signal ? { signal } : {}) };
    const foreground = async () => executionFromAct(await helper.act(actRequest(target, action, "foreground"), options));
    if (action.usesCurrentFocus || action.needsForeground) return await foreground();
    try {
      const result = await helper.act(actRequest(target, action, "background"), options);
      return canRetryInForeground(action, result.outcome) ? await foreground() : executionFromAct(result);
    } catch (error) {
      if ((error as { code?: string })?.code !== "foreground_required") throw error;
      return await foreground();
    }
  }

  function prepareActions(actions: UiAction[], look: LookResponse): PreparedAction[] {
    const state: ActionState = { currentFocus: false };
    return actions.map(action => {
      validateActionTarget(action);
      const prepared = prepareAction(action, state, {
        image: look.image,
        node: outlineNodeByRef,
        center: outlineNodeCenter,
        validatePoint: (x, y, label) => ensurePointIsInLookImage(x, y, look, label),
      });
      if (prepared.establishesFocus || (prepared.action === "click" && "x" in prepared.target)) state.currentFocus = true;
      return prepared;
    });
  }

  async function dispatchUiTransaction(actions: PreparedAction[], target: ResolvedTarget, signal?: AbortSignal): Promise<Execution> {
    const steps: Execution[] = [];
    for (const action of actions) {
      try {
        const step = await helperAct(target, action, signal);
        steps.push(step);
        if (step.outcome === "didnt" || step.error) break;
      } catch (error) {
        const code = (error as { code?: string })?.code;
        if (!steps.length && code !== "interrupted_unknown") throw error;
        const message = error instanceof Error ? error.message : String(error);
        if (signal?.aborted || code === "human_takeover") {
          throw Object.assign(new Error(`${steps.length} earlier action(s) returned before input stopped. ${message}`), { code });
        }
        steps.push({ outcome: "unknown", error: { code: "interrupted_unknown", message } });
        break;
      }
    }
    const outcomes = steps.map((step) => step.outcome);
    const stoppedAt = steps.findIndex((step) => step.outcome === "didnt" || step.error);
    return {
      outcome: outcomes.includes("unknown") ? "unknown" : outcomes.includes("didnt") ? "didnt" : "worked",
      steps,
      actionCount: actions.length,
      rootDelta: steps.flatMap((step) => step.rootDelta ?? []),
      ...(stoppedAt >= 0 ? { stoppedAt } : {}),
    };
  }

  /** Accessibility actions settle faster than input events. */
  function settleMs(execution: Execution): number {
    return execution.steps?.every((step) => step.performed?.delivery === "ax") ? AX_ACTION_SETTLE_MS : ACTION_SETTLE_MS;
  }

  function clearDesktopOperationState(state: OperationState): void {
    state.currentTarget = undefined;
    state.currentCapture = undefined;
    state.currentStateTarget = undefined;
    state.currentLook = undefined;
    state.currentOutline = undefined;
    state.currentNote = undefined;
  }

  /** The action was delivered but no successor could be observed: say whether its window closed, and end the state. */
  async function terminalActionResult(target: ResolvedTarget, execution: Execution, error: unknown, condition?: Condition): Promise<HostToolResult> {
    let exactRootAvailable: boolean | undefined;
    try {
      for (let attempt = 0; attempt < 3; attempt += 1) {
        const roots = await helper.listRoots({ pid: target.pid });
        exactRootAvailable = roots.some((root) => matchesRoot(target, root));
        if (exactRootAvailable) break;
        if (attempt < 2) await sleep(75);
      }
    } catch {
      // A failed identity probe cannot prove that the root closed.
    }
    const targetClosed = exactRootAvailable === false;
    const interrupted = isInterrupted(execution);
    if (targetClosed && condition && execution.stoppedAt === undefined) {
      // Its window closing satisfies an absence and fails a presence or value check.
      const status = condition.gone ? "verified" : "failed";
      execution.verification = { status, timeoutMs: condition.timeoutMs };
      execution.outcome = outcomeAfterCheck(execution.outcome ?? "unknown", status);
    }
    clearDesktopOperationState(operationState());
    const delivery = interrupted ? "The action may have been delivered" : "The action was delivered";
    const message = error instanceof Error ? error.message : String(error);
    const result = targetClosed
      ? `${delivery}, and its source root ${target.appName} — ${target.windowTitle} closed before a successor observation could be captured.`
      : `${delivery}, but its source root ${target.appName} — ${target.windowTitle} could not be observed afterward: ${message}`;
    const detail = outcomeLines(execution).join("\n");
    return { content: [{ type: "text", text: `${result}\n${detail}\nNo successor state was created. Call find_roots, then observe_ui to continue.` }] };
  }

  const isInterrupted = (execution: Execution) => execution.error?.code === "interrupted_unknown" || Boolean(execution.steps?.some((step) => step.error?.code === "interrupted_unknown"));

  function validateActionTarget(action: UiAction): void {
    const hasRef = Boolean(trimOrUndefined(action.ref));
    const hasX = Number.isFinite(action.x);
    const hasY = Number.isFinite(action.y);
    if (hasX !== hasY) throw new Error(`${action.action} coordinates require both x and y.`);
    if ((action.action === "click" || action.action === "moveMouse") && hasRef === (hasX && hasY)) throw new Error(`${action.action} requires exactly one target: ref or x/y coordinates.`);
    if (action.action === "press" && !hasRef) throw new Error("press requires an actionable ref.");
    if (action.action === "scroll" && toFiniteNumber(action.scrollX, 0) === 0 && toFiniteNumber(action.scrollY, 0) === 0) throw new Error("scroll requires a non-zero scrollX or scrollY delta.");
    if (action.clickCount !== undefined && (!Number.isInteger(action.clickCount) || action.clickCount < 1 || action.clickCount > 3)) throw new Error("clickCount must be an integer from 1 to 3.");
  }

  async function act(params: ActParams, signal?: AbortSignal): Promise<HostToolResult> {
    const actions = Array.isArray(params.actions) ? params.actions : [];
    if (actions.length === 0) throw new Error("act_ui.actions must contain at least one action.");
    if (actions.length > 20) throw new Error("act_ui supports at most 20 actions per transaction.");
    const state = operationState();
    state.currentImageMode = "auto";
    validateStateId(params.stateId);
    const look = currentLookOrThrow();
    const base = { stateId: state.currentCapture!.stateId, outline: state.currentOutline! };
    const condition = params.expect ? validateCondition(params.expect) : undefined;
    if (condition) conditionScopeNode(look.outline, condition);
    const prepared = prepareActions(actions, look);
    const target = await resolveCurrentTarget(signal);
    const noteBefore = state.currentNote;
    return await withWindowWriteLock(target, async () => {
      const execution = await dispatchUiTransaction(prepared, target, signal);
      const executedActions = actions.slice(0, execution.steps!.length);
      try {
        if (condition && execution.stoppedAt === undefined) {
          const desiredWasPreexisting = outlineConditionPresent(look.outline, condition) !== condition.gone;
          const verification = await helperWaitFor(target, look.outline, condition, signal);
          const status = verification.found ? (desiredWasPreexisting ? "preexisting" : "verified") : verification.complete === false ? "unverified" : "failed";
          execution.verification = { status, timeoutMs: condition.timeoutMs };
          execution.outcome = outcomeAfterCheck(execution.outcome ?? "unknown", status);
          if (!verification.found) {
            execution.error = {
              code: status === "unverified" ? "postcondition_unverified" : "postcondition_failed",
              message: status === "unverified"
                ? "The action was delivered, but part of the window could not be read (or it is larger than the scan limit), so its postcondition could not be established. Observe again before deciding what to do next."
                : `The action was delivered but its postcondition was not satisfied within ${condition.timeoutMs}ms.`,
            };
          }
        } else {
          await sleep(settleMs(execution), signal);
        }
        const capture = await captureCurrentTarget(signal, "auto", AUTO_IMAGE_MAX_DIMENSION, target);
        if (execution.stoppedAt === undefined) {
          const readableValue = (outline: Outline, ref: string) => {
            const node = nodeByRef(outline, ref);
            return !node || node.valueReadable === false || /password|secure/i.test(`${node.role} ${node.subrole}`) ? undefined : node.value;
          };
          const observed = outcomeAfterObservedValues(execution.outcome ?? "unknown", executedActions, (ref) => readableValue(capture.outline, ref), (ref) => readableValue(look.outline, ref));
          // Values can contradict a claimed success, but a matching text write never certifies a different postcondition that failed or went unverified.
          const postconditionUnmet = execution.verification?.status === "failed" || execution.verification?.status === "unverified";
          if (!(postconditionUnmet && observed === "worked")) execution.outcome = observed;
        }
        for (const action of executedActions) {
          state.currentNote = noteAfterAct(state.currentNote ?? noteBefore, action.ref, capture.outline, { window: noteWindowForTarget(capture.target, capture.look), rootDelta: execution.rootDelta });
        }
        const summary = `Attempted ${executedActions.length} checked UI action${executedActions.length === 1 ? "" : "s"} in ${target.appName} — ${target.windowTitle}. Returned state ${capture.capture.stateId}.`;
        return observationResult(summary, capture, state.currentImageMode ?? "auto", { execution, base });
      } catch (error) {
        if (signal?.aborted) {
          clearDesktopOperationState(state);
          throw error;
        }
        return await terminalActionResult(target, execution, error, condition);
      }
    });
  }

  // Calls

  const performers: Record<string, (params: any, signal?: AbortSignal) => Promise<HostToolResult> | HostToolResult> = {
    find_roots: findRoots,
    observe_ui: observe,
    search_ui: searchUi,
    expand_ui: expandUi,
    inspect_ui: inspectUi,
    act_ui: act,
    read_text: readText,
    wait_for: waitFor,
  };

  /** Runs one tool call on the observation its stateId names, and keeps the observation it produces. */
  async function execute(tool: string, params: any, signal?: AbortSignal): Promise<HostToolResult> {
    if (closed) throw new Error("This Chat's computer session has ended. Observe again in a new turn.");
    const perform = performers[tool];
    if (!perform) throw new Error(`There is no computer tool named ${tool}.`);
    const combined = signal ? AbortSignal.any([signal, lifetime.signal]) : lifetime.signal;
    const operation = (async () => {
      try {
        const outputRef = trimOrUndefined(params?.ref)?.startsWith("@o") === true;
        const stateId = outputRef ? undefined : trimOrUndefined(params?.stateId);
        const record = stateId ? savedStates.get(stateId) : undefined;
        if (stateId && !record) throw new Error(`State '${stateId}' is unavailable or was evicted. Observe the root again.`);
        const state = savedStates.hydrate(record);
        return await savedStates.operations.run(state, async () => {
          // Readiness checks are ordered across Chats: they may restart the one shared helper.
          await scheduler.read("session-lifecycle", () => ensureReady(combined));
          combined.throwIfAborted();
          const result = await perform(params, combined);
          persistOperation(state);
          return outputs.applyOutputEnvelope(tool, result);
        });
      } catch (error) {
        // The helper notices when the person moves the mouse or types during an action.
        if ((error as { code?: string })?.code === "human_takeover") options.onHumanTakeover?.();
        throw outputs.boundToolError(tool, error);
      }
    })();
    operations.add(operation);
    try { return await operation; } finally { operations.delete(operation); }
  }

  return { execute, close };
}
