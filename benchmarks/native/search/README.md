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
