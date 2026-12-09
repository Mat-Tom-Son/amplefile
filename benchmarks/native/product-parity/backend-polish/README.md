# Backend parity against Linux 0.4.1

The lane starts at `d29ca9a1`. The coordinator owns the parity register. The
backend changes leave the desktop crate and existing preview identities intact.

## First index

[The fixture](first-index.rs) keeps 10,001 text files across 50 folders. Most
files share their bytes through hard links. One file per folder has an
independent inode, so replacing it on the incremental pass leaves the
remaining identities stable. Each measurement uses a fresh profile on the
same fixture folder. It verifies the first and incremental file counts and
requires fresh ranked hits from the replacement files.

Build the matching Core libraries with the same Cargo profile and locked
dependencies. Save each library artifact before building the next revision.
Compile the current fixture against each library. Point `core_rlib` to the
saved artifact for that build and use a different path for each executable.

```sh
rustc --edition=2024 -L dependency=target/debug/deps \
  --extern "amplefile_core=$core_rlib" \
  benchmarks/native/product-parity/backend-polish/first-index.rs -o "$fixture_executable"
python3 benchmarks/native/product-parity/backend-polish/first-index.py \
  target/first-index-base target/first-index-candidate --scratch target --strace
```

The driver alternates base-first and candidate-first pairs and prints each
sample, followed by the median, min, max, and sample variance in ms². Search
is the median of 15 lexical recalls inside each run. The timings exclude
fixture creation, profile setup, input changes and syscall tracing. The
trace counts an additional first pass per build after profile setup.
On Linux hosts without `strace`, the fixture can use the
[local syscall counter](count-index-syscalls.c). It counts entry events for
the same five syscalls in the fixture process.

```sh
cc -O2 -Wall -Wextra benchmarks/native/product-parity/backend-polish/count-index-syscalls.c \
  -o target/count-index-syscalls
python3 benchmarks/native/product-parity/backend-polish/first-index.py \
  target/first-index-base target/first-index-candidate --scratch target \
  --trace-with target/count-index-syscalls
```

### Index-perf results

Five alternating pairs compared `3932f13b` and `ab47a3bb` using matched
debug builds on the shared Fedora machine's NVMe-backed Btrfs volume. The
sample spread includes concurrent verification and build work.

| Phase | Base median (range) | Candidate median (range) |
| --- | ---: | ---: |
| First index | 293.205 s (193.082–317.943) | 4.792 s (3.484–7.449) |
| Incremental re-index | 1,795.325 ms (928.628–3,503.662) | 661.962 ms (430.647–893.330) |
| Lexical recall | 56.752 ms (39.654–68.344) | 49.858 ms (28.402–59.813) |

The trace used the local counter because this host has no `strace` binary.
Counts include syscall entry events during the first-index fixture process.
Each column gives calls per indexed file, with whole-run counts in parentheses.

| Syscall | Base | Candidate |
| --- | ---: | ---: |
| `fsync` | 4.037796 (40,382) | 0.003600 (36) |
| `fdatasync` | 0.000000 (0) | 0.000000 (0) |
| `openat` | 10.040496 (100,415) | 8.023498 (80,243) |
| `unlink` | 1.000900 (10,010) | 0.000300 (3) |
| `unlinkat` | 0.000100 (1) | 0.000300 (3) |

[Samples, variance and syscall counts](index-perf.json)

## Sharing qualification

The Engine's complete suite runs `harness_protocols`, including a verified
Wayland helper fixture that exercises revocation when a settled Agent Chat is
deleted. For the Host journey, set `AMPLEFILE_TEST_SHARE_HELPER` to the absolute
path of the `harness_protocols` executable Cargo prints. The test installs
the exact helper bytes and Engine under a private fixture directory.

```sh
AMPLEFILE_TEST_SHARE_HELPER="$helper" \
  cargo test --locked --offline -j 2 -p amplefile-host --test desktop_session \
  chat_and_folder_removal_release_the_work_fence_before_sharing_stops -- --ignored --exact
```

The Host journey archives the controlling Chat, deletes controlling Worker
and AmpleFile Agent Chats, and disconnects the controlling Connected Folder.
The fixture withholds helper exit through each change. The Host admits an
unrelated file creation while helper shutdown is still pending.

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
| BE-DOM-063 | Closed for selection size | `90e36d78`, `8a0e6e88`. Compress and Extract round-trip a ZIP64 archive with 200,101 entries. Both enforce the released 256 MiB central-directory limit. |
| BE-DOM-085 | Closed | `e79bb846`, `0e5d4ade`. History tests exercise uncovered current content, a folder collision, nested ownership and an unavailable version. |
| BE-DOM-100 | Closed | `b1678cec`. Core ranking accepts the window's empty root-relative search path. The indexed fixture and AT-SPI journey verify eight ranked rows from twelve matches. |
| BE-DOM-128 | Closed | `751bf6da`. The real harness suite checks the exact question, result and job command limit wording. |
| BE-DOM-138 | Closed | `d9d5814d`, `05d08c31`. The Engine suite checks Tool and CLI attribution, an 8 MiB rotation, recovery from the previous generation, and removal of expired records in both generations. Engine4's Pi script checks external MCP output, early matching and service completion through the same route. |

| ID | Status | Remaining evidence or implementation |
| --- | --- | --- |
| BE-ENG-006 | Partial | Bundled Node and npm install both local registry fixtures with system Node and npm absent. Live installation and authenticated turns remain unqualified. [Engine5 evidence](../engine5/README.md). |
| BE-ENG-024 | Partial | PID-backed Linux waits survive the event stream in the detached-shell fixture. Live vendors without a reported process still need a completion event. [Engine5 evidence](../engine5/README.md). |
| BE-ENG-029 | Closed | The released preference instruction matches byte for byte with the preview command. The real Engine and CLI fixture persists it for later Chats. [Engine5 evidence](../engine5/README.md). |
| BE-ENG-073 | Closed | A process-isolated X11 action times out in 15 seconds, invalidates its references and allows the next observation. [Engine5 evidence](../engine5/README.md). |
| BE-ENG-078 | Closed | Released job_start teaching and schema match. The Engine uses a validated JavaScript regex subset and scans kept output beyond the model tail. [Engine5 evidence](../engine5/README.md). |
| BE-ENG-113 | Closed | Protocol fixtures show one picture step for a native Codex item and a late-identified MCP result. Live Claude Code and ACP remain unqualified. [Engine5 evidence](../engine5/README.md). |
| BE-ENG-121 | Partial | The native window verifies action and diff prose, postconditions, text and the condition reply. Search and observation notes and Wayland and macOS annotation parity remain partial. [Engine5 evidence](../engine5/README.md). |
| BE-DOM-012 | Partial | The released written-path reconnect fixture retains its original History key. Fresh alias-root registration still uses the resolved spelling. |
| BE-DOM-041, BE-DOM-050 | Partial | Cut still journals the batch. Per-item departure receipts and exclusions for plain copies and Trash reads remain. |
| BE-DOM-044 | Partial | The fixture exercises claims, occupied names and crash cleanup. No actual NFS mount was available, and the fallback deliberately limits itself to Linux NFS. |
| BE-DOM-049 | Partial | Per-row receipts exist. A shared pre-delete restore point for the selection remains. |
| BE-DOM-055 | Partial | `db781993`, `d94d59f0`. The Host suite checks operation-specific refusals during a Worker turn. Job and Automation refusals still need the kernel's individual blocker text. |
| BE-DOM-061 | Partial | Ordinary copy still transfers supported extended attributes. Cross-volume release continues to verify the landed copy. |
| BE-DOM-084 | Partial | History restore has an effectful safety plan. The read-only preview projection remains. |
| BE-DOM-089 | Partial | Standard Folder search still differs in page budgets, order and stop reasons. |
| BE-DOM-093 | Partial | `c58a6401`. Single-folder recall identifies unread material, stale and empty hits, and supplies age. Tree recall still needs aggregate coverage text. |
| BE-DOM-094 | Partial | `feb0ebd3`. Ranked coverage is true during an actual active refresh. Queued and due work remain outside that projection. |
| BE-DOM-027 | Blocked in this lane | The window's Connect This Folder action needs to pass its parent registration to a nested Connect route. |
| BE-DOM-079, 080, 081, 095 | Blocked | Packaged readers and OCR remain explicitly blocked. |
| BE-ENG-007–011 | Blocked | Browser tools remain explicitly blocked. |


## Backend-polish check commands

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

## Index-perf qualification

The index migration test opens an existing rollback-journal index, checks the
WAL settings, reads its previous snapshot while a refresh commits, and
verifies that reset and Disconnect remove the database and sidecars. The
scratch test verifies the attachment pragmas and cleanup on cancellation.
The refresh lease test pauses a forked child before exec and verifies that
both the completed pass and a fresh status lookup report idle.
The contention tests hold real SQLite locks to verify that WAL conversion
waits for a later pass and that status and ranked search report a busy index.
The archive refusal fixtures check the messages for backslashes, drive-letter
prefixes, and paths over 4,096 bytes.
The large archive test verifies both Compress and Extract at 200,101
entries. In the isolated 1280 × 800 native window, Compress and Extract
restored the original bytes through the file menu. Smart Search reported
file progress and an embedding estimate, then cleared its live record.
Best Matches displayed eight ranked files and three ordinary rows in view.

The complete package suites and the separate scaled Engine run include all
34 `harness_protocols` scenarios. The archive interoperability test and
the Host sharing journey also ran with their opt-in fixtures. The released
Settings reference ran in a separate X11 session.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 2
cargo clippy --locked --offline -j 2 --all-targets -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli -p amplefile-platform -p amplefile-clipboard -p amplefile-computer -- -D warnings
cargo test --locked --offline -j 2 --no-fail-fast -p amplefile-core -p amplefile-engine -p amplefile-host
AMPLEFILE_TEST_TIMEOUT_SCALE=2 cargo test --locked --offline -j 2 -p amplefile-engine --test harness_protocols
cargo test --manifest-path native/linux-wayland/Cargo.toml --target-dir target --locked --offline -j 2
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
```

The lane's two-job cap applies to the workspace check. Formatting was checked
on the changed Rust files, including the standalone benchmark. The workspace
check and window build report the existing future-incompatibility warning
from `proc-macro-error2`.
