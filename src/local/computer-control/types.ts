/** What the tools take from the model, and what the helper app answers. */

export type MouseButtonName = "left" | "right" | "middle";
export type ActOutcome = "worked" | "didnt" | "unknown";

export interface FindParams {
  text?: string;
  app?: string;
  bundleId?: string;
  pid?: number;
  /** The helper's best-effort presentation hint; only window versus transient is certain. */
  kind?: RootKind;
}

export interface ObserveParams {
  root: string;
  mode?: "semantic" | "visual" | "fused";
}

export interface SearchUiParams {
  stateId?: string;
  text?: string;
  role?: string;
  capability?: string;
}

export interface ExpandUiParams {
  stateId?: string;
  ref: string;
  depth?: number;
}

export interface InspectUiParams {
  stateId?: string;
  ref: string;
}

export interface UiCondition {
  ref?: string;
  scopeRef?: string;
  text?: string;
  role?: string;
  value?: string;
  until?: "present" | "absent";
  timeoutMs?: number;
}

export interface UiAction {
  action: "press" | "click" | "setText" | "typeText" | "keypress" | "scroll" | "drag" | "moveMouse";
  ref?: string;
  x?: number;
  y?: number;
  text?: string;
  keys?: string[];
  scrollX?: number;
  scrollY?: number;
  path?: Array<{ x: number; y: number } | [number, number]>;
  button?: MouseButtonName;
  clickCount?: number;
}

export interface ActParams {
  stateId?: string;
  actions: UiAction[];
  expect?: UiCondition;
}

export interface ReadTextParams {
  stateId?: string;
  ref: string;
  offset?: number;
}

export interface WaitForParams extends UiCondition {
  stateId?: string;
}

export type RootKind = "window" | "menu" | "sheet" | "popover" | "dialog";

export interface FramePoints { x: number; y: number; w: number; h: number }

export interface HelperApp {
  appName: string;
  bundleId?: string;
  pid: number;
}

/** A window or transient surface (menu, sheet, popover) the helper can observe. */
export interface HelperRoot {
  kind: RootKind;
  rootRef?: string;
  windowRef?: string;
  windowId?: number;
  pid?: number;
  appName?: string;
  bundleId?: string;
  title: string;
  role?: string;
  subrole?: string;
  zOrder: number;
  framePoints: FramePoints;
  scaleFactor: number;
  isOnscreen: boolean;
  isFocused: boolean;
  isMinimized: boolean;
  isMain: boolean;
  isModal: boolean;
  metadata: Record<string, unknown>;
}

export interface HelperActPerformed {
  /** `ax` is the Accessibility API; `pid` posts events to the app; `hid` is the system's input stream. */
  delivery?: "ax" | "pid" | "hid";
}

export interface RootDelta {
  change: "appeared" | "closed" | "focused";
  kind: string;
  ref?: string;
  title?: string;
  pid: number;
  isModal?: boolean;
  metadata?: Record<string, unknown>;
}

export interface HelperActResult {
  outcome: ActOutcome;
  performed?: HelperActPerformed;
  error?: { code?: string; message?: string };
  rootDelta?: RootDelta[];
  stoppedAt?: number;
}

export type ActTarget = { ref: string } | { x: number; y: number } | { focus: { x: number; y: number } };

/** `background` tries the Accessibility API or app-targeted events first; `foreground` uses the system's input stream. */
export type DeliveryPolicy = "background" | "foreground";

export type ActRequest = {
  lookId: string;
  pid: number;
  target: ActTarget;
  policy: DeliveryPolicy;
} & (
  | { action: "press" | "click"; params: { button?: MouseButtonName; clickCount?: number; delivery: "pid" | "hid" } }
  | { action: "setText" | "typeText"; params: { text: string; delivery: "pid" | "hid" } }
  | { action: "keypress"; params: { keys: string[]; delivery: "pid" | "hid" } }
  | { action: "scroll"; params: { scrollX: number; scrollY: number; delivery: "pid" | "hid" } }
  | { action: "drag"; params: { path: Array<{ x: number; y: number }>; delivery: "pid" | "hid" } }
  | { action: "moveMouse"; params: { delivery: "pid" | "hid" } }
);

export interface WindowRequest {
  pid: number;
  windowId: number;
  windowRef?: string;
}

export interface WaitForRequest extends WindowRequest {
  lookId: string;
  text?: string;
  role?: string;
  value?: string;
  scopeRef?: string;
  scopeExact: boolean;
  gone: boolean;
  timeoutMs: number;
}

export interface WaitForResponse {
  found: boolean;
  /** False when part of the root could not be read, so an absence is unconfirmed. */
  complete?: boolean;
  gone?: boolean;
  timedOut?: boolean;
  nodeCount?: number;
}

export interface ReadTextResponse {
  text: string;
  offset: number;
  limit: number;
  totalChars: number;
  hasMore: boolean;
}

export interface PermissionStatus {
  accessibility: boolean;
  /** Whether the running helper can capture, not only whether macOS says it may. */
  screenRecording: boolean;
}

export function toFiniteNumber(value: unknown, fallback: number): number {
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (typeof value === "string") {
    const parsed = Number(value);
    if (Number.isFinite(parsed)) return parsed;
  }
  return fallback;
}

export function toOptionalString(value: unknown): string | undefined {
  return typeof value === "string" && value.length > 0 ? value : undefined;
}
