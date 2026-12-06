// Private engine-to-host bookkeeping. Never registered as a model tool.
import { callAmpleFileHost } from "../AmpleFileHost.ts";
import type { OrchestrationV2AppThread, OrchestrationV2Run, OrchestrationV2Subagent } from "@t3tools/contracts";
import * as Effect from "effect/Effect";

function hostCall(threadId: string, method: string, params: unknown) {
  return callAmpleFileHost(threadId, method, params).pipe(
    Effect.filterOrFail(result => result.recorded === true, () => "The owning Chat is unavailable."),
    Effect.asVoid,
  );
}

// T3 tags follow-up runs. The first run belongs to the node the child forked from.
export const delegatedRunTaskId = (thread: OrchestrationV2AppThread, run: OrchestrationV2Run) =>
  run.delegatedTaskId ?? (thread.lineage.relationshipToParent === "subagent" && thread.forkedFrom?.type === "node"
    ? thread.forkedFrom.nodeId : undefined);

export class DelegationReservationError extends Error {}

export const reserveChild = (task: OrchestrationV2Subagent, parentMessageId: string, parentTaskId?: string) =>
  hostCall(task.threadId, "delegation/reserve", {
    parentMessageId, parentTaskId, parentThreadId: task.threadId, taskId: task.id, threadId: task.childThreadId,
    title: (task.title || task.prompt || "Subagent").slice(0, 200), harness: task.providerInstanceId,
    model: task.model, assignment: task.prompt,
  }).pipe(Effect.mapError(message => new DelegationReservationError(message)));

export const checkChildRun = (threadId: string, taskIds: readonly string[], wake: boolean) =>
  hostCall(threadId, "delegation/active", { taskIds, wake });
