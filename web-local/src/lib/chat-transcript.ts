import type { ChatMessage } from "../types";
import { api, ApiError } from "./api";

export function visibleChatMessage(message: ChatMessage) {
  return message.kind === "context_compaction" || message.role !== "system" && (!message.kind || message.kind === "assistant_continuation");
}

interface Page {
  messages: Array<ChatMessage & { byteOffset?: number }>;
  before: number | null;
  transcriptRevision: string | null;
}

export interface ChatTranscript extends Page { path: string; pages: number }

async function earlierPage(view: ChatTranscript): Promise<ChatTranscript> {
  if (view.before == null || !view.transcriptRevision) return view;
  const query = new URLSearchParams({ page: String(view.before), at: view.transcriptRevision });
  const page = await api<Page>(`${view.path}?${query}`);
  return { ...page, path: view.path, pages: view.pages + 1, messages: [...page.messages, ...view.messages] };
}

/** Revalidate only the pages the reader opened. A stale cursor starts over at the latest revision. */
export async function readChatTranscript(path: string, current: ChatTranscript | null, earlier = false): Promise<ChatTranscript> {
  const previous = current?.path === path ? current : null;
  if (earlier && previous) {
    try { return await earlierPage(previous); }
    catch (error) { if (!(error instanceof ApiError && error.status === 409)) throw error; }
  }
  const query = new URLSearchParams({ page: "latest" });
  if (previous?.transcriptRevision && !earlier) query.set("revision", previous.transcriptRevision);
  const page = await api<Page & { unchanged?: boolean }>(`${path}?${query}`);
  if (page.unchanged && previous && page.transcriptRevision === previous.transcriptRevision) return previous;
  let view = { ...page, path, pages: 1 };
  if (previous && (previous.pages > 1 || earlier)) {
    const first = previous.messages.find(message => message.role !== "system" || message.kind === "context_compaction");
    const depth = previous.pages;
    while (view.before != null && first && !view.messages.some(message => message.id === first.id) &&
      (view.pages <= depth || first.byteOffset !== undefined && view.before > first.byteOffset)) {
      view = await earlierPage(view);
    }
    const index = view.messages.findIndex(message => message.id === first?.id);
    const offset = view.messages[index]?.byteOffset;
    if (index > 0 && offset !== undefined) {
      view = { ...view, before: offset, messages: view.messages.slice(index) };
    }
    if (earlier) return earlierPage(view);
  }
  return view;
}
