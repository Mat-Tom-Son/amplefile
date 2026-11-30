// A bounded, read-only view of the JSONL transcript, shared by indexing and recall.
import { constants, type Stats } from "node:fs";
import { lstat, open } from "node:fs/promises";
import { untitledConversationTitle } from "../../shared/chat-title.js";
import { conversationFileIdentity, generatedConversationTitle, manualConversationTitle, parseChatMessage, type ChatMessage } from "../agent/chat-store.js";

export const indexChatIdentity = (info: Stats) => JSON.stringify(conversationFileIdentity(info));

export async function readIndexChat(path: string, visit: (messages: ChatMessage[]) => boolean | Promise<boolean>) {
  const file = await open(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK).catch(() => null);
  if (!file) return null;
  try {
    const info = await file.stat().catch(() => null);
    if (!info?.isFile()) return null;
    const end = Math.min(info.size, 16 * 1024 * 1024);
    const block = Buffer.allocUnsafe(16 * 1024);
    let parts: Buffer[] = [];
    let lineStart = 0;
    let seen = 0;
    let truncated = end < info.size;
    let authored = false;
    let manual: string | null = null;
    let generated: string | null = null;
    for (let offset = 0; offset < end;) {
      const bytesRead = (await file.read(block, 0, Math.min(block.length, end - offset), offset).catch(() => null))?.bytesRead;
      if (!bytesRead) return null;
      const bytes = block.subarray(0, bytesRead);
      const batch: ChatMessage[] = [];
      let stopped = false;
      for (let at = 0; at < bytes.length;) {
        const newline = bytes.indexOf(10, at);
        const next = newline < 0 ? bytes.length : newline;
        if (seen + batch.length >= 5_000) {
          stopped = bytes.subarray(at).some(byte => byte !== 10 && byte !== 13 && byte !== 32 && byte !== 9);
          break;
        }
        if (offset + next - lineStart > 512 * 1024) {
          // Drop this record without buffering its remainder; later whole messages still fit.
          truncated = true;
          parts = [];
          if (newline >= 0) { seen++; lineStart = offset + next + 1; }
          at = next + 1;
          continue;
        }
        parts.push(bytes.subarray(at, next));
        if (newline >= 0 || offset + next === info.size) {
          const line = parts.length === 1 ? parts[0]! : Buffer.concat(parts);
          const raw = line.toString("utf8");
          const message = parseChatMessage(raw, "index");
          if (message) batch.push(message);
          else if (raw.trim()) truncated = true;
          parts = [];
          lineStart = offset + next + 1;
        } else parts[parts.length - 1] = Buffer.from(parts[parts.length - 1]!);
        at = next + 1;
      }
      manual = manualConversationTitle(batch, seen === 0) ?? manual;
      generated = generatedConversationTitle(batch) ?? generated;
      authored ||= batch.some(message => message.role !== "system");
      seen += batch.length;
      if (!await visit(batch)) return null;
      if (stopped) { truncated = true; break; }
      offset += bytesRead;
    }
    const identity = indexChatIdentity(info);
    const current = await lstat(path).catch(() => null);
    if (!current?.isFile() || indexChatIdentity(current) !== identity) return null;
    return { identity, title: manual ?? generated ?? untitledConversationTitle, authored, truncated };
  } finally {
    await file.close();
  }
}
