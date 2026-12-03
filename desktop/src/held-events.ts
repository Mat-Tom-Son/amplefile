/**
 * Events that can arrive before anything is ready to handle them: the desktop
 * entry listens for `open-file` and `second-instance` as soon as it holds the
 * single-instance lock, and main.ts takes them over once it has loaded
 * (desktop/src/early-launch.ts). Until then each event is held; the listener
 * that takes over receives the held ones first, once each and in order, and
 * every later one as it arrives.
 */
export class HeldEvents<Args extends unknown[]> {
  #listener: ((...args: Args) => void) | null = null;
  readonly #held: Args[] = [];

  /** Hands an event to the listener, or holds it until one takes over. */
  deliver(...args: Args): void {
    if (this.#listener) this.#listener(...args);
    else this.#held.push(args);
  }

  /** Takes over delivery; what was held is handed over first, in order. */
  takeOver(listener: (...args: Args) => void): void {
    this.#listener = listener;
    for (const args of this.#held.splice(0)) listener(...args);
  }
}
