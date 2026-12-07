import { enablePagePrompts } from "./browser-dialogs.js";
import type { Debugger } from "electron";
import { backendNodeIdForRef, formatAccessibilitySnapshot, type AccessibilityNode } from "../../src/shared/browser-snapshot.js";

interface FrameTree {
  frame: { id: string; url: string; loaderId?: string; parentId?: string; mimeType?: string };
  childFrames?: FrameTree[];
}

export type BrowserFrame = FrameTree["frame"] & { session?: string };

export function splitBrowserRef(ref: string) {
  const [element, frame, extra] = ref.split("@");
  const id = backendNodeIdForRef(element ?? "");
  if (id === null || extra !== undefined || frame === "") throw new Error(`Invalid browser ref "${ref}". Read the page for current refs.`);
  return { id, frame };
}

/** Flattened debugger sessions belong to this tab. Never enumerate the browser's global target list. */
export class BrowserFrames {
  private readonly sessions = new Map<string, string>();
  private readonly parents = new Map<string, string | undefined>();

  constructor(readonly cdp: Debugger) {}

  async listen(session?: string) {
    await this.cdp.sendCommand("Target.setAutoAttach", {
      autoAttach: true, waitForDebuggerOnStart: true, flatten: true,
      filter: [{ type: "iframe" }, { exclude: true }],
    }, session);
  }

  attached(id: string, session: string, parent?: string) {
    this.sessions.set(id, session);
    // Electron names the top page's own session ""; commands for it take none.
    this.parents.set(session, parent || undefined);
    void Promise.all([this.listen(session), this.cdp.sendCommand("Page.enable", {}, session), enablePagePrompts(this.cdp, session)])
      .catch(() => undefined).finally(() => this.cdp.sendCommand("Runtime.runIfWaitingForDebugger", {}, session).catch(() => undefined));
  }

  detached(session: string) {
    for (const [id, value] of this.sessions) if (value === session) this.sessions.delete(id);
    this.parents.delete(session);
  }

  async list(): Promise<BrowserFrame[]> {
    const frames = new Map<string, BrowserFrame>();
    const visit = (tree: FrameTree, session?: string) => {
      frames.set(tree.frame.id, { ...tree.frame, session });
      for (const child of tree.childFrames ?? []) visit(child, session);
    };
    visit((await this.cdp.sendCommand("Page.getFrameTree")).frameTree);
    for (const session of this.sessions.values()) {
      const result = await this.cdp.sendCommand("Page.getFrameTree", {}, session).catch(() => null);
      if (result) visit(result.frameTree, session);
    }
    return [...frames.values()];
  }

  async frame(id?: string) {
    const frames = await this.list();
    const frame = id ? frames.find(frame => frame.id === id) : frames[0];
    if (!frame) throw new Error("That frame is gone. Read the tab again for current frames.");
    return frame;
  }

  async evaluate(frame: BrowserFrame, expression: string) {
    const { executionContextId } = await this.cdp.sendCommand("Page.createIsolatedWorld", { frameId: frame.id, worldName: "AmpleFile observations" }, frame.session);
    const response = await this.cdp.sendCommand("Runtime.evaluate", { expression, contextId: executionContextId, returnByValue: true }, frame.session);
    if (response.exceptionDetails) throw new Error(response.exceptionDetails.exception?.description ?? "Could not read the frame.");
    return response.result.value;
  }

  async structure(frame: BrowserFrame, root: boolean) {
    const tree = await this.cdp.sendCommand("Accessibility.getFullAXTree", { frameId: frame.id }, frame.session);
    return formatAccessibilitySnapshot(tree.nodes as AccessibilityNode[], root ? undefined : frame.id);
  }

  async node(ref: string) {
    const { id, frame } = splitBrowserRef(ref);
    const session = frame ? (await this.frame(frame)).session : undefined;
    const send = (method: string, args: Record<string, unknown>) => this.cdp.sendCommand(method, args, session);
    return { id, session, send };
  }

  private embedding(session: string) {
    const target = [...this.sessions].find(([, attached]) => attached === session);
    if (!target) throw new Error("The frame changed. Read the tab again.");
    const parent = this.parents.get(session);
    return this.cdp.sendCommand("DOM.getFrameOwner", { frameId: target[0] }, parent)
      .then(({ backendNodeId }) => ({ id: backendNodeId as number, session: parent }));
  }

  /** Chromium returns quads in target viewport pixels. Walk out through each process boundary. */
  async offset(session?: string) {
    let x = 0, y = 0;
    while (session) {
      const owner = await this.embedding(session);
      session = owner.session;
      const { model } = await this.cdp.sendCommand("DOM.getBoxModel", { backendNodeId: owner.id }, session);
      const [left, top, right, upperRightY, , bottom, lowerLeftX] = model.border;
      if (Math.abs(top - upperRightY) > 0.5 || Math.abs(left - lowerLeftX) > 0.5 ||
          Math.abs(right - left - model.width) > 1 || Math.abs(bottom - top - model.height) > 1) {
        throw new Error("This embedded frame is transformed. Take a viewport screenshot to target it by coordinates.");
      }
      x += model.content[0];
      y += model.content[1];
    }
    return { x, y };
  }

  private async contains(target: number, hit: number, session?: string) {
    if (target === hit) return true;
    const group = `hit-${target}-${hit}`;
    const resolve = async (backendNodeId: number) => (await this.cdp.sendCommand("DOM.resolveNode", { backendNodeId, objectGroup: group }, session)).object.objectId;
    try {
      const result = await this.cdp.sendCommand("Runtime.callFunctionOn", {
        objectId: await resolve(target), arguments: [{ objectId: await resolve(hit) }], returnByValue: true,
        functionDeclaration: "function(hit) { for (let n = hit; n; n = n.parentNode || n.host) if (n === this) return true; return false; }",
      }, session);
      return result.result.value === true;
    } catch {
      return false; // A node in another document or one removed during the check.
    } finally {
      void this.cdp.sendCommand("Runtime.releaseObjectGroup", { objectGroup: group }, session).catch(() => undefined);
    }
  }

  private async coverName(id: number, session?: string) {
    const tree = await this.cdp.sendCommand("Accessibility.getPartialAXTree", { backendNodeId: id }, session).catch(() => null);
    const nodes: AccessibilityNode[] = tree?.nodes ?? [];
    const cover = nodes.find(node => !node.ignored && node.name?.value) ?? nodes.find(node => !node.ignored);
    return [cover?.role?.value || "an element", cover?.name?.value && JSON.stringify(cover.name.value)].filter(Boolean).join(" ");
  }

  /** Verify the hit inside its target and through each embedding viewport. */
  async hit(ref: string, point: { x: number; y: number }) {
    let { id, session } = await this.node(ref);
    const verified = new Set<string>();
    for (;;) {
      const offset = await this.offset(session);
      const hit = await this.cdp.sendCommand("DOM.getNodeForLocation", {
        x: Math.round(point.x - offset.x), y: Math.round(point.y - offset.y), includeUserAgentShadowDOM: false,
      }, session);
      // A parent target may return either the iframe element or the deep hit already checked in its child.
      const key = `${hit.frameId}/${hit.backendNodeId}`;
      if (!verified.has(key) && !await this.contains(id, hit.backendNodeId, session)) {
        throw new Error(`${ref} is covered by ${await this.coverName(hit.backendNodeId, session)}. Scroll the target into view or close the overlay, then read it again.`);
      }
      verified.add(key);
      if (!session) return;
      ({ id, session } = await this.embedding(session));
    }
  }
}
