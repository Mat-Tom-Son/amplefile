/**
 * The index's embedder in words (docs/index-and-recall.md), for the `recall`
 * tool, the CLI, and Info. No runtime code: any surface may import it.
 */

import indexEmbeddingModel from "../../shared/index-embedding-model.json" with { type: "json" };

/**
 * Why an embedder cannot be used now:
 * - `turned-off`: embedding is turned off (`AMPLEFILE_INDEX_EMBEDDER=none`);
 * - `model-missing`: the model file is not where this copy of AmpleFile keeps it;
 * - `model-damaged`: the model file does not match its pinned checksum;
 * - `no-runtime`: llama.cpp has no prebuilt build for this computer, or it would not load;
 * - `self-test-failed`: the runtime loaded but gave wrong vectors for the fixed test texts;
 * - `paused`: it failed a moment ago and will be tried again shortly.
 */
export type EmbedderUnavailableReason = "turned-off" | "model-missing" | "model-damaged" | "no-runtime" | "self-test-failed" | "paused";

export const embedderUnavailableReasons: readonly EmbedderUnavailableReason[] = ["turned-off", "model-missing", "model-damaged", "no-runtime", "self-test-failed", "paused"];

/** The id vectors are stored under: the runtime, the model, and its quantization. */
export const llamaEmbedderId = `llama-${indexEmbeddingModel.id}`;

/** Why ranking is by words only, in words for a person or an agent. */
export function describeEmbedderUnavailable(reason: unknown): string {
  switch (reason) {
    case "turned-off": return "ranking by meaning is turned off";
    case "model-missing": return "the search model is missing from this copy of AmpleFile";
    case "model-damaged": return "the search model is damaged (it does not match its checksum)";
    case "no-runtime": return "the search model cannot run on this computer";
    case "self-test-failed": return "the search model gave wrong results in its self-test, so it is not used";
    case "paused": return "the search model stopped and will be tried again shortly";
    default: return "ranking by meaning is unavailable on this computer";
  }
}

/** The embedder that ranked, by name; null for none or one this build does not know. */
export function describeEmbedder(id: unknown): string | null {
  return id === llamaEmbedderId ? "Granite Embedding multilingual model" : null;
}
