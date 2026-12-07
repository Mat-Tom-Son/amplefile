import { randomUUID } from "node:crypto";
import type { HostToolResult } from "../engine/host-tools.js";
import type { SharedScreenAction, SharedScreenObservation, SharedScreenTarget, ComputerHostFacilities } from "../../shared/computer-session.js";
import { ResourceScheduler } from "./state.js";

type ScreenState = Pick<SharedScreenObservation, "targetId" | "observationId" | "inputAvailable"> & { root: string; point?: { x: number; y: number } };

export class SharedScreenTools {
  private readonly roots = new Map<string, SharedScreenTarget>();
  private readonly states = new Map<string, { resourceKey: string; epoch: number; value: ScreenState }>();
  private readonly lifetime = new AbortController();
  private readonly pending = new Set<Promise<unknown>>();
  constructor(private readonly backend: ComputerHostFacilities, private readonly scheduler: ResourceScheduler) {}
  async close() {
    this.lifetime.abort(); this.roots.clear(); this.states.clear();
    await this.backend.releaseSharedScreenSession();
    await Promise.allSettled(this.pending);
  }
  async execute(tool: string, params: any, signal: AbortSignal | undefined, native: (signal?: AbortSignal) => Promise<HostToolResult>): Promise<HostToolResult> {
    const combined = signal ? AbortSignal.any([signal, this.lifetime.signal]) : this.lifetime.signal;
    combined.throwIfAborted();
    const operation = this.run(tool, params, combined, native);
    this.pending.add(operation);
    return operation.finally(() => this.pending.delete(operation));
  }
  private async run(tool: string, params: any, signal: AbortSignal, native: (signal?: AbortSignal) => Promise<HostToolResult>): Promise<HostToolResult> {
    if (tool === "find_roots") {
      if (params.pid || params.app || params.bundleId || (params.kind && params.kind !== "shared_screen")) return native(signal);
      const targets = (await this.backend.listSharedScreens(signal)).filter(target => !params.text || target.title.toLocaleLowerCase().includes(params.text.toLocaleLowerCase()));
      // Remove roots that no longer exist; stale refs never adopt a new grant.
      for (const [ref, old] of this.roots) if (!targets.some(target => target.id === old.id)) this.roots.delete(ref);
      const roots = targets.map(target => {
        const previous = [...this.roots].find(([, old]) => old.id === target.id)?.[0];
        const ref = previous ?? `@r-shared-${randomUUID()}`;
        this.roots.set(ref, target);
        return { kind: "shared_screen", windowRef: ref, title: target.title, windowTitle: target.title };
      });
      let result: HostToolResult;
      try { result = params.kind === "shared_screen" ? { content: [], details: { windows: [] } } : await native(signal); }
      catch (error) {
        if (!roots.length || signal.aborted) throw error;
        result = { content: [{ type: "text", text: "Application accessibility roots are unavailable. The explicitly shared screen remains available as a visual target." }], details: { windows: [] } };
      }
      if (!roots.length) return result;
      return { content: [...result.content, { type: "text", text: roots.map(root => `${root.windowRef} shared_screen: ${root.title}. Use observe_ui with this exact root. This is a monitor, not an application window.`).join("\n") }],
        details: { ...result.details, windows: [...(result.details?.windows ?? []), ...roots] } };
    }
    const selected = tool === "observe_ui" ? this.roots.get(params.root) : undefined;
    if (selected) {
      if (params.mode === "semantic") throw new Error("A shared screen is visual-only. Use visual or fused observation; no accessibility identity has been established.");
      const resourceKey = "shared-screen-seat";
      const result = await this.scheduler.read(resourceKey, () => this.backend.observeSharedScreen(selected.id, signal));
      return this.save(tool, params.root, result.value, result.epoch);
    }
    const record = typeof params.stateId === "string" ? this.states.get(params.stateId) : undefined;
    if (!record) {
      if (typeof params.root === "string" && params.root.startsWith("@r-shared-") || typeof params.stateId === "string" && params.stateId.startsWith("@shared-")) throw new Error("Shared-screen state is unavailable. Find the current shared screen and observe it again.");
      return native(signal);
    }
    if (tool !== "act_ui") throw new Error("This shared screen has no semantic UI tree. Inspect its image and use pixel coordinates with act_ui.");
    if (!record.value.inputAvailable) throw new Error("This shared screen is capture-only. Its input permission or coordinate mapping is unavailable.");
    if (params.expect) throw new Error("A visual-only screen cannot verify a semantic expect condition. Inspect the successor image to verify the outcome.");
    if (!Array.isArray(params.actions) || params.actions.length < 1 || params.actions.length > 20) throw new Error("Use 1 to 20 actions.");
    let point = record.value.point;
    const actions: SharedScreenAction[] = params.actions.map((action: any) => {
      if (action.ref !== undefined || ["press", "setText"].includes(action.action)) throw new Error("Shared-screen actions require pixel coordinates, not accessibility refs.");
      switch (action.action) {
        case "click": case "moveMouse":
          point = { x: action.x, y: action.y };
          return { action: action.action, ...point, ...(action.action === "click" ? { button: action.button, count: action.clickCount } : {}) };
        case "drag": point = action.path?.at(-1); return { action: "drag", path: action.path };
        case "typeText": return { action: "typeText", text: action.text };
        case "keypress": return { action: "keypress", keys: action.keys };
        case "scroll":
          if (!point) throw new Error("Move or click at the intended location before scrolling a shared screen.");
          return { action: "scroll", ...point, scrollX: action.scrollX ?? 0, scrollY: action.scrollY ?? 0 };
        default: throw new Error("Unsupported shared-screen action.");
      }
    });
    return this.scheduler.write(record.resourceKey, record.epoch, async epoch => {
      const next = await this.backend.actOnSharedScreen(record.value.targetId, record.value.observationId, actions, signal);
      return this.save(tool, record.value.root, next, epoch, point);
    });
  }
  private save(tool: string, root: string, observation: SharedScreenObservation, epoch: number, point?: { x: number; y: number }): HostToolResult {
    const stateId = `@shared-${observation.observationId}`;
    if (this.states.size >= 8) this.states.delete(this.states.keys().next().value!);
    this.states.set(stateId, { resourceKey: "shared-screen-seat", epoch, value: { root, point, targetId: observation.targetId, observationId: observation.observationId, inputAvailable: observation.inputAvailable } });
    return { content: [{ type: "text", text: `${tool === "act_ui" ? "Input sent; verify the result in this image." : "Shared-screen observation."} State ${stateId}. Coordinates are relative to this ${observation.frame.width} × ${observation.frame.height} image. ${observation.inputAvailable ? "Keyboard input affects the desktop's focused application." : "Capture only; input is unavailable."}` },
      { type: "image", mimeType: "image/png", data: observation.image.data }],
      details: { tool, kind: "shared_screen", stateId, root: { ref: root, kind: "shared_screen", title: "Shared screen" },
        capture: { stateId, width: observation.frame.width, height: observation.frame.height, timestamp: observation.frame.capturedAtMs, coordinateSpace: "shared-screen-image-pixels" },
        inputAvailable: observation.inputAvailable, ...(observation.inputSent ? { inputSent: true, actionCount: observation.actionCount } : {}) } };
  }
}
