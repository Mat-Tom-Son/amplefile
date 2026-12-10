# Backend structure follow-up

The lane fast-forwarded to `codex/rust-rebuild` at `a0012dfc`. All source
counts below use that revision as the baseline. There are no Desktop source
changes in this lane after the fast-forward.

## Error signatures

The counts include functions under each crate's `src/`, including inline
tests, whose return type is written as `io::Result<…>` or
`std::io::Result<…>`. Counting both spellings makes the threshold independent
of import style. Thin filesystem helpers and frontend adapters are included.

| Crate | Before | After |
| --- | ---: | ---: |
| Core | 575 | 49 |
| Engine | 567 | 57 |
| Host | 304 | 59 |
| CLI | 32 | 1 |
| Platform | 146 | 19 |
| **Total** | **1,624** | **185** |

Clipboard and Computer Control were touched for hygiene. Their signature
counts stayed at 9 and 55. The total including both is 249. Using the earlier
report’s bare `io::Result` count gives 1,678 → 228 across all seven crates.

Each of the five priority crates owns a typed error result. Domain variants
carry failures and the I/O variant preserves foreign errors and their sources.
The Host renders the CLI's folder-selection and Chat lifecycle errors from
named variants. Core owns Search and folder-selection wording, Engine owns
request errors, and Platform owns app-launch errors. Remaining generic
message-bearing errors and compatibility entry points still carry wording
from individual call sites. Those call sites remain part of the error
consolidation work.

## Records and command payloads

The job journal, output counters, History records, delivery records and job
receipt pin use typed records. Graph summaries, scoped Agent views, person
questions and Host request/status queries use typed projections. Six recorded
job rows exercise the 0.4.1 layout, including the difference between null and
absent fields and native sorted serialization. The fixture excludes the
temporary absolute folder prefix of the recording run.

The following counts cover production string indexing and calls to the old
`string` and `rows` helpers. They include outgoing JSON assembly. They do
not count dynamically indexed fields.

| Source | Before | After |
| --- | ---: | ---: |
| Engine job journal, supervisor and counters | 80 | 0 |
| Engine request graph, delivery and collaboration | 35 | 18 |
| Host conversation and request views | 159 | 85 |

Request results can contain user-supplied JSON. The native records also keep
unknown fields for forward-compatible persistence. Existing external
response envelopes still serialize some replies directly to JSON.

The job receipt pin owns the two established command claim shapes. Core
owns generation rotation for Host receipts, Automation receipts and jobs.
Other receipt payloads still have independent response assembly.

The six entry points called out in the original review stayed split.
Physical source lines for the entry points include the function signature.

| Entry point | Before | After |
| --- | ---: | ---: |
| Host conversation dispatch | 184 | 184 |
| Core standard search | 83 | 83 |
| Engine overview | 45 | 45 |
| Core ranking | 142 | 142 |
| CLI execution | 150 | 150 |
| Host management dispatch | 93 | 102 |

## Lock and hygiene changes

The [lock audit](backend-lock-audit.md) lists the guards by protected
resource. Automation settlement, request lookups, Smart Search shutdown,
File Manager connection updates, and the Pi cache release were audited at
their actual guard boundaries. The shared poison recovery helper also
covers Clipboard and Computer Control and those crates inherit the
workspace lints. Platform safety annotations cover Linux and macOS
implementation sites.

## Backend commits

- `fac88ff9`, `a3a4a9ff`, `89740e34`, `6e8de6e6`, `4eb29dda`, and
  `1eafb6ba` introduce the crate error types and migrate callers.
- `1eafb6ba` types the job records, receipt pin, and request views.
  `659c0c34` checks the recorded job rows.
- `71b46795` moves the Automation settlement result load outside its
  locks. `7109b9d5` records the audit.
- `1f60efd4` gives journal generation rotation one owner.
- `66c6b8cc`, `1cf50691`, and `320c0ef4` cover lint inheritance,
  poison recovery, and safety comments.

## Qualification

The final formatting, workspace type check and strict backend lint check
passed. The Cargo commands use one job.

```sh
cargo fmt --all
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 1
cargo clippy --locked --offline -j 1 --all-targets -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli -p amplefile-platform -p amplefile-computer -p amplefile-clipboard -p amplefile-sync -- -D warnings
```

The complete workspace run reported 607 passing tests, one failure, and
21 ignored. All 34 `harness_protocols` scenarios passed. The recorded job
journal test and the Engine status-versus-slow-write test both passed.
One CLI transport timeout test failed during private Host startup while
the Host was blocked in the Btrfs log commit. The exact test passed in a
fresh session after the filesystem resumed. No assertions or timeouts
changed between runs. The result across both runs is 608 passing tests
and 21 ignored, plus the 34 harness scenarios.

```sh
RUST_BACKTRACE=1 RUST_TEST_THREADS=1 bash target/lane-test-env.sh cargo test --workspace --locked --offline -j 1 --no-fail-fast
RUST_BACKTRACE=1 RUST_TEST_THREADS=1 bash target/lane-test-env.sh "$PWD/target/debug/deps/host_cli-4dec99562e7f90a6" --exact a_transport_deadline_preserves_the_act_receipt_for_recovery
```

The wrapper used a disposable HOME, XDG state, and D-Bus session, with
`GVFS_DISABLE_FUSE=1` and the existing reader-model cache. The first run
and focused retry are recorded in `target/backend-followup-tests.log` and
`target/backend-followup-cli-retry.log`.

The workspace, smoke examples, and window drivers built successfully
before running the paired and graphical checks.

```sh
cargo build --workspace --locked --offline -j 1
cargo build --locked --offline -j 1 -p amplefile-desktop --example window-smoke --example accessibility_smoke
cargo build --manifest-path benchmarks/native/window/Cargo.toml --locked --offline -j 1 --bins
```

## Paired 0.4.1 CLI contracts

All four comparisons passed against the extracted `linux-0.4.1` RPM. The
RPM SHA-256 was
`8ab02740df6a7cbe7f2381a5a6fa7b8d25043013b7b73fce002a3057fd20ff6c`.

| Comparison | Passed | Existing owner decisions | Failed |
| --- | ---: | ---: | ---: |
| Contract | 24 | 1 | 0 |
| Mutate | 26 | 0 | 0 |
| Chats | 7 | 7 | 0 |
| CLI flags | 77 | 5 | 0 |
| **Total** | **134** | **13** | **0** |

```sh
GIO_USE_VFS=local bash target/lane-reference/paired.sh backend-followup
```

The wrapper ran the existing `profile_journey` and `compare_contracts` binaries
against the isolated release and native profiles. It reused the release-side
CLI flags capture from this same RPM. The four comparison reports are under
`target/lane-reference/pair-backend-followup-*/comparison.json`.

## Graphical qualification

The Desktop SHA-256 was
`5f92c5d3faef8b0be7c71244ef7f2b591e4d903f32d31794ff9f1bdbd755b564`.
The Engine SHA-256 was
`b5550f8eae59f65f348068e76b7094f7d5507987d324df01370e6edaeafa175d`.
Both matched the paired-contract binaries after rebuilding the smoke drivers.

The first AT-SPI sweep passed 22 of 27 journeys. Three file checks still
used pre-table selectors or counted named cells as rows. Settings looked for
its Chat attachment under the file-row role, and Request Work looked for the
Chat actions under the row that the sidebar redesign had made its sibling.
The drivers now select the existing controls by their roles and accessible
placement. The initial window sweep was stopped after the old example drivers
could not find ordinary file rows. Commits `71fa1254`, `29f58494`,
`933025d0`, `071c4041`, and `96a90600` update the drivers.
The workspace check and example builds passed again after these changes.
The second AT-SPI sweep passed all 27 journeys.

The drivers used private sessions, the extracted 0.4.1 Desktop and CLI,
Openbox from the lane tools, and software Vulkan with two threads. The
AT-SPI log includes the two caret-idle CPU samples.

```sh
source target/backend-followup-gui-env.sh
AMPLEFILE_ATSPI_STARTUP_ATTEMPTS=2 bash benchmarks/native/accessibility/run-parity.sh "$PWD/target/debug/amplefile-desktop" all
bash benchmarks/native/run-all-journeys.sh 'window-*'
```

The aggregate window sweep passed 40 of 46 journeys with zero blocked.
Window Smoke, File Navigation, File Window, and Recorder hit stale smoke
driver assumptions about the in-place Search field, the Search heading
position, or the Search scope control. The Niri and terminal drag drivers
exceeded the Unix socket path limit when starting the compositor in this
checkout. Commits `ed72a539`, `79436294`, `9df79c8f`, and `84e9d928`
correct the drivers and keep the file and Trash accessibility roles distinct.

The format check, all-targets workspace check, and smoke-example build
passed after the final driver edits. File Navigation, File Window, Niri,
terminal drag, and Window Smoke passed in focused runs. Mutter also passed
with the shortened socket directory. The aggregate receipt is in
`target/j.oUynib`. Focused receipts are in the evidence paths printed by
`target/backend-followup-window-retry-*.log`.

The combined Recorder passed all nine scenarios on the updated smoke driver.
All 46 window journeys have a passing result across the aggregate and focused
runs. The backend and Desktop application binaries stayed the same throughout
the window retries.

```sh
for journey in window-smoke window-file-navigation window-file-window window-wayland-niri window-drag-terminal window-wayland-mutter window-recorder; do
  bash benchmarks/native/run-all-journeys.sh "$journey"
done
```

The lane had no remaining fixture mounts or qualification processes after cleanup.
