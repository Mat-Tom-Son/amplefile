# Linux Settings and dialogs

The Settings review compared the installed `linux-0.4.1` RPM with the native preview on
`codex/parity-settings`. The driver opens each of the eleven Settings panes at
1280×800 on a private Xvfb display and compares Appearance in both modes. The
reference is on the left, the preview on the right. The windows show different
disposable folders behind Settings.

- [Light Appearance](appearance-light.png) and [Dark Appearance](appearance-dark.png)
- [All eleven Settings panes, with the release on the left in each pair](panes.jpg)
- [Watch status, watch error, and the next scheduled run](watch.png)
- [Delete, Rename, New Folder, a three-item conflict, and Go to Folder](dialogs.png)

The reference has blurred modal backgrounds, different control chrome, and
different pane spacing. The native preview uses a dimmed background, GPUI
controls, and the release's Original palette values. All panes were observed
with private profiles. That first private D-Bus session could not start
`org.a11y.Bus`, and it had no PipeWire connection. The later passes below
cover dedicated AT-SPI and GNOME preference journeys.

The review window journey checks the Agent toggle, focus of the existing file
window and restoration of its saved folder when none is open. It also checks
Ctrl+Page Up and Ctrl+Page Down, the Standard and Connected Folder New Folder
forms, and clearing a path while the dialog stays open. It checks arrow navigation by comparing the selected Automation inspector with pointer selection. [Agent Settings](agent-settings.png)

The release-derived [string fixture](release-strings.json) checks exact
production literals alongside [the documented exceptions](string-exceptions.json).
Regenerate the fixture using the repository's TypeScript dependency and the
release tag. The Rust contract test checks each group against its native
production modules and fails for missing copy or stale exceptions. The window journeys exercise the most consequential labels and controls. Substituting the two regressed Recently Deleted labels made the contract fail on both strings.

```sh
node scripts/generate-settings-string-contract.mjs /home/mat/Documents/Dev/amplefile
```

## Second pass

The 1280×800 comparison shows the release on the left and the preview on the
right. The upper pair is Dark and the lower pair is Light. The cards use the
shared file-manager roles and the title bar uses the application palette.
The released backdrop blurs the window behind Settings. The private preview
run still shows a shaded backdrop. [Appearance comparison](settings2-appearance.jpg)

The Search window uses a disposable reader that processes twelve files and
an embedding worker that returns a vector for each. The Engine runs its real
refresh transaction. The driver waits for a completed file count, then for a
time estimate, and verifies that the finished pass clears its progress.
[Reading files, preparation and completion](settings2-search.jpg)

The Connect Your AI journey starts with an empty private tool path. It opens
the dialog, installs the repository's Pi fixture into that path and refocuses
the file window. Choosing **Use Pi** writes the expected default Worker Model.
Return dismisses **Done**. There is no provider network or account access in
the fixture.

The full Settings driver also opens New Connected Folder, enters 81
characters, and submits the resulting 80-character name. It checks the saved
Connected Folder and returns to its previous location. Existing file
operation, Automation watch, and Agent-to-Settings journeys also run.

The tagged palette test compares all five palettes in both modes. Its
expected values come from `src/shared/application-appearance.ts` and
`web-local/src/components/file-manager/file-manager-tokens.css` as tagged
`linux-0.4.1`. It also checks the default selection color with a green device
accent. The mock KWallet suite exercises replacing an already configured
key and rejects a subsequent removal from the stale editor.

### Second-pass findings

All IDs below have the `FE-SET-` prefix. There were no open or partial P1
findings in the assigned areas after excluding accessibility. The string
contract now has 260 exceptions, down from 288.

| IDs | Status | Commit and evidence |
| --- | --- | --- |
| 003 | Partial | The existing scoped row route from `30851f1a` remains in place. The ready-provider journey covers the setup dialog. It leaves the deep link from a Worker Chat with multiple registered folders unverified. |
| 017 | Partial | `f304eaac`. The guidance test covers idle, request, active and stop conditions. Xvfb had no PipeWire connection for a real Wayland share. |
| 020 | Closed | `d32220ab`. The real-window index run observed file counts, a preparation estimate and the end of the pass. Core tests checked the live phase separately from committed counts. [Search](settings2-search.jpg) |
| 021 | Partial | `d32220ab`. The indexer now reports checking, file reading, Chat reading, preparation and failure. Waiting on another folder or a reservation, watch failure and battery pause still need live state inputs. |
| 037, 038 | Partial | `243c9a3f`. The pane refreshes the preview's own service state. Copy and behavior that assume ownership of the released FileManager1 service conflict with the side-by-side decision. |
| 059 | Closed | `6842352a`. The window journey detected a newly available Pi fixture after refocus, wrote the exact model preference and activated the focused Done button with Return. |
| 101 | Closed | `53f3df4d`. The window driver drags the scrollbar in a 150-item folder and in Settings and checks that each viewport moves. |
| 102 | Partial | `63290437`. The window driver verified Close and Minimize on the left with `close,minimize:`, and Close on the left and Minimize on the right with `close:minimize`. The tagged release parser splits at the colon. The register describes both buttons on the left for the split value. |
| 004, 040 | Partial | `243c9a3f`. Refresh failures retain the pane's last data. File Manager uses the release's read error, and row setter failures remain on their affected row. The isolated setter rollback tests passed. A painted setter failure and per-pane failure injection are still open. |
| 005 | Partial | `82408d00` and `f62e45e4`. Image key and Automation feedback follow their released strings. Command Line and Recently Deleted still have feedback exceptions. |
| 008 | Closed | `9b138feb`. About renders the release's provider-mark credit, the file and Fluent artwork notices and the GPUI Component Assets license. [Icon Credits](settings2-credits.jpg) |
| 010 | Closed | The earlier Shortcut Keys changes list Down and Return. The native driver searches two real folder names, selects the second with Down twice and opens it with Return. |
| 014 | Closed | The sidebar now remembers each dismissed offer version. See the Settings4 verification below. |
| 016 | Closed | `82408d00`. The private KWallet fixture replaces a configured key and rejects removal using its stale revision. The editor offers Reload using the released warning. |
| 031, 033 | Partial | `f62e45e4`. The inspector and proposals use release fallbacks and scope pending labels to their row. The Settings test checks independent proposal and inspector labels. The native window checks proposal-adjacent watch and selection states. Remaining schedule and run copy is documented in the string exceptions. A complete pointer replay of each pending mutation is still open. |
| 061 | Closed | The native window submits an 81-character input and verifies the stored name has 80 characters. The product implementation first landed in `e284c4d8`. |
| 097–098 | Partial | `53f3df4d`. The driver samples `#0a64d6` from a focused selected row and the palette contract covers both modes for all five palettes. Clicking an unfocusable blank region and comparing every visible token and shadow still need qualification. [Appearance comparison](settings2-appearance.jpg) |
| 099 | Closed | `53f3df4d`. The palette test resolves the file selection with a green device accent in every palette and mode. The window samples the default blue fill. |
| 100 | Closed | `0e1f0681`. The test covers extraction of the configured GNOME family and the private window ran with Adwaita Sans installed and selected. |
| 104 | Partial | The previous native entry animation remains in place. A retained inert frame is needed for the release's exit fade. Backdrop blur needs the compositor to sample the content already painted beneath the dialog. [Dialog layer](../../../../crates/amplefile-desktop/src/dialog.rs) |
| 110 | Closed | `63290437`. Turning on High Contrast in the private GNOME preferences changed Settings pixels while the window kept focus. |

## Finding disposition

All numbers in the first column have the `FE-SET-` prefix. The register is
maintained by the coordinator. A partial result includes a concrete
implementation or verification gap.

| ID suffixes | Status | Commits and evidence |
| --- | --- | --- |
| 025 | **Closed** | `ae1b0fc5`. Engine's watch integration and the Settings watch-details test. In the real window, renaming the watched directory produced the error and restoring it resumed watching. [Captures](watch.png) |
| 045 | **Closed** | `fe5dce72`. The delete-routing test covers plain folders, links and Connected Folder directories. The driver confirms Return cancels and Tab then Return deletes the fixture. [Dialog](dialogs.png) |
| 001, 002 | **Closed** | `b7701b5`, `f57cd76`, `7c3a14f`, `24ef7e1`. The driver confirms one Settings dialog, blocked tab input, Agent focus transfer, and restored tabs and folder when no file window is open. Unit tests cover requesting, front, and restored windows. [Agent Settings](agent-settings.png) |
| 003 | **Partial** | `30851f1a`. The window routes Model Settings to the Connected Folder row by id. Verify keyboard focus with a ready provider and several Connected Folders. [Model row](../../../../crates/amplefile-desktop/src/settings_models.rs) |
| 013 | **Closed** | `5bea9e0`. The Engine renders both the clipboard invocation and its own launch script from the same resolved program and PATH. The test runs both against an isolated vendor executable. [Invocation](../../../../crates/amplefile-engine/src/setup/terminal.rs) |
| 017 | **Partial** | `8710fa60`. Shared, requesting, blocked, and other-user guidance has a table test. The native permission prompts and cancellation while a Wayland portal request is pending still need a compositor run. [Guidance](../../../../crates/amplefile-desktop/src/settings_computer.rs#L13) |
| 020 | **Blocked** | The index refresh exposes a lease and committed database counts. Add transient per-pass phase and work counters alongside the lease, then base totals and ETA on those counters. [Index refresh](../../../../crates/amplefile-core/src/index_sync.rs#L474) |
| 021 | **Partial** | `2c78aed2`. The Search pane labels the existing index states. The Engine needs to expose walking, extraction, settling, and failure phases to match the full release sequence. [Status mapping](../../../../crates/amplefile-desktop/src/settings_search.rs#L179) |
| 022 | **Closed** | `2c78aed2`. The index test checks paging and real stored file diagnoses. Search's Technical Details renders the results and can reveal a file in the owning window. [Index reader](../../../../crates/amplefile-desktop/src/settings_search.rs#L100) |
| 026, 027, 028, 029 | **Closed** | `278f8841` and `3bad929`. The Engine test checks catch-up with a real changed file and consumes a one-time schedule. The inspector test covers named suspension, last-run outcome, a pinned model, handoff bounds and the standing residual. [Inspector test](../../../../crates/amplefile-desktop/src/settings_automation_detail.rs#L85) |
| 037 | **Partial** | The Settings pane shows the waiting, elsewhere and give-back states. The Show Files row observes the release's service. Changes to that service belong in the released app. The preview's separate Open Folders switch names the prior handler and is disabled when the release owns the default. [Isolation test](../../../../crates/amplefile-platform/tests/file_manager_bus.rs) |
| 047, 048, 049, 052 | **Closed** | `d4371d56`. The driver exercises Escape, a three-item sequence, and Apply to all and checks the original bytes. The transfer decision test checks Merge for unchecked children and the release’s thousands separator for a counted clash. The folder warning is rendered before Replace. [Conflict](dialogs.png) |
| 059 | **Partial** | `d71e0c71` and `3bad929`. The in-place surface saves the Worker Model through the real host. The installed-provider sign-in-to-Done journey needs a ready disposable provider. [Model save](../../../../crates/amplefile-desktop/src/settings_connect_ai.rs#L97) |
| 095, 096 | **Closed** | `ab61ad83`. Tests check the released icon rules and Fluent catalog. The native fixture shows PDF, Python and Word artwork and applies Rocket through the appearance act before rendering the connected folder. [Rocket and file icons](appearance-light.png) |
| 101 | **Partial** | `c1b9c2ff`. File listing, Settings and Chat transcripts now use the toolkit's draggable hover scrollbar. The release's visibility rules and 10px track and 42px minimum thumb are still open. [Shared scrollbar](../../../../crates/amplefile-desktop/src/controls.rs#L85) |
| 102 | **Partial** | `c1b9c2ff`. The platform parser test covers separate sides, ordering, and hidden buttons. The GNOME desktop layout still needs a painted-window test. [Window buttons](../../../../crates/amplefile-platform/src/window_buttons.rs) |
| 004, 005 | **Partial** | `76462ddf`. Settings names failed reads and has retry and success feedback. Individual pane failures still need a live pass for retained data, placement, and exact text. [Settings update](../../../../crates/amplefile-desktop/src/settings.rs#L186) |
| 008 | **Partial** | `76462ddf`. About names the bundled file-type and Fluent icons and their licenses. The release's provider-mark credits are tied to artwork absent from these native surfaces. Verify notices for any toolkit glyphs rendered beyond these sets. [Credits](../../../../crates/amplefile-desktop/src/settings_shell.rs#L363) |
| 009, 011, 012 | **Closed** | `82b2e5f`, `f57cd76`. Shortcut Keys renders the Linux key names and separate tab rows. The window driver exercises Ctrl+Page Up and Ctrl+Page Down and toggles the Agent with Ctrl+J. [Shortcut Keys](panes.jpg) |
| 010 | **Partial** | Shortcut Keys shows the Linux search navigation keys. Verify arrow selection and opening a real result through the file window. |
| 014 | **Closed** | The sidebar remembers a dismissed version across file windows and restarts. The `app-updates` walk checks dismissal, the retained offer in AI Providers, a new version, and **Waiting to Update Pi…** during a live turn. [Sidebar updates](../../../../crates/amplefile-desktop/src/sidebar/updates.rs) |
| 015 | **Closed** | `50e90257`. The code field names the Antigravity sign-in page. The Engine fixture covers its code-based sign-in sequence. [Provider controls](../../../../crates/amplefile-desktop/src/harness_setup.rs#L521) |
| 016 | **Partial** | `76462ddf` and `3bad929`. The visible warning and Reload cover an observed change in configured state. Detecting a replacement of an already saved key requires an opaque credential revision and a conditional save at the Engine boundary. [Save guard](../../../../crates/amplefile-desktop/src/settings_images.rs#L87) |
| 018 | **Closed** | `8710fa60`. Source labels match Share desktop, Share and Allow Control for niri, and Stop sharing. Tested the guidance with niri capabilities and the active owner. [State test](../../../../crates/amplefile-desktop/src/settings_computer.rs#L197) |
| 023, 024 | **Closed** | `2c78aed2`. The Search pane uses the release's technical disclosure and removes the extra Refresh and Update Index controls. The index attention test and Search capture cover the changed surface. [Search Settings](../../../../crates/amplefile-desktop/src/settings_search.rs) |
| 030, 032 | **Closed** | `9853d99`, `6ec9c30`. Rows show Done, Choose a Model when a pinned model is unavailable, the trigger, and the next slot or previous run. The Engine test verifies timing through completion. The window driver checks two rows, their inspector selection, and the visible schedule. The confirmation uses the release body and its row action says Delete. [Automation Settings](../../../../crates/amplefile-desktop/src/settings_automations.rs) |
| 031 | **Partial** | `9853d99`. The visible proposal headings are aligned. The exact fallback and action feedback still have differences listed in the Automation copy exceptions. [Copy exceptions](string-exceptions.json) |
| 033 | **Partial** | `278f8841`, `76462ddf`. Mutations show pending text for run, stop, enable, disable, and delete. Replaying every action and checking row-specific pending placement still needs a driver pass. [Automation actions](../../../../crates/amplefile-desktop/src/settings_automations.rs#L371) |
| 034 | **Closed** | `3d62b5e`. Command Line uses the release’s AppImage and Worker-shell sentence, including its punctuation. The preview names `amplefile-native`. [Command Line](../../../../docs/native-rust.md#command-line-and-outside-agents) |
| 038 | **Closed** | The Settings controls walk reads the full released Show Files description and observes the status update on an open page. [Settings controls walk](../../accessibility/parity.py) |
| 039 | **Closed** | `76462ddf`. The File Picker note is conditional on an actual settings change. The base pane was captured and platform hook tests used isolated XDG directories. [File Manager pane](../../../../crates/amplefile-desktop/src/linux_integration.rs) |
| 040 | **Partial** | `76462ddf`. The error stays on the affected row. The isolated integration tests exercise the setter. The window run did not induce a live failure. [Error rendering](../../../../crates/amplefile-desktop/src/linux_integration.rs#L211) |
| 041, 042, 043, 044 | **Closed** | `a29c999`, `2c1c373`, `8f6c31d`. Recently Deleted preserves the rendered retention and empty labels. A stored folder record exercises the origin, size boundaries and local deletion time. The source contract checks the labels the release actually renders. [Pane](../../../../crates/amplefile-desktop/src/settings_deleted.rs) |
| 050, 051 | **Closed** | `d4371d56`, `096ae82`. File-list date wording, Connected Folder root names, Stop and focused Keep Both follow the release. The driver checks the final bytes. [Dialog](dialogs.png) |
| 053, 054, 055, 056, 057 | **Closed** | `32d7565`, `97e36a2`, `c450283`, `bb310db`. The driver checks Rename selection, blank New Folder refusal, the ordinary-folder and Connected Folder forms, and both Go to Folder hints and Clear. The New File action is absent. [Dialogs](dialogs.png) |
| 060 | **Closed** | `d71e0c71`. Docs and the Set Up AI entry point now name the in-place dialog and clarify what it saves. [Description](../../../../docs/native-rust.md#ai-providers-and-ai-models) |
| 061 | **Partial** | `e284c4d8`. New Connected Folder opens a named form and validates 80 UTF-16 units. The real window driver has no over-limit submission yet. [Validation](../../../../crates/amplefile-desktop/src/file_actions.rs#L181) |
| 097, 098 | **Partial** | `f05c067`. Settings, file dialogs and window chrome take closed typed roles, and the structural test catches inline colors. Blank-area focus behavior and pixel coverage of all release surfaces are still open. [Theme](../../../../crates/amplefile-desktop/src/appearance/theme.rs) |
| 099 | **Partial** | `f05c067`. Default file selection still resolves independently of the system accent. The removed color-table test is replaced by the typed-role structural test. A green-accent GNOME desktop run remains open. [Selection resolver](../../../../crates/amplefile-desktop/src/appearance.rs) |
| 100 | **Partial** | `c1b9c2ff`. Default resolves the platform `system-ui` family. The isolated display used this machine's fontconfig fallback. Verify Adwaita Sans on a GNOME desktop with it configured. [Font resolution](../../../../crates/amplefile-desktop/src/appearance.rs#L47) |
| 104 | **Partial** | `c1b9c2ff`. Native modal entrances fade and rise. Closing removes the card immediately. Retain an inert render until the 150ms exit ends and add a render path that can sample the pixels behind the backdrop for blur. [Dialog dismissal](../../../../crates/amplefile-desktop/src/dialog.rs#L234) |
| 105, 106 | **Blocked** | Widgets have fill feedback. Faithful context-menu and pressed-button scaling needs a paint transform scoped to the element that keeps hit testing stable. That support is absent from the shared control path. [Menu opening](../../../../crates/amplefile-desktop/src/background_menu.rs#L83) · [Control states](../../../../crates/amplefile-desktop/src/controls.rs#L15) |
| 107 | **Closed** | `c1b9c2ff`. Settings page entry uses 4px and 180ms. The driver switches through all panes. [Page transition](../../../../crates/amplefile-desktop/src/settings.rs#L502) |
| 108, 109 | **Blocked** | Chat marks and file navigation still need animation hooks in their owning lanes. Use a one-shot overshoot at the Chat state transitions. Retain a noninteractive outgoing file list while the incoming list slides, with reduced-motion and interruption handling. [Motion primitives](../../../../crates/amplefile-desktop/src/motion.rs) |
| 110 | **Partial** | `c1b9c2ff`. Appearance reloads desktop contrast preferences while the app is active. Live GNOME High Contrast still needs verification on that desktop. [Device preferences](../../../../crates/amplefile-platform/src/appearance_device.rs#L14) |
| 111, 112, 113, 114 | **Closed** | `c1b9c2ff`, `e284c4d8`, and `3bad929`. Toolbar captures show the unselected flat controls. Appearance migration tests cover the preview's historical versions and read-only release data. The docs name the Rust theme, motion and settings storage. [Visual system](../../../../docs/visual-design.md) · [Appearance](../../../../docs/application-appearance.md) |

## Settings3 verification

The released and native Settings drivers both completed at 1280×800 in
private sessions. The native run covered all eleven pages, file conflicts,
Rename, New Folder and opening Settings from the Agent. The Search fixture
read twelve files and reported a time estimate. The Connect Your AI fixture
saved a Worker Model, and the device run exercised GNOME button placement,
live High Contrast and draggable scrollbars.

The Settings AT-SPI walk follows Model Settings from the calling Worker's
Chat to its focused AI Models row among multiple Connected Folders. It then
installs the preview command, copies its Skill, saves Recently Deleted
retention, and turns an Automation proposal on, off and deletes it. The
same walk checks that the File Manager page offers the folder handler and picker. The release string contract has 254 documented exceptions.
[AT-SPI runner](../../accessibility/run-parity.sh)

Original Appearance uses the released white and light grey surfaces in Light
mode and the released application and sidebar colours in Dark mode. The
comparison still shows differences in card and control chrome, typography and
the shaded backdrop. In Settings3 the shared dialog layer faded and rose on
entry and removed the dialog immediately on close. Card exit motion needs an
inert rendering of the closing card. Backdrop blur needs access to the window
pixels behind the dialog. [Dialog layer](../../../../crates/amplefile-desktop/src/dialog.rs)

The 2026-12-08 owner decision removes the private service from this preview.
The GNOME test places Close and Minimize on the left
for `close,minimize:` and on opposite sides for `close:minimize`, matching
the tagged release's parsing of the colon. The register asks for both on the
left for the latter value.

| Finding | Remaining check or behavior |
| --- | --- |
| FE-SET-004 | Induce failed reads on the other Settings pages and verify their existing data remains visible. |
| FE-SET-017 | Exercise Wayland permission prompts, cancellation, and the different sharing owners. The private X11 display has no PipeWire. |
| FE-SET-021 | Exercise the remaining Search phases, including waiting and failure, with corresponding Engine inputs. |
| FE-SET-033 | Hold individual Automation actions long enough to verify every in-progress label in its row. The fixture verifies the resulting changes. |
| FE-SET-097 | Check white text on the focused selected row and the grey transition after clicking away. The device driver samples the focused blue fill. |
| FE-SET-098 | Sample the remaining Original palette surfaces and their shadows in both modes. |
| FE-SET-104 | Keep an inert card on screen during the closing fade. |

## Reproduction

Set `LIBRARY_PATH` to the lane's existing `target/lane-tools/lib` before
building. The smoke scripts create a fresh home, state, XDG directories,
D-Bus session and 1280×800 display under `target/` for each run.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --locked --offline -j 3 -p amplefile-desktop -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-computer -p amplefile-platform
cargo build --locked --offline -j 3 --bins -p amplefile-desktop -p amplefile-cli -p amplefile-host
bash benchmarks/native/product-parity/settings/run.sh release
bash benchmarks/native/product-parity/settings/run.sh native
bash benchmarks/native/product-parity/settings/run.sh native-index
bash benchmarks/native/product-parity/settings/run.sh native-connect
bash benchmarks/native/product-parity/settings/run.sh native-device
git diff --check
```

Formatting is limited to changed code, preserving existing formatting drift
in the base. Workspace check and the six crate suites passed, followed by a desktop test rerun after expanding the string fixture. The isolated release and native window journeys both passed at 1280×800. The Engine's
existing ignored live account tests stayed ignored. The toolchain reports a
future compatibility warning from `proc-macro-error2` 2.0.1.

## Settings4

Settings now publishes its painted controls through the file window’s common
modal tree. The Settings controls walk checks selected page tabs, the
calling Worker’s focused model row, model-filter focus, Command Line actions,
Recently Deleted retention, and the front confirmation dialog. It also
makes a Search folder read fail, verifies the last folder and status beside
the scoped alert, then recovers with **Try Again**. The Automation journey
holds the disposable Engine at the process boundary while inspecting the
proposal, toggle, and delete pending labels, then lets each act settle.

The string contract checks the production Limits module and the added
appearance and model control names. There are 213 documented exceptions,
down from 254. The palette fixture is generated directly from the tagged
CSS cascade, sRGB mixes, and application palette grounds.

```sh
python3 scripts/generate-settings-palette-contract.py /home/mat/Documents/Dev/amplefile
```

Each Settings run checks the committed palette fixture against the tag.
`--check` reports a stale or missing fixture without rewriting it.

The device journey uses a private Settings portal. It checks the original
Light and Dark surface fills with **Opaque Surfaces**, selected-row text
and fill, GNOME button placement, High Contrast, and default font changes.
The fixture sends `SettingChanged`, then replaces the portal's D-Bus owner.
The open window reads the new snapshot and follows subsequent changes.
`Pass::advance` coverage checks published file counts and ETA against a
controlled clock, including a phase with unread work that was already
counted and a phase without a known total.

The Settings4 device run verified solid `#0a64d6` and white filename text on
the focused row, grey `#e8e8e8` when focus left the window, and blue after
focus returned. It also sampled the window, sidebar, and Info panel in
both modes. At Settings4 the release's blurred backdrop, dialog scale and
exit fade still differed. See the [dialog layer](../../../../crates/amplefile-desktop/src/dialog.rs).

The full native journey completed on the Settings4 build after the driver
waited for the interactive Engine, used the merged Linux bindings, and
waited for staged copies to publish before reading the results. It
captured all eleven panes and checked the delete and rename dialogs,
blank and completed New Folder forms, conflict choices, the 80-character
Connected Folder limit, and opening Settings from the Agent with and without
a file window. The released journey, native Search, device appearance,
and Connect Your AI journeys also completed in private sessions.

The merged File Manager pane uses the full released **Show Files from Other
Apps** description and follows the current service. The private D-Bus test
exercises the system, custom, replaced and current owner names without
activating the configured service. This covers BE-PLAT-173. The File Manager
copy is now covered by six more literals in the contract, with 206 exceptions
remaining across Settings and the dialogs.

The review walk selects Automation options in their list box, changes the
pressed Connected Folder filter, and checks the visible action names through
their pending states. It also retries Search and Image Providers reads while
their existing rows stay displayed. The keyboard run submits the naming
dialogs with Return and compares the whole window across Ctrl+T while Settings
is open.

## Settings5

The release and preview Settings drivers ran in private D-Bus and
1280 × 800 X11 sessions. The preview also ran the Search index, device
appearance and Connect Your AI journeys. The `native-failures` run injects
failed reads for Appearance, saved presets, AI Models, Image Providers,
Recently Deleted, File Manager and Search. It checks the released alert
text, retained data, and recovery through the pane's retry or status check
where available.

The preview dims the backdrop on entry and fades it over 150 ms on exit.
Reduced motion skips the fade. The card still disappears on close.
GPUI's public element API lacks a transform for the entire card and a way
to paint an inert snapshot of its contents. The release also blurs the
backdrop. [Dialog motion](../../../../docs/visual-design.md#motion)

Search and Info share the phase descriptions from the published index
status. The private Search fixture reads 12 files, reports an embedding
estimate and clears its live work. The Engine status still lacks separate
signals for battery pause, queue and reservation waits, unavailable
readers, and watcher failure.

Computer Control's guidance tests cover idle, requesting, stopping and
active sharing with restricted permissions. The existing GNOME fixture
covers starting and canceling sharing. This lane's Xvfb run had no
PipeWire connection. A new live Settings run with both ownership states
remains open. [GNOME fixture and receipts](../../computer-control/README.md)

The File Manager walk checks the released service description and the
off and elsewhere notices. **Show Files from Other Apps** remains an
observed setting in the preview. It can be changed in the released app.
An unavailable preview folder handler disables its toggle.

The Xvfb chooser walk observed both modal choices and the preview's two
X11 class fields at first map. On private headless Mutter, the GPUI chooser
sent `xdg_toplevel.set_app_id("com.amplefile.desktop.rust-development")`.
Wayland modality needs GPUI to expose its `xdg_toplevel` for
`xdg_dialog_v1`. Both GNOME switchers still need a rendered icon check.

The tour walk injects a creation collision, a private portal failure, a
missing created folder and a connection refusal. It asserts the four
released sentences. In the Open step, only the highlighted, selected
folder row is reachable inside the dialog. The walk activates that row
through AT-SPI, then connects the folder and holds the tour through the
suggestion debounce. The Pi fixture receives its first
suggestion prompt after Skip. [AT-SPI runner](../../accessibility/run-parity.sh)

The qualified desktop SHA-256 is
`8add58ea4cee677ab50a4d7892ea9a880bed113c62f3565b03e7a9696bb50644`.
The workspace all-target check passed. The Desktop suite passed 89 tests
with its existing timing comparison ignored. The adapter passed seven
tests. All 21 AT-SPI journeys passed across the aggregate run and focused
reruns. The aggregate reported keyboard delivery failures in `dialogs`
and `chooser-keys`. Both passed after restoring the registry's key and
modifier delivery. The native Settings run also passed after waiting for
the Delete backdrop fade to finish before looking for Rename.

### Recheck after merging `29047475`

The desktop SHA-256 was
`6689f9cbf6cdf61580e0eba006a9368009abb4ae4bb7194ec2ac99a3acbd27a3`.
The locked workspace check passed. Desktop passed 89 tests with its
existing timing comparison ignored, and AccessKit passed seven tests.
All 21 AT-SPI journeys passed across the aggregate run and the focused
`dialogs` rerun. The aggregate received the Go to Folder active-descendant
event but failed the selection assertion. The focused rerun verified both.

The installed 0.4.1 tour highlighted the selected folder row and advanced
to Connect when the row was double-clicked. The preview's AT-SPI walk
opened that same step's folder through its action in the dialog.

The release, native, Search index, device appearance, Connect Your AI,
and failure-injection Settings runs passed. The native driver now waits
for the final copy-conflict backdrop to clear and verifies that the New
Connected Folder dialog appears before typing its 80-character fixture.

### Independent release review

The desktop SHA-256 was
`2157e3d11a35e71461d85be3e47793161517eb1fd9e34836c5c799c97c880f70`.
The locked workspace check passed. Desktop passed 90 tests, including the
orphan-frame regression, with the existing timing test ignored. AccessKit
passed seven tests. The vendoring check verified both source notices and
the upstream licenses.

All 21 AT-SPI journeys and all six Settings modes passed. The Settings
walk checked the released read errors, the absence of a false empty
model state, and File Manager recovery after its inline alert. The walk
also checked the Context name and expansion, the default and waiting
options, and the Turn Steps group after the reply settled. The tour walk
made Documents unreadable before Make and read the released listing error.

### Integration and domain5 merge

Merge `26fca252` brings in `96c78601`. The qualified desktop SHA-256 was
`5ebb7b42679d61df4cf09b62e65427b5b249092dd4500e7eb13f471814e9f474`.
The locked workspace check passed. Desktop passed 90 tests with the
existing timing test ignored, and AccessKit passed seven.

One aggregate AT-SPI run passed all 21 journeys, including the caret
samplers. All six Settings modes and the release and native Agent
journeys passed. The native Agent rerun used the installed Tesseract
library with the overlay capture enlarged for OCR. The driver's copy
assertion passed. The isolated runs left no lane mounts.
