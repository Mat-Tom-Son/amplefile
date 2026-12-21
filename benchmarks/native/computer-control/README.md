# Computer Control Checks

## Linux Computer Control

AmpleFile's resident Rust Engine owns each accepted turn's accessibility roots, observation IDs, bounded text pages, and active native input session. The eight tools have the released names. Settings checks OS readiness and starts or stops Wayland sharing. Take Over revokes the owning turn. On Wayland the native portal helper owns the selected monitor and input lease, watches for session lock and revocation, and limits physical input to the granted geometry. Its binary and digest record live beside the Engine. The two Rust packages retain their release-source licenses.

## Private display checks

- `x11.json` records a GTK window in Xvfb, Openbox, and its own accessibility bus. Actual button activation, editable text, secure fields, paged reads, PNG capture, waits, stale observations, and cross-turn scope are checked through the same Rust API used by the Engine.
- `wayland.json` records a Fedora GNOME compositor in a network-disabled rootless container, running PipeWire, libei, a real native chooser, and a disposable GTK application. The container fixture granted a selected 1280×720 monitor. A native click, text entry, and keyboard shortcut saved the expected bytes. The test checked that another turn lacked access and Take Over closed the grant.
- These receipts exercise native service calls. The window Settings and real harness transport have their own qualification. Native Wayland input on other compositors needs its own device checks.

For X11, build `cargo build --locked -p amplefile-computer --example private_display`, then run `benchmarks/native/computer-control/private-display.sh /absolute/path/to/private_display`. Set `AMPLEFILE_PILOT_OPENBOX` when Openbox is outside PATH. The runner creates a private X server, D-Bus session, home and accessibility registry. The Python fixture is a test-only GTK target.

For GNOME, build `cargo build --locked --release --manifest-path native/linux-wayland/Cargo.toml` and `cargo build --locked -p amplefile-computer --example private_wayland`. Place the two binaries and the hash-bearing `wayland-helper.json` in one fresh directory. Mount only that directory at `/qual` and the checked-in `gnome` fixture directory at `/work/scripts/linux-wayland-probe` read-only in the disposable Fedora acceptance image. Run `gnome/qualify.sh` inside that container with a private home, no network, a private system and session bus, a private compositor, and `AMPLEFILE_ISOLATED_GNOME_TEST=1`. The fixture derives from AmpleFile release source `8f22b3b86e1f9ed6483d2d4a41f09c4e72ba8eeb`.


The [Wayland parity receipt](wayland-parity.json) uses the same private GNOME fixture. Build the current native helper and `private_wayland` and run `gnome/qualify.sh` with `AMPLEFILE_WAYLAND_TEST_END` set to `stop`, `lock` or `sleep`. The lock check runs GNOME ScreenShield. The sleep check emits logind's sleep notification on the container's private system bus. It does not suspend the host computer. All three runs verify that a fresh turn can no longer find the shared screen. The real helper also receives image-relative input and scroll, and both validation and helper refusals leave sharing active.

The [X11 parity receipt](x11-parity.json) uses `private-display.sh` with `AMPLEFILE_TEST_INACTIVE_X11=1`, GTK and AT-SPI under Xvfb, and a minimal EWMH window manager in an offline container. The inactive-window case starts with another window focused, then checks that a coordinate click activates the observed GTK window and increments its Save counter. It also checks the timeout successor and the X11 catalog and Settings status.

The [Engine round 3 X11 receipt](engine3-x11.json) adds `AMPLEFILE_TEST_SPARSE_X11=1` to exercise sparsely labeled windows and closure after an action. It also checks that inspection can read the preceding snapshot after an action while input using that snapshot is refused. This run used Xvfb, real GTK and a private AT-SPI registry connected through an isolated bus. Running `private_display` with `AMPLEFILE_TEST_WAYLAND_OUTLINE=1` uses the same accessibility fixture to exercise the Wayland application-root path in visual mode.

The [Engine round 3 GNOME receipt](engine3-gnome.json) includes runs with `AMPLEFILE_WAYLAND_TEST_END=settings-cancel` and `AMPLEFILE_WAYLAND_TEST_END=stop`. Include `amplefile-desktop`, `amplefile-engine`, and `private_display` alongside the native helper in `/qual`. The first run opens the real GNOME chooser from Computer Control in Settings, closes it through Stop Sharing, and observes a real GTK Wayland window in visual mode with no screen share. The second run grants the share and verifies actual input, ownership and revocation.

Engine round 4 adds two X11 fixture modes to `private-display.sh`.
`AMPLEFILE_TEST_EXPANSION_X11=1` finds a truncated region in a 650-plus-control
GTK window, expands it, and reads a row omitted from the initial accessibility
scan. `AMPLEFILE_TEST_CARET_X11=1` inserts text inside an existing GTK entry at
the caret established by a ref click, then sends Return to the entry after a
coordinate click. The same fixture checks inspection paths, action names,
capability search and the exploration note after a delivered action.
[Engine round 4 report](../engine/engine4.md)

## Mac Computer Control

Install the [Apple silicon preview](../../../docs/native-rust.md#build-the-apple-silicon-preview) in `~/Applications` and check its Computer Control permissions. Run [mac-visual-live.py](mac-visual-live.py) on an unlocked Mac with Swift and Pi installed. The test uses the installed Rust Engine, CLI and helper. A scripted local provider drives a real Worker against a [disposable AppKit window](mac-window.swift) that opens after its first tool call. No provider credentials are needed. Leave the keyboard and pointer alone during foreground tests.

```sh
python3 benchmarks/native/computer-control/mac-visual-live.py --background
python3 benchmarks/native/computer-control/mac-visual-live.py --keyboard
python3 benchmarks/native/computer-control/mac-visual-live.py --picker standalone
python3 benchmarks/native/computer-control/mac-visual-live.py --picker attached
python3 benchmarks/native/computer-control/mac-visual-live.py --picker save-attached
python3 benchmarks/native/computer-control/mac-visual-live.py --picker save-standalone
python3 benchmarks/native/computer-control/mac-visual-live.py --picker custom
python3 benchmarks/native/computer-control/mac-visual-live.py --picker canvas
python3 benchmarks/native/computer-control/mac-visual-live.py
python3 benchmarks/native/computer-control/mac-visual-live.py --pointer
python3 benchmarks/native/computer-control/mac-visual-live.py --burst
python3 benchmarks/native/computer-control/mac-visual-live.py --interrupt
python3 benchmarks/native/computer-control/mac-visual-live.py --stop
```

The background case edits and presses Save through Accessibility. The keyboard case uses foreground shortcuts and Unicode typing. The full run checks PNG dimensions, OCR, focus, mouse motion, a click, typing, a shortcut, Save, dragging and scrolling against the events the window received. The `--pointer` case sends sequential moves, a Shift-double-click, right and middle clicks, a drag with an intermediate waypoint, a two-axis scroll and a zero-duration drag. It checks coordinates, paired releases, click counts and the modifier state observed by AppKit. The `--burst` case sends 24 immediate moves, five drags and a scroll as one batch and checks every press and release against the expected targets.

The `--interrupt` case moves the window mid-drag. After the interruption the same Worker observes it again and moves to the field at its new location. The `--stop` case waits for three drag events before aborting the test Chat and verifying that the task settles. Both cases check that the button is released once at the last drag position and that no drop or subsequent scroll occurs. For an initial capture with no input, use `--image-only 30` to leave 30 seconds for a macOS direct-capture alert. Only the person can approve access. The helper requests one window image without audio.

The [picker fixture](mac-picker.swift) checks the target URL and the title shown by the receiving app. Every mode requires one acceptance. A missing button acknowledgement triggers verification without another press.

- `attached` and `standalone` navigate the system Open panel through **Go to Folder**. The Worker distinguishes a Unicode filename from a similar file.
- `save-attached` and `save-standalone` use **Go to Folder** for the folder, verify **Where**, change **Save As** and read back both the filename and the current folder name. Only the exact expected URL can receive a new file. The fixture uses an exclusive write. The driver verifies the bytes and checks that the existing file without the emoji is unchanged.
- `custom` checks a document library presented as a custom sheet. `canvas` draws the same three rows and the Choose button without native controls. The Worker locates them with a window image and text recognition. Both modes verify the selected row before choosing it.

The attached panel tests observe new dialogs through the ref returned by `act_ui`. The standalone tests rediscover them by PID. The tests use hexadecimal call IDs across the tenth call. The system can remember the last test path and the fixture’s panel layout.

The driver sets `AMPLEFILE_MAC_COMPUTER_HELPER` to the absolute path of the installed development helper. The Engine checks it against the bundled executable digest and signature. This keeps the executable at a consistent location across disposable profiles so a new temporary path does not trigger a fresh privacy prompt on every run. The process, private socket, turn leases, test folder, Chat, Pi home and Engine state remain isolated. Use the default installation path in the app.

The [pointer classification check](mac-takeover.m) runs without posting any input. It distinguishes the first tagged move from the final event and checks untagged movement, a tag from the wrong process and both disabled-listener signals.

```sh
tmp=$(mktemp -d)
clang -fobjc-arc -I crates/amplefile-computer/src/bin/amplefile-computer-mac \
  -framework CoreGraphics -framework CoreFoundation \
  benchmarks/native/computer-control/mac-takeover.m -o "$tmp/check"
"$tmp/check"
```
