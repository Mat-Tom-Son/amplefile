/**
 * What the index's helper processes (the reader and the embedder's worker)
 * may say about a failure: a fixed message chosen by a code, and a few facts,
 * each one of a closed list of values or a whole number in a range. No string
 * of any other shape crosses from a helper: a parser's or a library's own
 * message can quote the bytes it failed on, a file's name, or a path. Facts
 * are chosen where they are made and checked again where they are read, so a
 * helper that sends anything else is not believed. It imports nothing of the
 * app's own.
 */

/** System error codes that may be said. */
const errnoCodes = ["ENOENT", "ENOTDIR", "EISDIR", "EACCES", "EPERM", "EROFS", "ELOOP", "EMFILE", "ENFILE", "ENOMEM", "ENOSPC", "EDQUOT", "EIO", "EBUSY", "EAGAIN", "ETIMEDOUT", "EINVAL", "EEXIST", "MODULE_NOT_FOUND", "ERR_MODULE_NOT_FOUND", "ERR_WORKER_INIT_FAILED", "ERR_WORKER_OUT_OF_MEMORY", "ERR_DLOPEN_FAILED"] as const;
/** Error classes that may be said: JavaScript's own, PDF.js's, and Node's. */
const errorNames = ["Error", "TypeError", "RangeError", "SyntaxError", "ReferenceError", "EvalError", "URIError", "AggregateError", "AbortError", "InvalidPDFException", "MissingPDFException", "UnexpectedResponseException", "UnknownErrorException", "PasswordException", "FormatError", "AbortException", "ResponseException"] as const;
/** Modules of the app's own packages whose failure to load may be said, by their package-relative name. */
const moduleNames = [
  "tesseract.js", "tesseract.js-core", "wasm-feature-detect", "regenerator-runtime/runtime", "bmp-js", "is-url",
  "tesseract.js-core/tesseract-core", "tesseract.js-core/tesseract-core-simd", "tesseract.js-core/tesseract-core-relaxedsimd",
  "tesseract.js-core/tesseract-core-lstm", "tesseract.js-core/tesseract-core-simd-lstm", "tesseract.js-core/tesseract-core-relaxedsimd-lstm",
  "@tesseract.js-data/eng", "@tesseract.js-data/spa", "@tesseract.js-data/deu", "@tesseract.js-data/jpn",
  "pdfjs-dist", "pdfjs-dist/legacy/build/pdf.mjs", "@napi-rs/canvas", "node-llama-cpp",
] as const;
/** What became of a recognition thread. */
const threadStates = ["not started", "not yet online", "online", "failed", "ended"] as const;
/** Recognition's engines: a thread for a set of languages, with ink told from paper over the whole picture or around each pixel. */
export const recognitionEngines = ["latin", "german", "other", "latin-local", "german-local", "other-local"] as const;
export type RecognitionEngine = typeof recognitionEngines[number];

export interface FailureFacts {
  errno?: typeof errnoCodes[number];
  errorName?: typeof errorNames[number];
  module?: typeof moduleNames[number];
  thread?: typeof threadStates[number];
  /** The recognition engine that would not start. */
  engine?: RecognitionEngine;
  /** A thread's or a process's exit code, -255 to 255. */
  exitCode?: number;
  /** A time limit, in whole seconds, 0 to 3600. */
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

/** `value` when it is one of `allowed`, compared as a whole; otherwise nothing. */
function oneOf<T extends string>(allowed: readonly T[], value: unknown): T | undefined {
  return typeof value === "string" ? allowed.find((item) => item === value) : undefined;
}

function wholeIn(value: unknown, low: number, high: number): number | undefined {
  return typeof value === "number" && Number.isInteger(value) && value >= low && value <= high ? value : undefined;
}

/** The facts of an error that may be said about it; anything else in it is left out. */
export function errorFacts(error: unknown): FailureFacts {
  if (!error || typeof error !== "object") return {};
  const value = error as { code?: unknown; name?: unknown; message?: unknown };
  const missing = typeof value.message === "string" ? /^Cannot find (?:module|package) '([^'\n]{1,200})'/u.exec(value.message)?.[1] : undefined;
  return checkedFacts({ errno: value.code, errorName: value.name, module: missing });
}

/** Facts as received from another process: each kept only if it is one of its closed values or a whole number in range. */
export function checkedFacts(raw: unknown): FailureFacts {
  if (!raw || typeof raw !== "object") return {};
  const value = raw as Record<string, unknown>;
  const facts: FailureFacts = {
    errno: oneOf(errnoCodes, value.errno),
    errorName: oneOf(errorNames, value.errorName),
    module: oneOf(moduleNames, value.module),
    thread: oneOf(threadStates, value.thread),
    engine: oneOf(recognitionEngines, value.engine),
    exitCode: wholeIn(value.exitCode, -255, 255),
    seconds: wholeIn(value.seconds, 0, 3_600),
  };
  for (const key of Object.keys(facts) as Array<keyof FailureFacts>) if (facts[key] === undefined) delete facts[key];
  return facts;
}

/** A fixed message and its checked facts, in words: `Text recognition could not start (module: …; thread: failed).` */
export function failureText(message: string, facts: FailureFacts = {}): string {
  const checked = checkedFacts(facts);
  const parts = [
    checked.engine ? `engine: ${checked.engine}` : "",
    checked.module ? `module: ${checked.module}` : "",
    checked.errno ? `error: ${checked.errno}` : "",
    checked.errorName ? `error: ${checked.errorName}` : "",
    checked.thread ? `thread: ${checked.thread}${checked.exitCode !== undefined ? `, exit code ${checked.exitCode}` : ""}` : checked.exitCode !== undefined ? `exit code ${checked.exitCode}` : "",
    checked.seconds !== undefined ? `after ${checked.seconds} s` : "",
  ].filter(Boolean);
  const base = message.replace(/\.$/u, "");
  return parts.length ? `${base} (${parts.join("; ")}).` : `${base}.`;
}
