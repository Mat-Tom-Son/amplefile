// Fetches the index's embedding model (docs/index-and-recall.md) into the
// ignored cache `out/index-model/`, from the pinned URL, and verifies it
// against the pinned SHA-256 and size in src/shared/index-embedding-model.json.
// A cached copy that still matches is kept; anything else is replaced. A
// failed fetch or a mismatch fails the build: the app never ships without
// the model, or with another one.
//
// `--source <file>` (or AMPLEFILE_INDEX_MODEL_SOURCE) copies a local file
// instead of downloading, for an offline machine that already has the
// model; it is verified the same way.
import { createHash } from "node:crypto";
import { createReadStream, createWriteStream, readFileSync } from "node:fs";
import { mkdir, rename, rm, stat } from "node:fs/promises";
import { join, resolve } from "node:path";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { fileURLToPath } from "node:url";

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const model = JSON.parse(readFileSync(join(rootDir, "src", "shared", "index-embedding-model.json"), "utf8"));
export const indexModelCacheDir = join(rootDir, "out", "index-model");
const target = join(indexModelCacheDir, model.file);
/** A download that stalls this long without a byte fails. */
const stallMs = 60_000;

async function sha256Of(path) {
  const hash = createHash("sha256");
  await pipeline(createReadStream(path), hash);
  return hash.digest("hex");
}

async function matches(path) {
  const info = await stat(path).catch(() => null);
  if (!info?.isFile() || info.size !== model.bytes) return false;
  return await sha256Of(path) === model.sha256;
}

async function fetchTo(path) {
  const controller = new AbortController();
  let timer = setTimeout(() => controller.abort(), stallMs);
  try {
    const response = await fetch(model.url, { signal: controller.signal, redirect: "follow" });
    if (!response.ok || !response.body) throw new Error(`the server answered ${response.status}`);
    const declared = Number(response.headers.get("content-length") ?? NaN);
    if (Number.isFinite(declared) && declared !== model.bytes) throw new Error(`the server offers ${declared} bytes, not ${model.bytes}`);
    let received = 0;
    const body = Readable.fromWeb(response.body);
    body.on("data", (chunk) => {
      received += chunk.length;
      clearTimeout(timer);
      timer = setTimeout(() => controller.abort(), stallMs);
      if (received > model.bytes) controller.abort();
    });
    await pipeline(body, createWriteStream(path));
  } finally {
    clearTimeout(timer);
  }
}

function readOption(name) {
  const index = process.argv.indexOf(name);
  return index >= 0 ? process.argv[index + 1] : undefined;
}

async function main() {
  // The URL names the repository's exact commit, so a later upload there cannot change what a build fetches.
  if (!/^[0-9a-f]{40}$/.test(model.revision ?? "") || !model.url.includes(`/${model.repository}/resolve/${model.revision}/${model.file}`)) {
    throw new Error("src/shared/index-embedding-model.json must name the model's URL at its pinned repository revision.");
  }
  if (await matches(target)) {
    console.log(`Index model verified: ${model.file} (${model.sha256.slice(0, 12)}…).`);
    return;
  }
  await mkdir(indexModelCacheDir, { recursive: true });
  const partial = `${target}.part`;
  await rm(partial, { force: true });
  const source = readOption("--source") ?? process.env.AMPLEFILE_INDEX_MODEL_SOURCE?.trim();
  try {
    if (source) {
      console.log(`Copying the index model from ${source}…`);
      await pipeline(createReadStream(resolve(source)), createWriteStream(partial));
    } else {
      console.log(`Fetching the index model from ${model.url}…`);
      await fetchTo(partial);
    }
    if (!await matches(partial)) {
      throw new Error(`it does not match the pinned SHA-256 ${model.sha256} and size ${model.bytes}`);
    }
    await rm(target, { force: true });
    await rename(partial, target);
  } catch (error) {
    await rm(partial, { force: true });
    throw new Error(`Could not prepare the index model ${model.file}: ${error instanceof Error ? error.message : String(error)}.`);
  }
  console.log(`Index model verified: ${model.file} (${model.sha256.slice(0, 12)}…).`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  await main().catch((error) => {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  });
}

export { model as indexEmbeddingModel, target as indexModelCachePath, matches as indexModelMatches };
