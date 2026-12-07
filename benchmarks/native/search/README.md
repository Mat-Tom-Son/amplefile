# Smart Search relevance

Each receipt compares ordered results from the native reader and the independently compiled Linux release for the same 64 fixture queries over 30 authored documents. Both programs read a release-produced database, the same index after an incremental Rust refresh, and an index built from the original files by Rust. Every query records the expected documents and both programs’ paths, reasons and strength. Hashes identify the relevance set, release code, Rust ranking code and, for the hybrid lane, the actual worker and model used.

Run the lexical comparison with Node 24 available for the release oracle and a disposable temporary profile.

```sh
export AMPLEFILE_RELEASE_LOCAL_JS=/absolute/path/to/released/dist/desktop/src/local
export AMPLEFILE_RELEASE_RELEVANCE_SET=/absolute/path/to/released/tests/fixtures/index-eval/relevance.json
AMPLEFILE_SEARCH_RECEIPT="$PWD/benchmarks/native/search/linux-lexical.json" \
  cargo test -p amplefile-core --test smart_search release_relevance_corpus -- --ignored --nocapture
```

For the hybrid run, build the helper with the locked workspace dependencies and point both implementations at the pinned Granite GGUF. The oracle requires its independently packaged native embedding dependencies.

```sh
cargo build --locked -p amplefile-core --features llama-cpp-2 --bin amplefile-index-worker
export AMPLEFILE_INDEX_WORKER="$PWD/target/debug/amplefile-index-worker"
export AMPLEFILE_INDEX_MODEL=/absolute/path/to/granite-embedding-107m-multilingual-Q8_0.gguf
AMPLEFILE_SEARCH_RECEIPT="$PWD/benchmarks/native/search/linux-hybrid.json" \
  cargo test -p amplefile-core --test smart_search release_relevance_corpus -- --ignored --nocapture
```

The integration test checks freshness and scope separately from corpus relevance. Relevance assertions cover the top result, overlap, answerable queries in the top three, expected files with enough evidence, and unrelated queries returning a strong result. The cross-runtime scores in these fixtures measure ranking quality. Runtime latency and resource measurements belong in the native performance scorecard.

## Warm retrieval latency on Linux

Each implementation first answered all 64 queries once, then answered them in three deterministic permutations against each index. Timings surround the full query call in its own running process and use monotonic clocks. Each cell shows p50 / p95 in milliseconds across the 192 measured queries. Both programs used the same data on the same machine. These timings cover retrieval after startup. Window rendering, CLI round trips and model loading have separate costs.

| Index | Words, released | Words, Rust | Hybrid, released | Hybrid, Rust |
| --- | ---: | ---: | ---: | ---: |
| Release-produced | 3.18 / 11.45 | 1.87 / 3.15 | 11.46 / 18.42 | 5.37 / 9.20 |
| After Rust refresh | 2.67 / 6.26 | 1.93 / 4.90 | 10.09 / 15.84 | 4.96 / 7.54 |
| Rust-produced | 2.43 / 7.73 | 1.62 / 4.33 | 11.31 / 23.08 | 6.48 / 9.91 |

Use the same environment as the relevance check and pass `--release` to Cargo. Add `AMPLEFILE_SEARCH_TIMING_RECEIPT=/absolute/path/to/timing.json` to record the three timing rounds. Each observation contains a query index into the relevance fixture and a duration in microseconds. The receipt records the optimized Rust test binary hash and Node version. The exact embedding helper is identified in the hybrid relevance receipt. Its Rust process wrapper used the development profile and its native llama.cpp library was compiled with CMake Release and `-O3`. This is a single development-machine run with shared system load.

## Document evidence

The isolated Rust document helper accepts bytes over stdin after applying its process sandbox. The Linux fixture tests exercise DOCX paragraphs, XLSX shared strings and rows, PPTX slide order, legacy Excel, MIME email, RTF, EPUB spine order, visible HTML, digitally authored PDF text, picture OCR, multipage TIFF with thumbnail directories and an image-only PDF. They verify the locations returned by a real ranked query after indexing, the XML/ZIP size boundary, and the process's inability to open a file or socket. The OCR fixture ran with the installed Tesseract 5 English data, SHA-256 `7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2`. macOS document sandboxing and packaging need their own run.

```sh
cargo test --locked -p amplefile-core --features document-reader --test document_reader
cargo test --locked -p amplefile-core --features document-reader --test document_reader -- --include-ignored
cargo test --locked -p amplefile-core --test smart_search enabled_indexes
```
