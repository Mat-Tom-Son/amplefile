/** Observations a Chat can come back to by state id, and the ordering of live work per window. */
import { AsyncLocalStorage } from "node:async_hooks";
import type { WindowNote } from "./note.js";
import { restoreOutline, serializeOutline, type LookResponse, type Outline, type SerializedOutline } from "./outline.js";

export interface CurrentTarget {
  appName: string;
  bundleId?: string;
  pid: number;
  windowTitle: string;
  windowId: number;
  windowRef?: string;
  nativeWindowRef?: string;
}

export interface CurrentCapture {
  stateId: string;
  width: number;
  height: number;
  scaleFactor: number;
  timestamp: number;
}

export type ImageMode = "auto" | "always" | "never";

/** What one tool call works on: the observation its state id named, then the one it produces. */
export interface OperationState {
  currentTarget?: CurrentTarget;
  currentCapture?: CurrentCapture;
  currentStateTarget?: { pid: number; windowId: number; windowRef?: string };
  currentImageMode?: ImageMode;
  currentLook?: LookResponse;
  currentOutline?: Outline;
  currentNote?: WindowNote;
  resourceKey?: string;
  epoch?: number;
  lastSearchOcrEscalatedLookId?: string;
}

interface Observation {
  target: CurrentTarget;
  capture: CurrentCapture;
  look: Omit<LookResponse, "outline">;
  outline: SerializedOutline;
  note?: WindowNote;
  imageMode?: ImageMode;
}

interface StoredState {
  stateId: string;
  resourceKey: string;
  epoch: number;
  value: Observation;
}

const STATE_LIMIT = 128;
const STATE_MAX_BYTES = 32 * 1024 * 1024;
const STATE_MAX_AGE_MS = 30 * 60_000;

/** The Chat's recent observations: at most 128, 32 MiB and 30 minutes old, oldest dropped first. */
export class SavedStates {
  readonly operations = new AsyncLocalStorage<OperationState>();
  private readonly records = new Map<string, { record: StoredState; bytes: number; expires: number }>();
  private bytes = 0;

  current(): OperationState {
    const state = this.operations.getStore();
    if (!state) throw new Error("Computer Control's operation state is unavailable.");
    return state;
  }

  get(stateId: string): StoredState | undefined {
    const entry = this.records.get(stateId);
    if (entry && entry.expires < Date.now()) { this.remove(stateId); return undefined; }
    return entry?.record;
  }

  clear(): void {
    this.records.clear();
    this.bytes = 0;
  }

  /** The operation state a tool call starts from: the named observation, or nothing. */
  hydrate(record: StoredState | undefined): OperationState {
    if (!record) return {};
    const outline = restoreOutline(record.value.outline);
    return {
      currentTarget: { ...record.value.target },
      currentCapture: { ...record.value.capture },
      currentStateTarget: { pid: record.value.target.pid, windowId: record.value.target.windowId, windowRef: record.value.target.windowRef },
      currentImageMode: record.value.imageMode,
      currentLook: { ...record.value.look, outline },
      currentOutline: outline,
      currentNote: record.value.note ? structuredClone(record.value.note) : undefined,
      resourceKey: record.resourceKey,
      epoch: record.epoch,
    };
  }

  save(state: OperationState, resourceKey: string, epoch: number): void {
    if (!state.currentTarget || !state.currentCapture || !state.currentLook || !state.currentOutline) return;
    const look = state.currentLook;
    this.set({
      stateId: state.currentCapture.stateId,
      resourceKey,
      epoch,
      value: {
        target: { ...state.currentTarget },
        capture: { ...state.currentCapture },
        look: {
          lookId: look.lookId,
          window: structuredClone(look.window),
          image: look.image ? { ...look.image } : undefined,
          readText: look.readText ? { ...look.readText } : undefined,
        },
        outline: serializeOutline(state.currentOutline),
        note: state.currentNote ? structuredClone(state.currentNote) : undefined,
        imageMode: state.currentImageMode,
      },
    });
  }

  private set(record: StoredState): void {
    this.remove(record.stateId);
    const bytes = Buffer.byteLength(JSON.stringify(record));
    if (bytes > STATE_MAX_BYTES) throw new Error("The observation exceeds the 32 MiB state budget. Request a narrower observation.");
    this.records.set(record.stateId, { record, bytes, expires: Date.now() + STATE_MAX_AGE_MS });
    this.bytes += bytes;
    while (this.records.size > STATE_LIMIT || this.bytes > STATE_MAX_BYTES) {
      const oldest = this.records.keys().next().value;
      if (oldest === undefined) break;
      this.remove(oldest);
    }
  }

  private remove(stateId: string): void {
    this.bytes -= this.records.get(stateId)?.bytes ?? 0;
    this.records.delete(stateId);
  }
}

export class StaleResourceStateError extends Error {
  override name = "StaleResourceStateError";
  constructor(resourceKey: string, expectedEpoch: number, actualEpoch: number) {
    super(`The observation is stale for ${resourceKey}: expected epoch ${expectedEpoch}, current epoch ${actualEpoch}. Observe again.`);
  }
}

interface ResourceRecord { epoch: number; tail: Promise<void> }

/**
 * Orders live work per window (per app process) while unrelated windows overlap.
 * Each write advances the window's epoch, so state observed before it is stale.
 * One scheduler serves every Chat: there is one physical computer.
 */
export class ResourceScheduler {
  private readonly resources = new Map<string, ResourceRecord>();
  private closed = false;

  epoch(resourceKey: string): number {
    return this.resource(resourceKey).epoch;
  }

  async read<T>(resourceKey: string, work: (epoch: number) => Promise<T>): Promise<{ value: T; epoch: number }> {
    return await this.enqueue(resourceKey, async (record) => ({ value: await work(record.epoch), epoch: record.epoch }));
  }

  async readAt<T>(resourceKey: string, expectedEpoch: number, work: () => Promise<T>): Promise<T> {
    return await this.enqueue(resourceKey, async (record) => {
      if (record.epoch !== expectedEpoch) throw new StaleResourceStateError(resourceKey, expectedEpoch, record.epoch);
      return await work();
    });
  }

  async write<T>(resourceKey: string, baseEpoch: number, work: (nextEpoch: number) => Promise<T>): Promise<T> {
    return await this.enqueue(resourceKey, async (record) => {
      if (record.epoch !== baseEpoch) throw new StaleResourceStateError(resourceKey, baseEpoch, record.epoch);
      // Invalidate the base state before dispatch, so an uncertain or partial effect still makes later writes fail safe.
      record.epoch += 1;
      return await work(record.epoch);
    });
  }

  async close(): Promise<void> {
    this.closed = true;
    await Promise.all([...this.resources.values()].map((record) => record.tail.catch(() => undefined)));
    this.resources.clear();
  }

  private resource(resourceKey: string): ResourceRecord {
    let record = this.resources.get(resourceKey);
    if (!record) {
      record = { epoch: 0, tail: Promise.resolve() };
      this.resources.set(resourceKey, record);
    }
    return record;
  }

  private async enqueue<T>(resourceKey: string, work: (record: ResourceRecord) => Promise<T>): Promise<T> {
    if (this.closed) throw new Error("Computer Control is shutting down.");
    const record = this.resource(resourceKey);
    const previous = record.tail;
    let release!: () => void;
    const next = new Promise<void>((resolve) => { release = resolve; });
    record.tail = previous.catch(() => undefined).then(() => next);
    await previous.catch(() => undefined);
    try {
      return await work(record);
    } finally {
      release();
    }
  }
}
