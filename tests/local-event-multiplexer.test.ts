import assert from "node:assert/strict";
import test from "node:test";
import { EventEmitter } from "node:events";
import type { ServerResponse } from "node:http";
import { createLocalEventMultiplexer } from "../web-local/src/lib/local-event-multiplexer.js";
import { createLocalEventSink, createLocalEventChannel, parseLocalEventSubscriptions } from "../src/local/local-event-stream.js";
import { localEventStreamLimits, type LocalEventEnvelope, type LocalEventSubscription } from "../src/shared/local-event-stream.js";
import { publishControlHint } from "../src/local/api/event-streams.js";
import type { LocalApiState } from "../src/local/api/state.js";

const settle = () => new Promise<void>((resolve) => setImmediate(resolve));

test("many independent consumers share one connection, retain separate cursors and await old-stream drainage", async () => {
  const connections: Array<{ descriptors: () => LocalEventSubscription[]; receive: (event: LocalEventEnvelope) => void; error: (error: unknown) => void; release: () => void; closing: boolean }> = [];
  const pool = createLocalEventMultiplexer((descriptors, receive, error) => {
    let release!: () => void;
    const drained = new Promise<void>((resolve) => { release = resolve; });
    const connection = { descriptors, receive, error, release, closing: false };
    connections.push(connection);
    return { close: () => { connection.closing = true; return drained; } };
  });
  const sources = Array.from({ length: 12 }, (_, index) => pool.subscribe(`/api/connected-folders/lab/conversations/chat-${index}/events`));
  const duplicate = pool.subscribe("/api/connected-folders/lab/conversations/chat-0/events");
  const events: string[] = [];
  sources[0]!.onmessage = (event) => { events.push(`first:${event.data}`); };
  duplicate.onmessage = (event) => { events.push(`duplicate:${event.data}`); };
  await settle();
  assert.equal(connections.length, 1);
  const first = connections[0]!;
  const ids = first.descriptors().map((item) => item.id);
  assert.equal(new Set(ids).size, 13);
  first.receive({ subscriptionId: ids[0]!, event: "first snapshot", eventId: "21" });
  first.receive({ subscriptionId: ids[12]!, event: "new snapshot", eventId: "22" });
  assert.deepEqual(events, ['first:"first snapshot"', 'duplicate:"new snapshot"']);
  // descriptors() is what a (re)connect sends, so the cursors are read from the streams here.
  assert.equal(sources[0]!.lastEventId, "21");
  assert.equal(duplicate.lastEventId, "22");
  sources[1]!.close();
  await settle();
  assert.equal(first.closing, true);
  assert.equal(connections.length, 1, "the replacement cannot compete with a draining physical stream");
  first.receive({ subscriptionId: ids[0]!, event: "late old frame", eventId: "99" });
  first.error(new Error("late old failure"));
  assert.equal(sources[0]!.lastEventId, "21");
  const transient = pool.subscribe("/api/connected-folders/lab/file-events");
  transient.close();
  first.release();
  await settle();
  assert.equal(connections.length, 2);
  const second = connections[1]!;
  assert.equal(second.descriptors().length, 12);
  assert.equal(second.descriptors()[0]!.lastEventId, "21");
  let errors = 0;
  let opens = 0;
  sources[0]!.onerror = () => { throw new Error("bad consumer"); };
  duplicate.onerror = () => { errors++; };
  duplicate.onopen = () => { opens++; };
  second.receive({ subscriptionId: ids[0]!, error: { status: 404, message: "Connected Folder removed" } });
  second.receive({ subscriptionId: ids[12]!, ready: true });
  assert.equal(opens, 1);
  assert.equal(errors, 0, "a removed channel does not fail its sibling");
  second.error(new Error("physical disconnection"));
  assert.equal(errors, 1, "a throwing callback cannot stop delivery to other consumers");
  for (const source of sources) source.close();
  duplicate.close();
  await settle();
  second.release();
  await settle();
  assert.equal(connections.length, 2, "closing the last consumer opens no replacement");
});

test("local stream descriptors are bounded exact routes, never an arbitrary URL proxy", () => {
  assert.equal(parseLocalEventSubscriptions({ subscriptions: [{ id: "one", path: "/api/connected-folders/lab/conversations/chat/events", lastEventId: "42" }] })[0]!.lastEventId, "42");
  assert.equal(parseLocalEventSubscriptions({ subscriptions: [{ id: "one", path: "/api/connected-folders/lab/conversations/chat.history-1/events" }] }).length, 1, "existing valid conversation ids may contain dots");
  for (const path of ["https://elsewhere/api/amplefile-agent/control-events", "/api/requests/q/answer", "/api/connected-folders/../file-events", "/api/connected-folders/lab/file-events?token=x", "/api/amplefile-agent/overview"]) {
    assert.throws(() => parseLocalEventSubscriptions({ subscriptions: [{ id: "one", path }] }));
  }
  assert.throws(() => parseLocalEventSubscriptions({ subscriptions: [{ id: "one", path: "/api/amplefile-agent/control-events", lastEventId: "9007199254740992" }] }));
  assert.throws(() => parseLocalEventSubscriptions({ subscriptions: Array.from({ length: 129 }, (_, index) => ({ id: String(index), path: "/api/amplefile-agent/control-events" })) }));
  assert.throws(() => parseLocalEventSubscriptions({ subscriptions: [{ id: "same", path: "/api/amplefile-agent/control-events" }, { id: "same", path: "/api/amplefile-agent/control-events" }] }));
});

test("physical close disposes all channels once, including a watcher that finishes initialization after disconnect", async () => {
  const output: string[] = [];
  const response = Object.assign(new EventEmitter(), {
    destroyed: false, writableEnded: false, writableLength: 0,
    writeHead() {}, write(value: string) { output.push(value); return true; },
    end() { this.writableEnded = true; this.emit("close"); },
  });
  const parent = createLocalEventSink(response as unknown as ServerResponse);
  const channels = Array.from({ length: 10 }, (_, index) => createLocalEventChannel(parent, `channel-${index}`));
  let disposed = 0;
  for (const channel of channels) channel.onClose(() => { disposed++; });
  channels[0]!.send({ type: "turn_state", running: true }, 7);
  assert.match(output[0]!, /"subscriptionId":"channel-0".*"eventId":"7"/);
  let opened = 0;
  const pendingWatcher = Promise.resolve().then(() => { if (!channels[0]!.closed) opened++; });
  response.emit("close");
  await pendingWatcher;
  parent.close();
  assert.equal(disposed, 10);
  assert.equal(opened, 0);
  assert.equal(channels[1]!.send({ private: "late result" }), false);
  let lateCleanup = 0;
  channels[1]!.onClose(() => { lateCleanup++; });
  assert.equal(lateCleanup, 1);
});

test("control hints survive ordinary stream backpressure", () => {
  const response = Object.assign(new EventEmitter(), {
    destroyed: false, writableEnded: false, writableLength: 16_384,
    writeHead() {},
    write(frame: string) { this.writableLength += Buffer.byteLength(frame); return false; },
    end() { this.writableEnded = true; },
  });
  const sink = createLocalEventSink(response as unknown as ServerResponse);
  const control = createLocalEventChannel(sink, "control");
  const state = { controlStreams: new Set([control]) } as LocalApiState;
  publishControlHint(state, "activity");
  assert.equal(control.closed, false);
  publishControlHint(state, "models");
  assert.equal(sink.closed, false);
  response.writableLength = localEventStreamLimits.queuedBytes;
  publishControlHint(state, "connected-folders");
  assert.equal(sink.closed, true);
});

test("backpressure is bounded on the physical stream rather than independently per channel", () => {
  const response = Object.assign(new EventEmitter(), { destroyed: false, writableEnded: false, writableLength: 600_000,
    writeHead() {}, write() { throw new Error("must not queue more bytes"); }, end() { this.writableEnded = true; },
  });
  const parent = createLocalEventSink(response as unknown as ServerResponse);
  const child = createLocalEventChannel(parent, "chat");
  assert.equal(child.send({ text: "next" }), false);
  assert.equal(parent.closed, true);
  assert.equal(child.closed, true);
});

test("a subscription opened and closed before reconciling leaves the open connection alone", async () => {
  const connections: Array<{ closing: boolean }> = [];
  const pool = createLocalEventMultiplexer(() => {
    const connection = { closing: false };
    connections.push(connection);
    return { close: async () => { connection.closing = true; } };
  });
  const kept = pool.subscribe("/api/connected-folders/lab/file-events");
  await settle();
  assert.equal(connections.length, 1);
  const transient = pool.subscribe("/api/connected-folders/lab/conversations/chat/events");
  transient.close();
  await settle();
  assert.equal(connections.length, 1, "no rebuild when the subscription set is unchanged");
  assert.equal(connections[0]!.closing, false);
  kept.close();
  await settle();
  assert.equal(connections[0]!.closing, true, "closing the last consumer still closes the connection");
});

test("subscriptions opened and closed later change the open connection in place, never reopening the others", async () => {
  type Frame = Parameters<Parameters<typeof createLocalEventMultiplexer>[0]>[1] extends (frame: infer F) => void ? F : never;
  const connections: Array<{ descriptors: () => LocalEventSubscription[]; receive: (frame: Frame) => void; closing: boolean }> = [];
  const updates: Array<{ connectionId: string; add: string[]; remove: string[]; settle: (ok: boolean) => void }> = [];
  const pool = createLocalEventMultiplexer((descriptors, receive) => {
    const connection = { descriptors, receive, closing: false };
    connections.push(connection);
    return { close: async () => { connection.closing = true; } };
  }, (connectionId, change) => new Promise<void>((resolve, reject) => {
    updates.push({ connectionId, add: change.add.map((item) => item.path), remove: change.remove, settle: (ok) => ok ? resolve() : reject(new Error("closed")) });
  }));
  const opening = pool.subscribe("/api/amplefile-agent/control-events");
  await settle();
  // Before the first frame no subscription has had its ready, so a change
  // then reopens the connection at no cost.
  const files = pool.subscribe("/api/connected-folders/lab/file-events");
  await settle();
  assert.equal(connections[0]!.closing, true);
  assert.equal(updates.length, 0);
  const first = connections[1]!;
  const [, filesId] = first.descriptors().map((item) => item.id);
  let reopened = 0;
  files.onopen = () => { reopened++; };
  first.receive({ connection: { id: "named" } });
  first.receive({ subscriptionId: filesId!, ready: true });
  assert.equal(reopened, 1);
  opening.close();
  await settle();
  assert.deepEqual(updates.map(({ connectionId, add, remove }) => ({ connectionId, add, remove: remove.length })),
    [{ connectionId: "named", add: [], remove: 1 }]);
  updates.shift()!.settle(true);
  await settle();

  const chat = pool.subscribe("/api/connected-folders/lab/conversations/chat/events");
  await settle();
  assert.deepEqual(updates.map(({ connectionId, add, remove }) => ({ connectionId, add, remove })),
    [{ connectionId: "named", add: ["/api/connected-folders/lab/conversations/chat/events"], remove: [] }]);
  updates[0]!.settle(true);
  await settle();

  const transfers = pool.subscribe("/api/file-transfer/events");
  chat.close();
  await settle();
  assert.equal(updates.length, 2);
  assert.deepEqual(updates[1]!.add, ["/api/file-transfer/events"]);
  assert.equal(updates[1]!.remove.length, 1, "one change carries what happened in the same moment");
  updates[1]!.settle(true);
  await settle();
  assert.equal(connections.length, 2);
  assert.equal(first.closing, false);
  assert.equal(reopened, 1, "the file watcher is not sent ready again, so its folder is not listed again");

  // A refused change is a real reconnect: the whole set, and every ready again.
  transfers.close();
  await settle();
  updates[2]!.settle(false);
  await settle();
  assert.equal(first.closing, true);
  assert.equal(connections.length, 3);
  const second = connections[2]!;
  assert.deepEqual(second.descriptors().map((item) => item.path), ["/api/connected-folders/lab/file-events"]);

  // The physical stream reconnects by itself while a change is out: that
  // reconnect already carries the current set, so the failed change reopens nothing.
  second.receive({ connection: { id: "second" } });
  await settle();
  const late = pool.subscribe("/api/volumes/events");
  await settle();
  assert.equal(updates.length, 4);
  assert.deepEqual(second.descriptors().map((item) => item.path), ["/api/connected-folders/lab/file-events", "/api/volumes/events"]);
  updates[3]!.settle(false);
  await settle();
  assert.equal(connections.length, 3);
  second.receive({ connection: { id: "second-again" } });
  await settle();
  assert.equal(updates.length, 4, "the reconnect carried the set; nothing to change");

  // A server that names no connection is reopened for every change, as before.
  late.close();
  const legacy = createLocalEventMultiplexer((descriptors, receive) => {
    const connection = { descriptors, receive, closing: false };
    connections.push(connection);
    return { close: async () => { connection.closing = true; } };
  }, async () => { throw new Error("not called"); });
  const kept = legacy.subscribe("/api/amplefile-agent/control-events");
  await settle();
  const legacyConnection = connections.at(-1)!;
  legacyConnection.receive({ subscriptionId: legacyConnection.descriptors()[0]!.id, ready: true });
  const added = legacy.subscribe("/api/volumes/events");
  await settle();
  assert.equal(legacyConnection.closing, true);
  assert.equal(connections.at(-1)!.descriptors().length, 2);
  for (const stream of [files, kept, added]) stream.close();
  await settle();
});
