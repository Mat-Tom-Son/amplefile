import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { LlamaIndexEmbedder, noEmbedder, resolveIndexModelPath, type ConnectedFolderIndexEmbedder } from "../src/local/index/embedder.js";
import { ConnectedFolderIndexService } from "../src/local/index/indexer.js";
import { configureAmpleFileStateRoot } from "../src/local/state-paths.js";

const set = JSON.parse(readFileSync(new URL("./fixtures/index-eval/relevance.json", import.meta.url), "utf8")) as {
  documents: Record<string, string>;
  queries: Array<{ query: string; kind: string; relevant: string[] }>;
};

async function indexedFolder(t: { after: (fn: () => Promise<void>) => void }, documents: Record<string, string>, embedder: ConnectedFolderIndexEmbedder) {
  const base = await mkdtemp(join(tmpdir(), "amplefile-relevance-test-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  const root = join(base, "folder");
  await mkdir(root);
  configureAmpleFileStateRoot(join(base, "state"));
  for (const [name, text] of Object.entries(documents)) await writeFile(join(root, name), text);
  const folder = { id: "space-00000000000000e2", connectedFolderRoot: root };
  const index = new ConnectedFolderIndexService({ embedder, resolve: async () => folder, delays: { shownMs: 600_000, changedMs: 600_000, turnMs: 600_000, retryMs: 600_000 }, extract: { pdfPages: null } });
  t.after(() => index.close());
  await index.sync(folder);
  return { index, folder };
}

const paths = (hits: Array<{ source: string; path?: string }>) => hits.map((hit) => hit.source === "file" ? hit.path : "");

test("words too common in the folder do not rank: a match on its rare words comes first", async (t) => {
  // Twelve notes all saying "the" and "for"; one about the dog.
  const documents: Record<string, string> = Object.fromEntries(Array.from({ length: 12 }, (_, index) => [`note-${index}.md`, `The plan for week ${index} is the usual one, and the list for the shop is on the fridge.`]));
  documents["dog.md"] = "Rex the dog is due at the vet on Friday.";
  const { index, folder } = await indexedFolder(t, documents, noEmbedder);
  const result = await index.recall(folder, "the dog for the vet", { refresh: "background" });
  assert.equal(paths(result.hits)[0], "dog.md", "the note matching the rare words ranks first");
  // A query of only common words still finds what it can.
  assert.ok((await index.recall(folder, "the for", { refresh: "background" })).hits.length > 0);
});

test("a match on all of the query's words outranks one on a single word", async (t) => {
  const documents: Record<string, string> = Object.fromEntries(Array.from({ length: 10 }, (_, index) => [`filler-${index}.md`, `Unrelated filler note number ${index} about gardening and bread.`]));
  documents["one-word.md"] = "The renewal of the passport takes six weeks.";
  documents["both-words.md"] = "The lease renewal for the flat is due in March.";
  const { index, folder } = await indexedFolder(t, documents, noEmbedder);
  const result = await index.recall(folder, "lease renewal", { refresh: "background" });
  assert.equal(paths(result.hits)[0], "both-words.md");
});

// Opt-in: needs the model (npm run desktop:index-model); skipped in a fresh checkout.
const modelPresent = existsSync(resolveIndexModelPath());
test("the hand-written relevance set: every relevant document is found, the best in the top three (real model; runs only after npm run desktop:index-model)", { skip: modelPresent ? false : "the index model is not prepared (npm run desktop:index-model)" }, async (t) => {
  const embedder = new LlamaIndexEmbedder({ gpu: false, threads: 2 });
  t.after(() => embedder.close());
  const { index, folder } = await indexedFolder(t, set.documents, embedder);
  assert.equal(embedder.available(), true, `the embedder is available (${embedder.unavailableReason()})`);
  const missing: string[] = [];
  for (const { query, relevant } of set.queries) {
    const result = await index.recall(folder, query, { limit: 10, refresh: "background" });
    assert.equal(result.coverage.ranking, "hybrid", query);
    const ranked = paths(result.hits);
    for (const name of relevant) if (!ranked.includes(name)) missing.push(`${query} → ${name}`);
    if (relevant.length) {
      const best = Math.min(...relevant.map((name) => ranked.indexOf(name)).filter((at) => at >= 0));
      assert.ok(best < 3, `${query}: the best relevant document ranks ${best + 1}`);
    }
  }
  assert.deepEqual(missing, [], "every relevant pair is returned");
});
