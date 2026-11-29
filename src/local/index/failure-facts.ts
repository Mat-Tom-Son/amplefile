/**
 * What the index's helper processes (the reader and the embedder's worker)
 * may say about a failure: a fixed message chosen by a code, and a few facts
 * that can never carry a document's content, a file's name, a path, or
 * control characters. A parser's or a library's own message is never passed
 * on: it can quote the bytes it failed on. Facts are checked where they are
 * made and again where they are read, so a helper that sends anything else
 * is not believed. It imports nothing of the app's own.
 */

export interface FailureFacts {
  /** A system error code (`ENOENT`, `EACCES`). */
  errno?: string;
  /** The class of the error (`TypeError`, `InvalidPDFException`). */
  errorName?: string;
  /** A module of the app's own packages that could not be loaded (`tesseract.js-core/tesseract-core-simd`). */
  module?: string;
  /** What became of a recognition thread. */
  thread?: "not started" | "not yet online" | "online" | "failed" | "ended";
  /** A thread's or a process's exit code. */
  exitCode?: number;
  /** A time limit, in seconds. */
  seconds?: number;
}

/** The index reader's failures, by code: the only words the host says about them. */
export const readerFailureMessages = {
  "pdf-password": "The PDF needs a password.",
  "pdf-unreadable": "PDF.js could not read the file.",
  "pdf-text-slow": "Reading the PDF's text took too long.",
  "picture-unknown": "Not a picture this reader decodes.",
  "picture-too-many-pixels": "The picture has more pixels than the reader decodes.",
  "picture-undecodable": "The picture could not be decoded.",
  "picture-bad-size": "The picture decoded to an unexpected size.",
  "out-of-memory": "The file needed more memory than the reader may use.",
  "copy-gone": "The copy of the file is gone.",
  "copy-refused": "The reader may not read that copy.",
  "no-bytes": "No bytes were given.",
  "recognition-start": "Text recognition could not start.",
  "recognition-failed": "Text recognition failed on this file.",
  "reader-error": "The index reader failed.",
} as const;
export type ReaderFailureCode = keyof typeof readerFailureMessages;

/** A reader failure's words: its code's fixed message (an unknown code is the reader's own failure) and its checked facts. */
export function readerFailureText(code: unknown, facts: unknown): string {
  const known = typeof code === "string" && Object.hasOwn(readerFailureMessages, code) ? code as ReaderFailureCode : "reader-error";
  return failureText(readerFailureMessages[known], checkedFacts(facts));
}

const errnoPattern = /^E[A-Z0-9]{1,24}$/u;
// Names classes give themselves in code; never words of a document.
const errorNamePattern = /^[A-Z][A-Za-z]{1,48}(?:Error|Exception)$|^Error$/u;
// Only the app's own packages, by package-relative name: never a path.
const modulePattern = /^(?:tesseract\.js|tesseract\.js-core|@tesseract\.js-data\/(?:eng|spa|deu|jpn)|pdfjs-dist|@napi-rs\/canvas|node-llama-cpp|@node-llama-cpp\/[a-z0-9-]{1,40})(?:\/[A-Za-z0-9_-]{1,60}(?:\.[a-z]{1,8})?){0,4}$/u;
const threadStates = new Set(["not started", "not yet online", "online", "failed", "ended"]);

/** The facts of an error that may be said about it; anything else in it is left out. */
export function errorFacts(error: unknown): FailureFacts {
  const facts: FailureFacts = {};
  if (!error || typeof error !== "object") return facts;
  const value = error as { code?: unknown; name?: unknown; message?: unknown };
  if (typeof value.code === "string" && errnoPattern.test(value.code)) facts.errno = value.code;
  if (typeof value.name === "string" && errorNamePattern.test(value.name)) facts.errorName = value.name;
  const missing = typeof value.message === "string" ? /^Cannot find module '([^'\n]{1,200})'/u.exec(value.message) : null;
  if (missing && modulePattern.test(missing[1]!)) facts.module = missing[1];
  return facts;
}

/** Facts as received from another process: each kept only if it is one of the safe forms. */
export function checkedFacts(raw: unknown): FailureFacts {
  const facts: FailureFacts = {};
  if (!raw || typeof raw !== "object") return facts;
  const value = raw as Record<string, unknown>;
  if (typeof value.errno === "string" && errnoPattern.test(value.errno)) facts.errno = value.errno;
  if (typeof value.errorName === "string" && errorNamePattern.test(value.errorName)) facts.errorName = value.errorName;
  if (typeof value.module === "string" && modulePattern.test(value.module)) facts.module = value.module;
  if (typeof value.thread === "string" && threadStates.has(value.thread)) facts.thread = value.thread as FailureFacts["thread"];
  if (typeof value.exitCode === "number" && Number.isInteger(value.exitCode) && Math.abs(value.exitCode) < 1_000) facts.exitCode = value.exitCode;
  if (typeof value.seconds === "number" && Number.isInteger(value.seconds) && value.seconds >= 0 && value.seconds < 100_000) facts.seconds = value.seconds;
  return facts;
}

/** A fixed message and its checked facts, in words: `Text recognition could not start (module: …; thread: failed).` */
export function failureText(message: string, facts: FailureFacts = {}): string {
  const checked = checkedFacts(facts);
  const parts = [
    checked.module ? `module: ${checked.module}` : "",
    checked.errno ? `error: ${checked.errno}` : "",
    checked.errorName ? `error: ${checked.errorName}` : "",
    checked.thread ? `thread: ${checked.thread}${checked.exitCode !== undefined ? `, exit code ${checked.exitCode}` : ""}` : checked.exitCode !== undefined ? `exit code ${checked.exitCode}` : "",
    checked.seconds !== undefined ? `after ${checked.seconds} s` : "",
  ].filter(Boolean);
  const base = message.replace(/\.$/u, "");
  return parts.length ? `${base} (${parts.join("; ")}).` : `${base}.`;
}
