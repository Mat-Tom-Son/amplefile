# AmpleFile contributor guide

AmpleFile is a local-first file manager for ordinary folders. A **Connected Folder** adds a **Worker**, Chats, History and optional Automations. The **AmpleFile Agent** works across Connected Folders. This branch builds the Rust preview with a GPUI desktop, a separate Engine process and a shell CLI.

## Start here

- Read [Contributing](CONTRIBUTING.md) for prerequisites and checks, and [Native Rust development](docs/native-rust.md) for the source map, development profiles and qualification procedures.
- Before changing product behavior, read the relevant contract. Use the [product model](docs/product-model.md) for navigation, terminology, storage and trust, the [AmpleFile Agent and CLI](docs/amplefile-agent-and-cli.md#rust-preview) for the host and CLI, the [act ledger](docs/act-ledger.md) for receipts and recovery, the [collaboration contract](docs/collaboration-contract.md) for durable work, and [Automations](docs/automations.md) and the [overview](docs/amplefile-agent-overview.md) for those surfaces. Update a contract when a change affects it.
- Use the interface vocabulary in code and docs. See the [glossary](scripts/vocabulary/GLOSSARY.md). Labels are Title Case. Call an ordinary filesystem directory a folder.
- Project-wide Skills live once in `.agents/skills/`; `.claude/skills/` contains links to those sources. Keep contributor rules here for both harnesses.

## Rust preview and released AmpleFile

Linux distribution builds replace the Electron package and use the released AmpleFile identity and profile. Local development uses **AmpleFile Rust Development**, app ID `com.amplefile.desktop.rust-development`, and the separate `amplefile-native` command and Skill. Always use disposable profiles and ordinary test folders. The Linux behavior reference is `linux-0.4.1`. The in-app Browser pane is deferred.

The TypeScript and Electron directories supply the reference and legacy development commands. Mac packaging builds [the Rust application](docs/native-macos.md). The release check runs the npm reference checks plus `npm run desktop:check:native:mac`. Follow the [macOS release runbook](docs/macos-release.md) for signing, notarization and the guarded publisher. Keep Local Smoke, the installed app and published versions separate.

## Product rails

- Connecting a folder leaves its files in place. A Connected Folder carries its portable identity, Chat logs and optional Role in `.amplefile/`. Hide that directory and `.pi/` from the file window and History. Keep registrations, credentials, ignore rules, requests, index data and History objects in the owning app profile. Preserve a valid Connected Folder identity when its folder moves.
- A Chat belongs to one Connected Folder. Switching folders, windows or Chats leaves its accepted turn running. The Engine owns that work. Closing file windows keeps accepted work and enabled Automations alive until Quit. Provider sign-in belongs to the installed AI agent app. Computer Control and image-provider credentials are separate explicit setup actions.
- Connecting, copying and attaching are distinct actions. Agents see their specific folder and what the person or a request deliberately shares. A folder's harness configuration belongs to the person and harness. Keep our guides and tool catalog harness-neutral. The app has no general package, Extension or Skill manager.
- Every accepted act writes a receipt and executes once. Scope writes explicitly and recheck pinned identities before effect. Preserve journal-first admission, active-work reservations and recovery. History and Recently Deleted cover product deletion. The system Trash belongs to the user interface. The CLI cannot erase its contents, replace files in plain folders or set provider secrets.
- Each accepted turn belongs to a durable request. Live harness questions appear in their owning Chat. A collaboration question ends its asking turn. One accepted answer starts at most one continuation. Keep request lineage explicit and never replay dispatch after restart. Preserve a request's summary, outcome and selected files. A parent cannot finish successfully while a child is outstanding or unsuccessful.
- Above Connected Folders, only declared deterministic Automations run unattended. Preserve trigger bounds, exact-declaration enablement, ordered handoffs and the product's rules for changes observed during a run.

## Source and verification

- `amplefile-desktop` owns GPUI presentation, windows and person-driven interaction. `amplefile-platform` owns OS effects and integration. `amplefile-host` owns the socket, desktop session, receipt admission and interactive coordination. `amplefile-core` owns folder, History and portable records. `amplefile-engine` owns turns, requests, harness protocols and Automations. `amplefile-cli` translates shell arguments and output into the same host operations.
- Changes to a CLI command need focused process-level assertions for arguments, output, errors and exit status. Keep versioned JSON fields stable. The installed Linux command is `amplefile`. Help and recovery use the build’s command name. Use the [paired CLI contracts](benchmarks/native/contracts/README.md) against the release on disposable fixtures.
- Keep desktop launch, session, and platform effects with their owners. The desktop saves tabs and selections before it waits for the Engine to settle work and retire its session. Linux uses this Quit path for SIGTERM and committed GNOME session end. Linux desktop integration uses the build’s desktop identity. Verify native packages by extracting and checking them in a disposable directory. [Linux package guide](docs/native-linux.md)
- Run `cargo fmt --all`, `cargo check --workspace --all-targets --locked --offline -j 3` and the affected crate tests before handing off parity work. Keep one Cargo invocation at a time on shared build machines. Where behavior is visible, exercise the real window in an isolated display and session bus. Keep evidence reproducible and free of personal data.
