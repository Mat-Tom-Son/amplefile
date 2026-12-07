/** Turning the model's UI actions into checked helper requests, and settling their outcomes. */
import type { OutlineNode } from "./outline.js";
import { toFiniteNumber, type ActOutcome, type ActTarget, type MouseButtonName, type UiAction } from "./types.js";

export type PreparedAction = { target: ActTarget; establishesFocus: boolean; usesCurrentFocus: boolean; needsForeground: boolean } & (
  | { action: "press" | "click"; params: { button: MouseButtonName; clickCount: number } }
  | { action: "setText" | "typeText"; params: { text: string } }
  | { action: "keypress"; params: { keys: string[] } }
  | { action: "scroll"; params: { scrollX: number; scrollY: number } }
  | { action: "drag"; params: { path: Array<{ x: number; y: number }> } }
  | { action: "moveMouse"; params: Record<string, never> }
);

export interface ActionState {
  /** True once an earlier action in the batch put the keyboard focus where the next keystrokes belong. */
  currentFocus: boolean;
}

export interface ActionEnvironment {
  image?: { width: number; height: number };
  node(ref: string): OutlineNode;
  center(node: OutlineNode): { x: number; y: number };
  validatePoint(x: number, y: number, label?: string): void;
}

function mouseButton(value: unknown): MouseButtonName {
  return value === "right" || value === "middle" ? value : "left";
}

function clickCount(value: unknown): number {
  return Math.max(1, Math.min(3, Math.round(toFiniteNumber(value, 1))));
}

function scrollDelta(value: unknown): number {
  return Math.max(-10_000, Math.min(10_000, Math.round(toFiniteNumber(value, 0))));
}

function keys(value: unknown): string[] {
  if (!Array.isArray(value) || value.length === 0) throw new Error("keypress.keys must contain at least one key.");
  return value.map((key) => String(key));
}

function path(value: UiAction["path"], env: ActionEnvironment): Array<{ x: number; y: number }> {
  if (!Array.isArray(value) || value.length < 2) throw new Error("drag.path must contain at least two points.");
  return value.map((point, index) => {
    const x = Array.isArray(point) ? toFiniteNumber(point[0], NaN) : toFiniteNumber(point?.x, NaN);
    const y = Array.isArray(point) ? toFiniteNumber(point[1], NaN) : toFiniteNumber(point?.y, NaN);
    env.validatePoint(x, y, `Drag point ${index + 1}`);
    return { x, y };
  });
}

function nativeTarget(action: UiAction, env: ActionEnvironment): ActTarget {
  const operation = action.action;
  if (action.ref?.trim()) {
    const node = env.node(action.ref.trim());
    const semanticClick = operation === "click" || operation === "press";
    // Clicking a text field by its middle places the caret the way a person would.
    if (semanticClick && node.isTextInput) {
      const point = env.center(node);
      env.validatePoint(point.x, point.y);
      return point;
    }
    const onlyIncidentalActions = node.actions.every((candidate) => candidate === "AXShowMenu" || candidate === "AXScrollToVisible");
    if (node.wireRef && !node.pictureOnly && (!semanticClick || node.canPress || node.canFocus || node.canSetValue || !onlyIncidentalActions)) {
      return { ref: node.wireRef };
    }
    const point = env.center(node);
    env.validatePoint(point.x, point.y);
    return point;
  }
  const x = toFiniteNumber(action.x, NaN);
  const y = toFiniteNumber(action.y, NaN);
  if (Number.isFinite(x) && Number.isFinite(y)) {
    env.validatePoint(x, y);
    return { x, y };
  }
  if (operation === "drag" && action.path?.length) return path(action.path, env)[0]!;
  throw new Error(`${operation} requires either ref or both x and y.`);
}

function focusedTarget(env: ActionEnvironment): ActTarget {
  if (!env.image) throw new Error("Focused keyboard input requires an image-bearing state.");
  return { focus: { x: Math.floor(env.image.width / 2), y: Math.floor(env.image.height / 2) } };
}

function containsEditable(node: OutlineNode): boolean {
  if (node.canSetValue || node.role.toLowerCase().includes("text")) return true;
  return node.children.some(containsEditable);
}

export function prepareAction(action: UiAction, state: ActionState, env: ActionEnvironment): PreparedAction {
  const operation = action.action;
  const usesCurrentFocus = state.currentFocus && !action.ref && (operation === "typeText" || operation === "keypress");
  const target = usesCurrentFocus ? focusedTarget(env) : nativeTarget(action, env);
  const clicks = operation === "click" || operation === "press";
  const establishesFocus = Boolean(action.ref) && clicks && (env.node(action.ref!).canFocus || containsEditable(env.node(action.ref!)));
  const common = { target, establishesFocus: false, usesCurrentFocus: false, needsForeground: false };
  switch (operation) {
    case "press":
    case "click": return { ...common, action: operation, params: { button: mouseButton(action.button), clickCount: clickCount(action.clickCount) }, establishesFocus, needsForeground: "x" in target };
    case "setText": return { ...common, action: operation, params: { text: action.text ?? "" } };
    case "typeText": return { ...common, action: operation, params: { text: action.text ?? "" }, usesCurrentFocus };
    // App command handling belongs to the active key window. A pid-targeted event can be
    // accepted without reaching it, and a shortcut has no safe retry when its outcome is unknown.
    case "keypress": return { ...common, action: operation, params: { keys: keys(action.keys) }, usesCurrentFocus, needsForeground: true };
    case "scroll": return { ...common, action: operation, params: { scrollX: scrollDelta(action.scrollX), scrollY: scrollDelta(action.scrollY) } };
    case "drag": return { ...common, action: operation, params: { path: path(action.path, env) } };
    case "moveMouse": return { ...common, action: operation, params: {} };
  }
}

/** Typing that visibly changed nothing in the background may be tried once in the foreground. */
export function canRetryInForeground(action: PreparedAction, outcome: ActOutcome): boolean {
  return outcome === "didnt" && (action.action === "typeText" || action.action === "keypress");
}

export function outcomeAfterCheck(current: ActOutcome, check: "verified" | "preexisting" | "failed" | "unverified"): ActOutcome {
  if (check === "unverified") return "unknown";
  if (check === "verified") return "worked";
  if (check === "failed") return "didnt";
  return current;
}

/**
 * Successor values settle text writes. Each field is judged by its last write.
 * Every field holding exactly its text means the writes worked. A field that
 * still holds a value it had before that write (its observed value, or an
 * earlier write in the same batch) lost or reverted the write, which
 * contradicts any claimed success. A field the app reformatted (for example a
 * date or phone number), or one with no readable value, proves nothing either
 * way, so the helper's own reading at write time stands.
 */
export function outcomeAfterObservedValues(
  current: ActOutcome,
  actions: UiAction[],
  valueForRef: (ref: string) => string | undefined,
  observedValueForRef: (ref: string) => string | undefined,
): ActOutcome {
  if (actions.length === 0 || actions.some((action) => action.action !== "setText" || !action.ref)) return current;
  const writes = new Map<string, string[]>();
  for (const action of actions) writes.set(action.ref!, [...(writes.get(action.ref!) ?? []), action.text ?? ""]);
  let allMatch = true;
  for (const [ref, texts] of writes) {
    const expected = texts[texts.length - 1];
    const actual = valueForRef(ref);
    if (actual === expected) continue;
    allMatch = false;
    if (actual === undefined) continue;
    const observed = observedValueForRef(ref);
    const earlier = [...(observed === undefined ? [] : [observed]), ...texts.slice(0, -1)];
    if (earlier.includes(actual)) return "didnt";
  }
  return allMatch ? "worked" : current;
}
