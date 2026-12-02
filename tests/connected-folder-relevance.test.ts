import { optedInSearch } from "./support/search-preferences.js";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { LlamaIndexEmbedder, noEmbedder, normalizeVector, resolveIndexModelPath, type ConnectedFolderIndexEmbedder, type EmbedderInput } from "../src/local/index/embedder.js";
import { maxWeakMeaningOnly, orderRecallHits } from "../src/local/index/hit-order.js";
import { ConnectedFolderIndexService } from "../src/local/index/indexer.js";
import type { RecallHit } from "../src/local/index/recall.js";
import { configureAmpleFileStateRoot } from "../src/local/state-paths.js";

interface RelevanceSet {
  documents: Record<string, string>;
  queries: Array<{ query: string; kind: string; relevant: string[]; mayBeWeak?: string[]; knownStrong?: boolean; weakAnswer?: boolean; strongAnswer?: boolean }>;
  otherFolder: Record<string, string>;
  across: Array<{ query: string; first: string; weakFrom: string }>;
}
const set = JSON.parse(readFileSync(new URL("./fixtures/index-eval/relevance.json", import.meta.url), "utf8")) as RelevanceSet;

async function indexedFolders(t: { after: (fn: () => Promise<void>) => void }, folders: Record<string, Record<string, string>>, embedder: ConnectedFolderIndexEmbedder) {
  const base = await mkdtemp(join(tmpdir(), "amplefile-relevance-test-"));
  t.after(() => rm(base, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 }));
  configureAmpleFileStateRoot(join(base, "state"));
  const refs: Record<string, { id: string; connectedFolderRoot: string }> = {};
  let number = 0;
  for (const [name, documents] of Object.entries(folders)) {
    const root = join(base, name);
    await mkdir(root);
    for (const [file, text] of Object.entries(documents)) await writeFile(join(root, file), text);
    refs[name] = { id: `space-00000000000000f${number++}`, connectedFolderRoot: root };
  }
  const index = new ConnectedFolderIndexService({ preferences: optedInSearch(Object.values(refs).map(ref => ref.id)), embedder, resolve: async (id) => Object.values(refs).find((ref) => ref.id === id) ?? null, delays: { shownMs: 600_000, changedMs: 600_000, turnMs: 600_000, retryMs: 600_000 }, extract: { pdf: null } });
  t.after(() => index.close());
  for (const ref of Object.values(refs)) await index.sync(ref);
  return { index, refs };
}

const paths = (hits: RecallHit[]) => hits.map((hit) => hit.source === "file" ? hit.path : "");

/**
 * A stand-in embedder whose cosines are chosen: each text names the cosine it
 * should have with any query as "cos=0.NN"; a query is one fixed direction.
 * With no reference texts the recall falls back to its prior (unrelated text
 * at 0.50, spread 0.05), so 0.90 is strong and 0.55 weak.
 */
function cosineEmbedder(): ConnectedFolderIndexEmbedder {
  const dimension = 8;
  const query = new Float32Array(dimension); query[0] = 1;
  return {
    id: "test-cosines", dimension, available: () => true, close: async () => undefined,
    async embed(inputs: EmbedderInput[]) {
      return inputs.map(({ text }) => {
        const match = /cos=(0\.\d+)/.exec(text);
        if (!match) return { vector: query };
        const cosine = Number(match[1]);
        const vector = new Float32Array(dimension); vector[0] = cosine; vector[1] = Math.sqrt(1 - cosine * cosine);
        return { vector: normalizeVector(vector)! };
      });
    },
  };
}

test("every hit says how strong it is: a clear match is strong, near-unrelated meaning is weak, few, and comes last", async (t) => {
  const documents: Record<string, string> = { "answer.md": "The answer itself, cos=0.90." };
  for (let index = 0; index < 8; index++) documents[`noise-${index}.md`] = `Something unrelated number ${index}, cos=0.5${index}.`;
  const { index, refs } = await indexedFolders(t, { one: documents }, cosineEmbedder());
  const result = await index.recall(refs.one!, "the question", { limit: 10, refresh: "background" });
  assert.equal(paths(result.hits)[0], "answer.md");
  assert.equal(result.hits[0]!.strength, "strong");
  assert.equal(result.hits[0]!.cosine, 0.9);
  const weak = result.hits.filter((hit) => hit.strength === "weak");
  assert.equal(weak.length, maxWeakMeaningOnly, "weak hits found by meaning alone are capped");
  assert.ok(weak.every((hit) => hit.reasons.join() === "semantic" && typeof hit.cosine === "number"));
});

test("semantic strength uses the calibrated cutoff to one decimal place", async (t) => {
  const { index, refs } = await indexedFolders(t, { one: {
    "near.md": "An account, cos=0.6745.",
    "below.md": "Another account, cos=0.6700.",
  } }, cosineEmbedder());
  const result = await index.recall(refs.one!, "xyzzy plugh", { refresh: "background" });
  // The stored eight-bit scores are 3.487 and 3.444 deviations above the prior.
  assert.deepEqual(result.hits.map((hit) => [hit.cosine, hit.strength]), [[0.674, "strong"], [0.672, "weak"]]);
});

test("a query with no answer returns only a few weak hits, never a full page of meaning-only matches", async (t) => {
  const documents: Record<string, string> = {};
  for (let index = 0; index < 10; index++) documents[`note-${index}.md`] = `A note about nothing in particular, cos=0.5${index}.`;
  const { index, refs } = await indexedFolders(t, { one: documents }, cosineEmbedder());
  const result = await index.recall(refs.one!, "xyzzy plugh", { limit: 10, refresh: "background" });
  assert.ok(result.hits.length <= maxWeakMeaningOnly, `${result.hits.length} hits`);
  assert.ok(result.hits.every((hit) => hit.strength === "weak"));
});

test("hits from several folders merge by strength, then score: a small folder's noise never outranks another folder's answer", async (t) => {
  const { index, refs } = await indexedFolders(t, {
    small: { "a.md": "Boiler valve, cos=0.58.", "b.md": "Passport photos, cos=0.56." },
    big: Object.fromEntries([["okonkwo.md", "Call with Adaeze Okonkwo about the plan, cos=0.52."], ...Array.from({ length: 12 }, (_, index) => [`doc-${index}.md`, `Documentation page ${index}, cos=0.5${index % 10}.`])]),
  }, cosineEmbedder());
  const merged = orderRecallHits((await Promise.all(Object.values(refs).map((ref) => index.recall(ref, "Okonkwo", { limit: 10, refresh: "background" }))))
    .flatMap((result) => result.hits), 10);
  assert.equal(merged[0]?.source === "file" && merged[0].path, "okonkwo.md", "the exact name, matched by its word, comes first");
  assert.equal(merged[0]!.strength, "strong");
  assert.ok(merged.slice(1).every((hit) => hit.strength === "weak"));
  assert.ok(merged.filter((hit) => hit.strength === "weak" && hit.reasons.join() === "semantic").length <= maxWeakMeaningOnly);
});

test("words too common in the folder do not rank: a match on its rare words comes first", async (t) => {
  // Twelve notes all saying "the" and "for"; one about the dog.
  const documents: Record<string, string> = Object.fromEntries(Array.from({ length: 12 }, (_, index) => [`note-${index}.md`, `The plan for week ${index} is the usual one, and the list for the shop is on the fridge.`]));
  documents["dog.md"] = "Rex the dog is due at the vet on Friday.";
  const { index, refs } = await indexedFolders(t, { one: documents }, noEmbedder);
  const result = await index.recall(refs.one!, "the dog for the vet", { refresh: "background" });
  assert.equal(paths(result.hits)[0], "dog.md", "the note matching the rare words ranks first");
  assert.equal(result.hits[0]!.strength, "strong");
  // A query of only common words still finds what it can.
  assert.ok((await index.recall(refs.one!, "the for", { refresh: "background" })).hits.length > 0);
});

test("a match on all of the query's words outranks one on a single word, and a plural matches its singular", async (t) => {
  const documents: Record<string, string> = Object.fromEntries(Array.from({ length: 10 }, (_, index) => [`filler-${index}.md`, `Unrelated filler note number ${index} about gardening and bread.`]));
  documents["one-word.md"] = "The renewal of the passport takes six weeks.";
  documents["both-words.md"] = "The lease renewal for the flat is due in March.";
  documents["dog.md"] = "The dog walker comes on Mondays.";
  const { index, refs } = await indexedFolders(t, { one: documents }, noEmbedder);
  assert.equal(paths((await index.recall(refs.one!, "lease renewal", { refresh: "background" })).hits)[0], "both-words.md");
  const plural = await index.recall(refs.one!, "dogs walker", { refresh: "background" });
  assert.equal(paths(plural.hits)[0], "dog.md");
  assert.equal(plural.hits[0]!.strength, "strong", "\"dogs\" counts for \"dog\"");
});

test("a word match is strong when it holds a rare word or the whole query, never on a short word alone", async (t) => {
  const documents: Record<string, string> = Object.fromEntries(Array.from({ length: 12 }, (_, index) => [`filler-${index}.md`, `Meeting note number ${index} about gardening and bread.`]));
  documents["client.md"] = "The Okonkwo account renews in May; ok from legal.";
  const { index, refs } = await indexedFolders(t, { one: documents }, noEmbedder);
  const strength = async (query: string) => (await index.recall(refs.one!, query, { refresh: "background" })).hits.map((hit) => hit.strength);
  assert.deepEqual(await strength("okonkwo"), ["strong"], "a word in one chunk of thirteen is rare");
  assert.deepEqual(await strength("ok"), ["weak"], "a word of two letters is never rare");
  assert.ok((await strength("meeting")).every((value) => value === "strong"), "a word in most chunks is not rare, but a chunk holding the whole query is strong");
  assert.deepEqual((await strength("okonkwo meeting")).slice(0, 1), ["strong"], "half the weighted words with a rare one is strong");
});

test("a word common in the folder is strong on every chunk that holds it, but not when a query's words lie far apart", async (t) => {
  const documents: Record<string, string> = Object.fromEntries(Array.from({ length: 9 }, (_, index) => [`filler-${index}.md`, `Garden note number ${index} about bread and tomatoes.`]));
  for (let index = 0; index < 6; index++) documents[`lease-${index}.md`] = `The lease for unit ${index} ends in the spring.`;
  for (let index = 0; index < 5; index++) documents[`paint-${index}.md`] = `Select the paint colour for room ${index} first. Then sand the frames, fill the cracks, tape the edges, and lay the sheets, and only then ask the users.`;
  const { index, refs } = await indexedFolders(t, { one: documents }, noEmbedder);
  const hits = async (query: string) => (await index.recall(refs.one!, query, { refresh: "background" })).hits.map((hit) => `${hit.source === "file" ? hit.path : ""}:${hit.strength}`);
  for (const query of ["lease", "the lease", "leases"]) {
    const found = await hits(query);
    assert.equal(found.filter((hit) => hit.startsWith("lease-")).length, 6, query);
    assert.ok(found.every((hit) => hit.endsWith(":strong")), `${query}: each lease, in six of twenty notes, is strong: ${found.join(" ")}`);
  }
  assert.ok((await hits("select colour")).every((hit) => hit.endsWith(":strong")), "words held together are strong");
  assert.ok((await hits("select users")).every((hit) => hit.endsWith(":weak")), "words a long sentence apart are not the query");
});

// Opt-in: needs the model (npm run desktop:index-model); skipped in a fresh checkout.
const modelPresent = existsSync(resolveIndexModelPath());
const realModel = { skip: modelPresent ? false : "the index model is not prepared (npm run desktop:index-model)" } as const;

test("the hand-written relevance set: relevant documents are found, the best in the top three, and no-answer queries say so (real model; runs only after npm run desktop:index-model)", realModel, async (t) => {
  const embedder = new LlamaIndexEmbedder({ gpu: false, threads: 2 });
  t.after(() => embedder.close());
  const { index, refs } = await indexedFolders(t, { main: set.documents }, embedder);
  assert.equal(embedder.available(), true, `the embedder is available (${embedder.unavailableReason()})`);
  const missing: string[] = [];
  const strongWithoutAnswer: string[] = [];
  for (const { query, relevant, mayBeWeak = [], strongAnswer } of set.queries) {
    const result = await index.recall(refs.main!, query, { limit: 10, refresh: "background" });
    assert.equal(result.coverage.ranking, "hybrid", query);
    const ranked = paths(result.hits);
    if (!relevant.length) {
      if (result.hits.some((hit) => hit.strength === "strong")) strongWithoutAnswer.push(query);
      else assert.ok(result.hits.filter((hit) => hit.reasons.join() === "semantic").length <= maxWeakMeaningOnly, `${query}: few meaning-only hits`);
      continue;
    }
    for (const name of relevant) if (!mayBeWeak.includes(name) && !ranked.includes(name)) missing.push(`${query} → ${name}`);
    if (strongAnswer) {
      const weakAnswers = result.hits.filter((hit) => hit.source === "file" && relevant.includes(hit.path) && hit.strength !== "strong").map((hit) => hit.source === "file" ? hit.path : "");
      assert.deepEqual(weakAnswers, [], `${query}: every relevant document holding the query's words is strong`);
    }
    const best = Math.min(...relevant.map((name) => ranked.indexOf(name)).filter((at) => at >= 0));
    assert.ok(best < 3, `${query}: the best relevant document ranks ${best + 1}`);
  }
  assert.deepEqual(missing, [], "every relevant pair with evidence to find is returned");
  // No strong hit for a query with no answer, except the known limits marked
  // knownStrong in the set (docs/index-and-recall.md, "Strong and weak"): they
  // are expected failures, listed so a change in either direction is seen.
  assert.deepEqual(strongWithoutAnswer, set.queries.filter((item) => item.knownStrong).map((item) => item.query), "no-answer queries with a strong hit are exactly the known limits");
});

test("the hand-written relevance set across two folders: the owner's answer first, the other folder's hits weak (real model; runs only after npm run desktop:index-model)", realModel, async (t) => {
  const embedder = new LlamaIndexEmbedder({ gpu: false, threads: 2 });
  t.after(() => embedder.close());
  const { index, refs } = await indexedFolders(t, { main: set.documents, other: set.otherFolder }, embedder);
  for (const { query, first, weakFrom } of set.across) {
    const merged = orderRecallHits((await Promise.all(Object.entries(refs).map(async ([name, ref]) => (await index.recall(ref, query, { limit: 10, refresh: "background" })).hits.map((hit) => ({ ...hit, folder: name })))))
      .flat(), 10);
    const top = merged[0]!;
    assert.ok(`${top.folder}/${top.source === "file" ? top.path : ""}`.startsWith(first), `${query}: first is ${top.folder}/${top.source === "file" ? top.path : ""}`);
    assert.ok(merged.filter((hit) => hit.folder === weakFrom).every((hit) => hit.strength === "weak"), `${query}: ${weakFrom}'s hits are weak`);
  }
});
