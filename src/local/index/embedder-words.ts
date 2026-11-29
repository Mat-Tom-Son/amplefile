/**
 * The index's embedder, and what it read from images, in words
 * (docs/index-and-recall.md), for the `recall` tools, the CLI, and Info. No
 * runtime code: any surface may import it.
 */

import indexEmbeddingModel from "../../shared/index-embedding-model.json" with { type: "json" };

/**
 * Why an embedder cannot be used now:
 * - `turned-off`: embedding is turned off (`AMPLEFILE_INDEX_EMBEDDER=none`);
 * - `platform-unsupported`: llama.cpp has no prebuilt build for this kind of computer at all;
 * - `system-too-old`: this system is older than llama.cpp's prebuilt binaries support;
 * - `model-missing`: the model file is not where this copy of AmpleFile keeps it;
 * - `model-damaged`: the model file does not match its pinned checksum;
 * - `no-runtime`: llama.cpp has no prebuilt build for this computer, or it would not load;
 * - `self-test-failed`: the runtime loaded but gave wrong vectors for the fixed test texts;
 * - `paused`: it failed a moment ago and will be tried again shortly.
 *
 * Only `turned-off`, `platform-unsupported`, and `system-too-old` last for the whole run of the app;
 * the others are tried again, the last three on a slow schedule.
 */
export type EmbedderUnavailableReason = "turned-off" | "platform-unsupported" | "system-too-old" | "model-missing" | "model-damaged" | "no-runtime" | "self-test-failed" | "paused";

export const embedderUnavailableReasons: readonly EmbedderUnavailableReason[] = ["turned-off", "platform-unsupported", "system-too-old", "model-missing", "model-damaged", "no-runtime", "self-test-failed", "paused"];

/** The id vectors are stored under: the runtime, the model, and its quantization. */
export const llamaEmbedderId = `llama-${indexEmbeddingModel.id}`;

/**
 * Why ranking is by words only, in words for a person or an agent.
 * `requirement` is the system the binaries need ("macOS 14.0 or later"), for `system-too-old`.
 */
export function describeEmbedderUnavailable(reason: unknown, requirement?: unknown): string {
  switch (reason) {
    case "turned-off": return "ranking by meaning is turned off";
    case "system-too-old": return typeof requirement === "string" && requirement
      ? `ranking by meaning needs ${requirement}`
      : "ranking by meaning needs a newer version of this computer's system";
    case "platform-unsupported": return "ranking by meaning has no build for this kind of computer";
    case "model-missing": return "the search model is missing from this copy of AmpleFile";
    case "model-damaged": return "the search model is damaged (it does not match its checksum)";
    case "no-runtime": return "the search model cannot run on this computer just now";
    case "self-test-failed": return "the search model gave wrong results in its self-test, so it is not used for now";
    case "paused": return "the search model stopped and will be tried again shortly";
    default: return "ranking by meaning is unavailable on this computer";
  }
}

/** Ranking by meaning took longer than a search may wait: said when a query fell back to words. */
export const embedderNotReadyWords = "ranking by meaning was not ready in time; search again in a moment";

/**
 * Why a ranking was by words only, as one sentence: the embedder's reason,
 * a query that could not wait for meaning, or else the caller's `pending`
 * words (meaning still being prepared).
 */
export function lexicalOnlyWords(coverage: { lexicalOnlyReason?: unknown; embedderUnavailableReason?: unknown; embedderRequirement?: unknown }, pending = "Ranked by words only for now; ranking by meaning is still being prepared."): string {
  if (coverage.lexicalOnlyReason === "embedder-unavailable") return `Ranked by words only: ${describeEmbedderUnavailable(coverage.embedderUnavailableReason, coverage.embedderRequirement)}.`;
  if (coverage.lexicalOnlyReason === "embedder-not-ready") return `Ranked by words only: ${embedderNotReadyWords}.`;
  return pending;
}

/** The embedder that ranked, by name; null for none or one this build does not know. */
export function describeEmbedder(id: unknown): string | null {
  return id === llamaEmbedderId ? "Granite Embedding multilingual model" : null;
}

/**
 * What recognition read and has left, in one sentence: text read from images
 * can be wrong, pictures and scanned pages still waiting, pages skipped for
 * the budget, and pages that gave no clear text. Null when there is nothing.
 */
export function recognitionSentence(recognition: { files?: number; pages?: number; withoutText?: number; skipped?: number; tooLarge?: number; waitingFiles?: number; waitingPages?: number; retryLater?: number; turnedOff?: boolean } | undefined): string | null {
  if (!recognition) return null;
  const count = (value: number, noun: string) => `${value} ${noun}${value === 1 ? "" : "s"}`;
  const parts: string[] = [];
  if (recognition.files) parts.push(`${count(recognition.files, "file")} read from images (${count(recognition.pages ?? 0, "page")}; such text can be misread, so check the original)`);
  if (recognition.waitingFiles) parts.push(`${count(recognition.waitingPages ?? recognition.waitingFiles, "page")} of pictures and scans still to look at`);
  if (recognition.withoutText) parts.push(`${count(recognition.withoutText, "picture or page")} looked at with no clear text`);
  if (recognition.skipped) parts.push(`${count(recognition.skipped, "scanned page")} not read (${recognition.turnedOff ? "reading pictures and scans is off" : "past the per-file limit"})`);
  if (recognition.tooLarge) parts.push(`${count(recognition.tooLarge, "scanned page")} not read (a picture too large to read)`);
  if (recognition.retryLater) parts.push(`${count(recognition.retryLater, "PDF")} whose scanned pages failed, tried again later`);
  if (recognition.turnedOff && !parts.length) return "Pictures and scans are not read here.";
  return parts.length ? `Text in pictures and scans: ${parts.join("; ")}.` : null;
}
