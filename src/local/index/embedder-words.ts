/**
 * The index's embedder in words (docs/index-and-recall.md), for the `recall`
 * tool, the CLI, and Info. No runtime code: any surface may import it.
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
 * - `paused`: accepted when reading an older result.
 *
 * Startup verdicts last until AmpleFile is reopened.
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
    case "model-missing": return "AmpleFile could not find its search model at startup";
    case "model-damaged": return "the search model failed its checksum check";
    case "no-runtime": return "the search model could not start. AmpleFile can try again the next time it opens";
    case "self-test-failed": return "the search model failed its self-test. Ranking by meaning is unavailable until AmpleFile is reopened";
    case "paused": return "the search model was unavailable for this search";
    default: return "ranking by meaning is unavailable on this computer";
  }
}

/** Ranking by meaning took longer than a search may wait: said when a query fell back to words. */
export const embedderNotReadyWords = "ranking by meaning was not ready in time; search again in a moment";

/** Why a ranking used only words. An idle index may have no vectors to use. */
export function lexicalOnlyWords(coverage: { lexicalOnlyReason?: unknown; embedderUnavailableReason?: unknown; embedderRequirement?: unknown }): string {
  if (coverage.lexicalOnlyReason === "embedder-unavailable") {
    if (coverage.embedderUnavailableReason === "system-too-old") return `Ranked by words only: ${describeEmbedderUnavailable(coverage.embedderUnavailableReason, coverage.embedderRequirement)}.`;
    return "Smart Search matched words only.";
  }
  if (coverage.lexicalOnlyReason === "embedder-not-ready") return `Ranked by words only: ${embedderNotReadyWords}.`;
  return "Ranked by words only.";
}

/** The embedder that ranked, by name; null for none or one this build does not know. */
export function describeEmbedder(id: unknown): string | null {
  return id === llamaEmbedderId ? "Granite Embedding multilingual model" : null;
}

export const partialChatCoverageWords = "Some Chat text may be missing or indexed only in part.";
export const indexDisabledReason = "Smart Search is turned off in Settings → Search.";
