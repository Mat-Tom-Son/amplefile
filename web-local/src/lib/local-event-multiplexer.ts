import type {
  LocalEventConnectionFrame,
  LocalEventEnvelope,
  LocalEventSubscription,
  LocalEventSubscriptionUpdate,
} from "../../../src/shared/local-event-stream";
import type { LocalEventStream } from "../types";

interface Connection {
  close(): Promise<void>;
}
type LocalEventFrame = LocalEventEnvelope | LocalEventConnectionFrame;
type OpenConnection = (subscriptions: () => LocalEventSubscription[], receive: (frame: LocalEventFrame) => void, failed: (error: unknown) => void) => Connection;
type UpdateConnection = (connectionId: string, change: LocalEventSubscriptionUpdate) => Promise<void>;

/**
 * One physical stream, explicit independent subscriptions and cursors.
 *
 * A subscription opened or closed later is added to or removed from the open
 * connection by the id its first frame named (`updateConnection`), so the
 * other subscriptions are not reopened and sent `ready` again: a file watcher
 * cannot replay what it missed, so `ready` makes its folder list again. Only
 * when the server names no id, or refuses the change, is the connection
 * closed and reopened with the whole set; that is a real reconnect, and every
 * subscription is sent `ready`. A change made before the first frame
 * reopens it too, at no cost: no subscription has had its `ready` yet.
 */
export function createLocalEventMultiplexer(openConnection: OpenConnection, updateConnection?: UpdateConnection) {
  const subscriptions = new Map<string, { path: string; stream: LocalEventStream; failed: boolean }>();
  let nextId = 0;
  let connection: Connection | null = null;
  let generation = 0;
  // The subscription ids the open connection carries: those it was opened (or
  // last reconnected) with, and the changes sent to it since.
  let carried = new Set<string>();
  // The id the server named this connection by in its first frame; null
  // until then, or when it named none or failed. A change with no id reopens
  // the connection, which before the first frame costs no subscription a
  // second ready: none has had one yet.
  let connectionId: string | null = null;
  // Counts the physical connection's (re)connects; a change sent before one is moot.
  let epoch = 0;
  let pending = false;
  let reconciling = false;

  const deliver = (callback: (() => void) | undefined) => {
    try { callback?.(); } catch { /* One renderer consumer cannot break other subscriptions. */ }
  };
  const describe = (id: string): LocalEventSubscription => {
    const { path, stream } = subscriptions.get(id)!;
    return { id, path, ...(stream.lastEventId ? { lastEventId: stream.lastEventId } : {}) };
  };
  const inSync = () => carried.size === subscriptions.size && [...subscriptions.keys()].every((id) => carried.has(id));
  const schedule = () => {
    pending = true;
    if (reconciling) return;
    reconciling = true;
    queueMicrotask(() => { void reconcile(); });
  };
  const reconcile = async () => {
    try {
      while (pending) {
        pending = false;
        if (connection && subscriptions.size) {
          if (inSync()) continue;
          if (connectionId !== null && updateConnection) {
            const add = [...subscriptions.keys()].filter((id) => !carried.has(id)).map(describe);
            const remove = [...carried].filter((id) => !subscriptions.has(id));
            const at = epoch;
            carried = new Set(subscriptions.keys());
            try {
              await updateConnection(connectionId, { add, remove });
              continue;
            } catch {
              // A reconnect since then already carries the current set; otherwise reopen.
              if (at !== epoch) continue;
            }
          }
        }
        const owner = ++generation;
        const previous = connection;
        connection = null;
        carried = new Set();
        connectionId = null;
        // The old stream is aborted and drained before the next opens, so this
        // renderer never holds two physical event requests at once.
        await previous?.close().catch(() => undefined);
        if (pending || !subscriptions.size) continue;
        carried = new Set(subscriptions.keys());
        connection = openConnection(
          () => {
            // Called for the first connect and every automatic reconnect.
            if (owner === generation) {
              epoch++;
              connectionId = null;
              carried = new Set(subscriptions.keys());
            }
            return [...subscriptions.keys()].map(describe);
          },
          (frame) => {
            if (owner !== generation) return;
            if ("connection" in frame) {
              connectionId = frame.connection.id;
              schedule();
              return;
            }
            const subscription = subscriptions.get(frame.subscriptionId);
            if (!subscription) return;
            const { stream } = subscription;
            if (frame.error) {
              subscription.failed = true;
              deliver(() => stream.onerror?.(new Error(frame.error!.message)));
            } else if (frame.closed) {
              if (!subscription.failed) deliver(() => stream.onerror?.(new Error("This local event stream closed. Refresh to reconnect.")));
              subscription.failed = true;
            } else if (frame.ready) {
              subscription.failed = false;
              deliver(() => stream.onopen?.());
            } else if ("event" in frame) {
              if (frame.eventId !== undefined) stream.lastEventId = frame.eventId;
              deliver(() => stream.onmessage?.({ data: JSON.stringify(frame.event), ...(stream.lastEventId ? { lastEventId: stream.lastEventId } : {}) }));
            }
          },
          (error) => {
            if (owner !== generation) return;
            // A failed connection is reopened by the next change rather than changed in place.
            connectionId = null;
            for (const { stream } of [...subscriptions.values()]) deliver(() => stream.onerror?.(error));
          },
        );
      }
    } finally { reconciling = false; if (pending) schedule(); }
  };

  return {
    subscribe(path: string): LocalEventStream {
      // Duplicate paths remain separate logical subscriptions so each new
      // consumer receives its own initial snapshot, never just future deltas.
      const id = `stream-${++nextId}`;
      const stream: LocalEventStream = {
        onmessage: null, onerror: null, onopen: null, lastEventId: "",
        close() { if (subscriptions.delete(id)) schedule(); },
      };
      subscriptions.set(id, { path, stream, failed: false });
      schedule();
      return stream;
    },
  };
}
