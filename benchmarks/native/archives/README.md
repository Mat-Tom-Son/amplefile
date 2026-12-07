# Linux archive measurements

The release and native file-operation services compressed the same directory and extracted the resulting ZIP beside it. Each extraction collided with the original directory and kept both. The benchmark verified a SHA-256 over every extracted path and its bytes before cleaning up. Node ran the independently compiled Linux release modules. Rust ran in release mode. The services stayed warm, alternated execution order, and used the same tmpfs. The receipt records ten pairs per case after one warm-up pair, both archive sizes, input hashes, source hashes, CPU and toolchains.

| Fixture | Compress release | Compress Rust | Extract release | Extract Rust | ZIP bytes release / Rust |
|---|---:|---:|---:|---:|---:|
| 256 files of 1 KiB each | 133.10 ms | 13.44 ms | 74.26 ms | 16.84 ms | 82,215 / 78,119 |
| One 8 MiB file | 55.46 ms | 45.32 ms | 19.78 ms | 9.96 ms | 1,288,142 / 1,288,125 |

Times are medians from one Linux development machine. They cover metadata reads, compression or extraction, working-directory cleanup and publication. The native calls also record crash-cleanup state and check ownership. Real disks, Finder quarantine, desktop IPC, and window rendering require separate measurements. Both fixtures contain deterministic mixtures of repeated and variable bytes. Input entropy and the number of files affect compression time and size.

Reproduce the measurement with Node 24 and the compiled independent release on this machine or another Linux machine.

```sh
export AMPLEFILE_RELEASE_LOCAL_JS=/absolute/path/to/released/dist/desktop/src/local
AMPLEFILE_ARCHIVE_RECEIPT="$PWD/benchmarks/native/archives/linux.json" \
  cargo test --locked --release -p amplefile-core --test archive_benchmark -- --ignored
```

The functional suite exercises ZIP, Zip64 offsets beyond 4 GiB, TAR and gzip against Python's independent library, first-entry handling for duplicates, safe symbolic links, path rejection, instruction files, recoverable replacement, changed destinations, cancellation during streaming and process-exit cleanup.

```sh
cargo test --locked -p amplefile-core --test archive -- --include-ignored
cargo test --locked -p amplefile-host --test desktop_session window_archives_are_receipted_and_cancellable_while_streaming
```
