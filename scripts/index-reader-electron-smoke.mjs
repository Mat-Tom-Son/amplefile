// The index reader under Electron (docs/index-and-recall.md): started as a
// utility process the way the app starts it, it reads a PDF's text with
// PDF.js and recognizes a picture and a scanned page with tesseract.js, with
// its heap bound in place. `--asar <app.asar>` runs the reader from a packaged
// app's archive (its entries, tesseract.js, the WebAssembly cores, and the
// language models all read from inside it); by default it runs the build in
// dist/. Run with Electron: `electron scripts/index-reader-electron-smoke.mjs`.
import assert from "node:assert/strict";
import { cpSync, existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import Module, { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { app } from "electron";

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const asarIndex = process.argv.indexOf("--asar");

/**
 * The packages the reader loads (and its thread's), by the module that asks
 * for them: each must resolve inside the archive or its unpacked sibling.
 */
const readerPackages = [
  ["dist/desktop/src/local/index/reader-process.js", ["@napi-rs/canvas", "pdfjs-dist/package.json", "tesseract.js", "@tesseract.js-data/eng/package.json", "@tesseract.js-data/spa/package.json", "@tesseract.js-data/deu/package.json", "@tesseract.js-data/jpn/package.json"]],
  ["node_modules/tesseract.js/src/worker-script/node/getCore.js", ["wasm-feature-detect", "tesseract.js-core/tesseract-core-relaxedsimd-lstm", "tesseract.js-core/tesseract-core-simd-lstm", "tesseract.js-core/tesseract-core-lstm"]],
  ["node_modules/tesseract.js/src/worker-script/index.js", ["regenerator-runtime/runtime", "bmp-js", "is-url"]],
];
/** Ancestors of the copied archive hold these, each a module that throws when loaded. */
const poisoned = ["@napi-rs/canvas", "pdfjs-dist", "tesseract.js", "tesseract.js-core", "@tesseract.js-data/eng", "@tesseract.js-data/spa", "@tesseract.js-data/deu", "@tesseract.js-data/jpn", "wasm-feature-detect", "regenerator-runtime", "bmp-js", "is-url"];
const coreNames = ["tesseract-core", "tesseract-core-simd", "tesseract-core-relaxedsimd", "tesseract-core-lstm", "tesseract-core-simd-lstm", "tesseract-core-relaxedsimd-lstm"];

// A packaged archive is read from a copy in a temporary folder outside this
// checkout, with no module search path of the environment's and poisoned
// packages above it, so nothing it lacks can be found elsewhere instead (as a
// module the archive leaves out once was); then each package the reader
// loads must resolve inside the copy.
const appRoot = asarIndex >= 0 ? copyArchiveAway(resolve(process.argv[asarIndex + 1])) : rootDir;
if (asarIndex >= 0) assertResolvesInside(appRoot);

function copyArchiveAway(archive) {
  // The temporary folder is never inside the checkout, whatever TMPDIR says.
  const base = realpathSync(tmpdir());
  const isolatedBase = base === rootDir || base.startsWith(`${rootDir}${sep}`) ? realpathSync("/tmp") : base;
  const away = realpathSync(mkdtempSync(join(isolatedBase, "amplefile-reader-smoke-")));
  process.on("exit", () => { process.noAsar = true; rmSync(away, { recursive: true, force: true }); });
  // No search path from the environment, here or in the reader this starts; and no global folders.
  delete process.env.NODE_PATH;
  process.env.TMPDIR = away;
  Module.globalPaths.length = 0;
  for (const name of poisoned) {
    const directory = join(away, "node_modules", name);
    mkdirSync(directory, { recursive: true });
    const thrower = `throw new Error(${JSON.stringify(`The index reader's ${name} escaped the archive.`)});\n`;
    writeFileSync(join(directory, "package.json"), JSON.stringify({ name, main: "index.js" }));
    writeFileSync(join(directory, "index.js"), thrower);
    if (name === "tesseract.js-core") for (const core of coreNames) writeFileSync(join(directory, `${core}.js`), thrower);
    if (name === "regenerator-runtime") writeFileSync(join(directory, "runtime.js"), thrower);
  }
  process.noAsar = true;
  try {
    mkdirSync(join(away, "application"));
    cpSync(archive, join(away, "application", "app.asar"));
    if (existsSync(`${archive}.unpacked`)) cpSync(`${archive}.unpacked`, join(away, "application", "app.asar.unpacked"), { recursive: true });
  } finally {
    process.noAsar = false;
  }
  return join(away, "application", "app.asar");
}

function assertResolvesInside(archive) {
  const inside = (path) => path.startsWith(`${archive}${sep}`) || path.startsWith(`${archive}.unpacked${sep}`);
  for (const [from, names] of readerPackages) {
    const require = createRequire(join(archive, from));
    for (const name of names) {
      const resolved = require.resolve(name);
      assert.ok(inside(resolved), `${name} (asked for by ${from}) resolves outside the archive: ${resolved}`);
    }
  }
  assert.ok(!inside(dirname(archive)), "the archive's folder is not itself inside it");
}
const indexDir = join(appRoot, "dist", "desktop", "src", "local", "index");

app.on("window-all-closed", () => {});
let failed = false;
void app.whenReady()
  .then(runSmoke)
  .then(() => console.log(`Index reader Electron smoke passed (${asarIndex >= 0 ? appRoot : "dist"}).`))
  .catch((error) => { failed = true; console.error(error); })
  .finally(() => app.exit(failed ? 1 : 0));

async function runSmoke() {
  const { IndexReader } = await import(pathToFileURL(join(indexDir, "reader.js")).href);
  // The app's own launcher: a utility process, as the app starts it.
  const { electronIndexWorkerLauncher: launcher } = await import(pathToFileURL(join(appRoot, "dist", "desktop", "desktop", "src", "index-worker-launcher.js")).href);
  // The heap bound reaches a utility process, the host can read its memory,
  // and the reader starts as the utility process it is: PDF.js's process.type
  // setting is made only inside it, when it first reads a PDF.
  const ready = await new Promise((resolveReady, reject) => {
    const child = launcher(join(indexDir, "reader-process.js"), { heapMb: 1024 });
    const timer = setTimeout(() => { child.kill(true); reject(new Error("The reader did not start.")); }, 30_000);
    child.onMessage(async (message) => {
      if (message?.type !== "ready") return;
      clearTimeout(timer);
      const memory = await child.memoryBytes();
      child.kill();
      resolveReady({ ...message, memory });
    });
  });
  assert.ok(ready.heapLimit > 900 * 1024 ** 2 && ready.heapLimit < 1300 * 1024 ** 2, `heap limit ${ready.heapLimit}`);
  assert.equal(ready.processType, "utility");
  assert.ok(ready.memory > 10 * 1024 ** 2 && ready.memory < 1024 ** 3, `memory ${ready.memory}`);
  assert.equal(process.type, "browser", "the main process is untouched");

  const canvas = createRequire(join(appRoot, "package.json"))("@napi-rs/canvas");
  const picture = (lines) => {
    const surface = canvas.createCanvas(1200, 80 + lines.length * 60);
    const context = surface.getContext("2d");
    context.fillStyle = "#ffffff"; context.fillRect(0, 0, surface.width, surface.height);
    context.fillStyle = "#111111"; context.font = "38px sans-serif";
    lines.forEach((line, index) => context.fillText(line, 40, 60 * (index + 1)));
    return { surface, png: surface.toBuffer("image/png"), jpeg: surface.toBuffer("image/jpeg", 90) };
  };
  const scanned = picture(["Lighthouse keeper rota", "Lamp checks every evening at dusk."]);
  const textPdf = pdf([{ text: "Tide tables for the northern harbour." }, { image: scanned }]);

  const reader = new IndexReader({ launcher, workers: () => 2 });
  try {
    const started = performance.now();
    const image = await reader.read({ kind: "image", bytes: picture(["Offline text recognition in Electron"]).png });
    assert.equal(image.status, "read", JSON.stringify(image));
    assert.match(image.result.pages[0].text, /Offline text recognition in Electron/);
    const document = await reader.read({ kind: "pdf", mode: "text", bytes: textPdf });
    assert.equal(document.status, "read", JSON.stringify(document));
    assert.match(document.result.pages.find((page) => page.page === 1)?.text ?? "", /Tide tables for the northern harbour/);
    assert.deepEqual(document.result.needsRecognition, [2]);
    const scan = await reader.read({ kind: "pdf", mode: "pages", pages: [2], bytes: textPdf });
    assert.equal(scan.status, "read", JSON.stringify(scan));
    const page2 = scan.result.pages.find((page) => page.page === 2);
    assert.equal(page2?.recognized, true);
    assert.match(page2?.text ?? "", /Lighthouse keeper rota/);
    // After PDF.js ran in it, the same reader still recognizes a picture.
    assert.equal((await reader.read({ kind: "image", bytes: picture(["Still reading after a PDF"]).png })).status, "read");
    console.log(`Read a picture and a two-page PDF (one page recognized) in ${Math.round(performance.now() - started)} ms.`);
  } finally {
    await reader.close();
  }
}

/** A PDF of text pages and full-page pictures. */
function pdf(pages) {
  const objects = [];
  const add = (value) => { objects.push(value); return objects.length; };
  const catalog = add(""); const pagesObject = add(""); const font = add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
  const kids = [];
  for (const page of pages) {
    let resources = `/Font << /F1 ${font} 0 R >>`;
    let content = "";
    if (page.image) {
      const { width, height } = page.image.surface;
      const jpeg = page.image.jpeg;
      const image = add({ dict: `<< /Type /XObject /Subtype /Image /Width ${width} /Height ${height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ${jpeg.length} >>`, data: jpeg });
      resources += ` /XObject << /Im1 ${image} 0 R >>`;
      content = `q 612 0 0 ${Math.round(612 * height / width)} 0 ${792 - Math.round(612 * height / width)} cm /Im1 Do Q`;
    } else {
      content = `BT /F1 14 Tf 54 720 Td (${page.text}) Tj ET`;
    }
    const stream = add({ dict: `<< /Length ${Buffer.byteLength(content, "latin1")} >>`, data: Buffer.from(content, "latin1") });
    kids.push(add(`<< /Type /Page /Parent ${pagesObject} 0 R /MediaBox [0 0 612 792] /Resources << ${resources} >> /Contents ${stream} 0 R >>`));
  }
  objects[catalog - 1] = `<< /Type /Catalog /Pages ${pagesObject} 0 R >>`;
  objects[pagesObject - 1] = `<< /Type /Pages /Kids [${kids.map((kid) => `${kid} 0 R`).join(" ")}] /Count ${kids.length} >>`;
  const parts = [Buffer.from("%PDF-1.4\n", "latin1")];
  let length = parts[0].length;
  const offsets = [];
  objects.forEach((object, index) => {
    offsets.push(length);
    const bytes = typeof object === "string"
      ? Buffer.from(`${index + 1} 0 obj\n${object}\nendobj\n`, "latin1")
      : Buffer.concat([Buffer.from(`${index + 1} 0 obj\n${object.dict}\nstream\n`, "latin1"), object.data, Buffer.from("\nendstream\nendobj\n", "latin1")]);
    parts.push(bytes);
    length += bytes.length;
  });
  parts.push(Buffer.from(`xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((offset) => `${String(offset).padStart(10, "0")} 00000 n \n`).join("")}trailer\n<< /Size ${objects.length + 1} /Root ${catalog} 0 R >>\nstartxref\n${length}\n%%EOF\n`, "latin1"));
  return Buffer.concat(parts);
}
