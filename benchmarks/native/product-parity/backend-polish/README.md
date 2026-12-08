# Backend parity against Linux 0.4.1

The lane starts at `d29ca9a1`. The coordinator owns the parity register. The
backend changes leave the desktop crate and existing preview identities intact.

## First index

[The fixture](first-index.rs) puts 10,001 text files across 50 folders. Files
share bytes through hard links so the timing concentrates on enumeration,
reader-state lookups, and publication. It measures the first active index pass
on a fresh profile and verifies the resulting file count. Run the same fixture
against a Core library built from each revision, with the same Cargo profile
and dependencies. Set `core_rlib` to that compilation's library artifact.

```sh
rustc --edition=2024 -L dependency=target/debug/deps \
  --extern "amplefile_core=$core_rlib" \
  benchmarks/native/product-parity/backend-polish/first-index.rs \
  -o target/backend-first-index
run=$(mktemp -d "$PWD/target/backend-index.XXXXXX")
AMPLEFILE_INDEX_WORKER="$run/missing-worker" AMPLEFILE_INDEX_MODEL="$run/missing-model" \
  /usr/bin/time -f 'peak %M KiB' target/backend-first-index "$run/fixture"
```

The benchmark excludes fixture creation from the elapsed time. SQLite's
temporary table holds enumerated paths and pending reader decisions. The
process reads bounded batches and retains only the current file during
content extraction. There is one reader-state lookup per observed identity.
The test `a_file_replaced_after_enumeration_waits_for_the_next_index_pass`
checks the progress total, running coverage, and recovery on the next pass.

The matched debug builds ran on the shared Fedora machine with the reader and
model paths pointed at absent fixture files. Elapsed time excludes fixture
creation. Peak RSS is for the whole fixture process.

| Revision | First index | Peak RSS |
| --- | ---: | ---: |
| Baseline `d29ca9a1` | 180.402 s | 14,392 KiB |
| Bounded file enumeration `f1c77fee` | 211.502 s | 14,184 KiB |

The after run used 208 KiB less peak RSS and took 31.100 s longer in this
sample. Concurrent lane work constrained the timing comparison. The code
bounds the SQLite temporary page cache to 2 MiB and permits the remaining
enumeration data to spill to disk.

## Sharing qualification

The Engine's complete suite runs `harness_protocols`, including a verified
Wayland helper fixture that exercises revocation when a settled Agent Chat is
deleted. For the Host journey, set `AMPLEFILE_TEST_SHARE_HELPER` to the absolute
path of the `harness_protocols` executable Cargo prints. The test installs
the exact helper bytes and Engine under a private fixture directory.

```sh
AMPLEFILE_TEST_SHARE_HELPER="$helper" \
  cargo test --locked --offline -j 2 -p amplefile-host --test desktop_session \
  archiving_and_disconnecting_revoke_a_settled_share -- --ignored --exact
```

The Host journey archives the controlling Chat, then disconnects the
controlling Connected Folder while the helper withholds its exit. The registry
and sharing state change before shutdown completes, and an unrelated file
creation enters while the helper is still stopping. The inherited lock fix is
`f3f0ee51`, which also removed repeated verification around each embedding
commit.
