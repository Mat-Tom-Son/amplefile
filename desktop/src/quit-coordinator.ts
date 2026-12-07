interface QuitEvent {
  readonly defaultPrevented: boolean;
  preventDefault(): void;
}

interface QuitHost {
  installOnQuit(): Promise<boolean | undefined>;
  shutdown(): Promise<void>;
  exit(): void;
  onError(error: unknown): void;
}

/** Electron negotiates window closes. Only will-quit, after the last window
 * agreed, commits an ordinary Quit. An updater that already has confirmation
 * can commit directly and owns native termination after its handoff. */
export class GracefulQuitCoordinator {
  private phase: "running" | "closing-windows" | "draining" | "updater" | "exited" = "running";
  private shutdownPromise?: Promise<void>;

  constructor(private readonly host: QuitHost) {}

  get quitting(): boolean { return this.phase !== "running"; }
  get committed(): boolean { return this.quitting && this.phase !== "closing-windows"; }

  beforeQuit(event: QuitEvent): void {
    if (this.phase === "draining") {
      event.preventDefault();
    } else if (!this.committed && !event.defaultPrevented) {
      this.phase = "closing-windows";
      this.observeVeto(event);
    }
  }

  observeVeto(event: QuitEvent, beforeUnload = false): void {
    if (this.phase !== "closing-windows") return;
    // Read after every listener has voted. On will-prevent-unload Electron
    // inverts the vote: preventing that event permits the window to close.
    queueMicrotask(() => {
      if (this.phase === "closing-windows" && event.defaultPrevented !== beforeUnload) this.phase = "running";
    });
  }

  willQuit(event: QuitEvent): void {
    if (this.phase === "updater" || this.phase === "exited") return;
    if (event.defaultPrevented) {
      if (!this.committed) this.phase = "running";
      return;
    }
    event.preventDefault();
    if (this.phase === "draining") return;
    this.phase = "draining";
    void this.finishQuit();
  }

  private drain(): Promise<void> {
    return this.shutdownPromise ??= Promise.resolve().then(() => this.host.shutdown());
  }

  async prepareForUpdate(): Promise<void> {
    this.phase = "draining";
    await this.drain();
    this.phase = "updater";
  }

  private async finishQuit(): Promise<void> {
    try {
      if (await this.host.installOnQuit()) return;
    } catch (error) { this.host.onError(error); }
    try { await this.drain(); }
    catch (error) { this.host.onError(error); }
    this.exit();
  }

  exit(): void {
    if (this.phase === "exited") return;
    this.phase = "exited";
    this.host.exit();
  }
}
