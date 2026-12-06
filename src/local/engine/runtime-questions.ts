import { randomUUID } from "node:crypto";
import { runtimeAnswer, runtimeOptionValue, type RuntimeQuestion } from "../../shared/runtime-question.js";
import type { EngineConnection } from "./engine-rpc.js";

/** Join T3's capability and question fields. Either row can arrive first. */
export function pendingRuntimeQuestions(requests: readonly any[], items: Iterable<any>, includeMessage = false): RuntimeQuestion[] {
  if (!requests.length) return [];
  const fields = new Map<string, RuntimeQuestion["questions"]>();
  for (const item of items) {
    if (item.type === "user_input_request") fields.set(item.requestId, item.questions);
  }
  return requests.flatMap(request => {
    const capability = request.responseCapability?.type;
    const questions = fields.get(request.id);
    return request.kind === "user_input" && request.status === "pending" && questions?.length &&
      (capability === "live" || includeMessage && capability === "message") ? [{ requestId: request.id, questions }] : [];
  });
}

export function questionUnavailable() {
  return Object.assign(new Error("This question needs a current answer."), { statusCode: 409 });
}

export async function respondToRuntimeQuestion(rpc: EngineConnection, threadId: string, question: RuntimeQuestion, answers: unknown) {
  if (!answers || typeof answers !== "object" || Array.isArray(answers)) throw questionUnavailable();
  const values = answers as Record<string, unknown>;
  if (Object.keys(values).some(id => !question.questions.some(field => field.id === id))) throw questionUnavailable();
  for (const field of question.questions) {
    if (!Object.hasOwn(values, field.id)) {
      if (field.required === false) continue;
      throw questionUnavailable();
    }
    const value = values[field.id];
    if (typeof value === "string") {
      if (!field.multiSelect && field.options.some(option => runtimeOptionValue(option) === value)) continue;
      if (runtimeAnswer(field, value) === value) continue;
    } else if (field.multiSelect && Array.isArray(value) && value.every(item => typeof item === "string") &&
      Array.isArray(runtimeAnswer(field, value))) continue;
    throw questionUnavailable();
  }
  await rpc.call("orchestration.dispatchCommand", { type: "runtime-request.respond", commandId: randomUUID(), threadId,
    requestId: question.requestId, answers });
}
