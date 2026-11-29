// Retrieval quality of the index's embedder, measured through the real
// embedder (the index worker process with the shipped model) and the index's
// own 8-bit vector storage (docs/index-and-recall.md).
//
//   npx tsx scripts/index-quality-eval.ts --data <folder> [--cpu]
//
// <folder> holds the test sets the embedder was chosen with: docs-chunks.json
// and docs-queries.json (this repository's documentation and paraphrased
// questions), multilingual.json, and personal.json. They are not checked in;
// the model must be in out/index-model (npm run desktop:index-model) or at
// AMPLEFILE_INDEX_MODEL. Prints recall@1, recall@5, and mean reciprocal rank
// per set, ranking documents by their best chunk, and the cosines of
// relevant and unrelated pairs that set the semantic floor.
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { LlamaIndexEmbedder } from "../src/local/index/embedder.js";
import { encodeVector, encodedVectorScore } from "../src/local/index/store.js";

const dataIndex = process.argv.indexOf("--data");
if (dataIndex < 0 || !process.argv[dataIndex + 1]) {
  console.error("Usage: npx tsx scripts/index-quality-eval.ts --data <folder with the test sets> [--cpu]");
  process.exit(2);
}
const data = resolve(process.argv[dataIndex + 1]!);
const read = (name: string) => JSON.parse(readFileSync(join(data, name), "utf8"));

interface TestSet { chunks: Array<{ doc: string; text: string }>; queries: Array<{ doc: string; text: string; group: string }> }
const sets: Record<string, TestSet> = {
  docs: {
    chunks: (read("docs-chunks.json") as Array<{ doc: string; text: string }>).map(({ doc, text }) => ({ doc, text })),
    queries: (read("docs-queries.json") as Array<[string, string, string]>).map(([doc, text, group]) => ({ doc, text, group })),
  },
  "other languages": (() => {
    const set = read("multilingual.json") as { passages: Array<{ id: string; text: string }>; queries: Array<[string, string, string]> };
    return { chunks: set.passages.map((p) => ({ doc: p.id, text: p.text })), queries: set.queries.map(([doc, language, text]) => ({ doc, text, group: language === "en" ? "cross" : "same" })) };
  })(),
  personal: (() => {
    const set = read("personal.json") as { passages: Array<{ id: string; text: string }>; queries: Array<[string, string]> };
    return { chunks: set.passages.map((p) => ({ doc: p.id, text: p.text })), queries: set.queries.map(([doc, text]) => ({ doc, text, group: "all" })) };
  })(),
};

const embedder = new LlamaIndexEmbedder({ gpu: !process.argv.includes("--cpu") });
async function vectors(texts: string[], priority: "query" | "background"): Promise<Float32Array[]> {
  const out: Float32Array[] = [];
  for (let start = 0; start < texts.length; start += 16) {
    const part = await embedder.embed(texts.slice(start, start + 16).map((text) => ({ text })), undefined, { priority });
    if (!embedder.available()) throw new Error(`The embedder is unavailable: ${embedder.unavailableReason()}`);
    out.push(...part.map((item) => item?.vector ?? new Float32Array(384)));
  }
  return out;
}

const percentile = (values: number[], p: number) => { const sorted = [...values].sort((a, b) => a - b); return sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))] ?? NaN; };
const relevantBest: number[] = [];
const unrelated: number[] = [];
const started = performance.now();
let embedded = 0;
for (const [name, set] of Object.entries(sets)) {
  const t0 = performance.now();
  const chunkVectors = (await vectors(set.chunks.map((chunk) => chunk.text), "background")).map((vector) => encodeVector(vector));
  const chunkMs = performance.now() - t0;
  embedded += set.chunks.length;
  const queryVectors = await vectors(set.queries.map((query) => query.text), "query");
  const ranks: Record<string, number[]> = {};
  set.queries.forEach((query, index) => {
    const best = new Map<string, number>();
    chunkVectors.forEach((encoded, chunk) => {
      const score = encodedVectorScore(queryVectors[index]!, encoded);
      const doc = set.chunks[chunk]!.doc;
      if (score > (best.get(doc) ?? -Infinity)) best.set(doc, score);
      if (doc !== query.doc) unrelated.push(score);
    });
    relevantBest.push(best.get(query.doc) ?? NaN);
    const order = [...best.entries()].sort((a, b) => b[1] - a[1]).map(([doc]) => doc);
    const rank = order.indexOf(query.doc) + 1;
    for (const group of new Set(["all", query.group])) (ranks[group] ??= []).push(rank);
  });
  for (const [group, list] of Object.entries(ranks)) {
    const r1 = list.filter((rank) => rank === 1).length / list.length;
    const r5 = list.filter((rank) => rank > 0 && rank <= 5).length / list.length;
    const mrr = list.reduce((sum, rank) => sum + (rank ? 1 / rank : 0), 0) / list.length;
    console.log(`${`${name} / ${group}`.padEnd(28)} n=${String(list.length).padStart(3)}  r@1 ${r1.toFixed(2)}  r@5 ${r5.toFixed(2)}  MRR ${mrr.toFixed(3)}`);
  }
  console.log(`${"".padEnd(28)} ${set.chunks.length} chunks embedded in ${(chunkMs / 1000).toFixed(1)} s (${(chunkMs / set.chunks.length).toFixed(1)} ms each)`);
}
console.log(`relevant best cosine: p05 ${percentile(relevantBest, 0.05).toFixed(3)}  p50 ${percentile(relevantBest, 0.5).toFixed(3)}`);
console.log(`unrelated cosine:     p50 ${percentile(unrelated, 0.5).toFixed(3)}  p90 ${percentile(unrelated, 0.9).toFixed(3)}  p99 ${percentile(unrelated, 0.99).toFixed(3)}`);
for (const floor of [0.5, 0.55, 0.6, 0.65]) {
  const kept = relevantBest.filter((score) => score >= floor).length / relevantBest.length;
  const dropped = unrelated.filter((score) => score < floor).length / unrelated.length;
  console.log(`floor ${floor.toFixed(2)}: keeps ${(kept * 100).toFixed(1)}% of best relevant matches, drops ${(dropped * 100).toFixed(1)}% of unrelated pairs`);
}
console.log(`${embedded} chunks in ${((performance.now() - started) / 1000).toFixed(1)} s`);
await embedder.close();
