# Security

## Report a vulnerability privately

Please use a [GitHub private security advisory](https://github.com/Mat-Tom-Son/amplefile/security/advisories/new) to report a suspected vulnerability. Do not open a public issue for an unpatched security problem.

Include the affected version or commit, impact, reproduction steps or proof of concept, and any suggested mitigation you have. Remove real credentials, private documents, and unnecessary personal information from the report.

If a secret was exposed, revoke or rotate it with its provider first. Never paste API keys, tokens, certificate passwords, private keys, or signing material into an issue, discussion, screenshot, test fixture, or repository file.

## Supported versions

AmpleFile is an early-stage project. Security fixes target the current public release and the `main` branch. Upgrade to the newest release when a fix is published; older releases may not receive a backport.


## Rust preview on Linux

The GPUI process and Engine share machine-local state in the preview profile.
The Engine accepts framed requests over a Unix-domain socket. On Linux, it
binds inside a private `amplefile-native` directory under a valid
`XDG_RUNTIME_DIR`, or in the preview profile's private `native-host`
directory. The profile publishes the address for clients in the same session.
On each connection the client opens the socket directory with owner and mode
checks and verifies the socket peer's effective UID via `SO_PEERCRED` before
sending a token or any request data. macOS uses `getpeereid`. Desktop, CLI, and
per-turn harness requests still require their corresponding session tokens.
These checks establish a local user boundary. Processes running under the
same user account share access to that account's private files.

The preview keeps image-provider keys under its own service in the system
password store. Linux uses Secret Service, with a KWallet path on supported
sessions. Settings handles key setup. Neither the CLI nor a Worker tool can
enter those keys.

When enabled, the preview's FileManager1-compatible service accepts file URIs
from the user's D-Bus session and may show the files in a window. It uses
`com.amplefile.desktop.rust-development.FileManager1` and carries no file
contents back to the caller. Its file chooser backend accepts requests from
the desktop portal frontend under a separate preview service name. Enabling
either service is an explicit desktop setting.
[Native Linux integration](docs/native-linux.md)

## Electron release security boundaries

AmpleFile is local first, but local does not mean that every action is sandboxed:

- A Connected Folder exposes an ordinary folder to the local application and to the file and shell tools of the harness that runs its Chats.
- Selected chat attachments and later tool results may be sent, through the harness that runs the Chat, to that harness's model provider as part of an agent turn.
- The Engine resolves and verifies the Codex or Antigravity download. Its setup service opens browser sign-in only at the provider’s HTTPS origin and sends a submitted Antigravity code only to its active flow. GitHub Copilot installs through the ACP Registry into a versioned npm prefix. Pi installs with npm scripts disabled into an Engine-owned prefix. The Engine’s private npm reads the person’s npm configuration. Provider update checks run in the background. Choosing **Update** invokes the installer for that copy. The trusted desktop renderer can ask Terminal to install or launch Claude Code or sign in to GitHub Copilot or Pi by action name. The host selects the command and executable.
- Image Providers are OpenAI's and Google's image APIs, called over HTTPS at their fixed addresses with an API key the person enters in Settings → AI Providers. The key is AmpleFile's alone: it is sent only to its own provider, never returned to the window, a Chat, a model, or the CLI, and never logged or printed. AmpleFile reads no other app's credential store, so a key once kept in Pi's auth storage is entered again once. Provider credentials are encrypted with the operating system's secure storage in the application profile, never in a Connected Folder; the browser-only development lane keeps them instead in an owner-only (`0600`) `image-provider-keys.json` in its state folder. Each provider's encrypted key and its backup use mode `0600`. The desktop reads provider names from the directory to show which keys are configured. Reading or saving a key uses asynchronous secure storage. A disk or temporary Keychain error leaves the files in place for a later read. If secure storage reports that every existing copy for a provider has invalid ciphertext, AmpleFile retains those copies as `*.unreadable-<id>`. Settings asks for re-entry across restarts. Saving that provider's key marks its earlier unreadable copies `.superseded`.
- A harness that runs a Chat (Claude Code, Codex, Antigravity, GitHub Copilot, Pi) works with the current user's permissions and loads its own configuration, which AmpleFile neither installs nor reviews.
- A harness may load project configuration from the folder it works in, such as instructions, Skills, or settings in `.claude` or `.pi`, by its own rules. That configuration can influence model behavior and may run code with the current user's permissions. AmpleFile runs each harness without the person's personal setup of it where the harness allows (Codex uses a separate home for Chats; Claude Code reads only the folder's own settings and no tool server but the Chat's; Pi is told to load no extensions, skills, or prompt templates), keeps no trust prompt of its own, and does not review, sign, or scan what a folder holds.

A nested Connected Folder is another explicit registration. Its nearest registered container is projected as
`parentConnectedFolderId` in the kernel and CLI inventory. Parent file operations refuse
delete, move, or rename across nested ownership. These app controls do not sandbox a harness's full-trust tools. Local message
routes accept at most eight addressed Worker ids, resolve them against the
registry, and omit the sender and removed registrations. Those context hints
grant no new powers and do not change a retried message's acceptance identity.

### Worker tools

Workers and terminal jobs keep the harness's full-trust authority. Interactive
terminal processes are tracked and stopped by process-group identity. Managed
Git working copies disable checkout hooks and pin a commit before checkout.
See [Worker tools](docs/worker-tools.md).

### Computer Control

The [Rust Mac preview](docs/native-rust.md#build-the-apple-silicon-preview)
uses its own signed helper and separate macOS grants. It checks the active
turn and selected window before dispatch. Pointer input moves the shared
cursor. If a gesture stops partway through, check the result before retrying.
The helper releases held buttons and keys during ordinary cancellation.
Protected inputs and macOS Secure Input block keyboard events. Keyboard
events normally target the observed process. For AppKit file panels and
their path sheets, macOS routes the keys through the foreground session.
The helper checks the active process, focused control and same-process
sheet ancestry before dispatch. A focus change after posting can still
race system delivery. Check the new dialog before confirming a selection.
A temporary
mouse listener checks both the event marker and the originating process.
A disabled listener interrupts the gesture. A disposable profile can reuse
the installed helper executable after a signature and digest check. Each Engine
has a separate socket and turn leases. The helper verifies its Engine’s signed
code identity on each connection.

The following details describe the Electron app.

Computer Control gives a Chat the same full-user authority as the harness's
own tools: it can see the screen and use the mouse and keyboard. Its tools
reach whichever harness runs the Chat through the app's own tool server, on
loopback, bound to that Chat. Its host code (`src/local/computer-control/`) and
the Swift source of its helper (`native/computer-control/`) are part of this
repository. The helper is compiled from that source and signed in the app's
signing lane, and the packaged-app check refuses a helper whose recorded source
digests differ from the tree being packaged; nothing is downloaded. These
checks establish provenance, not a sandbox or proof that every external action
is safe.

The built-in browser's pages run in Chromium's sandbox with context isolation,
no Node integration, no preload, and no webview tags, in their own persistent
session; they never receive the app's desktop bridge, and a page is never a
trusted renderer for the app's IPC checks. Non-web schemes are refused (mail
links go to the mail app). A local `file:` address opens only when the person
types it in the address bar or a Worker opens it; a web page cannot navigate,
redirect, or open a pop-up to a local file, and its links to local files get no
"Open Link in New Tab". A local page may still link to other local files; that decision follows the frame that supplied the link, so a web frame embedded in a local page gets no local-file reach. Camera, microphone, location, notifications, MIDI,
clipboard reading, window placement, and activity status are granted only after
the person allows them for that site, never by a Worker; USB, serial, HID, and
Bluetooth devices are refused. Workers drive pages with the Chrome DevTools
Protocol through Electron's in-process debugger, which needs no extension or
port and exposes nothing outside the app. A page signed in to an account acts
with that account's authority whether the person or a Worker uses it. A Worker
can attach explicitly named local files to a site's file input through that
debugger; the page receives those files, never a filesystem or desktop bridge.
The tools teach agents to treat site content as untrusted and to use only
task-authorized files and destinations. See
[the built-in browser](docs/built-in-browser.md).

Computer Control setup names the actual helper identity, **AmpleFile
Computer**, for macOS's Accessibility and Screen Recording permissions, and
runs in Settings → Computer Control.
The actions that ask macOS or restart the helper refuse while accepted work
runs. Computer Control returns requested observations and provides no
continuous screen recording. External effects may survive Stop and are not made
reversible by receipts. See
[Extensions and computer work](docs/extension-foundation.md#computer-control).

### Application state and Connected Folder removal

AmpleFile has its own application id, profile, updater cache, internal scheme, CLI, and `.amplefile/` metadata contract. Image-provider API keys stay in AmpleFile's own credential store, and each AI agent app keeps its own sign-in; the AmpleFile Engine keeps its sessions and harness choices in its own `engine` folder under the app's state root.

The `local:api`, `local:dev`, and non-packaged Electron entrypoints use a separate platform application-data root by default so ordinary development cannot advance installed-product schemas, and the Mac smoke package keeps its own application-data directory. `AMPLEFILE_STATE_DIR` and `AMPLEFILE_DESKTOP_STATE_DIR` are explicit opt-in overrides; the child-only `AMPLEFILE_CLI_STATE_DIR` cannot opt a desktop process into that state.

Connected Folder removal itself is a durable two-phase operation. AmpleFile persists an intent before stopping clients; that intent keeps the Connected Folder hidden until idempotent startup recovery finishes. Managed-folder deletion is authorized only for the exact canonical directory and filesystem identity captured by the intent. AmpleFile atomically moves that identity to a random transaction-bound sibling on the same managed filesystem, revalidates it there, durably records the claim, and recursively deletes only the claimed path. A swap, failed restore, replacement directory, junction, symlink, retargeted parent, or uncertain I/O state remains preserved and cleanup-pending; recovery retries a mismatched-claim restore and never redirects deletion to a new occupant of the registered path. Node does not expose handle-relative recursive deletion, so a malicious process already running as the same operating-system user could still attempt to discover and race the high-entropy claim path after verification; hostile same-user filesystem manipulation is outside this local boundary. Post-commit cleanup failure is reported as pending rather than as a false rollback.

AmpleFile installs no Skills, Extensions, or packages. Only put configuration you understand in a harness's own settings or a folder's project configuration, especially when it can run shell commands or access sensitive folders.

A GUI launch (Dock, Finder, Spotlight, `open`) resolves the current user's login-shell environment after the first file manager window appears so the agent's shell tools see the same `PATH` a terminal session would. The probe executes the user's own profile files under the user's own account — the same code a new terminal tab runs, so it introduces no new trust boundary — with stdin closed, a bounded output size, a ten-second timeout, and a process-group kill on timeout; a failing or hanging profile leaves the launch environment untouched. Imported values never override explicit `AMPLEFILE_*`, `PI_*`, or Electron runtime variables, `NODE_OPTIONS` and process-identity variables are never imported, and `AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1` disables the probe.

### Thumbnails and folder sizes

The local API draws thumbnails from picture files and PDFs in any place the window can show, and treats every such file as hostile input:

- A thumbnail is read under the same path rules as the place's `raw-file` route: nothing outside the place, no symbolic link on the way, and nothing in `.amplefile/` or `.pi/`. The file itself is opened without following a link and must still be the file that was checked.
- The format comes from the file's bytes, not its name. Only PNG, JPEG, GIF, WebP, BMP, AVIF, and PDF are drawn. SVG is never drawn, because it is a document that can name other files and carry script.
- Pictures over 64 MB and PDFs over 50 MB are refused without being read. A picture's width and height are read from its header and refused above 64 million pixels or 30,000 pixels on a side before anything decodes it, so a small file that claims a huge picture never allocates for it.
- Pictures are decoded by the bundled canvas library (Skia) in the desktop's main process, off its JavaScript thread, at most two at a time so the app's other file work is not starved. A picture not drawn within 10 seconds is answered as timed out; a decode already under way cannot be interrupted, so it keeps its slot until it ends, or for 30 seconds at most. That decoder is native code and is not a sandbox: a flaw in a picture decoder could affect the app's main process. PDFs are drawn one at a time by PDF.js in a separate worker thread with its own heap bound, a 15-second bound after which the thread is ended, and a bound on the pictures inside a page it decodes. PDF.js is given only the file's bytes: it makes no network requests, runs no PDF JavaScript, and ignores XFA forms. A worker thread shares the process, so it bounds time and heap, not memory safety.
- Thumbnails are written only under AmpleFile's application-data directory, in folders readable by the current user alone, and never into the folder holding the file. Requests that went away are dropped before they are drawn, and a full queue is answered as busy rather than growing.

A folder's size is counted under the same path rules. The count never follows a symbolic link, does not enter another volume mounted inside the folder, leaves out `.amplefile/`, `.pi/`, and `.work-fold/` entirely, keeps a bounded number of file-system calls outstanding, and stops after 10 seconds or a million items with a total marked partial, or as soon as the request goes away.

## Local management surfaces

**Other AI agents (Settings → Command Line).** Adding the command to Terminal runs one administrator shell command, after the standard macOS password prompt, that writes the app's own `Contents/bin` path to `/etc/paths.d/<command>`; every value in it is shell-quoted, and the action is offered only by an installed app running from its own place. Adding the skill writes a `SKILL.md` into `~/.claude/skills/<command>/` or `~/.codex/skills/<command>/`, and Remove deletes only a skill whose front matter names this one. All of it happens only on the person's click. An agent using the command has the same act lane as the CLI, with the same receipts and limits; the skill tells it never to handle secrets.

Agent work is tracked in machine-local request records under the
application-data `requests/` directory: which turn asked, which Connected Folders and
turns it spans, its open questions, and the results handed back. Those records
never enter a Connected Folder's folder and are not captured by History. What crosses into a
Connected Folder Chat is only that Chat's assignment, an answer to a question it asked, a
payload someone deliberately released to it, and files copied through the
ordinary restore-pointed path — the request graph, other Connected Folders' results, and
the AmpleFile Agent's transcript stay above Connected Folders. A question stops its own task rather
than holding a resource: the turn ends, one accepted answer starts exactly one
continuation turn, and a second answer, a late answer, or an answer from a
Connected Folder that does not own the question is refused. Requests have no
lifetime or total-work quota; transport envelopes, concurrent execution, and
retained history are bounded, and every refusal names the limit it hit.

Background jobs run shell commands with the same local authority as a Worker's
`bash` tool, in their own process group with stdin closed, and outlive the turn
that started them only within the running app: Stop on their request, `jobs
stop`, and quitting AmpleFile end the whole process group, an abrupt exit kills
it, and a restart records any job left running as interrupted, never re-runs
it, and kills a leftover process only when its process id and start time both
match the record. Their combined output stays under the application-data
`jobs/` directory and reaches a Chat only through a turn's read or one
host follow-up carrying the end of it.

The packaged main renderer and AmpleFile Agent popover talk to a loopback-only local API with a per-launch desktop session token and an app-specific allowed origin. The trusted frame requests the API address and session header together over IPC. Its local API requests omit cookies. It refuses any request whose Host header does not name this computer (a loopback name or its listen address, on the port the request arrived at) or the host of an allowed origin, which protects against DNS rebinding. That boundary is for trusted packaged renderers; it is not a network API intended for other local applications. The sandboxed popover uses a dedicated narrow preload exposing only that API session, a write-only clipboard, dropped-file path resolution, opening a result file or AI Models settings, hide/show-main actions, and window material; it does not inherit the main renderer's folder, update, settings, or shell bridges. The main process enforces the same split: only the handlers behind those popover actions accept the popover's own top-level frame, and every other desktop handler accepts only a file manager window's own top-level frame (AmpleFile can show several, and each is checked against the host's window registry), so a compromised popover renderer cannot reach the folder picker, Open With, updates, or external links even by invoking channels directly. Development mode has different local-origin assumptions and must not be exposed beyond the loopback interface.

The file manager windows' file routes name a place by id and a relative path: a Connected Folder, a Standard Folder, or the computer place, whose top is the disk and which lets the window show any folder this user can read. Only Go to Folder and the folder-location lookup (Command-Up and the path bar) take a full path, and they only answer with the place and relative path that hold it, and with completing names. The host resolves every path itself, refuses `..`, any path through a symbolic link, `.amplefile/` and `.pi/`, and any path into `/System/Volumes/Data`, where macOS gives every folder on the data volume a second name that is not a link (a full path by that name is resolved to its usual one first), and changes nothing a registered Connected Folder owns except through that Connected Folder. Rename, delete, copy, move, Compress, and drag may name a symbolic link as the last segment: they act on the link itself (a copy or move makes the link again as written, Compress stores it as a link) and never read or write through it; Extract refuses a link, and nothing is created inside one. A folder handed to the app by Finder is resolved by the host to its real location and opened there; nothing is registered.

The installed `amplefile` command uses a separate protocol-v1 file broker under the platform application-data directory (`~/Library/Application Support/AmpleFile/cli`). Requests and responses are UUID-named, atomic, size- and age-bounded, path-confined, and rejected when they are symbolic links or unsafe file types. Electron's single-instance host claims each request on arrival, runs them one at a time except `jobs output` and `chat compact` (which their own services already fence and which run beside the queue), and cleans stale files.

That broker is same-operating-system-user coordination, not authenticated interprocess communication. Another process running as the same user may be able to submit a request or read its result. Protocol v1 — the read lane — therefore exposes only compact Connected Folder names/paths, and running-task metadata. It does not return file contents, conversation text, API keys, provider credentials, or signing material, and it never mutates anything.

A Chat’s engine session can delegate in its own folder. Its child view follows
engine-recorded thread edges, and a pending answer is scoped to the selected
child. The host records the delegation before the provider can start it.

Mutations ride a separately versioned act lane over the same broker files. Act requests must carry the per-launch act token the interactive app mints into `cli/act-token.json` on startup and removes on quit; without the running app there is no token match, no act facade, and nothing mutates. The token binds requests to one app run on a single-account machine — it does not distinguish same-user callers, and same-user processes remain inside the trust boundary. Every act command names its Connected Folder explicitly (no working-directory resolution for writes), reuses the interactive app's registered Connected Folders, History checkpoints, capability-mutation locks, and active-turn conflict checks, and is executed at most once: a mandatory flushed `accepted` journal record is written to `cli/receipts/act.jsonl` (status, list, show, and overview reads use `cli/receipts/act-reads.jsonl`) before the mutation runs, a terminal outcome record follows it, and a duplicated request id — including one replayed after the broker's response file was cleaned up — is refused rather than re-executed. Each accepted act returns its journal id as `receiptId` in JSON or a Receipt line in Terminal. A caller may name an act's id with `--request-id`, which the host reads from argv and journals the act under, while each try still travels as its own request file with its own answer, so a caller only ever reads the answer decided for its own try. `receipts show --id` reads one id's records back from both journals (journaling itself with the reads) and reports whether the host still holds that request, so a caller that stopped waiting can learn whether an act ran instead of running it again. A retry under a caller-chosen id is a new request file with a new creation time, so the freshness window does not bound it: it is refused only while the journals still hold that id's `accepted` line. Rotation keeps at least the freshness window and, in practice, the last 8 to 16 MB of act receipts; an id hidden in an unreadable line stops being refused once that line's window has passed. Past that point a retry under the id runs again, and `receipts show` reports how far back the journals reach (`journalSince`). An unreadable journal refuses every act; an unreadable line refuses acts until the freshness window and clock-skew allowance have passed since the line written after it, when no request file it could name can still be accepted. The broker additionally refuses requests older than its freshness window, the desktop host refuses an act that waited in its queue longer than that window, and the journals retain replay-relevant records for at least that window. Because act commands include starting agent turns, reading their results, searching names and content, and listing History records, act request and response files can briefly contain prompt, conversation, query, overview, and listing text; they remain bounded, local, and are deleted after completion (an answer whose command was stopped before reading it is removed once it is five minutes old by whichever run of AmpleFile is open then, or else when AmpleFile next starts; until then it stays on disk under the app profile), and the receipts journal records act metadata. For a Role change its undo record also keeps the previous Role text. The `agent` command group talks to the AmpleFile Agent — a machine-local conversation scope above all Connected Folders whose transcript lives under the app profile's `management/` root. Its Chats run in that app-owned folder, and AmpleFile sends the AmpleFile Agent's standing instructions with the Chat itself, as it does a Worker's, so every harness is told the same thing; AmpleFile writes no instruction files there. If the folder cannot be prepared as a safe app-owned directory, the AmpleFile Agent scope remains unavailable. It is a full-trust agent: like every AmpleFile Agent it keeps ordinary local file and shell tools that can reach anything this user can. Its instructions teach it to prefer the `amplefile` commands — journaled, connected-folder-explicit, restore-pointed — for cross–Connected Folder work, but that is guidance, not an enforced authority boundary. AmpleFile Agent file/folder/link attachments are bounded references, not copies: missing or unsupported sources are refused, a symlink cannot be attached as the reference root, and their contents remain untrusted data. Readable files may enter model context; folders, binaries, oversized files, and links remain path/link references until tools inspect them. Downstream mutation lineage is explicit rather than ambient: the agent passes the active AmpleFile Agent task id as `--parent-task`, the act host validates it before the journaled mutation, and unrelated same-user commands are not credited to the request. Request records are durable machine-local state; transcripts and act receipts are the durable content records. There are no Chat-scoped grants or per-grant revocation; the personal single-user boundary above applies. See [AmpleFile Agent and CLI](docs/amplefile-agent-and-cli.md).

A steering command pins the requested task and its Engine run. A later turn in the same Chat has a separate identity.

Connected Folder search can return a matching symbolic link’s target metadata. The name and text walks stay inside the Connected Folder and skip link targets, ignored items, reserved metadata, and nested Connected Folders.

**Receipts, not gates.** AmpleFile has one authority setting for acts: none. Every act-lane verb — including widening a standing power and deleting — runs on its first call through the same prepare, pin, journal-first, fenced execution path the desktop uses, and returns a receipt. The security properties are the receipt and the pins, not a person's click: journal-before-effect, identity pins rechecked at effect time, at-most-once execution, failure without automatic retry, the active-work reservation, and turn-conflict rejection all remain. A changed declaration or a moved target invalidates an act instead of executing something else. Receipts preserve the initiating surface.

Destruction by a product verb is reversible. (Outside a Connected Folder, the window's Move to Trash and an item a person's Replace takes the place of go to the system Trash, through Electron's `shell.trashItem` in the desktop app; a replaced item no Trash can take is removed and the window says so. Empty Trash and Delete Immediately in the window's Trash are final, after a dialog that says so; no agent or CLI verb reaches them.) File deletion and Connected Folder removal refuse until affected work has settled, including waiting questions and stopped turns still draining; the desktop and CLI share that reservation. Managed parents also refuse deletion while nested Connected Folder registrations remain. Once idle, `files delete` keeps History coverage and moves every uncovered path into a machine-local trash under the application-data root with a manifest per item (source Connected Folder, original Connected Folder–relative path, kind, size, deleted-at, restore-by, and the receipt that produced it). `connected-folders delete` moves the managed folder and its History there and unregisters the Connected Folder; interrupted moves retain remaining state until it can be matched to one intact recovery entry. Items are restorable from Settings → Recently Deleted and from `amplefile recently-deleted list|restore`, and are removed only when their retention window ends (30 days by default). No verb empties the trash. `.amplefile/` and `.pi/` are never valid file endpoints.

The local API reads the system Trash and the mount table as untrusted data ([Drives and the system Trash](docs/architecture.md#drives-and-the-system-trash)). Put Back names an item only by an id the host minted, never replaces an existing item, follows no link inside a trash folder, returns a drive's item only onto that drive, and records a History restore point when it lands in a Connected Folder. Eject runs the system's own tool without a shell and refuses while a Connected Folder on the drive, or on another drive that leaves with the same disk, has unsettled work. The tools the drives list and Eject read from (`mount`, `df`, `diskutil info`) run without a shell too, each with a time limit, and their output is parsed as untrusted text. Empty Trash and Delete Immediately are the only permanent deletions, and only for the system Trash. They act on host-minted ids or the whole Trash. At each removal they check again that the item's trash folder is a real folder, not a link swapped in. They remove a link as a link and follow nothing inside a folder, and they report each item removed or not.

The only human-only surface establishes secrets: entering a provider secret. It has no act verb, and no task needs it mid-flight. This boundary binds the product's lanes; the management agent remains full-trust and taught rather than tool-restricted, and same-user processes remain inside the local trust boundary, exactly as documented above.

Automations are the one thing above Connected Folders that runs unattended. An automation is a machine-local, closed, typed declaration — no code, no credentials, no expressions, and only the literal declared message plus a closed set of host-resolved placeholders — enabled by one receipted `automations enable` act that pins the exact declaration. The executor is app code on the shared scheduler discipline with its own bounded budget; every run and hop is journal-first receipted; a failed hop fails the run rather than being smoothed over; disable and Connected Folder removal stop the active run before the authority change reads as complete, and a suspended automation never retargets or resumes without a fresh enable. Unknown placeholders are refused at enable time; resolved text is bounded and recorded on the hop receipt, and an `agent` step reaches the AmpleFile Agent through the same acceptance path as any other message. Nothing automation-shaped is written into any Connected Folder's folder, and automation-caused settles never trigger other automations. The trusted renderer can also list the automations that name a Connected Folder and turn them on or off or run them through the session-authenticated local API (`/api/connected-folders/:id/automations`); those calls run the same facade methods and receipts as Settings, and refuse an automation that does not name that Connected Folder.

A created-files handoff copies the bounded set of History objects from the producing step's post-turn checkpoint. Replacing a source path after that checkpoint cannot change what reaches the destination.

## Release integrity

The [native Mac package](docs/native-macos.md) targets Apple silicon. The compile-time identity selects the profile and updater enrollment. Bare production executables require an explicit state directory. Packaging signs the Engine before binding Computer Control to its CodeDirectory hash. The helper must match the product identifier, expected program digest and protocol. Production also verifies the configured team's Developer ID signature. All bundled programs and Cocoa frameworks are checked, including ShipIt.

Only the distribution reads update metadata. The app constructs the canonical GitHub ZIP path from the configured repository and a higher stable version. It verifies length, digest, paths, allowed links, minimum system version and app identity before offering a restart. The manifest and ZIP come from the same host. Squirrel.Mac independently verifies the replacement against the running app's signing requirement after the person confirms. Smoke and app-only candidates are unenrolled.

The following ASAR and Electron process checks apply to the Electron reference.

The packaged app loads its application only from `app.asar` and validates the archive's embedded integrity hashes (the `onlyLoadAppFromAsar` and `enableEmbeddedAsarIntegrityValidation` fuses). The archive holds the main process, the local API runtime, its production dependencies, and the renderer for the file manager windows and the AmpleFile Agent popover; the main process serves that renderer through the internal scheme from inside the archive and, apart from one fixed icon image, answers nothing outside the renderer build, so no window code ships as loose files. Packaged-asset verification fails a build whose archived renderer is not the renderer build file for file (by name and SHA-256), whose pages name a script or stylesheet by anything but a path inside it, or whose renderer files are links, unpacked from the archive, or copied beside it. ASAR integrity covers only what is read from inside the archive. Electron reads anything under `app.asar.unpacked` straight from disk and does not check it against the archive's hashes, and that directory holds more than single files: besides the document worker entrypoint, Electron Builder unpacks every package that contains a binary or an executable, whole, so `jszip`, `quickjs-wasi`, the `@napi-rs/canvas` native binding, and llama.cpp's prebuilt binaries for the search index (`@node-llama-cpp/mac-arm64-metal`: `llama-addon.node`, its `libllama*` and `libggml*` libraries, and the `libggml-*.so` backends ggml loads by path) ship there with their JavaScript — main-process code that runs from loose files. Those files, the Engine with its Node executable and runtime dependencies, the index's model and the licences beside it in `Contents/Resources/index-model/`, the Computer helper, icons, and the CLI shims are covered by the bundle's code signature only. Every Mach-O file under `app.asar.unpacked` and `Contents/Resources/engine/` is re-signed with the app's identity (npm ships llama.cpp's files ad hoc signed), and the strict release verifier checks each one for the Developer ID, the app's team, and the hardened runtime. macOS checks that seal when Gatekeeper assesses the app, not on every launch, so a process that can write inside an already-assessed bundle can change them without tripping ASAR integrity.

The search index's embedding runs in a separate index worker process ([the index](docs/index-and-recall.md#the-embedder)): an Electron utility process whose entry is compiled code inside `app.asar`, started under the same fuses, so no `RunAsNode` or Node options are needed. It loads only the prebuilt llama.cpp binary (never compiling or downloading), checks the shipped model against its pinned SHA-256 before first use, and must pass a self-test against stored reference vectors before anything it computes is stored. A crash, abort, or hang there ends only that process; the host keeps running. An ambiguous batch is isolated by text. A passage that ends the worker on its own gets one confirming try on a later pass before its bytes are recorded without a vector for that model. Startup failures are never charged to passages. The worker reads only the model and the text the host sends it, and exits with the app.

Before reusing a document’s passages at a new path, the index reads the eligible file there and checks its SHA-256 and extraction mode. Recall checks the path’s current eligibility and file identity before reporting an excerpt as fresh.

A PDF's text for the index is read by PDF.js in a separate index reader process ([the PDF reader](docs/index-and-recall.md#the-pdf-reader)), started the same way under the same fuses. It is handed the PDF's bytes (at most 64 MiB) and opens no file of the person's (only PDF.js's own fonts and character maps from the app), draws nothing, and makes no network requests. Its JavaScript heap is bounded at launch and each request has a 60-second deadline; past either, or on any answer that is not page text, whole numbers, and values from closed lists within their bounds, the process is ended and the host keeps running. No text from the reader is ever shown or logged as a message; the host owns every word.

Local Mac smoke candidates are ad hoc signed and are not public release artifacts. They use the distinct `AmpleFile Local Smoke` name, `com.amplefile.desktop.local-smoke` bundle id, build-channel marker and application-data directory, and never start the production updater. They must not be renamed or installed over `AmpleFile.app`; interactive release-workstation testing uses a Developer ID-signed candidate because a user-data override does not isolate macOS Keychain access control. Public Mac releases are published as GitHub Releases in `Mat-Tom-Son/amplefile`, the feed installed copies check (copies through 0.1.4 check `Mat-Tom-Son/amplefile-mac-releases`, whose last release, 0.1.5, moves them there). Every public Mac release requires an exact public source tag, Developer ID signing, hardened runtime, Apple notarization and stapling, Gatekeeper acceptance, matching DMG/ZIP update metadata, and remote size/SHA-256 verification.

### History recovery and folder triggers

History restore checks safety-capture coverage before overwrite/deletion, preserves historically excluded descendants, rejects nested registered Connected Folder ownership, and holds an ownership/work reservation through capture and restore. Per-file restored bytes use an atomic sibling rename. Relocation of a registered folder rebinds this product's machine-local History/ignore state with a resumable marker; conflicting destination state is refused. External processes can still change ordinary files outside the app's reservations, so History is not a transactional backup against arbitrary concurrent writers. A capture reuses a file's earlier hash only on a local APFS volume, outside File Provider sync folders, while the file's device, inode, size, and nanosecond modification and change times match the capture that hashed it, that capture began more than a second after the file's last change, and the hashed content is still stored; user-space tools can restore a modification time but not a change time, and replacing a file changes its inode. The capture cache that holds these identities is machine-local state beside History's saved content; a damaged one is ignored and every file is hashed. A restore, an undo of a Worker's changes, and a restore preview never use the cache, and the cache applies only to files on the root's own device outside sync folders beneath it. Taking a restore point never reads an online-only placeholder, so it never makes a sync service download a file; a restore reads the placeholders it must overwrite or remove before it changes them.

Provider changes respect the shared active-work fence.

Automation v3 folder triggers observe a reviewed, bounded metadata tree; links, reserved paths, and separately registered child Connected Folders cannot expand scope. They use the existing journal-before-hop and exact-grant execution path. Observers are invalidated on revocation, count only content changes (never metadata, renames, or removals), pause while automation work executes, and rebaseline on resume/restart; they never replay offline edits. After a run, new files that arrived during it start one follow-up run of each watching Automation unless the run placed them itself (anywhere in a step's request lineage, through the harness's file edits, generated images, a files step, or an AmpleFile verb acting in a Connected Folder that work runs in or under one of its turns); a file placed by anything AmpleFile does not record as the run's work, such as a raw shell command, an Extension's tool, or a browser download, can start one such follow-up, a stopped run owes none of its own Automation, and anything that arrives while a follow-up run works is absorbed, so generated output fans out at most one hop and never becomes a recursive automation chain. A version-5 trigger that declares `"ifMissed": "run"` instead compares its first look after a gap with a saved, bounded, metadata-only snapshot and admits at most one coalesced run through the same dispatch and launch-boundary recheck; the post-run look is saved so a run's own edits never trigger it, and a snapshot an interrupted run may have touched is never compared.

### Control invalidation (development)

The local authenticated control-event stream carries only invalidation kinds,
with bounded connections and no event replay.

### Result file links

Child-file links derive from full History differences recorded in terminal turn
metadata, never filenames inferred from model prose. Projection rechecks current
Connected Folder registration, path visibility, reserved metadata, symlinks and nested
Connected Folder boundaries; opening performs the complete bounded file-read checks again.
These links do not widen the CLI read lane, which carries no file contents.

The [collaboration contract](docs/collaboration-contract.md#completion-delivery-and-recovery)
covers live harness questions within their owning Chat. Only the running turn can take their answers. The turn journal keeps a wait marker for interruption recovery. The contract also tracks work across model turns: durable collaboration questions and answer delivery, bounded
continuations for each owner, and selected request results. The request graph
and original assignments remain machine-local. Only deliberately released
child reports enter a Connected Folder Chat. See the contract for stop, expiry and restart behavior.

The popover’s saved-chat list and explicitly selected summary use the authenticated renderer lane and read only management-scope transcripts. Inline Connected Folder previews reuse the existing bounded inert preview broker. Preparing a connected-folder/file chat draft is local UI state and does not execute work.

### History comparison and selected edit evidence

Authenticated `history read`/`history diff` and the corresponding local API routes
resolve an explicit registered Connected Folder, checkpoint and relative path before reading
saved content. They do not accept arbitrary object hashes or expose file bytes in
protocol v1, which carries no file contents. They reject reserved paths, symlinks and nested registered
Connected Folder traversal, verify saved bytes, and disclose unavailable or incomplete
evidence. Reads create no capture or restoration. Large saved-text ranges stream-verify the complete checkpoint-owned object before releasing a bounded UTF-8 range. List and Search continuation cursors bind scope and source identities and expire on host restart; cursors grant no additional authority. Search streams ordinary files, honors ignore/internal/nested-connected-folder exclusions, and discloses unreadable or changed coverage. See [the History review contract](docs/amplefile-agent-and-cli.md#bounded-history-review-and-durable-turn-evidence).

A completed file edit can contribute a bounded display diff and relative path to the portable work trail.
A checklist can contribute its step labels and statuses. Raw tool results stay out of the transcript. This projection does not sandbox
a harness's tools; the harness remains full trust. Office attachment extraction
bounds actual decompression and expanded output, and refuses incomplete packages
instead of silently sending partial text as complete context.
