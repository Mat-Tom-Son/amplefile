export type QuitPreparationOutcome = "quit" | "handoff";

export interface GracefulQuitCoordinatorOptions {
  prepare: () => Promise<QuitPreparationOutcome>;
  quit: () => void;
  defer?: (callback: () => void) => void;
  onError?: (error: unknown) => void;
}

/**
 * Serializes graceful shutdown and resumes Electron termination on a fresh
 * event-loop turn. In particular, this avoids re-entering `app.quit()` while
 * a native macOS Quit menu role is still unwinding its first termination
 * request.
 */
export class GracefulQuitCoordinator {
  private nativeQuitAllowed = false;
  private preparation: Promise<void> | null = null;
  private quitScheduled = false;
  private readonly defer: (callback: () => void) => void;

  constructor(private readonly options: GracefulQuitCoordinatorOptions) {
    this.defer = options.defer ?? ((callback) => { setImmediate(callback); });
  }

  shouldPreventNativeQuit(): boolean {
    return !this.nativeQuitAllowed;
  }

  allowNativeQuit(): void {
    this.nativeQuitAllowed = true;
  }

  requestQuit(): void {
    if (this.nativeQuitAllowed) {
      this.scheduleQuit();
      return;
    }
    if (this.preparation) return;
    this.preparation = this.prepareAndContinue().finally(() => {
      this.preparation = null;
    });
  }

  private async prepareAndContinue(): Promise<void> {
    let outcome: QuitPreparationOutcome = "quit";
    try {
      outcome = await this.options.prepare();
    } catch (error) {
      this.options.onError?.(error);
    }
    this.nativeQuitAllowed = true;
    if (outcome === "quit") this.scheduleQuit();
  }

  private scheduleQuit(): void {
    if (this.quitScheduled) return;
    this.quitScheduled = true;
    this.defer(() => {
      this.quitScheduled = false;
      this.options.quit();
    });
  }
}

/** Quit gives Chats a short opportunity to interrupt before closing the Engine
 * connection. Closing it releases outstanding RPCs so the API can finish the
 * helper shutdown and flush its journals within the same desktop deadline. */
export async function closeDesktopServices(
  closeApi: () => Promise<void>,
  closeEngine: () => Promise<void>,
  revokeToken: () => Promise<void>,
): Promise<void> {
  const api = closeApi();
  let interruptTimer: ReturnType<typeof setTimeout>;
  const grace = new Promise<void>(resolve => { interruptTimer = setTimeout(resolve, 1_000); });
  const engine = Promise.race([api, grace]).finally(() => {
    clearTimeout(interruptTimer);
    return closeEngine();
  });
  const cleanup = Promise.allSettled([api, engine, revokeToken()]).then(results => {
    for (const result of results) if (result.status === "rejected") throw result.reason;
  });
  let deadline: ReturnType<typeof setTimeout>;
  const expired = new Promise<never>((_, reject) => {
    deadline = setTimeout(() => reject(new Error("Desktop services did not finish shutting down within ten seconds.")), 10_000);
  });
  try {
    await Promise.race([cleanup, expired]);
  } finally {
    clearTimeout(deadline!);
  }
}
