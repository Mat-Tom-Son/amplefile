# Backend parity against Linux 0.4.1

The earlier backend polish pass started at `d29ca9a1`. Domain5 follows up the
remaining BE-DOM findings. The coordinator owns the register. The window uses
the preview’s existing profile and command identity.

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

## Window checks

The released and preview Settings windows ran in separate disposable
1280 × 800 X11 sessions. The preview reported intermediate progress for 12
files, gave an estimate during embedding, and cleared the live progress
record when the index finished. The existing Settings drivers are
`benchmarks/native/product-parity/settings/run.sh release` and
`benchmarks/native/product-parity/settings/run.sh native-index`.

The [Best Matches driver](best-matches-window.py) registers a folder and
indexes 12 matching text files. Ctrl+R reloads its registration in the window.
Ctrl+F searches from the folder root. AT-SPI returned [eight distinct Best
Matches](best-matches-window.json) with ordinary matches below. From the
repository root, run it with built desktop, Engine and CLI binaries.

```sh
work=$(mktemp -d "$PWD/target/bp-view.XXXXXX")
mkdir -p "$work"/{home,config,data,cache,runtime,profile,tmp}
chmod 700 "$work/runtime"
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u AT_SPI_BUS_ADDRESS -u DBUS_SESSION_BUS_ADDRESS \
  HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" \
  XDG_CACHE_HOME="$work/cache" XDG_RUNTIME_DIR="$work/runtime" \
  AMPLEFILE_DESKTOP_STATE_DIR="$work/profile" AMPLEFILE_CLI_STATE_DIR="$work/profile" \
  AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 GSETTINGS_BACKEND=memory \
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  TMPDIR="$work/tmp" PYTHONDONTWRITEBYTECODE=1 \
  dbus-run-session -- xvfb-run -a -s '-noreset -screen 0 1280x800x24' \
  /usr/bin/python3 benchmarks/native/product-parity/backend-polish/best-matches-window.py "$work"
```

The [History interruption driver](../domain4/history-window.sh) preserved the
original through startup and Disconnect and returned it byte-for-byte through
the window's Restore button. It also preserved a later occupant. The older
[domain2 recovery driver](../domain2/window.py) timed out on its two History
deletes. The Host suite passed its row-receipt, delete and restore checks.

## Domain5 window checks

[The paired window driver](domain5-window.sh) runs the installed Linux 0.4.1
release and the preview on separate 1280 × 800 X11 displays and private
session buses. Both runs register an ordinary folder through a symlinked
ancestor and select three text files. Delete creates three row receipts and
one History restore point. Undo restores all three original byte sequences.
The driver also checks the written ancestor in the path bar with a file selected.

The preview driver leaves a **Connect This Folder** menu open while the
Engine registers the child, then invokes the original menu item and reads
the refusal from AT-SPI. It also opens a Standard Folder, checks that the root
file’s text match precedes its subfolder’s match, and opens system Trash.
These reads leave both journals byte-for-byte unchanged.
[Recorded results](domain5-evidence.json)

```sh
bash benchmarks/native/product-parity/backend-polish/domain5-window.sh release
bash benchmarks/native/product-parity/backend-polish/domain5-window.sh native
bash benchmarks/native/product-parity/backend-polish/noreplace-mount.sh
```

## Disposition

| ID | Status | Commit and evidence |
| --- | --- | --- |
| BE-DOM-024 | Closed | `16072048`. Entry and recovery tests refuse a path inside or containing a nested Connected Folder and check the path, owner, and released text. |
| BE-DOM-028 | Closed by documented preview policy | `b1bf3e8b`, `25a79b9d`. The real managed creation and portable Role test verifies the owner-only defaults. |
| BE-DOM-029 | Closed by documented preview policy | `11af97af`. The Connect fixture refuses reserved paths and a path with invalid UTF-8. |
| BE-DOM-030 | Closed by documented preview policy | `e546529c`. The real folder listing hides a UUID stage and shows an ordinary hidden name with the same prefix when requested. |
| BE-DOM-057 | Closed | `6d4e7df1`, `d94d59f0`. Empty Trash includes a payload and stray record that arrived after listing, tested against a disposable Trash. |
| BE-DOM-058 | Closed at the backend | `94e1a687`, `89ecdb45`, `8a0e6e88`. A damaged record is listed with `canPutBack: false` and the reason. The host response carries the kind, source and additive ISO timestamp. The window still needs to display the per-row capability. |
| BE-DOM-059 | Closed | `416ab7c6`. Host IPC moves a file into owned 0755 home Trash folders, and the same test refuses a group-writable destination with the source intact. |
| BE-DOM-063 | Closed for selection size | `90e36d78`, `8a0e6e88`. Compress writes a readable Zip64 archive with 200,101 entries and the expected contents. Mount and depth checks remain. |
| BE-DOM-085 | Closed | `e79bb846`, `0e5d4ade`. History tests exercise uncovered current content, a folder collision, nested ownership and an unavailable version. |
| BE-DOM-100 | Closed | `b1678cec`. Core ranking accepts the window's empty root-relative search path. The indexed fixture and AT-SPI journey verify eight ranked rows from twelve matches. |
| BE-DOM-128 | Closed | `751bf6da`. The real harness suite checks the exact question, result and job command limit wording. |
| BE-DOM-138 | Closed | `d9d5814d`, `05d08c31`. The Engine suite checks Tool and CLI attribution, an 8 MiB rotation, recovery from the previous generation, and removal of expired records in both generations. Engine4's Pi script checks external MCP output, early matching and service completion through the same route. |

| ID | Status | Remaining evidence or implementation |
| --- | --- | --- |
| BE-ENG-006 | Partial | Managed Node works in the no-system-Node fixture. Real vendor package installs and signed-in turns on a Node-free machine remain unqualified. |
| BE-ENG-024 | Partial | The Claude Code and Antigravity harness journeys wait while the provider process reports completion. A task that outlives that process still needs a durable completion source. |
| BE-ENG-029 | Partial | The private Pi turn wrote and reread the metric preference, and the resume fixture propagated changed instructions. Independent model behavior remains unqualified. |
| BE-ENG-073 | Partial | Asynchronous uncertain-effect errors exist. Synchronous native X11 still needs bounded process isolation. |
| BE-ENG-078 | Partial | The Pi fixture checks preflight, per-line matching, exit output and service behavior. Fractional waits and release regex and output-window semantics still differ. |
| BE-ENG-113 | Partial | The Engine4 Pi fixture records one picture step. Live Claude Code and ACP picture step rendering remains unqualified. |
| BE-ENG-121 | Partial | Some Computer Control results have prose. Root lists, text reads and full action formatting still differ. |
| BE-DOM-012 | Closed at the domain boundary | The compatibility suite covers the released written-path reconnect, a fresh path-derived identity, migration of an existing preview checkpoint, a move through the migrated registration, and protection of its physical ancestor. |
| BE-DOM-041 | Per-item receipts | The Host Cut fixture checks three separate departures including an error for the original the filesystem refused to release. |
| BE-DOM-050 | Journal exclusions | The Host fixture checks both journals across plain Copy, Trash listing, Move to Trash, and Put Back. |
| BE-DOM-044 | Closed for window rename and transfer | [The fuse2fs fixture](noreplace-mount.sh) verifies that `renameat2` returns `EINVAL` for `RENAME_NOREPLACE`. It checks an occupied name, a plain rename and folder move, staged copy publication, and registration followed by rename and move inside a Connected Folder on that mount. |
| BE-DOM-049 | Shared restore point | The Host IPC fixture deletes three rows, verifies that they point to one restore point, and restores their original bytes in one action. |
| BE-DOM-055 | Settled-work wording | The Host suite covers direct deletion and moving out during an outstanding Worker turn. The Engine fixture checks the running Automation and files-hop reason. |
| BE-DOM-061 | Copy and release | The transfer suite checks that Copy preserves bytes, mode and mtime without the source xattr, and that a move between the worktree and tmpfs retains an original whose destination lacks that xattr. |
| BE-DOM-084 | Restore preview | A Core test checks the would-write and would-remove sets, a folder collision, and verifies there are no new objects or checkpoints. |
| BE-DOM-089 | Files-first pages | The search suite checks the files-first continuation, file and byte stop reasons, the UTF-16 query limit, and a long-path fixture that crosses the result-byte budget without skipping rows. |
| BE-DOM-093 | Worker recall coverage | Engine tests exercise single-folder and tree recall over real indexed files, unsupported and oversized files, stale hits, and an empty search. |
| BE-DOM-094 | Ranked coverage | The active-refresh fixture remains in Core. The low-power queue fixture checks both single-folder and everywhere ranked coverage while work is pending. |
| BE-DOM-027 | Nested Connect refusals | The Host fixture checks connecting an existing child, a subfolder owned by that child, hidden Pi data, and an eligible new child. |
| BE-DOM-079, 080, 081, 095 | Blocked | Packaged readers and OCR remain explicitly blocked. |
| BE-ENG-007–011 | Blocked | Browser tools remain explicitly blocked. |


Archive and Agent Chat deletion still perform helper cleanup under their
Host work fence. Disconnect releases the Host work fence and Automation
removal guard before waiting for the helper.
[Chat edit and deletion](../../../../crates/amplefile-host/src/chat_edit.rs#L163)
[Connected Folder removal](../../../../crates/amplefile-host/src/history.rs#L273)

## Final check commands

Run these sequentially with the lane's `LIBRARY_PATH` and a disposable home,
profile, and temporary directory.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --locked --offline -j 2 --all-targets -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli -p amplefile-platform -p amplefile-clipboard -p amplefile-computer -- -D warnings
cargo test --locked --offline -j 2 --no-fail-fast -p amplefile-core
cargo test --locked --offline -j 2 --no-fail-fast -p amplefile-engine -p amplefile-host -p amplefile-platform
cargo test --locked --offline -j 2 --no-fail-fast -p amplefile-engine
cargo test --manifest-path native/linux-wayland/Cargo.toml --target-dir target --locked --offline -j 2
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke
```

The last Engine pass includes the retention check for the rotated job journal.
Both complete Engine invocations run the custom `harness_protocols` executable.
The workspace still reports the existing future-incompatibility notice for
`proc-macro-error2`. Workspace formatting was scoped back to the touched
files after rustfmt reported unrelated desktop formatting.
