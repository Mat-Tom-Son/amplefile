/** Let accepted turns interrupt, then disconnect even a stalled Engine so the
 * API can finish admitted file operations, close its helper and flush journals. */
export async function closeApiAndEngine(closeApi: () => Promise<void>, stopEngine: () => Promise<void>): Promise<void> {
  const api = Promise.resolve().then(closeApi);
  let timer: ReturnType<typeof setTimeout>;
  const grace = new Promise<void>(resolve => { timer = setTimeout(resolve, 1_000); });
  const engine = Promise.race([api, grace]).finally(() => {
    clearTimeout(timer);
    return stopEngine();
  });
  const results = await Promise.allSettled([api, engine]);
  for (const result of results) if (result.status === "rejected") throw result.reason;
}

/** The development hosts receive signals instead of a desktop Quit event.
 * A signal and the driver's normal finally block share one cleanup. */
export function closeOnSignal(cleanup: () => Promise<void>, interruptedExitCode: number): () => Promise<void> {
  let closing: Promise<void> | undefined;
  const signals = ["SIGINT", "SIGTERM"] as const;
  const close = () => closing ??= cleanup().finally(() => {
    for (const signal of signals) process.off(signal, interrupt);
  });
  const interrupt = () => void close().then(() => process.exit(interruptedExitCode), error => {
    console.error(error);
    process.exit(1);
  });
  for (const signal of signals) process.on(signal, interrupt);
  return close;
}
