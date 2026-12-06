
import { isAbsolute,} from "node:path";
import { containsReservedConnectedFolderPathSegment } from "../connected-folder-path-policy.js";
import {
  maxAssistantPresentationSegments,
  maxChatToolEditDiffBytes,
  type AssistantPresentation,
  type AssistantPresentationSegment,
  type ChatToolEdit,
  type ChatToolImage,
} from "../../shared/chat-presentation.js";

/** Bad optional metadata is discarded without losing a historical message. */
export function parseAssistantPresentation(value: unknown, content: string): AssistantPresentation | undefined {
  if (!isRecord(value) || value.version !== 1 || typeof value.truncated !== "boolean"
    || !Array.isArray(value.segments) || !value.segments.length || value.segments.length > maxAssistantPresentationSegments) return undefined;
  const segments: AssistantPresentationSegment[] = [];
  let offset = 0;
  for (const candidate of value.segments) {
    if (!isRecord(candidate) || !Number.isSafeInteger(candidate.start) || !Number.isSafeInteger(candidate.end)
      || candidate.start !== offset || (candidate.end as number) <= offset || (candidate.end as number) > content.length
      || (candidate.kind !== "progress" && candidate.kind !== "final" && candidate.kind !== "command")) return undefined;
    if (segments.length && content.slice(offset - 2, offset) !== "\n\n") return undefined;
    if (!content.slice(offset, candidate.end as number).trim()) return undefined;
    if (segments.some((segment) => segment.kind === "final")) return undefined;
    if (candidate.order !== undefined && (!Number.isSafeInteger(candidate.order) || (candidate.order as number) < 0
      || segments.some((segment) => segment.order !== undefined && segment.order >= (candidate.order as number)))) return undefined;
    segments.push({ start: offset, end: candidate.end as number, kind: candidate.kind,
      ...(candidate.order === undefined ? {} : { order: candidate.order as number }) });
    offset = (candidate.end as number) + 2;
  }
  const end = segments.at(-1)!.end;
  if ((!value.truncated && end !== content.length) || (value.truncated && (end >= content.length || segments.at(-1)?.kind === "final"))) return undefined;
  return { version: 1, segments, truncated: value.truncated };
}

/** The picture a completed generate_image step made, from its tool details or a stored log. */
export function parseChatToolImage(value: unknown): ChatToolImage | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
  const record = value as Record<string, unknown>;
  const id = record.id ?? record.imageId;
  const name = record.name;
  const mimeType = record.mimeType;
  if (typeof id !== "string" || !/^[0-9a-f]{32}$/.test(id)) return undefined;
  if (typeof name !== "string" || !name.trim() || name.length > 200 || /[\\/\u0000-\u001f]/.test(name)) return undefined;
  if (typeof mimeType !== "string" || !/^image\/(png|jpeg|webp|gif)$/.test(mimeType)) return undefined;
  const size = (value: unknown) => (typeof value === "number" && Number.isInteger(value) && value > 0 && value <= 100_000 ? value : undefined);
  const path = typeof record.path === "string" && record.path && !record.path.startsWith("/") && !record.path.split("/").includes("..") && record.path.length <= 4096 ? record.path : undefined;
  const width = size(record.width);
  const height = size(record.height);
  return { id, name, mimeType, ...(width ? { width } : {}), ...(height ? { height } : {}), ...(path ? { path } : {}) };
}

export function parseChatToolEdit(value: unknown): ChatToolEdit | undefined {
  if (!isRecord(value) || !isPortableEditPath(value.path) || typeof value.diff !== "string" || !value.diff.length
    || value.diff.length > maxChatToolEditDiffBytes || Buffer.byteLength(value.diff, "utf8") > maxChatToolEditDiffBytes || typeof value.truncated !== "boolean"
    || (value.firstChangedLine !== undefined && (!Number.isSafeInteger(value.firstChangedLine) || (value.firstChangedLine as number) < 1))) return undefined;
  return {
    path: value.path,
    diff: value.diff,
    ...(value.firstChangedLine === undefined ? {} : { firstChangedLine: value.firstChangedLine as number }),
    truncated: value.truncated,
  };
}

export function isPortableEditPath(value: unknown): value is string {
  return typeof value === "string" && value.length > 0 && value.length <= 4_096
    && !isAbsolute(value) && !/[\u0000-\u001f\u007f\\:]/u.test(value)
    && !containsReservedConnectedFolderPathSegment(value)
    && value.split("/").every((segment) => segment.length > 0 && segment !== "." && segment !== "..");
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}
