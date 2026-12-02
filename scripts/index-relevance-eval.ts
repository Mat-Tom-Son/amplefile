// The index's ranking on the hand-written relevance set in
// tests/fixtures/index-eval/relevance.json, through the real embedder (the
// index worker with the shipped model) and the whole ranked search:
//
//   npx tsx scripts/index-relevance-eval.ts [--gpu]
//
// It prints, per query, the cosine of each relevant document (8-bit storage)
// and where the best one ranks in a ranked search of a folder holding all the
// documents; then the cosines of unrelated pairs. The model must be in
// out/index-model (npm run desktop:index-model) or at AMPLEFILE_INDEX_MODEL.
// tests/connected-folder-relevance.test.ts asserts the same set.
import { readFileSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { embeddedVector, LlamaIndexEmbedder } from "../src/local/index/embedder.js";
import { ConnectedFolderIndexService } from "../src/local/index/indexer.js";
import { encodeVector, encodedVectorScore } from "../src/local/index/store.js";
import { configureAmpleFileStateRoot } from "../src/local/state-paths.js";

const root = resolve(fileURLToPath(new URL("..", import.meta.url)));
const set = JSON.parse(readFileSync(join(root, "tests", "fixtures", "index-eval", "relevance.json"), "utf8")) as {
  documents: Record<string, string>;
  queries: Array<{ query: string; kind: string; relevant: string[] }>;
};

const embedder = new LlamaIndexEmbedder({ gpu: process.argv.includes("--gpu"), threads: 2 });
const names = Object.keys(set.documents);
const vector = async (text: string, priority: "query" | "background") => {
  const [result] = await embedder.embed([{ text }], undefined, { priority });
  const value = embeddedVector(result);
  if (!value) throw new Error(`No vector (${embedder.unavailableReason() ?? "a miss"}) for: ${text.slice(0, 40)}`);
  return value;
};
const documentVectors = new Map<string, Uint8Array>();
for (const name of names) documentVectors.set(name, encodeVector(await vector(set.documents[name]!, "background")));

const base = await mkdtemp(join(tmpdir(), "amplefile-relevance-"));
const folderRoot = join(base, "folder");
await mkdir(folderRoot);
configureAmpleFileStateRoot(join(base, "state"));
for (const name of names) await writeFile(join(folderRoot, name), set.documents[name]!);
const folder = { id: "space-00000000000000e1", connectedFolderRoot: folderRoot };
const index = new ConnectedFolderIndexService({ embedder, resolve: async () => folder, delays: { shownMs: 600_000, changedMs: 600_000, turnMs: 600_000, retryMs: 600_000 }, extract: { pdf: null } });
await index.configure(folder, { mode: "on" });
await index.sync(folder);

const relevantScores: number[] = [];
const unrelated: number[] = [];
let foundTop3 = 0;
let answerable = 0;
let pairsReturned = 0;
let pairsBySemantic = 0;
for (const { query, kind, relevant } of set.queries) {
  const queryVector = await vector(query, "query");
  const scores = names.map((name) => [name, encodedVectorScore(queryVector, documentVectors.get(name)!)] as const);
  for (const [name, score] of scores) (relevant.includes(name) ? relevantScores : unrelated).push(score);
  const result = await index.recall(folder, query, { limit: 10, refresh: "background" });
  const ranked = result.hits.map((hit) => hit.source === "file" ? hit.path : "");
  const best = relevant.length ? Math.min(...relevant.map((name) => ranked.indexOf(name)).filter((at) => at >= 0)) : -1;
  if (relevant.length) { answerable++; if (Number.isFinite(best) && best < 3) foundTop3++; }
  for (const name of relevant) {
    const hit = result.hits.find((item) => item.source === "file" && item.path === name);
    if (hit) pairsReturned++;
    if (hit?.reasons.includes("semantic")) pairsBySemantic++;
  }
  const top = result.hits.slice(0, 3).map((hit) => `${hit.source === "file" ? hit.path : "chat"}(${hit.reasons.join("+")})`).join(", ");
  console.log(`${query.padEnd(42)} ${kind.padEnd(15)} ${relevant.map((name) => `${name}=${scores.find(([n]) => n === name)![1].toFixed(3)}`).join(" ") || "-"} | best rank ${relevant.length ? (Number.isFinite(best) ? best + 1 : "missing") : "-"} | ${top}`);
}
const sorted = [...unrelated].sort((a, b) => a - b);
const at = (p: number) => sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))]!.toFixed(3);
console.log(`relevant pairs: ${relevantScores.length}, lowest ${Math.min(...relevantScores).toFixed(3)}; returned in the top ten ${pairsReturned}, found by meaning ${pairsBySemantic}; best relevant document in the top three for ${foundTop3} of ${answerable} queries`);
console.log(`unrelated pairs: ${sorted.length}, median ${at(0.5)}, 90th ${at(0.9)}, 99th ${at(0.99)}, highest ${sorted.at(-1)!.toFixed(3)}`);
for (const floor of [0.3, 0.35, 0.4, 0.45, 0.5, 0.55, 0.6]) {
  console.log(`floor ${floor.toFixed(2)}: relevant below ${relevantScores.filter((score) => score < floor).length}, unrelated at or above ${unrelated.filter((score) => score >= floor).length}`);
}
await index.close();
await rm(base, { recursive: true, force: true });
