# Linux screen reader and History

The Rust probe starts the actual GPUI executable, the accessibility registry and an isolated D-Bus session under Xvfb. It verifies the OS-reported list-item role, sends AT-SPI focus and activation actions, and reads the selected file size through the inspector. It then activates a saved version in History, compares the file bytes, activates Undo Restore, and compares the restored bytes. It also opens Search and discovers the search field through AT-SPI. In the separate Settings window it selects Comfortable text, verifies the preference on disk, applies Paper, undoes the preset and checks the saved text size, opens AI Models and locates the model-search field. The receipt identifies the desktop executable. [Linux receipt](linux.json)

The text entry probe waits until AT-SPI reports Focused on each requested field. It types distinct values in Search and the Worker composer, copies both over the X11 clipboard, and checks them again after alternating focus. The Worker Send action appears for its populated draft. [Native entry controls](entry-controls.json)

Build the window, Engine and probe together. The executable needs its normal Vulkan driver. On a Fedora headless machine, choose the lavapipe ICD. The receipt path must be new.

```sh
cargo build --locked -p amplefile-desktop --bin amplefile-desktop --example accessibility_smoke \
  -p amplefile-host --bin amplefile-engine
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  xvfb-run -a -s '-screen 0 1440x900x24' \
  target/debug/examples/accessibility_smoke target/debug/amplefile-desktop /tmp/amplefile-atspi.json
```

Additional dialogs, long Chats and macOS VoiceOver have separate acceptance criteria.

## Parity walks

The parity driver uses the installed AT-SPI registry on a private D-Bus
session and ImageMagick's `import` command for the caret check. Give it a
GPUI build and the Engine next to that build. It creates
its Home, XDG directories, Connected Folder, and portal frontend under
`target/` by default. Set `AMPLEFILE_ATSPI_SCRATCH` to an existing directory
to keep the disposable profiles on another filesystem. The window walk keeps
its large transfer fixture under `target/` so the progress bar can appear.
X11 supplies initial window focus. The checks discover controls
by AT-SPI role and name and invoke their AT-SPI actions. The drive walk
uses bubblewrap to supply a private removable-volume fixture. The chooser walk
sends requests to the actual XDG backend and checks the returned URIs and
choices. The window walk opens a file from a saved Worker's reply through
AT-SPI and checks the path passed to the desktop opener. The dialog walk
uses a disposable Trash and cancels both permanent-deletion confirmations.
It also compares, restores and undoes a saved file version through the
Version History dialog.

The drive walk also starts a held Worker turn on the mounted volume. The
Engine refuses Eject while the Worker runs, and Eject succeeds after the
turn ends. The window walk checks the polite announcement from removing
a sidebar entry during Search. The dialog walk checks the assertive
announcement when the Trash changes after Empty Trash is reviewed.

```sh
cargo build --locked --offline -j 3 --bins -p amplefile-desktop -p amplefile-cli -p amplefile-host
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop
```

The runner opens one D-Bus and Xvfb session per journey. It focuses the
mapped X11 window and waits for its first paint before resizing and
walking the accessibility tree. An optional second argument selects one journey from `window`,
`dialogs`, `chooser`, `chooser-keys`, `drives`, or `settings-controls`.
The Settings walk opens the calling Worker’s AI Models row, then exercises
Command Line, Recently Deleted, File Manager and Automations. The chooser
walk checks that Escape in either dropdown, an invalid Save name, and
Cancel in Replace all leave the portal request pending. It also checks
that an obsolete row action cannot select a different file. A private
activation bus verifies a new chooser process starts on the next request
after idle exit. The keyboard walk waits for a visible caret blink, then
clicks at the accessible row bounds to verify that the painted file grid
still responds.

The optional `request-work` journey uses the panel parity fixture at
1280 × 800. It checks the running Chat row and its Actions button,
reads the Work Progress checklist and result file, and uses AT-SPI
to expand delegated work, choose the answer, and continue with saved
results. Build the CLI alongside the desktop and Engine.

```sh
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop request-work
```

The `domain-controls` journey uses AT-SPI to edit and save a Role, verify
that a Delete Now confirmation hides the underlying controls, and restore a
private file from Recently Deleted. Build the CLI beside the desktop and Engine.

```sh
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop domain-controls
```

The file-window walks `nested-folders`, `folder-activity` and `search-worker`
check disclosure across Quit, a nested Worker’s live and unread activity, and
Search routing and cancellation. The Worker walks use the bundled CLI and a
local Pi protocol fixture. `notice-cards`, `ordinary-notice` and
`notice-timeout` check painted error, ordinary and success cards, independent
dismissal, hover pause and warning suppression on reload. `trash-show` follows
a Put Back notice to the restored file. `trash-coverage` mounts a disposable
volume with an unreadable Trash, checks the named warning and readable items,
then restores access and uses Try Again. `drive-menu` checks the released
drive menu. `folder-tabs` checks the full path descriptions, keyboard
navigation and dragging. `tab-limit` checks the notice on a 65th tab request.
`chat-status-order` starts three local Worker turns for the sidebar status
ordering. `listing-details` exercises inherited Icons, measured Size, link
Kind, painted captions and a thumbnail across launches. `new-window-position`
checks the native window offsets. The `all` mode runs these file-window walks.

### Idle CPU with accessibility enabled

The `caret-idle` journey verifies a focused input and observes its caret
changing pixels. It samples the tagged application process family for eight
seconds using the window benchmark's Linux CPU counter. Use the same build
profile and Vulkan driver for both executables, and keep the matching Engine
beside each executable. `caret-idle-chooser` runs the same Save-name sample
without the file-window sample.

```sh
cargo build --manifest-path benchmarks/native/window/Cargo.toml --bin profile_journey \
  --target-dir target/window-pilot --locked --offline -j 3
export AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/window-pilot/debug/profile_journey"
benchmarks/native/accessibility/run-parity.sh target/lane-tmp/baseline/amplefile-desktop caret-idle-chooser
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop caret-idle-chooser
```

### Chats filter

`benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop chats-filter`
opens two Connected Folders and exercises the Chats filter through the actual
file window and the private AT-SPI bus. It checks the checked radio items and
checkbox, archived row and read-only transcript, Restore, shared filter across
tabs, independent defaults in a new window, and persistence after Quit.
