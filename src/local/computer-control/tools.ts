/** Computer Control's tools as the model sees them: names, descriptions and JSON Schemas. */
import type { HostTool } from "../engine/host-tools.js";
import type { ComputerSession } from "./session.js";

const string = (description?: string, maxLength?: number) => ({ type: "string", ...(description ? { description } : {}), ...(maxLength ? { maxLength } : {}) });
const number = (description?: string, bounds: { minimum?: number; maximum?: number } = {}) => ({ type: "number", ...(description ? { description } : {}), ...bounds });
const oneOf = (values: string[], description?: string) => ({ type: "string", enum: values, ...(description ? { description } : {}) });
function object(properties: Record<string, unknown>, required: string[] = []) {
  return { type: "object", properties, ...(required.length ? { required } : {}) };
}

const stateId = string("Required state id owning every @e ref used by this operation");
const point = { x: number(), y: number() };
const mouseButton = oneOf(["left", "right", "middle"]);
const clickCount = number(undefined, { minimum: 1, maximum: 3 });
const uiAction = {
  anyOf: [
    object({ action: { const: "press" }, ref: string("Actionable outline ref") }, ["action", "ref"]),
    object({ action: { const: "click" }, ref: string(), button: mouseButton, clickCount }, ["action", "ref"]),
    object({ action: { const: "click" }, ...point, button: mouseButton, clickCount }, ["action", "x", "y"]),
    object({ action: { const: "setText" }, ref: string("Editable outline ref"), text: string() }, ["action", "ref", "text"]),
    object({ action: { const: "typeText" }, ref: string("Omit after a click to type into the focus established by that click"), text: string() }, ["action", "text"]),
    object({ action: { const: "keypress" }, ref: string("Omit to send keys to the focused control"), keys: { type: "array", items: { type: "string" }, minItems: 1 } }, ["action", "keys"]),
    object({ action: { const: "scroll" }, ref: string(), scrollX: number(), scrollY: number() }, ["action"]),
    object({ action: { const: "drag" }, path: { type: "array", items: object(point, ["x", "y"]), minItems: 2 } }, ["action", "path"]),
    object({ action: { const: "moveMouse" }, ...point }, ["action", "x", "y"]),
  ],
};
const condition = {
  ref: string("Specific @e ref to test", 128),
  scopeRef: string("Restrict matching to this @e subtree", 128),
  text: string("Text that must match", 512),
  role: string("Exact normalized role", 128),
  value: string("Exact normalized value; normally pair with ref"),
  until: oneOf(["present", "absent"], "Desired condition, default present"),
  timeoutMs: number("Maximum wait, default 10000ms", { minimum: 100, maximum: 60_000 }),
};

/** The tools for one Chat's session, in the order the model is shown them. */
export function sessionTools(session: ComputerSession, sharedScreen = false): HostTool[] {
  const tool = (name: string, description: string, parameters: Record<string, unknown>): HostTool => ({
    name, description, parameters,
    execute: (params, context) => session.execute(name, params ?? {}, context.signal),
  });
  return [
    tool("find_roots", "Find a bounded, ranked set of controllable UI roots (windows, menus, sheets) with @r refs, geometry and focus state. Call it first: observe_ui needs an @r ref from here.", object({
      text: string("Ranked app or title text", 256),
      app: string("Exact normalized app name", 256),
      bundleId: string("Exact bundle id"),
      pid: number("Exact process id"),
      kind: oneOf(["window", "menu", "sheet", "popover", "dialog", ...(sharedScreen ? ["shared_screen"] : [])], sharedScreen ? "For Wayland screenshots and input, find the granted monitor with shared_screen and no app or PID filter." : "Exact root kind"),
    })),
    tool("observe_ui", "Observe one exact root returned by find_roots and return its bounded UI outline with a stateId. mode=semantic skips text recognition and images, visual forces them, fused (the default) decides. Follow with search_ui, expand_ui, inspect_ui or act_ui; pictureOnly refs can only be clicked by coordinates.", object({
      root: string("Exact @r ref issued by find_roots"),
      mode: oneOf(["semantic", "visual", "fused"], "Observation mode, default fused"),
    }, ["root"])),
    tool("search_ui", "Return a bounded, ranked search of the observed outline, for targets the compact observe_ui output does not show. At least one of text, role or capability is required; refine a broad search rather than paging through matches.", object({
      text: string("Human-readable text or label", 256),
      role: string("Exact normalized role, e.g. button", 128),
      capability: string("Exact capability, e.g. press", 128),
      stateId,
    }, ["stateId"])),
    tool("expand_ui", "Unfold bounded local outline context for one @e ref, instead of dumping unrelated parts of the window.", object({
      ref: string(),
      depth: number("Subtree depth, default 3", { minimum: 1, maximum: 8 }),
      stateId,
    }, ["ref", "stateId"])),
    tool("inspect_ui", "Inspect one exact outline ref: its fields, geometry, capabilities and annotations.", object({ ref: string(), stateId }, ["ref", "stateId"])),
    tool("act_ui", "Perform one or more precisely targeted, checked actions and return the successor state. Pass dependent click and type steps together, and use expect for an observable completion. After clicking an editable region, omit ref from typeText or keypress so input follows the focus the click established.", object({
      stateId,
      expect: object(condition),
      actions: { type: "array", items: uiAction, minItems: 1, maxItems: 20 },
    }, ["stateId", "actions"])),
    tool("read_text", "Read a fixed-size page of text from an @e UI ref (with its stateId) or an @o ref for the rest of a truncated result (no stateId needed).", object({
      ref: string(),
      offset: number(undefined, { minimum: 0 }),
      stateId,
    }, ["ref"])),
    tool("wait_for", "Wait for one scoped UI condition and return the successor state. Use it after an asynchronous change instead of observing repeatedly.", object({ ...condition, stateId }, ["stateId"])),
  ];
}
