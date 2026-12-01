// Checks the embedder's self-test references (src/local/index/embedder-self-test.ts)
// against the real runtime on the GPU and the CPU, and, when given one,
// against an independent reference computed elsewhere:
//
//   npx tsx scripts/index-self-test-reference.ts [--reference <file.json>] [--print]
//
// <file.json> is `[{ "text": "...", "vector": [384 numbers] }, ...]` for the
// same texts, computed from IBM's own release of the model (for example its
// ONNX or safetensors weights with CLS pooling, L2-normalized). It is not
// checked in; without it that comparison is skipped and said so. `--print`
// writes the vectors this runtime gives on the CPU, rounded to four decimals,
// for regenerating the references after a deliberate runtime upgrade.
//
// Exits non-zero when any cosine falls to the self-test's minimum or below.
import { readFileSync } from "node:fs";

import { dot, embeddedVector, LlamaIndexEmbedder, normalizeVector } from "../src/local/index/embedder.js";
import { embedderSelfTest, embedderSelfTestMinimumCosine } from "../src/local/index/embedder-self-test.js";

const referenceIndex = process.argv.indexOf("--reference");
const independent = referenceIndex >= 0
  ? new Map((JSON.parse(readFileSync(process.argv[referenceIndex + 1]!, "utf8")) as Array<{ text: string; vector: number[] }>).map((item) => [item.text, normalizeVector(item.vector)!]))
  : null;
let worst = 1;
const printed: Array<{ text: string; vector: number[] }> = [];
for (const gpu of [true, false]) {
  // The self-test is told to accept anything here: this script measures, it does not gate.
  const embedder = new LlamaIndexEmbedder({ gpu, selfTest: [], idleMs: 5_000 });
  const results = await embedder.embed(embedderSelfTest.map((item) => ({ text: item.text })));
  if (!embedder.available()) throw new Error(`The embedder is unavailable: ${embedder.unavailableReason()} ${embedder.lastFailure() ?? ""}`);
  embedderSelfTest.forEach((item, index) => {
    const vector = embeddedVector(results[index]);
    if (!vector) throw new Error(`No vector for self-test text ${index}`);
    const stored = dot(vector, normalizeVector(item.vector)!);
    worst = Math.min(worst, stored);
    const other = independent?.get(item.text);
    const independentCosine = other ? dot(vector, other) : null;
    if (independentCosine !== null) worst = Math.min(worst, independentCosine);
    console.log(`${gpu ? "GPU" : "CPU"} text ${index} (${item.text.length} characters): stored ${stored.toFixed(6)}${independentCosine === null ? "" : `, independent ${independentCosine.toFixed(6)}`}`);
    if (!gpu) printed.push({ text: item.text, vector: Array.from(vector, (value) => Math.round(value * 1e4) / 1e4) });
  });
  await embedder.close();
}
if (!independent) console.log("No independent reference given (--reference <file.json>): only this runtime was compared with the stored vectors.");
if (process.argv.includes("--print")) console.log(JSON.stringify(printed));
console.log(`lowest cosine ${worst.toFixed(6)}; the self-test requires more than ${embedderSelfTestMinimumCosine}`);
if (worst <= embedderSelfTestMinimumCosine) process.exitCode = 1;
