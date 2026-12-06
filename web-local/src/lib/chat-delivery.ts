import type { ChatMessage } from "../types";
import { api } from "./api";

export function clientTurnIdentity(prefix: "request" | "message" | "chat"): string {
  const value = globalThis.crypto?.randomUUID?.() ?? `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
  return `${prefix}-${value}`;
}

export function messageIdentity() {
  return { requestId: clientTurnIdentity("request"), userMessageId: clientTurnIdentity("message") };
}

/** Steering always names the specific running turn and sends text alone. */
export function steerChat(conversationId: string, turnId: string, content: string, identity: ReturnType<typeof messageIdentity>, connectedFolderId?: string) {
  const path = connectedFolderId
    ? `/api/connected-folders/${encodeURIComponent(connectedFolderId)}/conversations/${encodeURIComponent(conversationId)}/messages`
    : "/api/amplefile-agent/messages";
  return api<{ message: ChatMessage }>(path, {
    method: "POST", idempotent: true,
    body: { ...identity, content, turnId, delivery: "steer", ...(!connectedFolderId && { conversationId }) },
  });
}
