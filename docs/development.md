# Development

Start with [Contributing](../CONTRIBUTING.md). [AGENTS.md](../AGENTS.md) owns the
contributor rules; this guide explains how to run and navigate the checkout.

## Choose a development surface

Run commands from the repository root with Node 24 (`.nvmrc`) and npm 11.16.0
or newer. The install requirement and dependency-script policy are explained
in [Contributing](../CONTRIBUTING.md#prerequisites). `npm ci` uses the
committed lockfile. Git, Node, and npm are enough to run the repository checks;
AI agent apps and Apple signing credentials are separate.

| Surface | Command | What to expect |
|---|---|---|
| Browser UI + local API | `npm run engine:build` once, then `npm run local:dev` | The [AmpleFile Engine](#amplefile-engine), Vite at `http://localhost:5173`, local API at `http://127.0.0.1:4327`; live renderer updates. The local API accepts the UI only from port 5173, so free that port if Vite reports another one |
| Inert UI preview | `npx vite --config vite.local.config.ts`, then open `http://localhost:5173/?fixture=connected-folder` | Sample Connected Folders drawn as the Mac app shows them; no API or model needed, any port works |
| Native, unpackaged Electron | `npm run desktop:smoke` | Builds and verifies the desktop, then opens Electron; restart after native changes |
| Packaged Mac candidate | See [Mac build lanes](macos-build.md) | Packaging, signing, and publication are separate from everyday development |
| Packaged Linux candidate | `npm run desktop:make:linux` | Local x64 DEB/RPM/AppImage; see [Linux builds](linux-build.md) for dependencies and desktop qualification |

The inert UI preview is the fastest loop for layout and styling. It reads
sample data from `web-local/src/fixtures/` and never calls the local API, so
Vite alone (`npx vite --config vite.local.config.ts`) is enough. It imitates
the Mac app—Mac words and key glyphs, the traffic-light inset, and a stand-in
for the window material—unless `&platform=browser` asks for the plain browser
rendering. `&platform=linux` shows the Linux app's words and key names (Ctrl
instead of ⌘, "this computer", "your file manager", no Quick Look) in the
same preview, with the Linux title bar and its window buttons (the menus open
only in the desktop app). `&buttonLayout=` takes a GNOME button layout such as
`close,minimize:appmenu`, `&maximized=1` shows Restore, and `&windowFocused=0`
the background window. `/popover.html?fixture=agent` previews the menu-bar popover.
`&agentState=running` and `&agentEvents=1` show a running Chat and its live
steps; in development, `&script=fixture-chat-1` replays a Chat
(`&scriptDelay=` sets the pause in milliseconds). `&update=` shows an update
phase—`available`, `downloading`, `ready`, `installing`, `error`, or
`not_available`—in the sidebar's update indicator and Settings → About,
from the sample statuses in `web-local/src/fixtures/settings-fixture.ts`.
`&setUp=offer` shows the Set Up for Me card on the Connected Folder shown
first. The toolbar's Browser button opens the Browser pane over the sample pages in
`web-local/src/fixtures/browser-fixture.ts`; no page is drawn, and two of the
recent pages show a Worker's marker and a site's question.
Clicking an update asks the same restart question as the app (add
`&agentState=running` to have it name a working Chat) and then says
updating is disabled. The live transitions between phases need the desktop
updater. Actions that would change
files, settings, or History explain that they are disabled in the preview.

The browser preview cannot prove native dialogs, secure storage, preloads, or
built-in browser behavior, including where a page is drawn in the Browser
pane. Use the native lane for those changes.
`desktop:prepare` alone builds and runs automated probes; it does not launch the
normal interactive app or create an installer.

## Development state and model access

The browser/local API and unpackaged Electron default to **AmpleFile
Development** application data, separate from the installed app. They can
share that development profile. Run one development host at a time against a
given profile, and use disposable folders for tests that change files. The API, Engine
and Computer Control use the same development state root, including when set in `.env`.
The browser development host refuses a profile or service directory that points into installed app data.
An existing folder remains a real folder, even in a development build.

Each AI agent app keeps its own sign-in and configuration wherever it
normally does. Image-provider API keys live in AmpleFile's own store: the
desktop app's encrypted credential file, or for the browser development host
an owner-only `image-provider-keys.json` in its state folder. To use separate
app data, choose an explicit temporary profile in your shell before launching
either development surface:

```sh
amplefile_dev_root=$(mktemp -d "${TMPDIR:-/tmp}/amplefile-dev.XXXXXX")
export AMPLEFILE_STATE_DIR="$amplefile_dev_root/state"
export AMPLEFILE_DESKTOP_STATE_DIR="$amplefile_dev_root/state"
npm run local:dev
```

Use `npm run desktop:smoke` in place of the last command for Electron. The
variables apply to this shell and its children. Stop the host before removing
its temporary profile and keep test folders you want to retain. A data-directory
override shares the same macOS Keychain. The desktop lists configured Image Providers
from file names. Reading or saving a key uses asynchronous secure storage, and
the built-in browser creates its persistent partition when its first page opens.
The file manager loads its assets and calls the local API without cookies.
The first file manager window can paint while its renderer waits for the local
API address and session header over IPC. Once the window is visible, the host
loads the login-shell environment, starts the Engine and local API, and starts
the updater on supported builds. A signed Mac candidate uses the production
identity by default. Follow the [candidate guidance](macos-build.md#interactive-packaged-smoke)
before launching one.

Real Worker and AmpleFile Agent turns run on an AI agent app installed and
signed in on this Mac (Claude Code, Codex, Antigravity, GitHub Copilot, or Pi) and may incur
charges. Exported in the shell, `AMPLEFILE_ENGINE_HARNESS` and `AMPLEFILE_ENGINE_MODEL` name the
harness and model a development run uses; otherwise it uses the one chosen in
Settings, or the first that is ready. The browser development host and unpackaged desktop load the root
`.env` when present; already-exported variables win. Copy [the optional template](../.env.example)
only if you need it, and uncomment only the settings you intend to use.
`PI_CODING_AGENT_DIR` names the Pi profile folder whose Everywhere Skills
Recently Deleted restores into; otherwise it is `~/.pi/agent`.

The installed `amplefile ... --json` CLI addresses the running app.
`npm run amplefile:drive` is a separate real-turn test driver: it starts the
engine `npm run engine:build` built and runs one turn on the harness chosen
for the Chat; it is not an offline unit test. `--follow-ups <n>` keeps
its local API running for n more turns AmpleFile starts in the same Chat, such as
a [background job](background-jobs.md)'s wake-up, and reports each with the
message that started it. See
[the AmpleFile Agent and CLI](amplefile-agent-and-cli.md) before driving real work.

## Source map

| Path | Responsibility |
|---|---|
| `web-local/src/` | React UI, client state, styles, and inert UI fixtures |
| `src/local/server.ts`, `src/local/api/` | The local API: its entry and the [route modules](#local-api-modules) it serves requests through |
| `src/local/server-dev.ts` | The browser development host's entry (`npm run local:api`, started by `local:dev`) |
| `src/local/agent/` | Chat turns, AmpleFile's own tools, image-provider storage, and agent services |
| `src/local/engine/` | The [AmpleFile Engine](#amplefile-engine): its supervisor, a Chat on it, the host tool server, and harness choices |
| `src/local/connected-folder*.ts` | Connected Folder registration, path policy, ignore rules, watching, and appearance |
| `src/local/index/` | Each Connected Folder's index and ranked search: content policy, store, extraction and its PDF reader process, the embedder and its index worker process, indexer, and query ([index and ranked search](index-and-recall.md)) |
| `src/local/automations/`, `src/local/requests/`, `src/local/jobs/` | Automations (including their folder target resolver), durable request records, and background jobs |
| `src/local/history*.ts`, `src/local/recently-deleted-store.ts`, `src/local/prepared-acts.ts` | History capture and review, Recently Deleted, and prepared acts ([act ledger](act-ledger.md)) |
| `src/local/overview.ts`, `src/local/amplefile-agent-*.ts` | The AmpleFile Agent's overview, attachments, and instructions |
| [Kernel](../src/local/amplefile-kernel.ts), [CLI](../src/local/cli/), [adapter](../src/local/amplefile-cli-adapter.ts) | Shared context, tasks, and control-plane contracts |
| `src/shared/` | Shared types and the product identity contract |
| `src/shared/desktop-ipc.ts`, `desktop/src/desktop-ipc-main.ts` | The [desktop IPC contract](#desktop-ipc): every channel between the main process, the preloads, and `window.ampleFileDesktop` |
| `desktop/src/command-line-host.ts`, `desktop/src/linux-file-manager-host.ts` | IPC handler groups that register themselves with their dependencies passed in ([Desktop IPC](#desktop-ipc)) |
| `desktop/src/bootstrap.ts`, `desktop/src/early-launch.ts` | The desktop entry: the work every launch does before `ready` and the single-instance lock; only the process that holds it loads `desktop/src/main.ts` |
| `desktop/src/` | Electron windows, lifecycle, preloads, the built-in browser, and updater |
| `desktop/cli/`, `desktop/assets/` | The installed `amplefile` command's shims; icons and brand artwork |
| `src/local/computer-control/`, `native/computer-control/` | Computer Control: the host service and its tools, and the Swift source of the AmpleFile Computer helper ([Extensions and computer work](extension-foundation.md#computer-control)) |
| `resources/guides/`, `src/local/agent/worker-guides.ts` | The guides AmpleFile writes for its Workers, and the code that installs them and names them in a Worker's instructions |
| `patches/included-tools/` | The reviewed patches to dependencies, with their manifest and notes |
| `tests/` | Application regression tests (`*.test.ts`; see [Verification](#verification)) |
| `scripts/` | Shared development, validation, and release commands |
| `site/` | The amplefile.com page and its build ([Website](website.md)) |
| `docs/`, `.agents/skills/` | Product contracts and task-specific contributor workflows |

### Local API modules

`src/local/server.ts` is the entry. `startLocalApi` builds one
`LocalApiState`, constructs the services that close over it, and listens;
`handleRequest` authorizes each request and tries the route groups in a fixed
order. A route group takes a `LocalApiRequest` (the state and the request),
answers and returns `true`, or returns `false` when the request is not one of
its routes. Every module under `src/local/api/` receives the state as an
argument; none imports from `server.ts`.

| Path under `src/local/api/` | Holds |
|---|---|
| `state.ts`, `http.ts` | `LocalApiState`, `LocalApiOptions`, and `LocalApiRequest`; request authorization, body reading, and JSON and error responses |
| `event-streams.ts` | The event connection, control hints, Chat snapshots and live events, and file-change streams |
| `reservations.ts` | The active-work and Connected Folder mutation reservations, the settled-deletion check, and the History restore and safety wrappers |
| `conversation-clients.ts`, `turn-acceptance.ts`, `turn-run.ts`, `chat-routes.ts` | A Chat's client on the engine, turn acceptance with steering and the queued message, running a turn to its settled record, and a Connected Folder's Chat routes |
| `request-routes.ts`, `request-records.ts`, `background-jobs.ts` | Request routes, the request-level stop, and settle evaluation; the collaboration verbs' ownership rules, views, and results; the host side of background jobs |
| `file-routes.ts`, `file-changes.ts`, `place-routes.ts` | A Connected Folder's file routes; renames, moves, New Folder, New File, deletes, and added files with their recovery, one function per verb that the routes and the CLI's act lane share; Standard Folders, transfers, Compress, Extract, their progress events and cancel, Recents, and Go to Folder (the file engine is `src/local/file-transfer.ts`, `file-conflicts.ts`, `archive-extract.ts`, `zip-writer.ts`, `disk-space.ts`, `move-to-system-trash.ts`, and `file-operations.ts`) |
| `thumbnail-routes.ts` | Picture and PDF thumbnails and folder sizes in every kind of place (`src/local/thumbnails.ts` with its PDF worker, `image-header.ts`, and `folder-size.ts`) |
| `history-routes.ts`, `recently-deleted-routes.ts` | History routes; Settings → Recently Deleted and its restores |
| `connected-folder-routes.ts` | Health, the bootstrap read, and creating, connecting, renaming, removing, and customizing Connected Folders |
| `ai-model-routes.ts`, `model-defaults-routes.ts`, `computer-control-routes.ts` | Settings → AI Providers, the model pickers, and Worker instructions; Settings → AI Models' table (`GET` and `PUT /api/agent/model-defaults`); Settings → Computer Control's status and setup |
| `amplefile-agent-routes.ts`, `overview-routes.ts` | The AmpleFile Agent's conversations and request view; the overview and its source readers |
| `automation-settings.ts`, `automation-receipts.ts`, `automation-hops.ts` | The Automations settings facade and Connected Folder routes; run-receipt projection; the hop ports |
| `act-lane.ts`, `act-support.ts`, `prepared-act-adapters.ts` | The act facade; what it shares with the routes; the prepared-act fence and adapters |

Add a route to the group that owns its area. Groups are tried in the order
`handleRequest` lists them, so a new group's routes must not match a request
an earlier group answers.

### Desktop IPC

`src/shared/desktop-ipc.ts` declares every channel between the Electron main
process, the sandboxed preloads, and the renderer once: renderer requests with
their arguments and answers (`DesktopInvokeChannels`), renderer messages with
no answer (`DesktopSendChannels`), and the main process's notifications
(`DesktopEventChannels`). It also declares what each preload exposes:
`AmpleFileDesktopBridge` for the file manager window, which
`web-local/src/desktop.d.ts` gives the renderer as `window.ampleFileDesktop`,
and the narrower `AmpleFileAgentPopoverBridge` for the AmpleFile Agent popover.

The main process registers handlers on `ipcMain` typed as `DesktopIpcMain`
and sends events with `sendToRenderer` (`desktop/src/desktop-ipc-main.ts`).
Each preload views Electron's `ipcRenderer` as `DesktopIpcRenderer` and checks
its exposed object with `satisfies`. A channel renamed, added, or retyped on one
side and not the others therefore fails `npm run check`. The contract is types
only: the preloads run sandboxed, can require nothing but Electron, and import
it with `import type`. Handlers still receive their arguments as `unknown` and
check them, and still begin with the sender check their channel needs.

To add a channel, declare it in the contract, register its handler with the
sender check, and expose it from the preload that needs it. A popover channel
also needs `assertMainOrAgentPopoverRenderer` and a place in
`AmpleFileAgentPopoverBridge`.

A group of related handlers lives in a module of its own rather than in
`main.ts`'s `registerIpc`. `desktop/src/command-line-host.ts` is the model:
`registerCommandLineIpc(options)` takes `ipcMain` (as `DesktopIpcMain`), the
sender check as `assertTrusted`, and every other dependency as an option, so it
imports nothing from `main.ts`. `registerIpc` calls it with
`assertTrustedMainRenderer`; `tests/command-line-host.test.ts` registers it on a
stand-in `ipcMain` and checks what each channel answers and that a refused
sender gets nothing. To move or add a group, write such a module, call it from
`registerIpc`, test it the same way, and add it to the handler-group row of the
[source map](#source-map).

Use the [docs map](README.md) to find the document that owns an area. Files
in `docs/reference-skills/` are examples; app-generated AmpleFile Agent instructions are runtime resources. Neither is an
extra repository instruction source.

## Verification

- `npm run repo:check` runs without installed dependencies or network access.
  It includes new, non-ignored files, so it is useful before staging a change.
  It verifies shared files, paths, and heading anchors, not model obedience or
  personal settings.
- `npm run check` runs repository hygiene plus all three TypeScript checks:
  `local:check` (renderer), `desktop:check` (local API and Electron), and
  `harness:check` (the development driver scripts). Test files are
  not type-checked; `tsx` strips their types when they run.
- `npm test` runs the application suite. While editing, run a focused file with
  `npm test -- tests/server-dev-state.test.ts`, substituting the relevant
  test files. Use the full suite before handing off behavior changes.
  The runner can divide the discovered test files into four disjoint shards;
  run one with `npm test -- --shard=1/4` (through `4/4`). Every file belongs to exactly
  one shard; an unsharded `npm test` still runs everything. Test files run in
  parallel, one per core but one; the window suites hold about half a gigabyte
  each, so on a machine with less memory than that calls for, set
  `AMPLEFILE_TEST_CONCURRENCY` (for example `AMPLEFILE_TEST_CONCURRENCY=4 npm test`)
  to run fewer at once.
- A test that hangs or grows without end fails by name. Each test has three
  minutes (`AMPLEFILE_TEST_TIMEOUT_MS`), and each test process has a 2 GB heap
  ceiling (`AMPLEFILE_TEST_HEAP_MB`), past which it ends with Node's "heap out
  of memory" and its file fails; `0` turns either limit off. In a window test,
  compare plain values, not live elements: a failed `assert.equal` on an
  element makes Node describe the whole mounted window.
- Tests never use your real Pi folder. The runner points `PI_CODING_AGENT_DIR`
  at a temporary folder for every test process, so no test reads your
  provider credentials or writes sessions, settings, or locks into `~/.pi`, and
  it fails the run and names the test file if anything still changes the real
  folder. Running a test file directly with `node --import tsx --test` skips
  that isolation; use `npm test -- <file>` instead.
- Tests leave nothing in the system's temporary folder. A test removes the
  folders it makes, and when each test file's process ends the runner removes
  any folder that file made with `mkdtemp` and left there. Cleanup hooks run
  in the order they were added, so add the hook that removes a folder after
  the hook that closes whatever writes into it.
- Two index tests use the real search model and run only when it is in the
  build cache (`out/index-model/`, made by `npm run desktop:index-model` or
  `desktop:prepare`); their names say so, and in a fresh checkout they are
  skipped. So `npm test` checks a little more after a desktop build than
  before one. The release check runs `npm test` before `desktop:prepare` on a
  fresh install that keeps `out/`, so it runs them only when an earlier build
  in that checkout left the model there.
- `npm run desktop:prepare` verifies desktop resources, compiled code, native
  preloads, and the built-in browser. After a compiled native change,
  `npm run desktop:browser:smoke` drives real browser pages served from a
  loopback server.

GitHub Actions is off in the source repository, so pushes, PRs, and release
tags run no remote checks. The checked-in CI and source-tag workflows are
dormant diagnostics. Use local verification, and do not turn Actions on unless
asked.

Public Mac releases use `npm run desktop:release:mac:check` on the final clean,
committed release SHA with Node 24, supported npm, and Google Chrome on an
Apple-silicon Mac. Chrome runs the real CSS tests. This performs a fresh
install, `check`, the complete unsharded `npm test`, and `desktop:prepare`,
then saves an ignored receipt at `out/release-checks/local-verification.json`.
It records the exact source SHA, tree, build-input fingerprint, runtime, and successful stages; starting or
failing a run invalidates the old receipt, and source changes during the run
fail verification. `npm run desktop:release:mac:check -- --status` checks that
receipt without running the stages. A receipt cannot carry across a merge or
other commit change, even when the tree matches. The full signed build must
start after that check succeeds; a fresh check reinstalls dependencies and
requires a subsequent fresh build. Publication verifies matching Node/npm and
dependency state, including hidden lockfile hashes. A shared per-worktree lock
serializes local checks, all macOS builds, and publication so installation or
preparation cannot race packaging. Test-filter environment flags cannot narrow
the release check. GitHub Actions status is not a publication dependency. See
the [release runbook](macos-release.md).

Async tests should wait on the owned completion signal and verify persistence
separately. Avoid arbitrary sleeps or assuming a journal write appears within
one event-loop turn. When using a fake clock, advance it as async continuations
settle so newly armed timers can run.

## AmpleFile Engine

The **AmpleFile Engine** is a separate server process that runs agent harnesses
(Claude Code, Codex, Antigravity, GitHub Copilot, Pi) as outside processes behind one protocol.
Every Chat runs on it. The packaged Mac app ships it; an unpackaged app, the
browser development lane, and `amplefile:drive` run the one
`npm run engine:build` left under `out/engine/` and stop with that instruction
when it is missing.

The engine is [T3 Code](https://github.com/pingdotgg/t3code)'s server (MIT,
T3 Tools Inc.) at one pinned commit. `scripts/build-engine.mjs` is the whole
fork: it fetches that commit into the ignored `out/engine/upstream` and applies,
in order,

- the names in `scripts/engine-rename.mjs`, so no upstream product name reaches
  a model, a harness's environment, a git ref, commit message or config key the
  engine writes in a folder, or a file path it reads; upstream's own server
  names become `amplefile-engine.invalid`, which never resolves. The build fails
  if a built file still carries one of the names `forbiddenEngineNames` lists.
  Upstream stays named where it is credited or a package is published under its
  name: `pingdotgg/t3code`, `@t3tools/…`, "T3 Tools Inc.";
- the host-tool and request-record adapters under `scripts/engine-overrides/`;
- the few behaviour edits in `scripts/engine-edits.mjs`, each with its reason.
  A Chat sees the engine’s local delegation toolkit alongside AmpleFile’s host tools. The engine takes the app's
  tool-server address and token out of its environment before it starts
  anything, so no harness process inherits them. It never fetches a model list
  from upstream's repository and never reports usage. It stops itself when the
  app that started it is gone.

The script builds the server with upstream's package manager, using the pinned
server manifest version and fixed public configuration. To move to a
newer upstream, change `UPSTREAM_COMMIT`; an edit whose text has moved fails the
build instead of quietly leaving the old behaviour in.

The build leaves the engine as it runs and ships in `out/engine/package/`: the
built server without its source maps, its runtime dependencies under `node_modules/`,
its Node, npm under `lib/node_modules/npm/`, their licenses, and
`THIRD_PARTY_LICENSES.md`, the license of every package the server is built
from as the package manager reads them. The folder is put together beside its
place and moved in whole.
The Node is the official build of the version upstream pins (`NODE` in the
script), fetched from nodejs.org once, kept under `out/engine/`, and checked
against its pinned SHA-256 on every build. The engine never runs on the app's
own program: a packaged app's `runAsNode` fuse is off, and the engine starts
Node for its own helpers. The build uses upstream's bundler external list and the
emitted chunks to stage a hoisted production install from upstream's frozen
lockfile, including native packages for the build target. Before recording a build,
it copies the payload outside the checkout and verifies desktop readiness with
its own Node. To repeat that proof, run `node --import tsx scripts/check-engine-start.ts`.
`out/engine/build.json` records the upstream commit, the Node version and checksum,
a digest of the build's inputs, and a digest of the folder's files
(`scripts/engine-package.mjs`). A build whose inputs have not changed and whose
folder still matches is kept; `desktop:preflight` and the packaged-app check
compare the folder they are about to ship, and the one inside the app, against
that record. Build on Apple-silicon macOS or x64 glibc Linux. Each target packages the corresponding official Node archive from the same version pin.

A Chat's turns run on the engine:

- `src/local/engine/engine-supervisor.ts` owns the engine's life: it listens on
  loopback only, keeps its state in an `engine` folder under the app state root,
  starts with automatic continuation disabled globally and for every project.
  Provider update checks are on. Usage reporting is off. The app passes per-launch secrets
  through a private bootstrap pipe. It verifies the Engine's readiness challenge
  on loopback and exchanges a desktop bootstrap token for an expiring access token
  held in memory. The Engine watches its parent and stops when the app exits. `engine-rpc.ts` is one connection to it. `engine-chats.ts`
  sets it up to run Chats and holds the app's standing line to it (`EngineLink`):
  a closed connection is opened again, an engine that ended is started again
  for the next request, and an engine that would not start at launch is tried
  again when a Chat or Settings next needs it. An accepted turn follows its
  original process across a socket loss. The client checks socket liveness
  with a ping. It resends a lost dispatch at most twice with its original
  command ID. After that, on a deadline, or after Stop, the Engine checks the
  admission receipt and fences a command it never received. An admitted turn
  keeps its reservation and tools through the provider's foreground run,
  subagents and awaited background work, or until that process exits.
  The host finishes outstanding tool calls and file attribution before releasing the Chat.
- `engine-conversation-client.ts` is a Chat on the engine, behind the
  `ConversationClient` interface
  (`src/local/agent/conversation-client.ts`). A Chat is one engine thread whose
  id is worked out from the Chat's folder and id. The Chat's instructions (who
  the Worker is, the person's Worker instructions, the folder's Role, how
  AmpleFile works) travel with the turn text on the first turn a client sends
  and again after the harness compacts. Make a Copy forks at the Engine run
  for the last reply in the copied transcript. When the app cannot identify
  that run, it seeds the new session from the copied messages.
- `engine-turn.ts` turns what the engine reports into the Chat's stream events,
  saved work trail and reply segments, the same for every harness. At a bounded
  snapshot the client pages back to the turn's starting message and applies
  local rows in order. It verifies the ending at the Engine's synchronization
  marker. An incomplete history leaves a partial reply and a recorded failure.
  The root node's latest failed error item or the provider session's last error
  supplies the failure reason. In the root Chat, native approval requests are declined and native
  questions are cancelled. A delegated child can ask a runtime question in its child view. A harness that cannot resume the request is stopped,
  and the Chat directs the Worker to ask through `chat ask`.
- `host-tools.ts` is the Chat's tool server. Every harness gets the same
  AmpleFile tools from it, run as the Chat's running turn: the collaboration
  tools (`chat_handoff`, `chat_report`, `chat_ask`, `chat_wait`, …), `recall`,
  `checklist`, `generate_image`, background jobs, managed worktrees, and in the
  desktop app the built-in browser. The engine runs same-folder delegation and the host records each
  delegated task under its parent’s durable request. `generate_image` uses the image models
  connected in Settings → AI Providers, or without a key asks Codex for the picture
  through a delegated child of the running turn (`codex-pictures.ts`), whichever
  harness runs the Chat, and the picture it makes shows on the Chat's step.
- `harness-choices.ts` keeps which harness and model run Chats. AmpleFile
  bundles no harness: it uses the ones already installed, and the engine
  reports which are installed and signed in. It offers them in the order
  Claude Code, Codex, Antigravity, GitHub Copilot, Pi, and with no choice made a Chat runs on
  the first that is ready. A working local Codex or Antigravity installation
  keeps its driver and sign-in. Choosing setup switches Codex to its managed
  provider or Antigravity to its dedicated ACP driver. Both resolve local
  executables and support verified downloads. Antigravity uses native prompt
  steering when its version supports it. A steer that would interrupt and restart a run is refused. There is a default, which
  Settings calls the Worker Model (the API and storage say `default`), and a
  Connected Folder or the AmpleFile Agent may have its own choice. Giving one
  of them its own model leaves the others where they were: with no default
  saved yet, what they were running on (the first ready harness's first
  model) is saved as the default. The default changes only through Settings →
  AI Models, the tour's Worker Model choice, or Connect Your AI.
  The choices live in the engine's folder. An Automation can pin a model to
  its Chat there, including for answers and continuations after restart.
  A Chat reads its choice before every message, so a change reaches the Chat's
  next message, and the engine hands the session to the new harness.

A Chat also has:

- **Reasoning levels.** The levels are the ones the chosen model offers. A level
  set before a Chat starts belongs to that Connected Folder or the AmpleFile
  Agent and applies while its model matches. A level set in an existing Chat
  holds for that Chat until the app restarts.
- **The context meter** uses provider turn usage and completed compactions.
  The provider thread supplies cumulative processed tokens when available.
  A turn receipt counts complete usage ledgers for the root node once per
  provider turn. Missing or incomplete usage stays unknown.
- **Compaction by hand** is available when the Engine advertises the harness's
  `compact` command and succeeds when the harness confirms compaction. Pi
  accepts optional instructions when its command advertises input. Pi
  declines to compact a short session and says so. A Chat is told when its
  session was compacted, by hand or by the harness, and the next turn carries
  the Chat's instructions again.
- **Generated titles.** The engine titles a new Chat from the person's first
  message with the Chat's own harness and model. The client reads the title
  from thread metadata while the next turn can run.
- **Attachments.** Files are admitted against the room the harness reports;
  the client posts each admitted picture's bytes to its Engine upload URL
  and sends the resulting attachment ID with the message.

The app's model routes answer for the engine
(`src/local/api/engine-models.ts`): `/api/agent/models` lists every installed
harness's models under the harness's name and adds `harnesses`, the status of
each. `/api/agent/status` and `/api/agent/composer` describe the effective
model, and `/api/agent/thinking` saves reasoning preferences. The composer,
Customize Connected Folder, and AI Models all save model choices through
`PUT /api/agent/model-defaults`. **Settings → AI Providers** and the tour read
`GET /api/agent/apps` for app readiness and setup progress. Codex and Antigravity
actions and GitHub Copilot and Pi installation use `POST /api/agent/apps/setup`.
The Engine registers `copilot` with the ACP Registry driver for `github-copilot-cli`.
**Install** calls `server.prepareAcpRegistryAgent`. The registry chooses the
distribution. The Engine’s private `bin/` supplies Node, npm and npx. npm reads the person’s
`~/.npmrc`. The registry package lives in
the Engine’s versioned tools directory. The row shows **Installing…** until
the call completes. **Cancel** interrupts that request. Copilot’s **Sign In**
runs the installed CLI’s `login` command in Terminal. Claude Code setup also
opens Terminal on the Mac. Pi installs with npm’s `--ignore-scripts` in
`engine/tools/pi`. Its configured binary path lets the driver recognize its
global npm prefix. Pi sign-in opens Terminal. A JavaScript launcher for a
managed app uses the Engine’s Node by absolute path. The browser offers
**Copy** for Terminal actions. Settings, the tour and the sidebar read update
availability and progress from `GET /api/agent/apps`. For managed Codex and
Antigravity, `POST /api/agent/apps/update` starts the vendor download with
`provider.install.start`. Its subscription reports the offered and installed
versions, download progress and the operation ID for `provider.install.cancel`.
Other updates use the provider snapshot’s version advisory and
`server.updateProvider` by driver and instance. T3 waits for work using a
shared executable before replacing it. Managed downloads install beside
the versions held by open sessions. Copilot prepares the new
registry version in its own prefix while Chats can use the prepared copy.
Under it, **Image Providers** shows
the `providers` list from `GET /api/agent/auth` (Google and OpenAI, with each
key's configured status). `POST /api/agent/configure` saves a key and
`DELETE /api/agent/auth` removes one. Both return the updated provider status.
Image keys, `/api/agent/image-models`, and Worker instructions
(`GET` and `POST /api/agent/instructions`) remain available during an Engine
outage. An app readiness change, a completed setup action, or saving an image model publishes a
`models` control hint so open pickers refresh.
**Settings → AI Models** is the table `/api/agent/model-defaults` serves
(`src/local/api/model-defaults-routes.ts`): `GET` returns the providers and
their models, the default, the AmpleFile Agent's own choice, and every
Connected Folder's (`own` is null while one follows the default); `PUT` with
`{ target, choice }` sets the default (`{ kind: "default" }`), the AmpleFile
Agent's (`{ kind: "agent" }`), or one Connected Folder's (`{ kind:
"connected-folder", connectedFolderId }`), and a null `choice` follows the
default again. Model pickers report an unavailable Engine. The worker status
read can still report a saved choice. The CLI's `connected-folders worker show`
and `worker model` read and save the same choice, with the harness id as the
provider.

Preview the tour at `/?fixture=connected-folder&tour=1`. Add `&folders=none`
to make, open, and connect the sample Documents/AmpleFile folder. Add
`&documents=denied` for the Documents access error or `&ai=none` for setup without a ready app.
These switches can be combined. Folder choices use sample data in the preview.

**Connect Your AI** opens from **Set Up AI** or a Send without a ready app:
it lists the same harnesses
(`web-local/src/components/onboarding/ConnectAi.tsx`). One that is ready
is a single button, **Use Claude Code**, which saves it with its first model as
the default through `PUT /api/agent/model-defaults`. One that is not shows the
same next step Settings does; with none ready the first harness's step is
already open. The list refreshes during setup and when the window gets focus back. The bootstrap
read reports whether there is a default, and Worker actions check the target
Connected Folder's status. Without a saved model for that Worker or a default,
a Chat started from the CLI uses the first ready harness.

A harness runs a Chat without the person's own setup of it where supported.
Existing Codex uses a separate home with a link to the person's CLI sign-in.
Managed Codex uses its own home and Engine-managed ChatGPT sign-in; Claude Code reads
only the folder's own settings and uses no tool server but the Chat's; Pi is
told to load no extensions, skills or prompt templates. Each keeps its sign-in.

The desktop opens the file manager while the Engine initializes in the background.
Engine setup requests time out if the process stops answering. Desktop Quit,
stopping the development server, and closing the real-turn driver's own server
give active Chats up to one second to interrupt. They then disconnect the Engine
and wait for the API to finish file operations, close Computer Control and save turn records.
A packaged app runs
`engine/bin.mjs` on `engine/node` from its resources, and an unpackaged app
runs the built engine. With no engine to run, the app says so in a dialog and
Chats cannot start; an engine that will not start is tried again when a Chat
or Settings next needs it.
An existing Antigravity CLI uses its own setup. The dedicated driver uses an Engine profile. A harness uses its own sign-in, its own sub-agents and its own
compaction. In a folder that is a Git repository the engine keeps checkpoint
refs under `refs/amplefile-engine/`.

- `npm run engine:build` builds the engine; `desktop:prepare` runs it. The first
  build needs a network connection and Git, and downloads Node (58 MB); later
  ones with the same inputs do nothing.
- After the engine build, `node --import tsx --test out/engine/upstream/apps/server/src/mcp/AmpleFile*.test.ts`
  exercises the authenticated MCP transport, Ready-provider discovery, and model
  selection against the staged T3 server with fake harnesses.
- `npm run engine:smoke` runs real turns through the built engine the way a Chat
  does, in a disposable folder: instructions, an AmpleFile tool, a file edit,
  a title, a reasoning level, an attached picture, the context meter,
  compaction, a rebuilt client, Stop, and Chat copy. Name a harness to choose
  one: `npm run engine:smoke -- codex`. It uses that harness's own sign-in and
  spends model usage.
- `npm run engine:browser:smoke`, after `npm run desktop:compile`, has a real
  harness open and read a page in the built-in browser in Electron.
- `npm run local:dev`, `npm run desktop:smoke` and
  `npm run amplefile:drive -- …` run Chats on the built engine.
  `AMPLEFILE_ENGINE_HARNESS` (`claudeAgent`, `codex`, `antigravity`, `copilot`, `pi`) and
  `AMPLEFILE_ENGINE_MODEL` name what runs Chats until a choice is made in
  Settings; otherwise the first ready harness and its first model do.

## Agent setup and shared Skills

Launch your coding agent from the repository root. Codex reads `AGENTS.md`;
Claude Code reads the root `CLAUDE.md`, whose `@AGENTS.md` import loads the same
contract. Other shell-capable agents can read `AGENTS.md` explicitly and use the
same npm commands. No project-specific plugin or private config is required.

Confirm the instruction sources in a new session. Ask Codex which instruction
files it loaded; in Claude Code, `/context` lists its memory files. Global and
machine-local settings can add instructions or override skill discovery, so
this repository can verify its shared files, not guarantee identical behavior
across personal harness configurations.

Shared workflows have one source at `.agents/skills/<name>/SKILL.md`. Each has
one tracked link at `.claude/skills/<name>` pointing to that directory. There is
no `.agent/` contract. Root `CLAUDE.md` stays an import shim; `.claude/rules/`,
`.claude/agents/`, launch settings, and `.codex/` are not additional shared policy.

To add a shared Skill, author it under `.agents/skills/`, then run from the root
(replace `my-skill` with its name):

```sh
ln -s ../../.agents/skills/my-skill .claude/skills/my-skill
```

Add `!/.claude/skills/my-skill` to the allowlist in `.gitignore`, run
`npm run repo:check`, and commit the source and link together. Edit the canonical
source when updating it. The optional `agents/openai.yaml` is discovery/UI
metadata, not a second workflow. Never copy the Skill into the Claude directory.
Git must preserve symlinks; a flattened link is diagnosed by `repo:check`.

Loading conventions verified against [Codex instructions](https://developers.openai.com/codex/guides/agents-md),
[Codex Skills](https://developers.openai.com/codex/skills),
[Claude memory](https://code.claude.com/docs/en/memory#agentsmd), and
[Claude Skills](https://code.claude.com/docs/en/skills#where-skills-live).
Repository behavior remains defined by `AGENTS.md`.


## Focused harness evaluation

Before proposing a new runtime layer, exercise ordinary content work with
`npm run amplefile:drive` in disposable Connected Folders. Keep app state and
reference fixtures separate as above; an isolated profile is not an OS sandbox.
The Engine sets `AMPLEFILE_CLI_STATE_DIR` to the profile that launched it.
A development Worker invoking the installed CLI therefore addresses the development profile. Tests needing that lane
must supply a matching development broker/host. `amplefile:drive` alone does not
start the installed desktop's CLI broker.

Useful repeatable cases are narrow edits across prose and a guide with unrelated
bytes held out; CSV reconciliation with duplicates, refunds and separate currencies;
a small code repair against independent inputs; and a fresh-Chat comparison of a
saved file with current bytes. Seed known before/after files and keep expected outputs
outside model context. Check final claims as well as file bytes: a correct calculation
can still have an incorrect explanation. Record harness, model, reasoning level,
instructions and starting bytes, and change one factor at a time. Tool counts are
observations, not pass criteria. Keep live results separate from deterministic
regressions and do not report one run as a measured success rate.

The deterministic coverage includes `local-history-review`,
`amplefile-history-review-adapters`, `conversation-context-office`, `chat-presentation`,
`history-comparison-ui`, `history-comparison-keyboard`, and `amplefile-turn-store`
test files. They cover scope, completeness, persistence and UI behavior without
requiring a paid model or production user data.

`npm run harness:check` type-checks the development driver scripts without
making model requests; it is also part of `npm run check`.
