# Privacy

Last updated December 21, 2026

AmpleFile is a local-first desktop application. It does not use an AmpleFile account or a hosted AmpleFile service. The application does not include first-party analytics, advertising, or usage telemetry.

This document describes the behavior of the open-source AmpleFile application. AI agent apps (Claude Code, Codex, Antigravity, GitHub Copilot, Pi), model providers, GitHub, package hosts, cloud-sync software, and third-party Skills or Extensions have their own privacy terms.


## Rust preview on Linux

The preview keeps the Connected Folder registry, requests, receipts and Engine
state in its own **AmpleFile Rust Development** profile. Its CLI exchanges
requests and responses over a local Unix socket. Image-provider keys are kept
under the preview's service in the system credential store. Changes to folder
defaults and chooser settings are made only when enabled in Settings.

The Linux Trash view reads system Trash entries and their `.trashinfo` records
for the original location and deletion date used by Put Back. These records
stay on the computer. Linux Computer Control can read screen pixels and
accessibility data and send input when the user enables it and the desktop
session grants the required access. A Worker can share what its tools return
with its model provider as part of the turn. The Rust preview has no in-app
Browser pane. The Electron browser and secure-storage details below describe
the release. [Native Computer Control](docs/native-rust.md#computer-control-on-linux)

## Rust on Mac

The [native Mac app](docs/native-macos.md) stores machine-local data under its
own application support profile. The CLI talks to the Engine over a local Unix
socket. Image Provider keys use the Mac Keychain. The Electron browser and
secure storage details below apply to the Electron app.

If a separate APFS drive disappears during an ordinary copy, the Engine may
leave an unfinished copy in a hidden folder on that drive. It keeps a
[local cleanup record](docs/native-rust.md) in `native-interrupted-copies/`
in the app profile. This includes the destination folder path, identifiers,
a random marker for the hidden folder, the time, an item count and a digest
of file identities and change times. The record contains no file contents.
The Engine removes it after verified cleanup. An offline drive or changes
to the unfinished copy can leave the record in place.

PDF previews run in an isolated local process. For large files on a compatible
volume the renderer makes a copy-on-write snapshot in a private temporary
directory and unlinks it before decoding. Otherwise it reads a bounded copy
into memory. This lets the original change or close while a page is visible.

## What stays on this computer

By default, AmpleFile stores:

- Connected Folder files in the ordinary folders the user creates or registers.
- A hidden `.amplefile/` directory inside each Connected Folder. Its `connected-folder.json` file stores the portable Connected Folder identity, and its `conversations/` directory stores that Connected Folder's append-only Chat records, including title, archive, and snooze lifecycle events. An optional `role.json` file stores the folder's Role: a one-line purpose and short lists saying what the folder is for. It is written only when a person or a Worker sets one, and its text is shown to that folder's Worker, to a parent folder's Worker, and to the AmpleFile Agent, so it goes to the AI provider you connected with their prompts.
- The Connected Folder registry, History objects and History's capture cache (each captured file's Connected Folder–relative path, size, file times, device and inode numbers, and content hash), ignore rules, application settings, per–Connected Folder model defaults and Connected Folder instructions, and machine-local Chat attention acknowledgements under the local AmpleFile application-data directory or browser-backed application storage.
- The AmpleFile Engine's sessions, scoped model and reasoning choices, and per-Chat Automation model choices in an `engine` folder under AmpleFile's state folder. Each AI agent app also keeps its own sign-in, settings, and session records wherever it normally does; those are that app's data.
- The built-in browser's profile — cookies, sign-ins, site storage, cache, the pages the browser's tabs visited (`browser-history.json`), and what you allowed or blocked for each site (`browser-site-permissions.json`) — under the local AmpleFile application-data directory, apart from any other browser on the Mac and from every Connected Folder. Open browser tabs are not kept: quitting AmpleFile closes them. A site gets the camera, microphone, location, notifications, or similar access only after you allow it. Its cookies are encrypted with the operating system's keychain. Files it downloads go to the Downloads folder. Nothing is imported from Chrome or another browser ([built-in browser](docs/built-in-browser.md)).
- Each Image Provider's API key is encrypted through Electron's operating-system-backed `safeStorage` in its own file under `secure-settings/`. Its backup and primary file have owner-only permissions. Settings lists the providers with saved keys from file names. AmpleFile decrypts a key when reading it for its provider and never logs or prints it. If both copies are unreadable, it retains them with an `.unreadable-<id>` suffix. Saving a replacement for that provider marks those copies `.superseded`. The browser-only development lane keeps keys in an owner-only `image-provider-keys.json` file in its state folder.
- Short-lived CLI request, claim, and response files under the owning app's application-data directory: `~/Library/Application Support/AmpleFile/cli` for the installed Mac app, or the separately identified smoke app's own directory.
- The AmpleFile Agent's machine-local transcript under the application-data `management/` root. When a request includes attachments, its user message stores their typed absolute local paths or http(s) links. Request records — the turns and Connected Folders one ask spans, its questions and answers, and the results handed back — are durable machine-local app state under the application-data `requests/` directory, reconciled after a restart and never replayed, and kept for 30 days after the request settles; act lineage stays metadata in the receipt journal. Like the other records below, nothing in `requests/` is written into a Connected Folder's folder, captured by History, or synchronized by anything that synchronizes a Connected Folder.
- Thumbnails: small WebP pictures of picture files (PNG, JPEG, GIF, WebP, BMP, AVIF) and of a PDF's first page, drawn by the local API on request from the file's own bytes. Those of a Connected Folder's files are kept in that Connected Folder's machine-local state folder in the application-data directory, so disconnecting or deleting the Connected Folder removes them with the rest of that state (a deleted managed Connected Folder's state, thumbnails included, goes to Recently Deleted with it); those of any other folder's files are kept in the application-data `thumbnails/` directory. Each file is named by a hash of the original file's path, size, inode, modification time, and the thumbnail size, so the cache's file names do not show names or paths, though anyone who can read the application-data directory can see the small pictures themselves. A thumbnail stays until it has gone unused for 30 days, until the cache needs room (it is kept under 256 MB, the least recently used going first), or until its Connected Folder is disconnected; a thumbnail of a file that was since changed, moved, or deleted is not shown again and ages out the same way. The window's own browser cache, in the application profile, may also hold thumbnails it was sent. Nothing is written into the folder the file is in, and thumbnails are never sent anywhere. A folder's size and item count are counted on request and kept only in memory, for 15 seconds; nothing about them is stored.
- **Settings → Search → Smart Search** is saved on this computer and defaults to on. Each Connected Folder starts with Smart Search off. Choosing **Smart Search** in the folder’s **Info** tab enables its index on this computer. Turning off the computer-wide switch stops both index helpers and deletes every Connected Folder index and the AmpleFile Agent’s Chat index, including their SQLite sidecars. Files and Chat transcripts stay in place. Turning it back on allows the AmpleFile Agent’s Chat index and the indexes of opted-in folders to rebuild on demand.
- Each Connected Folder's index for ranked search: the text of its indexable files and Chat messages, cut into passages, with their content hashes, paths, sizes, device and inode numbers, and modification and change times, and sentence vectors for eligible prose passages, computed by the IBM Granite Embedding model that ships inside AmpleFile. It is an SQLite database in that Connected Folder's machine-local state folder (`index/index.sqlite`), never in the folder itself. Indexing and embedding happen on this computer, by AmpleFile, an index worker process, and a PDF reader process it starts and ends (the reader is handed a PDF's bytes and sends back only its text); the app ships with the model. The database stays on this computer. The calling Chat and its model provider receive the paths, Role purposes and short text excerpts that recall returns. It follows the folder's ignore rules, leaves out hidden support folders, nested Connected Folders, and generated folders, and never opens a file a sync service has not downloaded. It is deleted when the Connected Folder is disconnected or deleted, and rebuilt whenever it is missing ([the index and ranked search](docs/index-and-recall.md)).
- The AmpleFile Agent's own index of its Chats, so its `recall` tool can find what was said in earlier Chats: the text of those Chat messages, cut into passages, with their content hashes and the same kind of sentence vectors as a Connected Folder's index, made the same way, on this computer, by the index worker process. It is an SQLite database in one fixed folder of application state (`state/amplefile-agent/index/index.sqlite` in the application-data directory), never inside a Connected Folder, and it holds Chats only: no file is read into it, and the Agent's working folder is never walked. Deleting an Agent Chat removes its messages, and the text only they held, from the index as part of the delete; if that step fails, the Chat's text stays in the index only until the next sync of it, which runs shortly after the delete, at startup, after each Agent turn, and at the next search of the Agent's own Chats, and a search never returns a Chat whose transcript is gone. Recently Deleted keeps the transcript itself for its retention window and is not searched; purging it at the end of that window touches no index, because the Chat already left it. A restored Chat is indexed again. The whole index is rebuilt whenever it is missing or has a different schema version. The index file itself is never sent anywhere; what a search of it returns enters the Agent's transcript, as described below.
- Unsent answers to agent questions in the current renderer's session storage. They survive refresh/reconnect, clear when accepted or when the session ends, and are not sent to the host or model until submitted.
- Act receipts; Recently Deleted items under the application-data `recently-deleted/` directory, each holding the moved bytes or a recovered copy plus a manifest (source Connected Folder id, original Connected Folder–relative path, kind, size, deleted-at, restore-by, and the receipt that produced it), kept for the retention window — 30 days by default, changed in Settings → Recently Deleted — and then removed; automation declarations with their exact-declaration enablement receipts, cadence anchors, and run receipts (including the summary each chat step's Worker reports); request records with their questions, answers, and results under the application-data `requests/` directory; background job records and each job's combined command output under the application-data `jobs/` directory, kept for 30 days after the job ends (only the part a Worker reads, or the end of it in one follow-up turn, enters a Chat); and per-surface overview last-seen markers — all under the AmpleFile application-data directory. Receipts record the initiating surface. None of these records is written into any Connected Folder's folder, captured by History, or synchronized by anything that synchronizes a Connected Folder.

A harness runs a Chat with its own sign-in, and where the harness allows, without the person's personal setup of it.

The sidebar's **Standard Folders** (Desktop, Documents, Downloads, Pictures, the home folder, iCloud Drive, and any folder the person adds with the sidebar's **+**) are read only when the person opens one; macOS asks for access the first time. The list of added folders is kept on this computer only, in AmpleFile's state folder, and **Remove from Sidebar** takes a folder off the list without touching it. AmpleFile writes nothing into them on its own — no `.amplefile/` record, History, or Chat — and changes them only when the person renames, makes a folder, moves an item to the system Trash, or puts the folder to work, which registers it like any other folder.

The window's **Trash** reads the computer's Trash each time it is shown: each item's name, kind, and size (from the Trash folders of the Mac's own disk and each mounted drive, which needs Full Disk Access; macOS keeps no record AmpleFile can read of where an item came from). **Drives** reads this computer's list of mounted drives (each one's name, mount folder, and the device or network share behind it) and each drive's free space, and Eject asks macOS which disk each mounted volume is on. Search in a Standard Folder or any other folder reads names and the text of files below the folder shown, on this computer, and keeps nothing once the search ends. None of this is stored by AmpleFile or sent anywhere. **Delete Immediately** and **Empty Trash** delete items from the Trash for good, only after the person confirms; nothing AmpleFile keeps can bring them back.

Any other folder on the computer is treated the same way. It is read only when the person opens it in the window: with Go to Folder, the path bar, Command-Up, or by handing it to AmpleFile from Finder or a desktop launcher. AmpleFile keeps no list of these folders and writes nothing into them on its own; opening one never connects it.

Registering an existing folder does not upload, move, duplicate, or rename the user's files. It does add the documented hidden `.amplefile/` identity and Chat storage. Removing a linked Connected Folder from AmpleFile leaves both the ordinary files and `.amplefile/` in place. Deleting an AmpleFile-managed Connected Folder unregisters it and moves its managed folder into Recently Deleted, where it stays restorable for the retention window. Uninstalling AmpleFile does not itself delete linked Connected Folders.

File and Chat deletion and Connected Folder removal refuse while affected request
work is unfinished, including waiting questions and stopped turns still
draining. Managed parent deletion requires removing nested registrations
first. Its machine-local History travels with the folder into Recently
Deleted; interrupted moves keep the remaining state until recovery can
identify one intact destination. This recovery remains local.

Nested Connected Folder relationships are derived from registered folder paths;
the kernel and CLI expose the nearest container as `parentConnectedFolderId` without
adding a portable nesting record. A parent Worker's model context includes
its directly nested Connected Folders' ids, names, and relative paths. When a
parent's Worker uses `recall` with tree scope, the ids, names, relative
paths, and Role purposes of every Connected Folder nested inside it, and
paths, locations, and excerpts of at most 240 characters from those nested
folders' files (never their Chats), enter the parent's Chat and the model
provider that Chat uses. The parent's Chat travels with the parent's folder,
so those excerpts stay in it even if a nested folder is later moved out or
disconnected. Before recall releases a file excerpt or duplicate path, its index checks current folder ownership and ignore and content rules. Unreadable rules withhold affected files. Chat indexing reads transcripts in bounded slices and never edits or removes them. The machine-local index records a transcript’s file identity and whether it or a message was indexed only in part. Recall checks that identity before releasing a Chat excerpt. If it changed, the live message must match its indexed digest. The AmpleFile Agent's `recall` tool puts
excerpts and Role purposes from every Connected Folder's index into the
AmpleFile Agent's transcript, which stays on this computer and travels with
no Connected Folder, and to the model provider the Agent uses. That includes
excerpts of Worker Chats the folders' indexes hold and, when it searches its
own earlier Chats, excerpts of those. The same search run as `amplefile search --everywhere --ranked` by an outside shell agent (Claude Code, Codex) puts those excerpts into that agent's own context instead, and they go to that agent's model provider, not to AmpleFile's. Managed working copies are never searched across
folders. When a
person addresses Workers with `@`, their registered ids and names enter only
that message's turn context; the text remains an ordinary Chat message.
The whole registry and other Connected Folders' transcripts do not enter a
Connected Folder turn. Activity marks use running Connected Folder and Chat ids from the
local host, with unseen-reply acknowledgements saved on this computer.

## Worker tools

Interactive terminal input goes to the local process; only output read by an
agent enters model context. Managed Git working copies remain on this computer
in an app-owned sibling directory; archiving retains their files and history.
See [Worker tools](docs/worker-tools.md).

## Computer Control and the built-in browser

The [Rust Mac preview](docs/native-rust.md#build-the-apple-silicon-preview)
uses **AmpleFile Rust Development Computer**. The native distribution
uses **AmpleFile Computer**. Its default observation reads
accessible controls without a screenshot. A visual observation requests one
window image, optionally with on-device text recognition. These results can
reach the selected model and its local session. The helper captures no audio
and saves no screenshot file. Text continuations live in memory for the turn.
To stop when you take over, the helper checks input event counts. During a
pointer gesture it also listens for mouse events and checks their source.
It discards the events immediately and does not listen for key contents.

The following details describe the Electron app.

Computer Control observes during requested work, not through continuous
desktop recording. It captures the observations a Worker or the AmpleFile
Agent asks for, using the macOS permissions granted to its helper,
**AmpleFile Computer**. Selected screenshots and on-screen text can enter the
selected model's context as ordinary tool results, and the harness that runs
the Chat can keep those results in its own machine-local session. The compact
portable Chat trail is a separate projection. On-screen text too long for one
tool result is kept in an owner-only file in the system's temporary folder, so
the agent can read the rest, and is deleted when the Chat's use of Computer
Control ends. The status Settings → Computer Control shows is kept in memory
only.

The built-in browser's pages are ordinary web traffic to the sites the person or
a Worker opens; an address-bar search goes to Google. A Worker can read and use
every browser tab, including pages signed in to the person's accounts, and what
it reads or captures from a page reaches the selected model as a tool result.
Workers and the AmpleFile Agent can attach local files to a site's file input;
the site may transmit them as soon as they are attached. The tools teach the
agent to use only the files and destination authorized by the task. Download
observation reports source URLs, filenames, progress, and completed local paths
to the model; the recent transfer records stay in memory for this app launch.

An earlier AmpleFile could register a Native Messaging helper with Google
Chrome. At launch, the installed app removes the helper copy and connection
records from its own application-data directory, and removes Chrome's
registration file only when it names AmpleFile's host and points into that
directory; any other file is left as it is. It reads no Chrome profile. You can
remove the AmpleFile extension from Chrome; removing it deletes its local
connection storage.

## When data leaves this computer

When the agent above your Connected Folders hands work to a Connected Folder, the assignment it
writes becomes an ordinary message in that Connected Folder's portable Chat and goes to
that Connected Folder's configured model provider with the rest of the turn. The same is
true of an answer to a question that Connected Folder asked, and of the message and files
handed over when one Connected Folder asks another for help — copied files land in the
destination Connected Folder with a restore point, exactly like adding a file yourself. A
result handed back — its summary, its structured details, and the list of files
it chose — is recorded machine-locally and reaches another Connected Folder's Chat only
when someone deliberately puts it there. Questions, answers, results, and the
request graph are not sent anywhere else by AmpleFile.

### Model providers

The Engine reads the public ACP Registry to check GitHub Copilot availability. Choosing **Install** downloads the listed Copilot package from npm. **Sign In** opens the installed Copilot CLI in Terminal. The Engine checks installed AI agent apps for newer versions through their installers or vendors. Choosing **Update** uses the same installer. Pi installs through npm into the Engine’s state folder. npm uses the person’s registry configuration. Other apps contact their vendors for installation. Choosing **Sign In** for Codex or Antigravity opens the vendor’s sign-in page in your browser. The Engine keeps managed Codex sign-in data on this Mac. Antigravity keeps its sign-in in its Engine profile. If Google returns a one-time code, the setup row passes it to the active Antigravity sign-in. Setup data stays outside Chats and Connected Folders.

When Info shows a Connected Folder with nothing selected, its chosen AI model
can receive names and kinds from the folder shown, short excerpts from up to
three text files, recent Chat titles and latest requests, the Role, and part
of the Worker instructions. The AmpleFile Engine asks once for suggested
requests and suitable ready-made Automations. AmpleFile keeps the answer in
memory for the session.

The Rust desktop uses the saved Worker Model when the Connected Folder has
no model of its own. If the selected model cannot respond, Info shows the
standard choices without sending the folder material to another model.
The desktop saves Automation visibility settings and hashes of dismissed
requests and their folder locations. On startup it removes generated text
from older suggestion files, including entries for disconnected folders.

A delegated task sends its assignment and selected context to the child harness
and model. The engine keeps its transcript on this Mac. The host stores its
harness, model, status and result summary in the parent request’s graph.

When a user sends an agent message, AmpleFile hands it to the AI agent app chosen in Settings → AI Models (Claude Code, Codex, Antigravity, GitHub Copilot, or Pi), which sends the request to its own model provider under its own sign-in. The request can include the message, relevant conversation history and instructions, explicitly selected text attachments, and tool results produced during the turn. A Connected Folder's optional **Connected Folder instructions** stay in machine-local application state rather than the Connected Folder's folder, but they are appended to every subsequent model request for that Connected Folder and therefore sent to that provider. Management attachments are references: readable text files can be included directly within the shared context budget; folders, binaries, and oversized files are initially path-only; and attached links are listed as data. If the agent later inspects one with filesystem or network tools, information those tools return may become part of model context. If the agent uses filesystem or other tools, information those tools return may likewise become part of later model context.

When a Worker or the AmpleFile Agent makes a picture with [image generation](docs/image-generation.md) and an image provider's model, the picture's description, with the chosen model and shape, goes directly from AmpleFile to OpenAI's or Google's image API with the API key saved for it. When the picture comes from Codex, AmpleFile starts a child Chat on Codex in the same Connected Folder; its assignment (the description, the shape, and the paths of any reference pictures in the folder) and the reference pictures Codex looks at go to OpenAI under the person's Codex sign-in, as in any Codex Chat, and AmpleFile copies the picture Codex saved into its own app state. A Worker's picture is kept in AmpleFile's machine-local app state (`generated-images/`) so its Chat can show it; the Chat log records only the picture's id, name, type, and size. It becomes a file in the Connected Folder only when the person adds it or asked for it there. The image model chosen in Settings → AI Models is a machine-local preference outside every Connected Folder.

AmpleFile does not proxy these requests through an AmpleFile account service. The chosen AI agent app and its provider receive and process them under their own terms and settings. Do not send sensitive material to a provider unless its handling is acceptable for that material.

### Application updates

Installed Mac builds check the public `Mat-Tom-Son/amplefile` feed, the source repository's GitHub Releases, shortly after startup, every four hours while running, and when the platform update command is selected. Versions through 0.1.4 check the public `Mat-Tom-Son/amplefile-mac-releases` repository instead. A check sends a normal network request to GitHub, which can receive standard request metadata such as an IP address and user agent.

Checks only request metadata. In the [native Mac build](docs/native-macos.md#update-and-restart), choosing **Download Update** stores a ZIP under the app's private updater cache. The app checks it locally. Choosing **Restart to Update** and confirming allows the bundled installer to verify the signed app, replace it and relaunch. Quitting before confirmation discards the pending ZIP. The application checks for unfinished downloads left by an interruption. It leaves other updater files and active downloads alone. The ad hoc Local Smoke build and signed app-only candidate omit update enrollment.

The Electron version can restart after a confirmed download or install an already prepared update on explicit quit. Both versions use the release feed in the installed app. A check sends no filenames, folder contents, conversations or credentials.

### Native command line

The [Rust CLI](docs/amplefile-agent-and-cli.md#rust-preview) reads the local registry and uses the Engine's local socket for acts. Adding it to Terminal creates a per-user link when needed. Settings recognizes an existing system entry for this copy without changing it.

### Harness configuration

AmpleFile installs no Skills, Extensions, or packages. A harness's own configuration, and what it loads from a folder it works in (such as `.claude` or `.pi`), can run scripts, make their own network requests, or open external sites. Their data handling is determined by their code and the services they contact, not by this document.

## Local CLI and development harness

Settings → Command Line writes only on this computer, and only on a click: one line naming the app's command folder in `/etc/paths.d`, and a skill file in Claude Code's or Codex's skills folder. Nothing is sent anywhere. What another agent then does with the command, and what it sends to its own model provider, is up to that agent and its settings.

The packaged `amplefile` command writes an atomic request beneath the owning app's production or isolated development profile containing its arguments, the terminal's current working directory, a random request id (an act command's own `--request-id`, when it gives one, is among its arguments), protocol version, and timestamp. The desktop host returns stdout, stderr, exit status, and a structured result. For read commands that result stays compact: local Connected Folder names and paths, each Connected Folder's Role purpose (a line a person or Worker wrote), and the resolved Connected Folder id and its running task metadata — never file contents, conversation text, or credentials. A CLI-only environment value routes requests to that exact broker root but is not accepted as desktop-state authorization.

Act commands carry more. A `chat send` or `agent send` request includes the message text (a `--message-file` is embedded into the bounded request payload by the shim), `agent send --attach` places the typed path or link strings in argv, `search` places its query in argv, and `connected-folders worker instructions` places the bounded instruction text in argv. Content-bearing act responses — chat results, search matches, Connected Folder instructions, overview, and History listings — travel through the same bounded, short-lived request/response files and are deleted after the command. A command stopped before it reads its answer leaves that answer behind until it is five minutes old: AmpleFile removes it then if it is running, whether or not it has restarted in between, or else when it next starts. Until then, the answer stays on this computer, under the app profile, and can hold whatever that command returned, such as Chat text, matching names, symbolic link target paths, or matching lines from files. Those files do not contain referenced local file contents beyond what the command itself returns. `chat`/`agent` status, result, wait, and list responses include Chat titles, states, and message content. Sending a message routes that prompt and its turn through the configured model provider exactly like an interactive desktop Chat, so treat CLI prompts, attachments, and Connected Folder instructions with the same privacy care. The AmpleFile Agent's transcript is machine-local application state under the app profile (`management/.amplefile/conversations/`), not portable Connected Folder data; it never moves with any folder. Act commands work only while the AmpleFile app is running: the app mints a per-launch token into `cli/act-token.json` (removed on quit), and every act command appends receipt records to the local `cli/receipts/act.jsonl` journal (status, list, show, and overview reads to `cli/receipts/act-reads.jsonl`) — timestamps, command names, connected-folder/Chat/task ids (including an explicit AmpleFile Agent parent task id when present), outcomes, error codes, restore-point ids, the initiating surface, and receipt, Recently deleted item, and typed undo references. A Role change stores the previous Role text in its undo reference. The journal excludes Worker instructions, Chat messages, indexed file content, search queries, and credentials. Both journals are size-rotated and stay on this computer; `receipts show --id` returns one request id's records through the same short-lived response files.

The shim removes its request and response after completion; for a command stopped before then, see the answer rule above. The broker also cleans stale bounded files during initialization. All of these files remain local and are not sent to an AmpleFile service, but another process running as the same operating-system user may be able to read or submit them. See [AmpleFile Agent and CLI](docs/amplefile-agent-and-cli.md) and [Security](SECURITY.md).

`npm run amplefile:drive` is a developer test harness, not the installed management CLI. It sends the supplied prompt and any explicitly selected context through the chosen AI agent app by the same engine and local-API path as a desktop Chat. In-process runs use temporary AmpleFile application state unless `AMPLEFILE_STATE_DIR` is set. The image-provider key file belongs to that state directory. Treat its prompts, reports, and provider traffic with the same privacy care as an interactive Chat.

## Connected Folder authorization and agent context

Creating or registering a Connected Folder lets Chats run in that folder. The harness that runs a Chat may load project instructions, Skills, settings, and scripts from the folder by its own rules. This does not upload the whole folder and does not certify its code as safe. After a Connected Folder is removed, no Chat runs there; the folder and its portable `.amplefile/` data remain according to the linked-versus-managed removal rules above.

The folder's executable configuration can later change through local edits, source control, or a desktop synchronization tool without a prompt. Review such changes with the same care as other current-user code.

When the app is launched from the Dock, Finder, Spotlight, or `open` rather than a terminal, it runs the current user's login shell once at startup (`$SHELL -ilc`, so the same profile files a new terminal tab reads) to learn the environment those profiles define, and adopts it for the agent's shell tools: `PATH` entries for tools such as Homebrew or nvm, plus ordinary exported variables. The probe runs only on this computer, nothing it reads is sent anywhere by AmpleFile itself, and it is skipped entirely when `AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1` is set or the app was launched from a terminal. Pi's `httpProxy` setting and the `HTTP_PROXY`, `HTTPS_PROXY`, and `NO_PROXY` variables are honored for provider requests, exactly as in the Pi CLI; a proxy configured that way sees the provider traffic it relays.

A Connected Folder image attached to a Chat turn (PNG, JPEG, GIF, or WebP) is handed to the engine and sent to the chosen harness's model provider as image content with that message. A pasted screenshot is first written into the Connected Folder's dated `Dropped/` folder, like a dropped file, and stays there as ordinary user content. A message sent while a turn is running is delivered to the model after its current step and recorded in the Chat transcript with the turn ID and steering request ID. AmpleFile uses that record to recognize a retry.

## Google Drive and other synchronized folders

AmpleFile does not currently connect to the Google Drive API or run its own cloud mirror. It can register an ordinary local folder managed by Google Drive for desktop or another sync application. That separate application may upload and synchronize the folder—including `.amplefile/connected-folder.json`, `.amplefile/role.json`, `.amplefile/conversations/`, and any `.pi/` project configuration—under its own settings and privacy terms. Do not place a Connected Folder in a synchronized folder unless synchronizing its Chat history and hidden metadata is acceptable.

## User choices

Users choose which folders become Connected Folders, which files are attached to Chats, and which model provider receives Worker and AmpleFile Agent requests. Everything the AmpleFile Agent, a Worker, or the command line does runs at once and leaves a receipt; nothing waits for a further click. Deletions stay recoverable from Recently Deleted for the retention window. Enabling each automation and turning it off remain separately recorded effects. Revoking one authority does not imply revoking the others or invalidating a credential at its remote provider.

Because this project is early stage, not every data-management action has a dedicated UI yet. Application and engine data remain ordinary local files, but manual changes should be made only while AmpleFile is closed and after creating a backup.

## Automations, results, and saved evidence

### Folder-change Automations

An explicitly enabled folder-change automation scans metadata only for its named folder and file types. It does not read file contents or attach files to Chat. Observer baselines, and the device and inode of each file an automation run places, moves away, or removes while it works (through the harness's file edits, generated images, a files step, or an AmpleFile verb acting as the run's work), are kept in memory; run receipts retain the source Connected Folder, snapshot digest, change count, and, for a follow-up run, how many of the files arrived during a run. It pauses while automation work runs and afterward starts one follow-up run for new files that arrived meanwhile and that no run placed; it restarts from a fresh baseline after wake or launch, without replaying missed edits. An automation that opts into catching up (`"ifMissed": "run"`) also saves that metadata — relative paths with size, times, device, and inode, never contents — plus the relative paths of new files still waiting for a follow-up run, in machine-local app state under `automations/folder-snapshots/`, never in the Connected Folder, so that after AmpleFile was closed or asleep it can start one run for the files added or changed meanwhile; deleting the automation, removing its watched Connected Folder, or turning catch-up off removes the snapshot. Each Chat step still sends only its declared message with the host-resolved placeholders it names; a separate files step is the explicit cross–Connected Folder transfer.

### Result file links

Recent machine-local turn records may retain up to 64 changed/new relative file
paths, hashes and sizes with pre/post History checkpoint ids. This is metadata
about observed changes during a turn, not additional file content or a model
request.

### Requests and drafts

The [collaboration contract](docs/collaboration-contract.md#completion-delivery-and-recovery)
covers live harness questions within their owning Chat. Only the running turn can take their answers. The turn journal keeps a wait marker for interruption recovery. The contract also tracks work across model turns: durable collaboration questions and answer delivery, bounded
continuations for each owner, and selected request results. The request graph
and original assignments remain machine-local. Only deliberately released
child reports enter a Connected Folder Chat. See the contract for stop, expiry and restart behavior.

The native app saves unsent text and attachment references on this computer. The private tab sessions in `native-window` hold drafts from the folder message box, including while the last window is closed. Each draft belongs to one tab, Connected Folder identity and folder path. The app drops these drafts when the message is sent, the composition is cleared or the tab or window is discarded. Worker and AmpleFile Agent Chats keep separate files in `native-window/chat-drafts`. Restoring a draft never contacts an AI provider to send the message.

The Electron reference popover keeps per-Chat drafts in renderer memory while switching saved conversations.

### Saved-file comparisons and edit excerpts

History read/diff results may contain bounded complete UTF-8 text from the selected
saved/current file, explicit verified ranges of a large saved file, and a bounded difference. Search pages may contain matching snippets from ordinary files larger than 1 MiB; ignore rules and internal/nested-connected-folder exclusions still apply. Continuation cursors are transient, scope-bound positions (including bounded scan context), expire on host restart, and are not receipt content. They travel through authenticated local
API or act-lane responses; CLI receipt records never include those bytes. The
read lane, which carries no file contents, gains no file-reading operation.
Comparison itself contacts no model provider; a Worker that requests it can use the
returned text in its ordinary provider conversation.

Portable Connected Folder Chat logs may retain a successful native edit's selected diff,
relative path and first changed line, up to 16 KiB per edit and 64 KiB per turn.
These excerpts travel with the Connected Folder just like its existing Chat content. Excerpts
outside the Connected Folder, within nested Connected Folder identities or reserved metadata, and through
symlinks are excluded. Raw tool results are not copied. Optional assistant segment
metadata stores offsets/classifications, not a second copy of message text. Management
transcripts remain machine-local.

### Document and attachment artifacts

Document runs can retain selected render artifacts, complete overflow returns, logs,
and observation metadata in machine-local `document-artifacts/` (or the ordinary
artifact directory explicitly selected for the run). They remain until deliberately
removed so the Worker can retrieve evidence after a bounded response or failure.
Installed-engine conversions remove their private input copy and temporary Office
profile; the selected output and diagnostic log remain. These files are not uploaded
merely by creation. Only deliberately selected tool observations enter model context.

When a large attachment selection's path metadata cannot fit in model context,
the complete selection is retained as a private JSON manifest under machine-local
`attachment-artifacts/`. It contains names, paths, sizes and turn ownership, not
file contents. The model receives its path and can inspect selected files with
ordinary tools. These manifests remain until deliberately removed; standalone
runtimes without application/session storage use explicitly identified system
temporary storage instead. Creating a manifest does not upload the selected files.

## Changes and questions

Material privacy behavior changes should update this file in the same release. General questions can use [GitHub Issues](https://github.com/Mat-Tom-Son/amplefile/issues), but do not include private data or credentials. Report security concerns privately through [SECURITY.md](SECURITY.md).
