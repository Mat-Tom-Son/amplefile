# Desktop architecture qualification

`FileManager` went from 73 fields in `main.rs` to 12 in `file_window.rs`.
The window coordinates navigation, the file browser, sidebar, inspector,
window chrome, Chat, Search, and its accessible surface. The startup,
tab session, tab strip, search pipeline, composer, and transcript each
have their own modules. [Desktop ownership map](../../../../crates/amplefile-desktop/src/README.md)

Model readiness schedules focus transfer. Location, activation and listing
events advance the tour or report a missing target. Info context changes
schedule folder suggestions. Question and Agent history updates prepare
their views, and the composer hint follows its inputs. Accessibility updates
the root on activation and title changes. The renderer samples motion and
collects control semantics while an assistive client is listening. Tests
cover root revisions, reuse of a stable frame, and new rows after scroll.

## Release performance

Five alternating pairs compared optimized Desktop builds of `b921c4fd`
and `33b6ab61` against the same 100,000 files. Both sides used the same
Engine binary, a fresh private X11 session per trial, and lavapipe with
four threads. Stationary samples lasted 30 seconds. CPU percentages use
one logical core as the denominator. [Raw paired samples](paired-release.json)

| Workload | Baseline median | Candidate median | Median paired change |
| --- | ---: | ---: | ---: |
| List wheel to changed filename pixels | 24.855 ms | 24.835 ms | +0.074 ms |
| Icons wheel to changed filename pixels | 24.838 ms | 24.858 ms | +0.032 ms |
| Stationary Desktop CPU | 0.400% | 0.400% | 0.000 pp |
| Stationary Engine CPU | 0.033% | 0.033% | 0.000 pp |

Both median paired wheel changes were below the 8 ms polling interval.
Across the 40 wheel samples per side, List p95 fell from 33.757 ms to
26.095 ms. Icons p95 moved from 33.045 ms to 33.167 ms.

```sh
cargo build --release --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
cargo build --release --locked --offline -j 2 -p amplefile-desktop --bin amplefile-desktop
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  "$baseline" "$candidate" target/desktop-architecture/paired-release \
  --mode list --mode icons --pairs 5 --seconds 30
```

## Build and test checks

The baseline is `b921c4fd` and the final source build is `33b6ab61`.
Both optimized binaries were built from the same scratch source directory.
The reference window journeys used the published Linux 0.4.1-1 RPM in a
disposable extraction because the installed app was 0.5.0.
[Qualification input versions and hashes](inputs.tsv)

All commands below passed. The workspace ran 665 tests with 21 ignored and
completed the separate `harness_protocols` executable. After the watched
listing fix, the standalone desktop suite ran 150 tests with one ignored.
The geometry check reported zero legacy calls across zero files.

```sh
cargo fmt --all --check
python3 -I scripts/check-ui-geometry.py
python3 -I scripts/check-gpui-vendor.py
node scripts/check-repository.mjs
git diff --check b921c4fd
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --locked --offline -j 2 --all-targets --workspace -- -D warnings
unset CARGO_PROFILE_TEST_DEBUG
dbus-run-session -- cargo test --locked --offline -j 2 --no-fail-fast --workspace
dbus-run-session -- cargo test --locked --offline -j 2 --no-fail-fast -p amplefile-desktop
```

The fixtures ran with a separate home and XDG profile, a private display and
session bus, and `GVFS_DISABLE_FUSE=1`. The AT-SPI sweep used
`GIO_USE_VFS=local` and the window CPU sampler. The initial sweep exposed a
missing tour warning when the folder listing changed between navigations.
The focused `tour-failures` rerun passed after the watcher began notifying
the tour about listing changes.

```sh
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli \
  --bins --example window-smoke --example accessibility_smoke
cargo build --locked --offline -j 2 --manifest-path benchmarks/native/window/Cargo.toml \
  --target-dir target --bin profile_journey --bin record_journeys --bin amplefile-window-pilot
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all
benchmarks/native/run-all-journeys.sh 'window-*'
```

The window sweep passed 45 of 46 journeys on its first run. File Navigation
missed the grouping menu after Copy Paths. It passed in a fresh session,
bringing the total to 46 of 46. The Recorder completed all nine scenarios,
and both private Wayland compositor journeys and the Terminal journey passed.

The final AT-SPI sweep passed 25 of 27 walks. Settings Controls timed out
expanding the recorded command during the sweep and passed in a fresh
session, bringing the total to 26 of 27. Listing Details timed out at the
same selected-caption paint assertion on the baseline and candidate
optimized binaries. A separate run verified the tile's selected state and
captured byte-identical caption crops with SHA-256
`5f59854d2eec6899295400c1a3b2b4bafb3eccb41e2f07ecf552995616863372`.
The full AT-SPI gate still has that baseline failure.
[Listing Details assertion](../../accessibility/parity.py#L1365) ·
[Matching caption crop](listing-details-caption.png)

```sh
benchmarks/native/run-all-journeys.sh window-file-navigation
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop settings-controls
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop listing-details
benchmarks/native/accessibility/run-parity.sh "$baseline" listing-details
benchmarks/native/accessibility/run-parity.sh "$candidate" listing-details
```

The lane finished with zero mounts in `/proc/mounts` and zero surviving
processes running executables from its `target/` tree.
