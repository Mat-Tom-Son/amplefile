# Rust on Apple silicon

The Rust Mac build uses GPUI, a separate Engine, a native CLI, two isolated reader and index processes, and the Computer Control helper. No Electron runtime or local web server runs the window. The in-app Browser pane and its Worker tools are deferred. Chats have Archive and Restore. The native app ignores any earlier Snooze time. Agents can use external apps through [Computer Control](native-rust.md#build-the-apple-silicon-preview). The [product model](product-model.md) and [CLI contract](amplefile-agent-and-cli.md#rust-preview) describe the user and agent surfaces.

## Choose a build

| Build | App and command | Profile | Installed updates |
| --- | --- | --- | --- |
| [Development](native-rust.md#build-the-apple-silicon-preview) | `AmpleFile Rust Development.app` and `amplefile-native` | `AmpleFile Rust Development` | Off |
| `npm run desktop:make:mac` | `AmpleFile Local Smoke.app` and `amplefile-local-smoke` | `AmpleFile Local Smoke` | Off |
| `npm run desktop:rc:mac` | `AmpleFile.app` and `amplefile` | `AmpleFile` | Off |
| `npm run desktop:make:mac:release` | `AmpleFile.app` and `amplefile` | `AmpleFile` | Public Mac feed |

Each profile is under `~/Library/Application Support`. The signed app-only candidate and distribution use the production identity. Give the candidate an explicit disposable profile and ordinary test folders. Do not run the two production copies together. A production-identity binary in a build directory requires an explicit state directory. The [release runbook](macos-release.md) governs publication, recovery and real update evidence.

The packaged Engine also holds the profile lock understood by the Electron release. An existing owner keeps its profile. A second copy cannot take over an active session, and the native desktop reports a conflict before restoring tabs. On a normal quit the Engine releases its links. Recovery checks the local host, listener and owner process before removing stale links.

## Upgrading from Electron

The Rust app stores Image Provider keys in separate Keychain entries. If you used OpenAI or Google for image generation in Electron, enter those keys again under **Settings → AI Providers → Image Providers**. The upgrade leaves the older encrypted files in place. AI agent apps keep their own sign-ins.

## Prepare the Mac

Use an arm64 shell, macOS 14 or later, full Xcode 26 or later selected with its command-line tools, CMake, Python 3.9 or later, Rust with Cargo and rustfmt, Node 24, npm 11.16.0 or later and Chrome for the reference UI tests. The Cargo lockfile specifies the dependency versions. See [native development](native-rust.md) for the tested compiler. Keep the source and installed dependencies unchanged while packaging. Use one Cargo process at a time.

```sh
npm ci
npm run repo:check
cargo fetch --locked --target aarch64-apple-darwin
python3 scripts/fetch-reader-models.py
npm run desktop:check:native:mac
npm run desktop:make:mac
npm run desktop:verify:installer:mac
```

The native check uses a short private temporary directory and runs formatting checks, all workspace targets, workspace tests and the Mac assembly tests. It mounts a disposable 256 MiB APFS disk image for cross-volume transfer and recovery tests, then detaches the volume before removing the scratch directory. Compilation uses the local Cargo cache offline. Reader weights and the Smart Search model have pinned digests. Packaging fetches the Smart Search weights automatically. To reuse a local GGUF file, set `AMPLEFILE_INDEX_MODEL_SOURCE` to its full path before packaging. See [Mac build lanes](macos-build.md) for the separate reference tests and the five-stage release check.

## What goes in the bundle

`packaging/native/identity.rs` selects the profile, version, bundle identifier and command at compile time. Mac packages read the version from `package.json` and the product identifiers from `src/shared/product-identity.json`. A package build rejects the wrong platform, CPU or build profile. A signed build requires a Developer ID Application identity for the configured team. The development app continues to read the Cargo workspace version.

The main executable lives in `Contents/MacOS` beside `amplefile-engine`, `amplefile-cli`, `amplefile-document-reader` and `amplefile-index-worker`. The command in `Contents/bin` is a relative link to `../MacOS/amplefile-cli`. Keeping it out of the main executable directory avoids a collision between `AmpleFile` and `amplefile` on case-insensitive volumes. Settings recognizes an existing login-shell entry that resolves to this app and can install a per-user link explicitly. The DMG leaves Terminal configuration alone.

The packager signs the Engine before building the Computer helper. The helper pins the Engine’s CodeDirectory hash. The app carries `Contents/Helpers/AmpleFile Computer.app` and a digest of its signed program. The Engine verifies the helper’s identifier, binary digest, protocol and signature before copying or reusing it in a private profile directory. Production requires the configured Apple team and a Developer ID Application signature. The package check exercises both paths with temporary data. It never opens a helper window or requests Accessibility or Screen Recording.

Smart Search uses the bundled embedding model on two CPU threads. The Engine disables GPU enumeration for this helper to avoid compiling unused Metal shaders on a cold start. A first query releases the large buffers used to verify the model. Indexing can reuse them. The helper frees the inference context after five idle seconds and exits after 60 seconds of inactivity. Only another active embedding request can make a query skip the busy helper.

Only the native Squirrel.Mac, ReactiveObjC and Mantle frameworks are taken from the pinned arm64 Electron distribution. `packaging/native/macos-frameworks.json` pins the version and the inventory of each framework, including ShipIt, resources, executable bits and symbolic links. When changing that dependency, review the new archive, framework contents and licenses before updating the inventory. The packager verifies the original and staged copies, signs nested code first and signs the outer bundle last. The release lane requires a secure timestamp, hardened runtime and notarization. The archive helper uses only the prepackaged app, DMG layout and release metadata policy.

## Appearance and accessibility

The window title follows the folder, Recents or Trash in the front tab. Changing window width, opening Info or switching views keeps a visible file in place. If the selection is off screen, Icons preserves the part of the folder you were reading.

[Drives](product-model.md#the-file-manager-window) refreshes when macOS reports a mount, a rename, an unmount or a wake. For a local volume that supplies a unique identifier, the saved tab keeps its mount path and a fingerprint of that identifier on this Mac. A live tab also checks the device. Reopening a tab can tolerate a new device number. A renamed volume is followed only to a verified ordinary folder on the same volume. A symlink, a different mounted filesystem or a Connected Folder registration prevents that automatic move. An absent or replaced drive returns the tab to the home folder. An ambiguous identity leaves the location unavailable with **Try Again**. Connecting a folder stays a separate action.

The [window commands](product-model.md#windows) distinguish closing a tab from closing its window. In the View menu, Zoom In and Zoom Out scale file-window content. Use Actual Size (⌘0) to reset it. Window → Zoom changes the size of the window itself.

A completely covered file window keeps its Accessibility tree up to date for a client reading the front tab. It batches changes while covered. Reading the tree does not bring the window forward or start a continuous display loop.

In the Worker message box, macOS Accessibility reports the current insertion point and selected text. Setting the selection uses the current text and refuses to split a character or interrupt an active input method.

To check the AppKit text client, run `cargo run --locked --offline -p amplefile-desktop --example text-composition` in an unlocked Mac session. A small test window opens and closes on its own. Leave it in front while it replaces selected text, updates a composition, commits, cancels and joins emoji. This exercises the input method callbacks directly without changing your keyboard settings or placing text on the clipboard.

To check a profile conflict, open the same disposable profile in the packaged app while the earlier copy holds it. The warning must identify the conflict, tell you to quit the other copy, and expose its text and OK button through Accessibility. Only after the earlier copy quits should the next launch show the saved tabs. Never use a profile with real work for this test.

To check window restoration, start a Worker turn in the only window and choose File → Close Window. Let the Worker finish, then choose File → New Window and verify the reply. Quit and relaunch. Exactly one window should reopen with the same tabs. Opening a folder from Finder while all windows are closed should also reuse the last window’s slot.

The window reads the Mac’s accent color, Increase Contrast, Reduce Motion and Reduce Transparency settings from AppKit before drawing. It listens for display and color changes while open. In Settings → Appearance, Higher Contrast, Reduce Motion and Opaque Surfaces can also be selected for AmpleFile alone. These choices leave the Mac’s settings unchanged.

## Files from other Mac apps

Drag files and folders into a folder or use Copy and Paste. Both paths check the entire selection before a transfer. A mix of file items and separate text items, a remote URL, or a file list with a missing entry cannot start a partial copy. A file item with extra representations such as a text label still works. Folder menus check the clipboard’s advertised types. Choosing Paste reads the selection. A drag from another app must allow copying, reach a matching drop target and keep the same pasteboard generation until mouse-up. Dragging an item from the same Connected Folder into its message box attaches a reference to the draft. It does not copy the item into the folder or send the message.

The Mac file clipboard tests use private pasteboards. To check a live drag, offer two local files and a folder from another app, check both the contents and original names, then retry with a separate text item in the selection. Only the first drop should copy anything. Check both file-first and text-first ordering.

## Update and restart

Only a distribution build reads the signed `Contents/Resources/app-update.yml`. The app reads the public latest release manifest after startup and checks every four hours while idle. A failed automatic check gets one quiet retry after a minute. **Check for Updates…** refreshes an existing offer. A check leaves an active download or prepared update alone. An available update has a higher stable version, the configured repository, the correct runtime, platform and architecture, a supported macOS minimum and a single expected ZIP. An older Electron manifest can confirm that the app is current. It cannot authorize a native replacement.

When AmpleFile runs from a read-only disk such as a mounted installer image, **Settings → About** explains how to open a copy in Applications. The app checks the volume before contacting the update feed and again before handing the download to the installer. An administrator-owned app on a writable volume can still update.

**Download Update** fetches the ZIP from its exact version tag into a private directory under `~/Library/Caches/amplefile-desktop-updater`. The app checks the length and SHA-256, paths, links, property list, version and channel. The update remains inactive until the person chooses **Restart to Update** and confirms. Cancel leaves the current app running. Quitting before confirmation discards the download. A later check cleans interrupted downloads, skipping active copies and other cache files.

Restarting discards queued messages, including any marked **Held After Stop**. Even when no Worker is running, the confirmation warns about those messages. To keep the text, cancel the restart and choose **Edit** on the message to bring it back to the composer.

One restart prompt across all windows identifies active Worker Chats, the AmpleFile Agent and running or queued Automations. Confirming checks the active Chats, live turn ids and Automation run ids again. A new turn in the same Chat also brings the prompt back with an updated warning. After confirmation the app checks the ZIP’s identity, size, permissions and timestamps and requires a strictly newer numeric version again. Only then does it create a single-use local request for Squirrel.Mac. The pinned framework’s optional `ElectronSquirrelPreventDowngrades` check misclassifies numeric versions as invalid, so the Rust checks enforce the upgrade policy. Squirrel checks the replacement against the running app’s signing requirement.

After the installer prepares the update, it will install on quit. AmpleFile checks running work again before restarting. If new work has begun, Cancel in the revised prompt keeps the app open. Closing the original window during preparation or waiting five minutes for the installer leaves AmpleFile open. If the installer finishes late, **Restart to Update** asks for a fresh confirmation.

The Engine compares the confirmed turn and Automation run ids one last time while closing both paths to new work. A change during this check leaves both paths open and brings back the review. If the check fails, the app stays open.

Quit from the Dock, logout, and Quit from the app use the same window save and Engine shutdown. Closing a file window keeps work running. Quitting waits up to 30 seconds for the Engine to finish and release the profile. Only an explicit restart asks the installer to reopen AmpleFile. A packaged app or CLI refuses a running Engine with a different product version. If it cannot verify shutdown or start the relaunch, a native alert explains how to reopen AmpleFile and check Settings → About. The old Electron updater reads `latest-mac.yml` and compares the minimum as Darwin 23.0.0. The native manifest and bundle use macOS 14.0.

## Evidence before a release

The native Mac check reconstructs the pinned [GPUI](../vendor/gpui/PATCHES.md) and [GPUI Component](../vendor/gpui-component/PATCHES.md) sources from their documented patches in a temporary directory. It verifies the upstream tree, reapplies the patch set and compares the result with the checked-in files. This works without downloading a crate.

The native Mac check also remounts its cross-volume test disk read-only. It checks that the updater recognizes an app running from a read-only mount and distinguishes it from an app with restricted permissions on writable storage.

The structural build runs [a Smart Search query](index-and-recall.md#native-encoder) through the bundled worker. It checks the CLI and Engine identity, Computer helper, model, attribution, signatures, architecture, lower OS bound and Finder folder declarations. It inspects every program’s library dependencies and search paths to catch links to the build machine. The packaged Engine parses its real ZIP with the same preflight used by the updater. The verifier compares the complete extracted ZIP and mounted DMG application against the verified bundle. The finalizer also checks the mounted DMG before signing or submitting it to Apple. A resumed build requires the same signing identity, team and secure timestamp policy. It also checks the manifest, installer metadata, sizes and digests. Keep the resulting smoke app separate from any signed builds.

After the structural build, `npm run desktop:verify:installer:mac` tests the packaged frameworks and Mac bridge with independent, disposable, windowless fixture apps. It checks that a different ad hoc signature is rejected and that an identically signed copy can replace itself and relaunch. The latter requires identical content and is separate from the Rust version checks. The test removes its temporary helper registration, cache and fixture apps.

To check a packaged app with Pi and Node on `PATH`, close the other copies and run the following from the repository root. On the release workstation, build the [signed candidate](macos-build.md#interactive-packaged-smoke) first. For manual checks of an ad hoc build, use a disposable macOS account. Each test uses its own temporary home, Pi resources, Connected Folders and AmpleFile profile. The model is a scripted loopback peer. The tests need no provider keys.

```sh
app="$PWD/out/mac-rc/mac-arm64/AmpleFile.app"
proof="$(mktemp -d /private/tmp/af-proof.XXXXXX)"
cargo run --locked --offline -p amplefile-host --example native_smoke -- "$app" "$(command -v pi)" "$proof/worker.json"
python3 benchmarks/native/engine/pi-native-tools/run.py "$app" "$(command -v pi)" "$proof/catalog.json"
```

The first test opens the app, has a Worker use the bundled command to create a file, then checks the receipt, History, Chat and result across Quit and restart. It counts title and suggestion requests separately from the Worker’s calls. The second test checks that a folder’s Skill and Extension stay local while global Pi resources work in both folders. Run these with the window unlocked and keep the generated evidence private.

A structural build cannot establish Developer ID, notarization, Gatekeeper or a real upgrade. For interactive testing, follow [the signed candidate procedure](macos-build.md#interactive-packaged-smoke). Verify Finder Open With, first launch, a real Worker, closing and reopening windows, Computer Control, Settings and the CLI with an explicit disposable profile. For publication, run the guarded checks on the exact release commit. Record [an installed lower-version update](macos-release.md#updater-evidence) and a subsequent native-to-native update whenever testing the respective transition.
