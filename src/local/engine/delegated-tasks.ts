import { setTimeout as delay } from "node:timers/promises";
import { activeChild } from "../../shared/chat-child.js";
import type { AmpleFileDurableTurnUsage } from "../agent/turn-store.js";
import type { EngineChildRecord } from "../requests/request-records.js";
import { runHistory, type EngineConnection } from "./engine-rpc.js";
import { EngineRun, EngineTurn } from "./engine-turn.js";

export interface ChildAdmission extends Omit<EngineChildRecord, "status" | "summary"> {
  parentMessageId: string;
  parentTaskId?: string;
  assignment: string;
}

export interface DelegationHost {
  canRun(taskId: string, wake: boolean): boolean;
  /** The parent and returned task ids belong to AmpleFile. The admission carries T3's ids. */
  reserve(parentTaskId: string, child: ChildAdmission): Promise<string>;
  observe(taskId: string, status: EngineChildRecord["status"], model: string, summary: string, usage?: AmpleFileDurableTurnUsage): Promise<void>;
}

export function outstanding(status: EngineChildRecord["status"]) {
  return activeChild(status) || status === "idle";
}

/** Read the engine's record of this specific task. A follow-up can reuse a child thread. */
export async function readDelegatedOutcome(rpc: EngineConnection, child: Pick<ChildAdmission, "taskId" | "threadId" | "parentThreadId">, cwd?: string) {
  const parent = await rpc.call<any>("orchestration.getThreadProjection", { threadId: child.parentThreadId, childTaskId: child.taskId });
  const task = parent.subagents.find((row: any) => row.id === child.taskId && row.childThreadId === child.threadId && row.origin === "app_owned");
  if (!task) return;
  const status: EngineChildRecord["status"] = task.status;
  const model: string = task.executedModel || task.model;
  if (outstanding(status)) {
    // The provider can request input while its delegated task still reports running.
    const projection = await rpc.call<any>("orchestration.getThreadProjection", { threadId: child.threadId }).catch(() => null);
    const question = projection?.runtimeRequests?.some((r: any) => r.kind === "user_input" && r.status === "pending");
    return { status: question ? "waiting" as const : status, model, summary: "", files: [], question: Boolean(question) };
  }
  const projection = await rpc.call<any>("orchestration.getThreadProjection", { threadId: child.threadId });
  const run = projection.runs.find((row: any) => row.delegatedTaskId === task.id)
    ?? (projection.thread.forkedFrom?.nodeId === task.id
      ? projection.runs.find((row: any) => row.ordinal === 1 && !row.delegatedTaskId) : undefined);
  const record = run && new EngineRun(run.userMessageId);
  const edits = cwd && new EngineTurn(cwd);
  if (record) {
    record.update("run.updated", run);
    for (const row of projection.providerTurns) record.update("provider-turn.updated", row);
    if (edits) {
      const history = await runHistory(rpc, child.threadId, { projection, historyCursor: projection.historyCursor,
        hasMoreHistory: Boolean(projection.historyCursor) }, run.id, run.userMessageId);
      for (const item of history.items) if (item.type === "file_change") edits.apply(item);
    }
  }
  const usage: AmpleFileDurableTurnUsage | undefined = record?.usage() ?? undefined;
  const summary = task.result || (status === "completed" ? "Finished without a result summary."
    : status === "cancelled" ? "Stopped." : status === "interrupted" ? "Interrupted." : record?.failure.message || "The delegated task failed.");
  return { status, model: task.executedModel || usage?.modelId || model, summary, usage,
    files: edits ? edits.takeWrittenFiles() : [] };
}

/** One host turn owns admission and observation for its entire engine subtree. */
export class DelegatedTasks {
  private readonly tasks = new Map<string, ChildAdmission & { localTaskId: string }>();
  private readonly pending = new Set<string>();
  private readonly attention = new Map<string, string>();
  private timer?: NodeJS.Timeout;
  private reading?: Promise<void>;
  private closing = false;
  private draining = false;

  constructor(private readonly rpc: () => EngineConnection, private readonly host: DelegationHost,
    private readonly cwd: string, private readonly fileWritten: (path: string) => Promise<void>,
    private readonly changed: () => void) {}

  owns(threadId: string, ids: string[], wake: boolean) {
    return ids.every(id => {
      const task = this.tasks.get(id);
      return task && this.host.canRun(id, wake) && (wake ? task.parentThreadId === threadId : task.threadId === threadId && this.pending.has(id));
    });
  }

  parentTaskId(threadId: string, nodeId?: string) {
    if (!nodeId || !this.pending.has(nodeId)) return;
    const child = this.tasks.get(nodeId);
    return child?.threadId === threadId ? child.localTaskId : undefined;
  }

  async reserve(parentTaskId: string, child: ChildAdmission) {
    if (this.closing) throw new Error("The parent turn is ending.");
    const localTaskId = await this.host.reserve(parentTaskId, child);
    if (!this.tasks.has(child.taskId)) {
      this.tasks.set(child.taskId, { ...child, localTaskId });
      this.pending.add(child.taskId);
      this.schedule();
    }
  }

  private schedule() {
    if (this.timer || this.closing || this.draining || !this.pending.size) return;
    this.timer = setTimeout(() => {
      this.timer = undefined;
      this.reading = this.refresh(false).catch(() => { /* Replay the observation at the next read. */ })
        .finally(() => { this.reading = undefined; this.schedule(); });
    }, 750);
    this.timer.unref();
  }

  private async refresh(final: boolean) {
    for (const id of [...this.pending]) {
      const child = this.tasks.get(id)!;
      const seen = await readDelegatedOutcome(this.rpc(), child, this.cwd);
      if (!seen && !final) continue;
      const status = seen?.status ?? "failed";
      for (const file of seen?.files ?? []) await this.fileWritten(file);
      await this.host.observe(id, status, seen?.model ?? child.model, seen?.summary ?? "The engine did not start this task.", seen?.usage);
      const presentation = [status, seen?.model, seen?.question].join("|");
      if (presentation !== this.attention.get(id)) {
        this.attention.set(id, presentation);
        this.changed();
      }
      if (!outstanding(status)) this.pending.delete(id);
    }
  }

  get hasChildren() { return this.tasks.size > 0; }

  async drain() {
    this.draining = true;
    clearTimeout(this.timer);
    await this.reading;
    while (this.pending.size) {
      await this.refresh(true);
      if (this.pending.size) await delay(250);
    }
  }

  async close() {
    this.closing = true;
    clearTimeout(this.timer);
    await this.reading;
    const outcomes = await Promise.allSettled([...this.pending].map(id =>
      this.host.observe(id, "interrupted", this.tasks.get(id)!.model, "The engine connection ended before this task settled.")));
    for (const outcome of outcomes) if (outcome.status === "rejected") console.warn("Could not record interrupted delegation", outcome.reason);
    this.pending.clear();
  }
}
