/** A renderer's subscriptions to existing local read streams. No work is dispatched. */
export interface LocalEventSubscription {
  id: string;
  path: string;
  lastEventId?: string;
}

export interface LocalEventEnvelope {
  subscriptionId: string;
  event?: unknown;
  eventId?: string;
  ready?: boolean;
  closed?: boolean;
  error?: { status: number; message: string };
}

/**
 * The first frame of a `POST /api/events` connection names it, so the
 * renderer can add and remove subscriptions on it without reopening it:
 * `POST /api/events/<id>/subscriptions` with `{ add, remove }`. Only an added
 * subscription is opened and sent `ready`; the others carry on untouched.
 */
export interface LocalEventConnectionFrame {
  connection: { id: string };
}

/** One change to an open connection's subscriptions. */
export interface LocalEventSubscriptionUpdate {
  add: LocalEventSubscription[];
  remove: string[];
}

export const localEventStreamLimits = { subscriptions: 128, bodyBytes: 64 * 1024, queuedBytes: 512 * 1024 } as const;
