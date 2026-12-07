import { randomUUID } from "node:crypto";

import { ampleFileSchedulerDefaultConcurrency, ampleFileSchedulerErrorTextMaxLength } from "../../shared/amplefile-limits.js";

/** A run receipt keeps a job's error text whole up to this bound. */
const ampleFileSchedulerMaxErrorLength = ampleFileSchedulerErrorTextMaxLength;

const defaultMaxConcurrency = ampleFileSchedulerDefaultConcurrency;
const defaultMaxRunResults = 500;
const maximumTimerDelayMs = 2_147_483_647;
const maximumKeyPartLength = 200;

export interface AmpleFileSchedulerJobKey {
  ownerId: string;
  jobId: string;
}

type AmpleFileSchedulerCatchUp = "none" | "latest";
type AmpleFileSchedulerSchedule =
  | { kind: "interval"; intervalMinutes: number; catchUp: AmpleFileSchedulerCatchUp }
  | { kind: "at"; at: string; ifMissed: "run" | "skip" };
type AmpleFileSchedulerRunReason = "scheduled" | "manual" | "resume";
type AmpleFileSchedulerRunOutcome = "success" | "failure" | "skipped" | "cancelled";
type AmpleFileSchedulerNoLaunchReason =
  | "closed"
  | "suspended"
  | "disabled"
  | "overlap"
  | "registration-changed";

export interface AmpleFileSchedulerRunContext {
  runId: string;
  key: AmpleFileSchedulerJobKey;
  reason: AmpleFileSchedulerRunReason;
  scheduledAt: string;
  startedAt: string;
  signal: AbortSignal;
}

export interface AmpleFileSchedulerRunResult {
  runId: string;
  key: AmpleFileSchedulerJobKey;
  reason: AmpleFileSchedulerRunReason;
  scheduledAt: string;
  startedAt: string;
  finishedAt: string;
  outcome: AmpleFileSchedulerRunOutcome;
  /** Present only when scheduler admission settled before the callback launched. */
  notLaunchedReason?: AmpleFileSchedulerNoLaunchReason;
  error?: string;
}

export interface AmpleFileSchedulerRunAdmission {
  runId: string;
  result: Promise<AmpleFileSchedulerRunResult>;
  /**
   * True when the scheduler settled this admission without queuing it:
   * closed, suspended, disabled, overlapping another run, or unregistered.
   * Its result then follows at once, with no run work to wait for.
   */
  refused?: true;
}

/**
 * Where one admitted run stands: waiting for a slot, running (including the
 * moment its result is being recorded), or settled with its result. A run
 * still settling reads as unsettled, so a caller that sees "settled" can
 * rely on everything the result observer records.
 */
export type AmpleFileSchedulerRunState =
  | { state: "queued" | "running"; key: AmpleFileSchedulerJobKey }
  | { state: "settled"; key: AmpleFileSchedulerJobKey; result: AmpleFileSchedulerRunResult };

interface AmpleFileSchedulerResultCallbackError {
  runId: string;
  key: AmpleFileSchedulerJobKey;
  occurredAt: string;
  error: string;
}

export interface AmpleFileSchedulerJobDefinition {
  key: AmpleFileSchedulerJobKey;
  /** Canonical scheduling contract. */
  schedule?: AmpleFileSchedulerSchedule;
  /**
   * Compatibility input for interval-only callers. It is normalized
   * immediately into an interval schedule and may not accompany `schedule`.
   */
  intervalMinutes?: number;
  enabled: boolean;
  catchUp?: AmpleFileSchedulerCatchUp;
  /** Optional durable cadence anchor supplied by the owning domain. */
  lastScheduledAt?: string;
  run(context: AmpleFileSchedulerRunContext): void | Promise<void>;
}

export interface AmpleFileSchedulerClock {
  now(): Date;
  setTimeout(callback: () => void, delayMs: number): unknown;
  clearTimeout(handle: unknown): void;
}

interface AmpleFileSchedulerServiceOptions {
  maxConcurrency?: number;
  maxRunResults?: number;
  clock?: AmpleFileSchedulerClock;
  createRunId?: () => string;
  catchUpStagger?: (key: AmpleFileSchedulerJobKey) => number;
  /**
   * Receives every terminal result before a manual run promise resolves. A
   * callback failure is isolated in listResultCallbackErrors().
   */
  onResult?: (result: AmpleFileSchedulerRunResult) => void | Promise<void>;
}

interface RegisteredJob {
  definition: NormalizedSchedulerJobDefinition;
  encodedKey: string;
  registration: symbol;
  nextScheduledAt?: number;
  pendingCatchUpAt?: number;
  atConsumed: boolean;
  scheduleTimer?: unknown;
  catchUpTimer?: unknown;
}

interface NormalizedSchedulerJobDefinition {
  key: AmpleFileSchedulerJobKey;
  schedule: AmpleFileSchedulerSchedule;
  enabled: boolean;
  lastScheduledAt?: string;
  run(context: AmpleFileSchedulerRunContext): void | Promise<void>;
}

interface PendingRun {
  runId: string;
  key: AmpleFileSchedulerJobKey;
  encodedKey: string;
  registration: symbol;
  reason: AmpleFileSchedulerRunReason;
  scheduledAt: number;
  resolve(result: AmpleFileSchedulerRunResult): void;
}

interface ActiveRun {
  registration: symbol;
  controller: AbortController;
}

/**
 * Coordinates named, in-process automation callbacks for the whole AmpleFile
 * host. Authority checks, durable schedules, and run persistence deliberately
 * remain the responsibility of the registering domain service.
 */
export class AmpleFileSchedulerService {
  readonly #maxConcurrency: number;
  readonly #maxRunResults: number;
  readonly #clock: AmpleFileSchedulerClock;
  readonly #createRunId: () => string;
  readonly #catchUpStagger: (key: AmpleFileSchedulerJobKey) => number;
  readonly #onResult?: (result: AmpleFileSchedulerRunResult) => void | Promise<void>;
  readonly #jobs = new Map<string, RegisteredJob>();
  readonly #pending: PendingRun[] = [];
  readonly #busyKeys = new Set<string>();
  readonly #active = new Map<string, ActiveRun>();
  readonly #runResults: AmpleFileSchedulerRunResult[] = [];
  /** Admitted runs not yet settled, by run id; an entry leaves once its result has resolved. */
  readonly #unsettled = new Map<string, { state: "queued" | "running"; key: AmpleFileSchedulerJobKey }>();
  readonly #resultCallbackErrors: AmpleFileSchedulerResultCallbackError[] = [];
  #activeCount = 0;
  #suspended = false;
  #closed = false;
  #finishClose!: () => void;
  readonly #drained = new Promise<void>(resolve => { this.#finishClose = resolve; });

  constructor(options: AmpleFileSchedulerServiceOptions = {}) {
    this.#maxConcurrency = positiveInteger(options.maxConcurrency ?? defaultMaxConcurrency, "Automation concurrency");
    this.#maxRunResults = positiveInteger(options.maxRunResults ?? defaultMaxRunResults, "Automation result history size");
    this.#clock = options.clock ?? systemSchedulerClock;
    this.#createRunId = options.createRunId ?? randomUUID;
    this.#catchUpStagger = options.catchUpStagger ?? ampleFileSchedulerCatchUpStagger;
    this.#onResult = options.onResult;
  }

  get size(): number {
    return this.#jobs.size;
  }

  get activeCount(): number {
    return this.#activeCount;
  }

  get pendingCount(): number {
    return this.#pending.length;
  }

  get suspended(): boolean {
    return this.#suspended;
  }

  get closed(): boolean {
    return this.#closed;
  }

  has(key: AmpleFileSchedulerJobKey): boolean {
    return this.#jobs.has(automationKey(key));
  }

  nextScheduledAt(key: AmpleFileSchedulerJobKey): string | undefined {
    const job = this.#jobs.get(automationKey(key));
    return job?.definition.enabled && job.nextScheduledAt !== undefined ? isoTime(job.nextScheduledAt) : undefined;
  }

  register(definition: AmpleFileSchedulerJobDefinition): void {
    this.#assertOpen();
    const normalized = normalizeDefinition(definition);
    const encodedKey = automationKey(normalized.key);
    if (this.#jobs.has(encodedKey)) {
      throw new Error(`Automation ${displayKey(normalized.key)} is already registered.`);
    }
    const now = this.#now();
    const initial = initialSchedule(normalized, now);
    const job: RegisteredJob = {
      definition: normalized,
      encodedKey,
      registration: Symbol(encodedKey),
      nextScheduledAt: initial.nextScheduledAt,
      atConsumed: initial.atConsumed,
      ...(initial.pendingCatchUpAt === undefined ? {} : { pendingCatchUpAt: initial.pendingCatchUpAt }),
    };
    this.#jobs.set(encodedKey, job);
    this.#armCatchUp(job);
    this.#armSchedule(job);
  }

  update(definition: AmpleFileSchedulerJobDefinition): void {
    this.#assertOpen();
    const normalized = normalizeDefinition(definition);
    const encodedKey = automationKey(normalized.key);
    const job = this.#jobs.get(encodedKey);
    if (!job) throw new Error(`Automation ${displayKey(normalized.key)} is not registered.`);

    const wasEnabled = job.definition.enabled;
    const scheduleChanged = !schedulesEqual(normalized.schedule, job.definition.schedule);
    const anchorChanged = normalized.lastScheduledAt !== job.definition.lastScheduledAt;
    job.definition = normalized;

    if (!normalized.enabled) {
      this.#clearJobTimers(job);
      job.pendingCatchUpAt = undefined;
      this.#cancelPending(job, "disabled", "Automation was disabled before this run could start.", (pending) => pending.reason !== "manual");
      this.#abortActive(job, "Automation was disabled while this run was active.");
      return;
    }

    if (!wasEnabled || scheduleChanged || anchorChanged) {
      this.#clearJobTimers(job);
      const initial = normalized.schedule.kind === "at" && !scheduleChanged && job.atConsumed
        ? { atConsumed: true }
        : initialSchedule(normalized, this.#now());
      job.nextScheduledAt = initial.nextScheduledAt;
      job.pendingCatchUpAt = initial.pendingCatchUpAt;
      job.atConsumed = initial.atConsumed;
      this.#armCatchUp(job);
      this.#armSchedule(job);
      return;
    }

    if (
      !scheduleCatchesUp(normalized.schedule)
      && !(normalized.schedule.kind === "at" && job.pendingCatchUpAt !== undefined)
    ) {
      this.#clearCatchUpTimer(job);
      job.pendingCatchUpAt = undefined;
    }
  }

  unregister(key: AmpleFileSchedulerJobKey): boolean {
    const encodedKey = automationKey(key);
    const job = this.#jobs.get(encodedKey);
    if (!job) return false;
    this.#jobs.delete(encodedKey);
    this.#clearJobTimers(job);
    this.#cancelPending(job, "registration-changed", "Automation was unregistered before this run could start.");
    this.#abortActive(job, "Automation was unregistered while this run was active.");
    return true;
  }

  runNow(key: AmpleFileSchedulerJobKey): Promise<AmpleFileSchedulerRunResult> {
    return this.runNowAdmission(key).result;
  }

  /**
   * Admits a manual run and exposes its host-minted id immediately. The
   * result still settles only after the callback (and result observer) does.
   */
  runNowAdmission(key: AmpleFileSchedulerJobKey): AmpleFileSchedulerRunAdmission {
    const normalizedKey = normalizeKey(key);
    const scheduledAt = this.#now();
    const runId = this.#nextRunId();
    if (this.#closed) {
      return {
        runId,
        result: this.#immediateResult(runId, normalizedKey, "manual", scheduledAt, "cancelled", "closed", "Automation service is closed."),
        refused: true,
      };
    }
    const job = this.#jobs.get(automationKey(normalizedKey));
    if (!job) {
      return {
        runId,
        result: this.#immediateResult(runId, normalizedKey, "manual", scheduledAt, "cancelled", "registration-changed", "Automation is not registered."),
        refused: true,
      };
    }
    return this.#requestRun(job, "manual", scheduledAt, runId);
  }

  /**
   * One run by id: unsettled while it waits or runs, then its result from the
   * bounded history. Undefined for an id this process never admitted, or one
   * that has aged out of that history.
   */
  runState(runId: string): AmpleFileSchedulerRunState | undefined {
    const unsettled = this.#unsettled.get(runId);
    if (unsettled) return { state: unsettled.state, key: copyKey(unsettled.key) };
    for (let index = this.#runResults.length - 1; index >= 0; index -= 1) {
      const result = this.#runResults[index]!;
      if (result.runId === runId) return { state: "settled", key: copyKey(result.key), result: copyRunResult(result) };
    }
    return undefined;
  }

  listRunResults(key?: AmpleFileSchedulerJobKey): AmpleFileSchedulerRunResult[] {
    const encodedKey = key ? automationKey(key) : undefined;
    return this.#runResults
      .filter((result) => encodedKey === undefined || automationKey(result.key) === encodedKey)
      .map(copyRunResult);
  }

  listResultCallbackErrors(): AmpleFileSchedulerResultCallbackError[] {
    return this.#resultCallbackErrors.map(copyResultCallbackError);
  }

  suspend(): void {
    if (this.#closed || this.#suspended) return;
    this.#suspended = true;
    for (const job of this.#jobs.values()) {
      this.#clearJobTimers(job);
      this.#abortActive(job, "Automation scheduling was suspended while this run was active.");
    }
    this.#cancelAllPending(
      "suspended",
      "Automation scheduling was suspended before this run could start.",
      true,
    );
  }

  resume(): void {
    if (this.#closed || !this.#suspended) return;
    this.#suspended = false;
    const now = this.#now();
    for (const job of this.#jobs.values()) {
      if (!job.definition.enabled) continue;
      if (job.nextScheduledAt !== undefined && job.nextScheduledAt <= now) {
        if (job.definition.schedule.kind === "interval") {
          const intervalMs = intervalMilliseconds(job.definition.schedule.intervalMinutes);
          const latestDue = latestDueAt(job.nextScheduledAt, intervalMs, now);
          job.nextScheduledAt = latestDue + intervalMs;
          if (job.definition.schedule.catchUp === "latest") job.pendingCatchUpAt = latestDue;
        } else {
          const dueAt = job.nextScheduledAt;
          job.nextScheduledAt = undefined;
          job.atConsumed = true;
          if (job.definition.schedule.ifMissed === "run") job.pendingCatchUpAt = dueAt;
        }
      }
      if (canLaunchPendingCatchUp(job) && job.pendingCatchUpAt !== undefined) this.#armCatchUp(job);
      this.#armSchedule(job);
    }
  }

  close(): Promise<void> {
    if (this.#closed) return this.#drained;
    this.#closed = true;
    this.#suspended = false;
    this.#cancelAllPending("closed", "Automation service closed before this run could start.");
    for (const job of this.#jobs.values()) {
      this.#clearJobTimers(job);
      this.#abortActive(job, "Automation service closed while this run was active.");
    }
    this.#jobs.clear();
    if (!this.#unsettled.size) this.#finishClose();
    return this.#drained;
  }

  #requestRun(
    job: RegisteredJob,
    reason: AmpleFileSchedulerRunReason,
    scheduledAt: number,
    requestedRunId?: string,
  ): AmpleFileSchedulerRunAdmission {
    const runId = requestedRunId ?? this.#nextRunId();
    let resolveResult!: (result: AmpleFileSchedulerRunResult) => void;
    const result = new Promise<AmpleFileSchedulerRunResult>((resolve) => {
      resolveResult = resolve;
    });
    const pending: PendingRun = {
      runId,
      key: copyKey(job.definition.key),
      encodedKey: job.encodedKey,
      registration: job.registration,
      reason,
      scheduledAt,
      resolve: resolveResult,
    };
    this.#unsettled.set(runId, { state: "queued", key: copyKey(pending.key) });
    if (this.#closed) {
      this.#finishWithoutLaunch(pending, "cancelled", "closed", "Automation service is closed.");
      return { runId, result, refused: true };
    }
    if (this.#suspended) {
      this.#finishWithoutLaunch(pending, "skipped", "suspended", "Automation scheduling is suspended.");
      return { runId, result, refused: true };
    }
    if (reason !== "manual" && !job.definition.enabled) {
      this.#finishWithoutLaunch(pending, "skipped", "disabled", "Automation is disabled.");
      return { runId, result, refused: true };
    }
    if (this.#busyKeys.has(job.encodedKey)) {
      // A manual copy must never spend a one-time slot. Keep the exact due
      // instant pending until that copy settles, including for `ifMissed:
      // skip`: the app was awake and admitted the occurrence on time; it was
      // only this job's own non-overlap fence that delayed launch.
      if (reason !== "manual" && job.definition.schedule.kind === "at") {
        job.pendingCatchUpAt = scheduledAt;
        job.atConsumed = false;
      }
      this.#finishWithoutLaunch(pending, "skipped", "overlap", "Another run of this automation is already pending or active.");
      return { runId, result, refused: true };
    }
    this.#busyKeys.add(job.encodedKey);
    this.#pending.push(pending);
    this.#pump();
    return { runId, result };
  }

  #pump(): void {
    if (this.#closed || this.#suspended) return;
    while (this.#activeCount < this.#maxConcurrency && this.#pending.length > 0) {
      const pending = this.#pending.shift()!;
      const job = this.#jobs.get(pending.encodedKey);
      if (!job || job.registration !== pending.registration) {
        this.#busyKeys.delete(pending.encodedKey);
        this.#finishWithoutLaunch(pending, "cancelled", "registration-changed", "Automation registration changed before this run could start.");
        continue;
      }
      if (pending.reason !== "manual" && !job.definition.enabled) {
        this.#busyKeys.delete(pending.encodedKey);
        this.#finishWithoutLaunch(pending, "skipped", "disabled", "Automation was disabled before this run could start.");
        continue;
      }

      // The callback is intentionally read only after a global slot is
      // acquired. Updates made while a run is queued therefore take effect at
      // the launch boundary instead of executing a stale closure.
      const run = job.definition.run;
      const startedAt = this.#now();
      const controller = new AbortController();
      this.#activeCount += 1;
      this.#active.set(pending.encodedKey, { registration: job.registration, controller });
      this.#unsettled.set(pending.runId, { state: "running", key: copyKey(pending.key) });
      void this.#execute(pending, run, startedAt, controller);
    }
  }

  async #execute(
    pending: PendingRun,
    run: NormalizedSchedulerJobDefinition["run"],
    startedAt: number,
    controller: AbortController,
  ): Promise<void> {
    let outcome: AmpleFileSchedulerRunOutcome = "success";
    let failure: unknown;
    try {
      await run({
        runId: pending.runId,
        key: copyKey(pending.key),
        reason: pending.reason,
        scheduledAt: isoTime(pending.scheduledAt),
        startedAt: isoTime(startedAt),
        signal: controller.signal,
      });
    } catch (error) {
      outcome = "failure";
      failure = error;
    }
    if (controller.signal.aborted) {
      outcome = "cancelled";
      failure = controller.signal.reason;
    }
    const finishedAt = this.#now();
    const active = this.#active.get(pending.encodedKey);
    if (active?.controller === controller) this.#active.delete(pending.encodedKey);
    this.#activeCount = Math.max(0, this.#activeCount - 1);
    this.#busyKeys.delete(pending.encodedKey);
    const completion = this.#complete(pending, {
      runId: pending.runId,
      key: copyKey(pending.key),
      reason: pending.reason,
      scheduledAt: isoTime(pending.scheduledAt),
      startedAt: isoTime(startedAt),
      finishedAt: isoTime(finishedAt),
      outcome,
      ...(outcome === "success" ? {} : { error: boundedError(failure) }),
    });
    this.#pump();
    await completion;
    const job = this.#jobs.get(pending.encodedKey);
    if (job?.registration === pending.registration) this.#armCatchUp(job);
  }

  async #finishWithoutLaunch(
    pending: PendingRun,
    outcome: Extract<AmpleFileSchedulerRunOutcome, "skipped" | "cancelled">,
    notLaunchedReason: AmpleFileSchedulerNoLaunchReason,
    error: string,
  ): Promise<void> {
    const now = this.#now();
    await this.#complete(pending, {
      runId: pending.runId,
      key: copyKey(pending.key),
      reason: pending.reason,
      scheduledAt: isoTime(pending.scheduledAt),
      startedAt: isoTime(now),
      finishedAt: isoTime(now),
      outcome,
      notLaunchedReason,
      error: boundedError(error),
    });
  }

  async #immediateResult(
    runId: string,
    key: AmpleFileSchedulerJobKey,
    reason: AmpleFileSchedulerRunReason,
    scheduledAt: number,
    outcome: Extract<AmpleFileSchedulerRunOutcome, "skipped" | "cancelled">,
    notLaunchedReason: AmpleFileSchedulerNoLaunchReason,
    error: string,
  ): Promise<AmpleFileSchedulerRunResult> {
    const now = this.#now();
    const result: AmpleFileSchedulerRunResult = {
      runId,
      key: copyKey(key),
      reason,
      scheduledAt: isoTime(scheduledAt),
      startedAt: isoTime(now),
      finishedAt: isoTime(now),
      outcome,
      notLaunchedReason,
      error: boundedError(error),
    };
    this.#unsettled.set(runId, { state: "queued", key: copyKey(key) });
    try {
      await this.#record(result);
    } finally {
      this.#settled(runId);
    }
    return copyRunResult(result);
  }

  async #complete(pending: PendingRun, result: AmpleFileSchedulerRunResult): Promise<void> {
    try {
      await this.#record(result);
      pending.resolve(copyRunResult(result));
    } finally {
      this.#settled(pending.runId);
    }
  }

  #settled(runId: string): void {
    this.#unsettled.delete(runId);
    if (this.#closed && !this.#unsettled.size) this.#finishClose();
  }

  async #record(result: AmpleFileSchedulerRunResult): Promise<void> {
    this.#runResults.push(copyRunResult(result));
    const overflow = this.#runResults.length - this.#maxRunResults;
    if (overflow > 0) this.#runResults.splice(0, overflow);
    if (!this.#onResult) return;
    try {
      await this.#onResult(copyRunResult(result));
    } catch (error) {
      this.#resultCallbackErrors.push({
        runId: result.runId,
        key: copyKey(result.key),
        occurredAt: isoTime(this.#now()),
        error: boundedError(error),
      });
      const callbackOverflow = this.#resultCallbackErrors.length - this.#maxRunResults;
      if (callbackOverflow > 0) this.#resultCallbackErrors.splice(0, callbackOverflow);
    }
  }

  #armSchedule(job: RegisteredJob): void {
    if (
      this.#closed
      || this.#suspended
      || !job.definition.enabled
      || job.nextScheduledAt === undefined
      || job.scheduleTimer !== undefined
    ) return;
    const delay = boundedTimerDelay(job.nextScheduledAt - this.#now());
    job.scheduleTimer = this.#clock.setTimeout(() => {
      job.scheduleTimer = undefined;
      const current = this.#jobs.get(job.encodedKey);
      if (this.#closed || this.#suspended || current !== job || !job.definition.enabled) return;
      const now = this.#now();
      if (job.nextScheduledAt === undefined) return;
      if (job.nextScheduledAt > now) {
        this.#armSchedule(job);
        return;
      }
      let scheduledAt: number;
      if (job.definition.schedule.kind === "interval") {
        const intervalMs = intervalMilliseconds(job.definition.schedule.intervalMinutes);
        scheduledAt = latestDueAt(job.nextScheduledAt, intervalMs, now);
        job.nextScheduledAt = scheduledAt + intervalMs;
        this.#armSchedule(job);
      } else {
        scheduledAt = job.nextScheduledAt;
        job.nextScheduledAt = undefined;
        job.atConsumed = true;
      }
      void this.#requestRun(job, "scheduled", scheduledAt);
    }, delay);
  }

  #armCatchUp(job: RegisteredJob): void {
    if (
      this.#closed
      || this.#suspended
      || !job.definition.enabled
      || !canLaunchPendingCatchUp(job)
      || job.pendingCatchUpAt === undefined
      || job.catchUpTimer !== undefined
    ) return;
    const rawDelay = this.#catchUpStagger(copyKey(job.definition.key));
    if (!Number.isFinite(rawDelay) || rawDelay < 0) throw new Error("Automation catch-up staggering must return a non-negative number of milliseconds.");
    const delay = boundedTimerDelay(rawDelay);
    job.catchUpTimer = this.#clock.setTimeout(() => {
      job.catchUpTimer = undefined;
      const current = this.#jobs.get(job.encodedKey);
      if (
        this.#closed
        || this.#suspended
        || current !== job
        || !job.definition.enabled
        || !canLaunchPendingCatchUp(job)
        || job.pendingCatchUpAt === undefined
      ) return;
      const scheduledAt = job.pendingCatchUpAt;
      job.pendingCatchUpAt = undefined;
      if (job.definition.schedule.kind === "at") job.atConsumed = true;
      void this.#requestRun(job, "resume", scheduledAt);
    }, delay);
  }

  #clearJobTimers(job: RegisteredJob): void {
    if (job.scheduleTimer !== undefined) this.#clock.clearTimeout(job.scheduleTimer);
    job.scheduleTimer = undefined;
    this.#clearCatchUpTimer(job);
  }

  #clearCatchUpTimer(job: RegisteredJob): void {
    if (job.catchUpTimer !== undefined) this.#clock.clearTimeout(job.catchUpTimer);
    job.catchUpTimer = undefined;
  }

  #cancelPending(
    job: RegisteredJob,
    notLaunchedReason: AmpleFileSchedulerNoLaunchReason,
    reason: string,
    shouldCancel: (pending: PendingRun) => boolean = () => true,
  ): void {
    const cancelled: PendingRun[] = [];
    const retained: PendingRun[] = [];
    for (const pending of this.#pending) {
      if (pending.registration === job.registration && shouldCancel(pending)) cancelled.push(pending);
      else retained.push(pending);
    }
    if (!cancelled.length) return;
    this.#pending.splice(0, this.#pending.length, ...retained);
    for (const pending of cancelled) {
      this.#busyKeys.delete(pending.encodedKey);
      void this.#finishWithoutLaunch(pending, "cancelled", notLaunchedReason, reason);
    }
  }

  #cancelAllPending(
    notLaunchedReason: AmpleFileSchedulerNoLaunchReason,
    reason: string,
    preserveCatchUp = false,
  ): void {
    for (const pending of this.#pending.splice(0)) {
      this.#busyKeys.delete(pending.encodedKey);
      const job = this.#jobs.get(pending.encodedKey);
      if (
        preserveCatchUp
        && pending.reason !== "manual"
        && job?.registration === pending.registration
        && scheduleCatchesUp(job.definition.schedule)
      ) {
        job.pendingCatchUpAt = job.pendingCatchUpAt === undefined
          ? pending.scheduledAt
          : Math.max(job.pendingCatchUpAt, pending.scheduledAt);
        if (job.definition.schedule.kind === "at") job.atConsumed = false;
      }
      void this.#finishWithoutLaunch(pending, "cancelled", notLaunchedReason, reason);
    }
  }

  #abortActive(job: RegisteredJob, reason: string): void {
    const active = this.#active.get(job.encodedKey);
    if (active?.registration === job.registration) active.controller.abort(reason);
  }

  #nextRunId(): string {
    const value = this.#createRunId();
    if (typeof value !== "string" || !value.trim() || value.length > maximumKeyPartLength) {
      throw new Error("Automation run ids must be non-empty strings of at most 200 characters.");
    }
    return value;
  }

  #now(): number {
    const value = this.#clock.now().getTime();
    if (!Number.isFinite(value)) throw new Error("Automation clock returned an invalid date.");
    return value;
  }

  #assertOpen(): void {
    if (this.#closed) throw new Error("AmpleFile automation service is closed.");
  }
}

export function ampleFileSchedulerCatchUpStagger(key: AmpleFileSchedulerJobKey): number {
  const normalized = normalizeKey(key);
  let value = 0;
  for (const character of `${normalized.ownerId}\0${normalized.jobId}`) {
    value = (value * 31 + character.charCodeAt(0)) >>> 0;
  }
  return 1_000 + (value % 30_000);
}

const systemSchedulerClock: AmpleFileSchedulerClock = {
  now: () => new Date(),
  setTimeout(callback, delayMs) {
    const handle = setTimeout(callback, delayMs);
    handle.unref?.();
    return handle;
  },
  clearTimeout(handle) {
    clearTimeout(handle as NodeJS.Timeout);
  },
};

function normalizeDefinition(definition: AmpleFileSchedulerJobDefinition): NormalizedSchedulerJobDefinition {
  if (!definition || typeof definition !== "object") throw new Error("Automation definition is required.");
  const key = normalizeKey(definition.key);
  if (typeof definition.enabled !== "boolean") throw new Error("Automation enabled state must be a boolean.");
  if (typeof definition.run !== "function") throw new Error("Automation run callback is required.");
  const schedule = normalizeSchedule(definition);
  const lastScheduledAt = definition.lastScheduledAt === undefined
    ? undefined
    : normalizedIsoTime(definition.lastScheduledAt, "Automation scheduling anchor");
  if (schedule.kind === "at" && lastScheduledAt !== undefined) {
    throw new Error("A one-time automation cannot carry an interval cadence anchor.");
  }
  return {
    key,
    schedule,
    enabled: definition.enabled,
    ...(lastScheduledAt === undefined ? {} : { lastScheduledAt }),
    run: definition.run,
  };
}

function normalizeSchedule(definition: AmpleFileSchedulerJobDefinition): AmpleFileSchedulerSchedule {
  if (definition.schedule !== undefined) {
    if (definition.intervalMinutes !== undefined || definition.catchUp !== undefined) {
      throw new Error("Automation schedule cannot be combined with the flat interval fields.");
    }
    if (definition.schedule.kind === "interval") {
      intervalMilliseconds(definition.schedule.intervalMinutes);
      if (definition.schedule.catchUp !== "none" && definition.schedule.catchUp !== "latest") {
        throw new Error('Automation catch-up policy must be "none" or "latest".');
      }
      return { ...definition.schedule };
    }
    if (definition.schedule.kind === "at") {
      if (definition.schedule.ifMissed !== "run" && definition.schedule.ifMissed !== "skip") {
        throw new Error('Automation one-time missed policy must be "run" or "skip".');
      }
      return {
        kind: "at",
        at: normalizedIsoTime(definition.schedule.at, "Automation one-time schedule"),
        ifMissed: definition.schedule.ifMissed,
      };
    }
    throw new Error("Automation schedule kind is unsupported.");
  }
  if (definition.intervalMinutes === undefined) throw new Error("Automation schedule is required.");
  intervalMilliseconds(definition.intervalMinutes);
  if (definition.catchUp !== "none" && definition.catchUp !== "latest") {
    throw new Error('Automation catch-up policy must be "none" or "latest".');
  }
  return { kind: "interval", intervalMinutes: definition.intervalMinutes, catchUp: definition.catchUp };
}

function normalizeKey(key: AmpleFileSchedulerJobKey): AmpleFileSchedulerJobKey {
  if (!key || typeof key !== "object") throw new Error("Automation key is required.");
  return {
    ownerId: keyPart(key.ownerId, "owner"),
    jobId: keyPart(key.jobId, "job"),
  };
}

function keyPart(value: unknown, label: string): string {
  if (typeof value !== "string" || !value.trim() || value.length > maximumKeyPartLength) {
    throw new Error(`Automation ${label} id must be a non-empty string of at most ${maximumKeyPartLength} characters.`);
  }
  return value;
}

function intervalMilliseconds(intervalMinutes: number): number {
  const milliseconds = intervalMinutes * 60_000;
  if (!Number.isFinite(intervalMinutes) || intervalMinutes <= 0 || !Number.isSafeInteger(milliseconds) || milliseconds < 1) {
    throw new Error("Automation interval must be a positive number of minutes resolving to a whole millisecond.");
  }
  return milliseconds;
}

function automationKey(key: AmpleFileSchedulerJobKey): string {
  const normalized = normalizeKey(key);
  return JSON.stringify([normalized.ownerId, normalized.jobId]);
}

function displayKey(key: AmpleFileSchedulerJobKey): string {
  return `${key.ownerId}/${key.jobId}`;
}

function copyKey(key: AmpleFileSchedulerJobKey): AmpleFileSchedulerJobKey {
  return { ownerId: key.ownerId, jobId: key.jobId };
}

function copyRunResult(result: AmpleFileSchedulerRunResult): AmpleFileSchedulerRunResult {
  return { ...result, key: copyKey(result.key) };
}

function copyResultCallbackError(error: AmpleFileSchedulerResultCallbackError): AmpleFileSchedulerResultCallbackError {
  return { ...error, key: copyKey(error.key) };
}

function positiveInteger(value: number, label: string): number {
  if (!Number.isSafeInteger(value) || value <= 0) throw new Error(`${label} must be a positive integer.`);
  return value;
}

function latestDueAt(firstDueAt: number, intervalMs: number, now: number): number {
  if (firstDueAt > now) return firstDueAt;
  return firstDueAt + Math.floor((now - firstDueAt) / intervalMs) * intervalMs;
}

function initialSchedule(
  definition: NormalizedSchedulerJobDefinition,
  now: number,
): { nextScheduledAt?: number; pendingCatchUpAt?: number; atConsumed: boolean } {
  if (definition.schedule.kind === "at") {
    const at = Date.parse(definition.schedule.at);
    if (at > now) return { nextScheduledAt: at, atConsumed: false };
    return definition.enabled && definition.schedule.ifMissed === "run"
      ? { pendingCatchUpAt: at, atConsumed: false }
      : { atConsumed: true };
  }
  const intervalMs = intervalMilliseconds(definition.schedule.intervalMinutes);
  if (definition.lastScheduledAt === undefined) return { nextScheduledAt: now + intervalMs, atConsumed: false };
  const firstDueAt = Date.parse(definition.lastScheduledAt) + intervalMs;
  if (firstDueAt > now) return { nextScheduledAt: firstDueAt, atConsumed: false };
  const latestDue = latestDueAt(firstDueAt, intervalMs, now);
  return {
    nextScheduledAt: latestDue + intervalMs,
    atConsumed: false,
    ...(definition.enabled && definition.schedule.catchUp === "latest" ? { pendingCatchUpAt: latestDue } : {}),
  };
}

function scheduleCatchesUp(schedule: AmpleFileSchedulerSchedule): boolean {
  return schedule.kind === "interval" ? schedule.catchUp === "latest" : schedule.ifMissed === "run";
}

/**
 * A one-time `ifMissed: skip` schedule normally has no catch-up. The sole
 * exception is an exact due occurrence held behind its own manual copy: that
 * pending instant is not a missed launch/wake slot, and run-now is specified
 * not to mutate it.
 */
function canLaunchPendingCatchUp(job: RegisteredJob): boolean {
  return scheduleCatchesUp(job.definition.schedule)
    || (job.definition.schedule.kind === "at" && job.pendingCatchUpAt !== undefined);
}

function schedulesEqual(left: AmpleFileSchedulerSchedule, right: AmpleFileSchedulerSchedule): boolean {
  if (left.kind !== right.kind) return false;
  return left.kind === "interval" && right.kind === "interval"
    ? left.intervalMinutes === right.intervalMinutes && left.catchUp === right.catchUp
    : left.kind === "at" && right.kind === "at" && left.at === right.at && left.ifMissed === right.ifMissed;
}

function boundedTimerDelay(value: number): number {
  return Math.min(maximumTimerDelayMs, Math.max(0, Math.ceil(value)));
}

function isoTime(value: number): string {
  return new Date(value).toISOString();
}

function normalizedIsoTime(value: unknown, label: string): string {
  if (typeof value !== "string" || !value.trim()) throw new Error(`${label} must be an ISO date string.`);
  const time = Date.parse(value);
  if (!Number.isFinite(time)) throw new Error(`${label} must be an ISO date string.`);
  return isoTime(time);
}

/**
 * Error text for a durable receipt: well-formed (a lone surrogate becomes
 * U+FFFD, and the cut never splits a pair, so the receipt always persists)
 * and at most `ampleFileSchedulerMaxErrorLength` characters.
 */
function boundedError(error: unknown): string {
  const message = (error instanceof Error ? error.message : String(error ?? "Automation run failed."))
    .replace(/[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/g, "\uFFFD");
  let bounded = message.slice(0, ampleFileSchedulerMaxErrorLength);
  if (/[\uD800-\uDBFF]$/.test(bounded)) bounded = bounded.slice(0, -1);
  return bounded.trim() ? bounded : "Automation run failed.";
}
