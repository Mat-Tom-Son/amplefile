import { constants } from "node:fs";
import { open, type FileHandle } from "node:fs/promises";
import { join } from "node:path";
import { untitledConversationTitle } from "../shared/chat-title.js";
import { conversationsDir, generatedConversationTitle, isValidConversationId, manualConversationTitle, parseChatMessage, type ChatMessage } from "./agent/chat-store.js";
import { fileChangeIdentity } from "./file-version.js";
import { ordinaryDirectoryRoot, ordinaryPathOpenFlag } from "./ordinary-directory.js";
import { searchDirectoryPage } from "./search-directory.js";

interface TranscriptPosition {
  id: string;
  revision: string;
  offset: number;
  lineStart: number;
  authored: boolean;
  first: boolean;
  manual: string | null;
  generated: string | null;
  title: string | null;
}
export interface ChatSearchPosition { after: string | null; current: TranscriptPosition | null; }

const maxRecordBytes = 16 * 1024 * 1024;

/** A record that spans a block or a page is read from its start once its boundary is known. */
async function readRecord(file: FileHandle, block: Buffer, blockStart: number, from: number, to: number) {
  if (to - from > maxRecordBytes) return null;
  if (from >= blockStart) return block.toString("utf8", from - blockStart, to - blockStart);
  const bytes = Buffer.allocUnsafe(to - from);
  let offset = 0;
  while (offset < bytes.length) {
    const { bytesRead } = await file.read(bytes, offset, bytes.length - offset, from + offset);
    if (!bytesRead) throw new Error("The Chat changed during search.");
    offset += bytesRead;
  }
  return bytes.toString("utf8");
}

/** Discover titles and authored Chats first, then return their matching messages in transcript order. */
export async function searchChatTranscripts(root: string, position: ChatSearchPosition, options: {
  maxFiles: number; maxBytes: number; signal?: AbortSignal;
  visit(id: string, title: string, message: ChatMessage): "continue" | "stop" | "retry";
}) {
  let scanned = 0;
  let changed = 0;
  let unreadable = 0;
  const result = (done: boolean) => ({ done, scanned, changed, unreadable });
  const block = Buffer.allocUnsafe(64 * 1024);
  const after = position.after;
  const held = position.current?.id;
  let dir;
  let listing;
  try {
    dir = conversationsDir(await ordinaryDirectoryRoot(root));
    listing = await searchDirectoryPage(dir, Math.min(options.maxFiles, 1024), entry => {
      const id = entry.name.slice(0, -6);
      return entry.isFile() && entry.name.endsWith(".jsonl") && isValidConversationId(id) && (held ? id >= held : after === null || id > after);
    }, (a, b) => {
      const left = a.name.slice(0, -6), right = b.name.slice(0, -6);
      return left < right ? -1 : left > right ? 1 : 0;
    }, options.signal);
  } catch (error) {
    options.signal?.throwIfAborted();
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") unreadable++;
    else if (position.current) changed++;
    return result(true);
  }
  const ids = listing.entries.map(entry => entry.name.slice(0, -6));
  if (held && ids[0] !== held) { changed++; position.after = held; position.current = null; }
  for (const id of ids) {
    if (scanned >= options.maxBytes) return result(false);
    const path = join(dir, id + ".jsonl");
    let file;
    try {
      file = await open(path, constants.O_RDONLY | constants.O_NONBLOCK | ordinaryPathOpenFlag);
      const info = await file.stat({ bigint: true });
      if (!info.isFile()) throw new Error("The Chat is unavailable.");
      const revision = fileChangeIdentity(info);
      const current = position.current ??= { id, revision, offset: 0, lineStart: 0, first: true, authored: false, manual: null, generated: null, title: null };
      if (current.revision !== revision) changed++;
      else {
        const end = Number(info.size);
        while (current.offset < end && scanned < options.maxBytes) {
          options.signal?.throwIfAborted();
          const start = current.offset;
          const { bytesRead } = await file.read(block, 0, Math.min(block.length, end - start, options.maxBytes - scanned), start);
          if (!bytesRead) throw new Error("The Chat changed during search.");
          const bytes = block.subarray(0, bytesRead);
          scanned += bytesRead;
          while (current.offset < start + bytesRead) {
            const newline = bytes.indexOf(10, current.offset - start);
            const to = start + (newline < 0 ? bytesRead : newline);
            current.offset = to + (newline < 0 ? 0 : 1);
            if (newline < 0 && to !== end) break;
            const raw = await readRecord(file, bytes, start, current.lineStart, to);
            const message = raw && parseChatMessage(raw, "index");
            if (current.title === null) {
              if (!message) { if (raw === null || raw.trim()) unreadable++; }
              else {
                current.manual = manualConversationTitle([message], current.first) ?? current.manual;
                current.generated = generatedConversationTitle([message]) ?? current.generated;
                current.authored ||= message.role !== "system";
                current.first = false;
              }
            } else if (message && !message.kind) {
              const action = options.visit(id, current.title, message);
              if (action === "retry") { current.offset = current.lineStart; return result(false); }
              if (action === "stop" && current.offset < end) { current.lineStart = current.offset; return result(false); }
              if (action === "stop") { position.after = id; position.current = null; return result(id === ids.at(-1) && !listing.more); }
            }
            current.lineStart = current.offset;
          }
          if (current.offset === end && current.title === null && current.authored) {
            current.title = current.manual ?? current.generated ?? untitledConversationTitle;
            current.offset = current.lineStart = 0;
          }
        }
        if (current.offset < end) return result(false);
      }
    } catch (error) {
      options.signal?.throwIfAborted();
      if ((error as NodeJS.ErrnoException).code === "ENOENT") changed++; else unreadable++;
    } finally { await file?.close(); }
    position.after = id;
    position.current = null;
  }
  return result(!listing.more);
}
