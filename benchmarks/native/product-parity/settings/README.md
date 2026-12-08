# Linux Settings and dialogs

This run compared the installed `linux-0.4.1` RPM with the native preview on
`codex/parity-settings`. The driver opens each of the eleven Settings panes at
1280×800 on a private Xvfb display and compares Appearance in both modes. The
reference is on the left, the preview on the right. The windows show different
disposable folders behind Settings.

- [Light Appearance](appearance-light.png) and [Dark Appearance](appearance-dark.png)
- [All eleven Settings panes, with the release on the left in each pair](panes.jpg)
- [Watching and watch error, with Limits collapsed](watch.png)
- [Delete, Rename, New Folder, a three-item conflict, and Go to Folder](dialogs.png)

The reference has blurred modal backgrounds, different control chrome, and
different pane spacing. The native preview uses a dimmed background, GPUI
controls, and the release's Original palette values. All panes were observed
with private profiles. Provider sign-in, the native Wayland permission
prompts, live GNOME appearance changes, AT-SPI, and the narrow-window layout
need separate verification. The private D-Bus session could not start
`org.a11y.Bus`, and it had no PipeWire connection.

## Finding disposition

All numbers in the first column have the `FE-SET-` prefix. The register is
maintained by the coordinator. A partial result includes a concrete
implementation or verification gap.

| ID suffixes | Status | Commits and evidence |
| --- | --- | --- |
| 025 | **Closed** | `ae1b0fc5`. Engine's watch integration and the Settings watch-details test. In the real window, renaming the watched directory produced the error and restoring it resumed watching. [Captures](watch.png) |
| 045 | **Closed** | `fe5dce72`. The delete-routing test covers plain folders, links and Connected Folder directories. The driver confirms Return cancels and Tab then Return deletes the fixture. [Dialog](dialogs.png) |
| 001, 002 | **Closed** | `30851f1a`. The driver opens Settings over the owning window, sends Ctrl+T, and reopens Settings with Ctrl+comma. Window count and the visible result stay the same. [Appearance](appearance-dark.png) |
| 003 | **Partial** | `30851f1a`. The window routes Model Settings to the Connected Folder row by id. Verify keyboard focus with a ready provider and several Connected Folders. [Model row](../../../../crates/amplefile-desktop/src/settings_models.rs) |
| 013 | **Closed** | `50e90257`. Terminal rows show and copy the command obtained from the same Engine setup path. Provider pane captured. The Engine suite covers pinned installer commands. [Controls](../../../../crates/amplefile-desktop/src/harness_setup.rs#L386) |
| 017 | **Partial** | `8710fa60`. Shared, requesting, blocked, and other-user guidance has a table test. The native permission prompts and cancellation while a Wayland portal request is pending still need a compositor run. [Guidance](../../../../crates/amplefile-desktop/src/settings_computer.rs#L13) |
| 020 | **Blocked** | The index refresh exposes a lease and committed database counts. Add transient per-pass phase and work counters alongside the lease, then base totals and ETA on those counters. [Index refresh](../../../../crates/amplefile-core/src/index_sync.rs#L474) |
| 021 | **Partial** | `2c78aed2`. The Search pane labels the existing index states. The Engine needs to expose walking, extraction, settling, and failure phases to match the full release sequence. [Status mapping](../../../../crates/amplefile-desktop/src/settings_search.rs#L179) |
| 022 | **Closed** | `2c78aed2`. The index test checks paging and real stored file diagnoses. Search's Technical Details renders the results and can reveal a file in the owning window. [Index reader](../../../../crates/amplefile-desktop/src/settings_search.rs#L100) |
| 026, 027, 028, 029 | **Closed** | `278f8841` and `3bad929`. The Engine test checks catch-up with a real changed file and consumes a one-time schedule. The inspector test covers named suspension, last-run outcome, a pinned model, handoff bounds and the standing residual. [Inspector test](../../../../crates/amplefile-desktop/src/settings_automation_detail.rs#L85) |
| 037 | **Partial** | `76462ddf`. The pane distinguishes missing components, prior provider, current default, and unavailable states. The previous handler and default restoration have isolated platform tests. The compositor- and portal-dependent states still need a visual run. [Status reader](../../../../crates/amplefile-platform/src/linux_file_manager/mod.rs#L113) |
| 047, 048, 049, 052 | **Closed** | `d4371d56`. The driver exercises Escape, a three-item sequence, and Apply to all and checks the original bytes. The transfer decision test checks the Merge policy for unchecked children. The folder warning is rendered before Replace. [Conflict](dialogs.png) |
| 059 | **Partial** | `d71e0c71` and `3bad929`. The in-place surface saves the Worker Model through the real host. The installed-provider sign-in-to-Done journey needs a ready disposable provider. [Model save](../../../../crates/amplefile-desktop/src/settings_connect_ai.rs#L97) |
| 095, 096 | **Closed** | `ab61ad83`. Tests check the released icon rules and Fluent catalog. The native fixture shows PDF, Python and Word artwork and applies Rocket through the appearance act before rendering the connected folder. [Rocket and file icons](appearance-light.png) |
| 101 | **Partial** | `c1b9c2ff`. File listing, Settings and Chat transcripts now use the toolkit's draggable hover scrollbar. The release's visibility rules and 10px track and 42px minimum thumb are still open. [Shared scrollbar](../../../../crates/amplefile-desktop/src/controls.rs#L85) |
| 102 | **Partial** | `c1b9c2ff`. The platform parser test covers separate sides, ordering, and hidden buttons. The GNOME desktop layout still needs a painted-window test. [Window buttons](../../../../crates/amplefile-platform/src/window_buttons.rs) |
| 004, 005 | **Partial** | `76462ddf`. Settings names failed reads and has retry and success feedback. Individual pane failures still need a live pass for retained data, placement, and exact text. [Settings update](../../../../crates/amplefile-desktop/src/settings.rs#L186) |
| 008 | **Partial** | `76462ddf`. About names the bundled file-type and Fluent icons and their licenses. The release's provider-mark credits are tied to artwork absent from these native surfaces. Verify notices for any toolkit glyphs rendered beyond these sets. [Credits](../../../../crates/amplefile-desktop/src/settings_shell.rs#L363) |
| 009, 010, 011, 012 | **Closed** | `008ed578`. Shortcut Keys uses the released row descriptions, includes search navigation, and is named consistently in Help and Settings. All Settings pages, including Shortcut Keys, were captured. [Shortcut rows](../../../../crates/amplefile-desktop/src/settings_shell.rs#L240) |
| 014 | **Partial** | `3bad929`. The provider waiting message now names the app. The release hides an offered version in the sidebar but still offers it in Settings. A shared per-version dismissal is still needed with the sidebar owner. [Waiting label](../../../../crates/amplefile-desktop/src/harness_setup.rs#L567) |
| 015 | **Closed** | `50e90257`. The code field names the Antigravity sign-in page. The Engine fixture covers its code-based sign-in sequence. [Provider controls](../../../../crates/amplefile-desktop/src/harness_setup.rs#L521) |
| 016 | **Partial** | `76462ddf` and `3bad929`. The visible warning and Reload cover an observed change in configured state. Detecting a replacement of an already saved key requires an opaque credential revision and a conditional save at the Engine boundary. [Save guard](../../../../crates/amplefile-desktop/src/settings_images.rs#L87) |
| 018 | **Closed** | `8710fa60`. Source labels match Share desktop, Share and Allow Control for niri, and Stop sharing. Tested the guidance with niri capabilities and the active owner. [State test](../../../../crates/amplefile-desktop/src/settings_computer.rs#L197) |
| 023, 024 | **Closed** | `2c78aed2`. The Search pane uses the release's technical disclosure and removes the extra Refresh and Update Index controls. The index attention test and Search capture cover the changed surface. [Search Settings](../../../../crates/amplefile-desktop/src/settings_search.rs) |
| 030, 031, 032 | **Closed** | `278f8841`. Keyboard navigation has a boundary test. The driver captures the status list, an empty history, and collapsed Limits. The confirmation uses the release body. [Automation Settings](../../../../crates/amplefile-desktop/src/settings_automations.rs) |
| 033 | **Partial** | `278f8841`, `76462ddf`. Mutations show pending text for run, stop, enable, disable, and delete. Replaying every action and checking row-specific pending placement still needs a driver pass. [Automation actions](../../../../crates/amplefile-desktop/src/settings_automations.rs#L371) |
| 034 | **Closed** | `76462ddf). Packaged command, AppImage, and Worker-shell wording are visible in Command Line. The preview names `amplefile-native` per the side-by-side decision. [Command Line](../../../../docs/native-rust.md#command-line-and-outside-agents) |
| 038, 039 | **Closed** | `76462ddf`. File Manager has the release descriptions. The File Picker note is conditional on an actual settings change. The base pane was captured and platform hook tests used isolated XDG directories. [File Manager pane](../../../../crates/amplefile-desktop/src/linux_integration.rs) |
| 040 | **Partial** | `76462ddf`. The error stays on the affected row. The isolated integration tests exercise the setter. The window run did not induce a live failure. [Error rendering](../../../../crates/amplefile-desktop/src/linux_integration.rs#L211) |
| 041, 042, 043, 044 | **Closed** | `76462ddf`. Recently Deleted uses the release title, held-entry description and retention copy, and shares file-list units. Core retention tests passed. The pane was captured. [Pane](../../../../crates/amplefile-desktop/src/settings_deleted.rs) |
| 050, 051 | **Closed** | `d4371d56`. Conflict metadata uses the file-list dates. Escape stops, and Return defaults to Keep Both. The input journey confirmed that behavior with real file bytes. [Dialog](dialogs.png) |
| 053, 054, 055, 056, 057 | **Closed** | `e284c4d8`. The driver checks that typing in Rename replaces its selection and checks the connected folder New Folder flow and Go to Folder. The extra New File action is removed. [Dialogs](dialogs.png) |
| 060 | **Closed** | `d71e0c71`. Docs and the Set Up AI entry point now name the in-place dialog and clarify what it saves. [Description](../../../../docs/native-rust.md#ai-providers-and-ai-models) |
| 061 | **Partial** | `e284c4d8`. New Connected Folder opens a named form and validates 80 UTF-16 units. The real window driver has no over-limit submission yet. [Validation](../../../../crates/amplefile-desktop/src/file_actions.rs#L181) |
| 097, 098 | **Partial** | `c1b9c2ff`. Theme contract tests cover selection and palette token values. Same-size captures show the shared surfaces. Blank-area focus behavior and pixel coverage of all release surfaces are still open. [Theme](../../../../crates/amplefile-desktop/src/appearance/theme.rs) |
| 099 | **Closed** | `c1b9c2ff`. The theme test passes a green system accent and checks `#0a64d6` for default file selection. [Selection test](../../../../crates/amplefile-desktop/src/appearance.rs#L558) |
| 100 | **Partial** | `c1b9c2ff`. Default resolves the platform `system-ui` family. The isolated display used this machine's fontconfig fallback. Verify Adwaita Sans on a GNOME desktop with it configured. [Font resolution](../../../../crates/amplefile-desktop/src/appearance.rs#L47) |
| 104 | **Partial** | `c1b9c2ff`. Native modal entrances fade and rise. Closing removes the card immediately. Retain an inert render until the 150ms exit ends and add a render path that can sample the pixels behind the backdrop for blur. [Dialog dismissal](../../../../crates/amplefile-desktop/src/dialog.rs#L234) |
| 105, 106 | **Blocked** | Widgets have fill feedback. Faithful context-menu and pressed-button scaling needs a paint transform scoped to the element that keeps hit testing stable. That support is absent from the shared control path. [Menu opening](../../../../crates/amplefile-desktop/src/background_menu.rs#L83) · [Control states](../../../../crates/amplefile-desktop/src/controls.rs#L15) |
| 107 | **Closed** | `c1b9c2ff`. Settings page entry uses 4px and 180ms. The driver switches through all panes. [Page transition](../../../../crates/amplefile-desktop/src/settings.rs#L502) |
| 108, 109 | **Blocked** | Chat marks and file navigation still need animation hooks in their owning lanes. Use a one-shot overshoot at the Chat state transitions. Retain a noninteractive outgoing file list while the incoming list slides, with reduced-motion and interruption handling. [Motion primitives](../../../../crates/amplefile-desktop/src/motion.rs) |
| 110 | **Partial** | `c1b9c2ff`. Appearance reloads desktop contrast preferences while the app is active. Live GNOME High Contrast still needs verification on that desktop. [Device preferences](../../../../crates/amplefile-platform/src/appearance_device.rs#L14) |
| 111, 112, 113, 114 | **Closed** | `c1b9c2ff`, `e284c4d8`, and `3bad929`. Toolbar captures show the unselected flat controls. Appearance migration tests cover the preview's historical versions and read-only release data. The docs name the Rust theme, motion and settings storage. [Visual system](../../../../docs/visual-design.md) · [Appearance](../../../../docs/application-appearance.md) |

## Reproduction

Set `LIBRARY_PATH` to the lane's existing `target/lane-tools/lib` before
building. The smoke scripts create a fresh home, state, XDG directories,
D-Bus session and 1280×800 display under `target/` for each run.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --locked --offline -j 3 -p amplefile-desktop -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-computer -p amplefile-platform
cargo build --locked --offline -j 3 --bins -p amplefile-desktop -p amplefile-cli
bash benchmarks/native/product-parity/settings/run.sh release
bash benchmarks/native/product-parity/settings/run.sh native
git diff --check
```

Formatting is limited to changed code, preserving existing formatting drift
in the base. Workspace check and the six crate suites passed. The Engine's
existing ignored live account tests stayed ignored. The toolchain reports a
future compatibility warning from `proc-macro-error2` 2.0.1.
