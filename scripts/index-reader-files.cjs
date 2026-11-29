// What the packaged app carries for the index reader's PDF text and text
// recognition (docs/index-and-recall.md, docs/macos-build.md), shared by the
// builder configuration, the packaged-app verifier, and the tests so they
// cannot disagree.
//
// tesseract.js, its WebAssembly core, and the language models are read with
// the file system from inside `app.asar` (Electron reads the archive in worker
// threads too), so ASAR integrity covers them; only what recognition uses
// ships.

/**
 * The bundled language models: one file each, the `4.0.0_best_int` variant
 * (LSTM only, 8-bit integer weights: the smallest of the packages' variants,
 * and the one tesseract.js itself picks for its LSTM engine). Pinned here,
 * byte for byte.
 */
const indexReaderLanguages = [
  { language: "eng", path: "@tesseract.js-data/eng/4.0.0_best_int/eng.traineddata.gz", bytes: 2952873, sha256: "45b4cb346724ac1774f1c36f42f182b887bcdb28ebe63e6fff90ac41f3fcff91" },
  { language: "spa", path: "@tesseract.js-data/spa/4.0.0_best_int/spa.traineddata.gz", bytes: 2100190, sha256: "40be52f97b5d4eb7460073dc1f94cd546b27150333c0bf854ed7e7132db6bceb" },
  { language: "deu", path: "@tesseract.js-data/deu/4.0.0_best_int/deu.traineddata.gz", bytes: 1333102, sha256: "306c4280d0cbed46fbff727486bd43b92730181bae80f56941a091f363bdf28b" },
  { language: "jpn", path: "@tesseract.js-data/jpn/4.0.0_best_int/jpn.traineddata.gz", bytes: 2030256, sha256: "2b63ebfbf1484de4a08ce53b29ef98a1c17658a93cbd38acb665d7d316d0be88" },
];

/** The WebAssembly builds of Tesseract the LSTM engine loads: relaxed SIMD, SIMD, or neither, as the runtime supports. */
const tesseractCoreFiles = [
  "tesseract-core-relaxedsimd-lstm.js", "tesseract-core-relaxedsimd-lstm.wasm",
  "tesseract-core-simd-lstm.js", "tesseract-core-simd-lstm.wasm",
  "tesseract-core-lstm.js", "tesseract-core-lstm.wasm",
];

/**
 * Paths under node_modules that recognition never loads, left out of the app:
 * the legacy-engine cores and every core embedded as base64 for browsers
 * (`*.wasm.js`), each language's larger legacy-and-LSTM model (`4.0.0`),
 * tesseract.js's browser bundles and examples, the browser-only cache and
 * gunzip packages, and its copy of `node-fetch` (only loaded where there is
 * no built-in `fetch`; Electron and Node have one, and the reader refuses the
 * network anyway).
 */
const indexReaderUnusedPaths = [
  "tesseract.js-core/tesseract-core.js", "tesseract.js-core/tesseract-core.wasm",
  "tesseract.js-core/tesseract-core-simd.js", "tesseract.js-core/tesseract-core-simd.wasm",
  "tesseract.js-core/tesseract-core-relaxedsimd.js", "tesseract.js-core/tesseract-core-relaxedsimd.wasm",
  "tesseract.js-core/tesseract-core.wasm.js", "tesseract.js-core/tesseract-core-simd.wasm.js", "tesseract.js-core/tesseract-core-relaxedsimd.wasm.js",
  "tesseract.js-core/tesseract-core-lstm.wasm.js", "tesseract.js-core/tesseract-core-simd-lstm.wasm.js", "tesseract.js-core/tesseract-core-relaxedsimd-lstm.wasm.js",
  ...indexReaderLanguages.map((entry) => `@tesseract.js-data/${entry.language}/4.0.0`),
  "tesseract.js/dist", "tesseract.js/docs", "tesseract.js/examples", "tesseract.js/scripts", "tesseract.js/karma.conf.js",
  "tesseract.js/node_modules/node-fetch",
  // tesseract.js's own thread script and its disk cache: the reader's
  // recognition thread replaces both (reader-recognition-thread.ts).
  "tesseract.js/src/worker-script/node/index.js", "tesseract.js/src/worker-script/node/cache.js",
  "zlibjs", "idb-keyval", "opencollective-postinstall",
];

/**
 * Notices THIRD_PARTY_NOTICES.md must carry for what the reader ships: PDF.js,
 * tesseract.js and its core, Tesseract, Leptonica, the image and compression
 * libraries built into the WebAssembly core, and the language models.
 */
const indexReaderNotices = ["PDF.js", "tesseract.js", "tesseract.js-core", "Tesseract", "Leptonica", "libpng", "Independent JPEG Group", "LibTIFF", "zlib", "libwebp", "tessdata_best"];

/** The reader's own entries, which run from the archive: the process and its recognition thread. */
const indexReaderEntries = [
  "dist/desktop/src/local/index/reader-process.js",
  "dist/desktop/src/local/index/reader-recognition-thread.js",
];

module.exports = { indexReaderLanguages, tesseractCoreFiles, indexReaderUnusedPaths, indexReaderEntries, indexReaderNotices };
