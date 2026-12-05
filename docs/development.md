# Development

Start with [Contributing](../CONTRIBUTING.md). [AGENTS.md](../AGENTS.md) owns the
contributor rules; this guide explains how to run and navigate the checkout.

## Choose a development surface

Run commands from the repository root with Node 24 (`.nvmrc`) and npm 11.16.0
or newer. The install requirement and dependency-script policy are explained
in [Contributing](../CONTRIBUTING.md#prerequisites). `npm ci` uses the
committed lockfile. Git, Node, and npm are enough to run the repository checks;
model credentials and Apple signing credentials are separate.

| Surface | Command | What to expect |
|---|---|---|
| Browser UI + local API | `npm run local:dev` | Vite at `http://localhost:5173`, local API at `http://127.0.0.1:4327`; live renderer updates. The local API accepts the UI only from port 5173, so free that port if Vite reports another one |
| Inert UI preview | `npm run local:dev`, then open `http://localhost:5173/?fixture=connected-folder` | Sample Connected Folders drawn as the Mac app shows them; no API or model needed, any port works |
| Native, unpackaged Electron | `npm run desktop:smoke` | Builds and verifies the desktop, then opens Electron; restart after native changes |
| Packaged Mac candidate | See [Mac build lanes](macos-build.md) | Packaging, signing, and publication are separate from everyday development |

The inert UI preview is the fastest loop for layout and styling. It reads
sample data from `web-local/src/fixtures/` and never calls the local API, so
Vite alone (`npx vite --config vite.local.config.ts`) is enough. It imitates
the Mac app—Mac words and key glyphs, the traffic-light inset, and a stand-in
for the window material—unless `&platform=browser` asks for the plain browser
rendering. `/popover.html?fixture=agent` previews the menu-bar popover.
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
given profile, and use disposable folders for tests that change files.
An existing folder remains a real folder, even in a development build.

Pi's personal Skills, Extensions, and auth can still be shared with your normal Pi
configuration. To use separate app and Pi data, choose an explicit temporary
profile in your shell before launching either development surface:

```sh
amplefile_dev_root=$(mktemp -d "${TMPDIR:-/tmp}/amplefile-dev.XXXXXX")
export AMPLEFILE_STATE_DIR="$amplefile_dev_root/state"
export AMPLEFILE_DESKTOP_STATE_DIR="$amplefile_dev_root/state"
export AMPLEFILE_AGENT_DIR="$amplefile_dev_root/pi"
npm run local:dev
```

Use `npm run desktop:smoke` in place of the last command for Electron. The
variables apply to this shell and its children. Stop the host before removing
its temporary profile; keep test folders you want to retain. A data-directory
override does **not** isolate macOS Keychain. In an unpackaged build, opening
**Settings → AI Providers** can make macOS ask to let "Electron" use the
installed app's **AmpleFile Safe Storage** Keychain item, and the build stops
responding until the dialog is answered. Choose **Deny**: Always Allow would
give a development build the installed app's storage key. A signed Mac candidate uses the
production identity by default—follow the [candidate guidance](macos-build.md#interactive-packaged-smoke)
before launching one.

Real Worker and AmpleFile Agent turns need a model provider and may incur
charges. The browser development host and unpackaged desktop load the root
`.env` when present; already-exported variables win. Copy [the optional template](../.env.example)
only if you need it, and uncomment only the settings you intend to use.
`AMPLEFILE_AGENT_DIR` selects AmpleFile's Pi directory; the native Pi variable
`PI_CODING_AGENT_DIR` is also supported. `PI_AGENT_DIR` is not supported.

The installed `amplefile ... --json` CLI addresses the running app.
`npm run amplefile:drive` is a separate real-Pi-turn test driver and can use a
chosen agent directory; it is not an offline unit test. `--follow-ups <n>` keeps
its local API running for n more turns AmpleFile starts in the same Chat, such as
a [background job](background-jobs.md)'s wake-up, and reports each with the
message that started it. See
[the AmpleFile Agent and CLI](amplefile-agent-and-cli.md) before driving real work.

## Inspect a model request

For an installed Mac build, run:

```sh
open -n -a /Applications/AmpleFile.app --args --amplefile-inspect-context
```

The same command opens or focuses a separate inspector when AmpleFile is
already running. It uses the existing single-instance host and never enables
recording automatically. Close or Escape closes just the inspector window;
turn recording off explicitly when finished, or quit AmpleFile to discard it.
During browser development, open the local renderer with `?dev-context`
(for example, `http://localhost:5173/?dev-context` at Vite's default port).
This is a developer diagnostic route, with no normal Chat, AmpleFile Agent or
Settings entry. Enable **Record model context**, reproduce the behavior in the
app, then refresh and choose the request. The all-request view includes Worker
and AmpleFile Agent turns, titles, bounded inference, and compaction. Search or copy assembled context, compare
provider payloads where the adapter exposes them, and inspect provenance from
the loaded runtime: source paths, instruction digests, Skills, Extensions and
tools. These facts are captured at dispatch, not reconstructed from later file
contents. Inspection itself never starts a model request.

Recording starts off, covers future calls through AmpleFile's native Pi
transport, and keeps bounded snapshots in memory for up to 30 minutes. Images
appear as metadata. Text may contain private content; review it before sharing
a copied snapshot. **Clear all** discards captures while recording continues;
turning recording off clears them and stops capture. Independent transports
inside Extensions are outside this observer. See [the feedback contract](tool-feedback.md#inspect-model-context)
for capture stages, coverage and bounds.

## Source map

| Path | Responsibility |
|---|---|
| `web-local/src/` | React UI, client state, styles, and inert UI fixtures |
| `src/local/server.ts`, `src/local/api/` | The local API: its entry and the [route modules](#local-api-modules) it serves requests through |
| `src/local/server-dev.ts` | The browser development host's entry (`npm run local:api`, started by `local:dev`) |
| `src/local/agent/` | Pi integration, Chat turns, and agent services |
| `src/local/connected-folder*.ts` | Connected Folder registration, path policy, ignore rules, watching, and appearance |
| `src/local/index/` | Each Connected Folder's index and ranked search: content policy, store, extraction and its PDF reader process, the embedder and its index worker process, indexer, and query ([index and ranked search](index-and-recall.md)) |
| `src/local/automations/`, `src/local/requests/`, `src/local/jobs/` | Automations (including their folder target resolver), durable request records, and background jobs |
| `src/local/history*.ts`, `src/local/recently-deleted-store.ts`, `src/local/prepared-acts.ts` | History capture and review, Recently Deleted, and prepared acts ([act ledger](act-ledger.md)) |
| `src/local/overview.ts`, `src/local/amplefile-agent-*.ts` | The AmpleFile Agent's overview, attachments, and instructions |
| [Kernel](../src/local/amplefile-kernel.ts), [CLI](../src/local/cli/), [adapter](../src/local/amplefile-cli-adapter.ts) | Shared context, tasks, and control-plane contracts |
| `src/shared/` | Shared types and the product identity contract |
| `src/shared/desktop-ipc.ts`, `desktop/src/desktop-ipc-main.ts` | The [desktop IPC contract](#desktop-ipc): every channel between the main process, the preloads, and `window.ampleFileDesktop` |
| `desktop/src/command-line-host.ts` | IPC handler groups that register themselves with their dependencies passed in ([Desktop IPC](#desktop-ipc)) |
| `desktop/src/bootstrap.ts`, `desktop/src/early-launch.ts` | The desktop entry: the work every launch does before `ready` and the single-instance lock; only the process that holds it loads `desktop/src/main.ts` |
| `desktop/src/` | Electron windows, lifecycle, preloads, the built-in browser, and updater |
| `desktop/cli/`, `desktop/assets/` | The installed `amplefile` command's shims; icons and brand artwork |
| `resources/computer-control/`, `src/local/agent/computer-control.ts` | Computer Control's tools, loaded as written, and their one owner in the host ([Extensions and computer work](extension-foundation.md#computer-control)) |
| `resources/guides/`, `src/local/agent/worker-guides.ts` | The guides AmpleFile writes for its Workers, and the code that installs them and names them in a Worker's instructions |
| `patches/included-tools/` | The reviewed patches to dependencies, with their manifest and notes |
| `examples/packages/` | Example Pi packages, not installed by default |
| `tests/` | Application regression tests (`*.test.ts`; see [Verification](#verification)) |
| `scripts/` | Shared development, validation, and release commands |
| `site/` | The amplefile.com page and its build ([Website](website.md)) |
| `docs/`, `.agents/skills/` | Product contracts and task-specific contributor workflows |

Code that builds Pi session services and then chooses a model calls `createPiSessionServices` in `src/local/agent/pi-runtime-config.ts`, never Pi's `createAgentSessionServices` directly. Pi records which providers are connected in a snapshot that background availability checks overwrite, and a provider an Extension registers while resources load can be missing from it when Pi's call returns; the wrapper rechecks each provider first, so the session never starts without a model. If background passes keep overwriting the snapshot for all three rounds, it logs one warning and the model choice asks the preferred model's provider directly (`piModelProviderConnected`) instead of trusting the snapshot.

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
| `event-streams.ts`, `extension-ui.ts` | The event connection, control hints, Chat event logs, and file-change streams; an Extension's questions in a Chat |
| `reservations.ts` | The active-work and Connected Folder mutation reservations, the settled-deletion check, and the History restore and safety wrappers |
| `conversation-clients.ts`, `turn-acceptance.ts`, `turn-run.ts`, `chat-routes.ts` | A Chat's Pi client, turn acceptance with steering and the queued message, running a turn to its settled record, and a Connected Folder's Chat routes |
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
  `harness:check` (evaluation and development driver scripts). Test files are
  not type-checked; `tsx` strips their types when they run.
- `npm test` runs the application suite. While editing, run a focused file with
  `npm test -- tests/documentation-contract.test.ts`, substituting the relevant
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
(Claude Code, Codex, Antigravity, Pi) as outside processes behind one protocol.
The packaged Mac app ships it and runs Chats on it. An unpackaged app and the
browser development lane use it only with `AMPLEFILE_ENGINE=1`; without it,
Workers and the AmpleFile Agent run on the in-process Pi runtime.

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
- the whole-module replacements under `scripts/engine-overrides/`, which remove
  the engine's own instructions to a model;
- the few behaviour edits in `scripts/engine-edits.mjs`, each with its reason.
  A model is offered none of the engine's own tools, and the engine forwards
  each Chat session's tool traffic to the app. The engine takes the app's
  tool-server address and token out of its environment before it starts
  anything, so no harness process inherits them. It never fetches a model list
  from upstream's repository and never reports usage. It stops itself when the
  app that started it is gone.

Then it builds the server with upstream's own package manager. To move to a
newer upstream, change `UPSTREAM_COMMIT`; an edit whose text has moved fails the
build instead of quietly leaving the old behaviour in.

The build leaves the engine as it runs and ships in `out/engine/package/`: the
built server without its source maps, the Node that runs it, both licenses, and
`THIRD_PARTY_LICENSES.md`, the license of every package the server is built
from as the package manager reads them. The folder is put together beside its
place and moved in whole.
The Node is the official build of the version upstream pins (`NODE` in the
script), fetched from nodejs.org once, kept under `out/engine/`, and checked
against its pinned SHA-256 on every build. The engine never runs on the app's
own program: a packaged app's `runAsNode` fuse is off, and the engine starts
Node for its own helpers. Two native libraries upstream loads at start, its
terminal library and its file finder, are loaded only when asked for and are
not shipped, so the engine's own terminals and file search fail when called;
AmpleFile uses neither. `out/engine/build.json` records the entry, the Node,
a digest of the build's inputs, and a digest of the folder's files
(`scripts/engine-package.mjs`). A build whose inputs have not changed and whose
folder still matches is kept; `desktop:preflight` and the packaged-app check
compare the folder they are about to ship, and the one inside the app, against
that record. The build runs on an Apple-silicon Mac only.

With `AMPLEFILE_ENGINE=1`, a Chat's turns run on the engine:

- `src/local/engine/engine-supervisor.ts` owns the engine's life: it listens on
  loopback only, keeps its state in an `engine` folder under the app state root,
  runs with usage reporting and update checks off, and gets a new access token
  on every start, held in memory. It holds the engine's standard input open and
  never writes to it; when the app ends, however it ends, that input ends and
  the engine stops. `engine-rpc.ts` is one connection to it. `engine-chats.ts`
  sets it up to run Chats and holds the app's standing line to it (`EngineLink`):
  a closed connection is opened again, an engine that ended is started again
  for the next request, and an engine that would not start at launch is tried
  again when a Chat or Settings next needs it.
- `engine-conversation-client.ts` is a Chat on the engine, behind the same
  `ConversationClient` interface as the native Pi client
  (`src/local/agent/conversation-client.ts`). A Chat is one engine thread whose
  id is worked out from the Chat's folder and id. The Chat's instructions (who
  the Worker is, the person's Worker instructions, the folder's Role, how
  AmpleFile works) travel with the turn text on the first turn a client sends
  and again after the harness compacts.
- `engine-turn.ts` turns what the engine reports into the Chat's stream events,
  saved work trail and reply segments, the same for every harness.
- `host-tools.ts` is the Chat's tool server. Every harness gets the same
  AmpleFile tools from it, run as the Chat's running turn: the collaboration
  tools (`chat_handoff`, `chat_report`, `chat_ask`, `chat_wait`, …), `recall`,
  `checklist`, `generate_image`, background jobs, managed worktrees, and in the
  desktop app the built-in browser. Durable request records stay the one way
  Workers and the AmpleFile Agent work together; the engine's own thread and
  delegation tools are not offered. `generate_image` uses the image models
  connected in Settings → AI Providers whichever harness runs the Chat, and the
  picture it makes shows on the Chat's step.
- `harness-choices.ts` keeps which harness and model run Chats. AmpleFile
  bundles no harness: it uses the ones already installed, and the engine
  reports which are installed and signed in. It offers them in the order
  Claude Code, Codex, Antigravity, Pi, and with no choice made a Chat runs on
  the first that is ready. Antigravity runs through the engine's Agent Client
  Protocol driver as the `agy acp` command. There is a default, and a
  Connected Folder or the AmpleFile Agent may have its own choice. Giving one
  of them its own model leaves the others where they were: with no default
  saved yet, what they were running on (the first ready harness's first
  model) is saved as the default. The default changes only through Settings →
  AI Models' Default Model row or Connect AI's one-click choice at first run.
  The choices live in the engine's folder.
  A Chat reads its choice before every message, so a change reaches the Chat's
  next message, and the engine hands the session to the new harness.

On the engine, a Chat also has:

- **Reasoning levels.** The levels are the ones the chosen model offers. A level
  set in Settings is saved with the choice; one set in a Chat holds for that
  Chat until the app restarts.
- **The context meter**, from what the harness reports after each step.
- **Compaction by hand**, which sends the harness its own compact command. Pi
  declines to compact a short session and says so. A Chat is told when its
  session was compacted, by hand or by the harness, and the next turn carries
  the Chat's instructions again.
- **Generated titles.** The engine titles a new Chat from the person's first
  message with the Chat's own harness and model.
- **Attachments.** Files are admitted against the room the harness reports;
  pictures are handed to the engine and sent with the message.

With the engine running, the app's existing model routes answer for it
(`src/local/api/engine-models.ts`): `/api/agent/models` lists every installed
harness's models under the harness's name and adds `harnesses`, the status of
each; `/api/agent/configure` with a harness and model saves the choice;
`/api/agent/status`, `/api/agent/composer` and `/api/agent/thinking` describe
and change it; `/api/agent/harness-default` makes a scope's choice the default
or drops it. The composer's model picker and Customize Connected Folder read
and save through those. **Settings → AI Providers** shows `harnesses` as **AI
Agent Apps**: one status per harness (Ready, Sign In Needed, Not Installed,
Not Ready), the command that installs it or signs in, a link
to its setup page, and **Check Again**. Provider connections sit under it as
**Image Providers**: on the engine they serve only `generate_image`.
**Settings → AI Models** is the table `/api/agent/model-defaults` serves
(`src/local/api/model-defaults-routes.ts`): `GET` returns the providers and
their models, the default, the AmpleFile Agent's own choice, and every
Connected Folder's (`own` is null while one follows the default); `PUT` with
`{ target, choice }` sets the default (`{ kind: "default" }`), the AmpleFile
Agent's (`{ kind: "agent" }`), or one Connected Folder's (`{ kind:
"connected-folder", connectedFolderId }`), and a null `choice` follows the
default again. Without the engine `GET` answers `{ available: false }`. The CLI's `connected-folders worker
show` and `worker model` read and save the same choice, with the harness id as
the provider.

**Connect Your AI** (first run's step, the dialog **Set Up AI** opens, and the
one a message sent with no AI opens first) asks for no provider and no key on
the engine: it lists the same harnesses
(`web-local/src/components/onboarding/ConnectHarness.tsx`). One that is ready
is a single button, **Use Claude Code**, which saves it with its first model as
the default for every Worker and the AmpleFile Agent. One that is not shows the
same next step Settings does; with none ready the first harness's step is
already open, and the list looks again when the window gets focus back, so
installing or signing in in Terminal and returning is enough. AI counts as
connected (`status.configured`) once someone has chosen. Until then a Chat
started another way, such as from the CLI, still runs on the first harness that
is ready.

A harness runs a Chat without the person's own setup of it. Codex gets a home
of its own that holds only a link to the person's sign-in; Claude Code reads
only the folder's own settings and uses no tool server but the Chat's; Pi is
told to load no extensions, skills or prompt templates. Each keeps its sign-in.
`personalSetup: true` on `startEngineChats` turns this off.

Computer Control's tools are offered to engine Chats only; a Chat on the
in-process Pi runtime does not get them. Not on the engine lane: the `helper`
and `progress` tools, background compaction, and suggestions that need a model call
outside a Chat. The desktop app starts one engine for the app's life and stops
it on quit (`desktop/src/desktop-engine.ts`): a packaged app runs
`engine/bin.mjs` on `engine/node` from its resources, and an unpackaged app
runs the built engine when `AMPLEFILE_ENGINE=1`. With no engine, or one that
will not start, Chats run on the in-process Pi runtime and the app's log says
why.
Antigravity still loads the person's own setup of it. A harness uses its own sign-in, its own sub-agents and its own
compaction. In a folder that is a Git repository the engine keeps checkpoint
refs under `refs/amplefile-engine/`.

- `npm run engine:build` builds the engine; `desktop:prepare` runs it. The first
  build needs a network connection and Git, and downloads Node (58 MB); later
  ones with the same inputs do nothing.
- `npm run engine:smoke` runs real turns through the built engine the way a Chat
  does, in a disposable folder: instructions, an AmpleFile tool, a file edit,
  a title, a reasoning level, an attached picture, the context meter,
  compaction, a rebuilt client, Stop, and Chat copy. Name a harness to choose
  one: `npm run engine:smoke -- codex`. It uses that harness's own sign-in and
  spends model usage.
- `npm run engine:browser:smoke`, after `npm run desktop:compile`, has a real
  harness open and read a page in the built-in browser in Electron.
- `AMPLEFILE_ENGINE=1 npm run local:dev`,
  `AMPLEFILE_ENGINE=1 npm run desktop:smoke` and
  `AMPLEFILE_ENGINE=1 npm run amplefile:drive -- …` run Chats on the engine.
  `AMPLEFILE_ENGINE_HARNESS` (`claudeAgent`, `codex`, `antigravity`, `pi`) and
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

Before proposing a new runtime layer, exercise ordinary content work with the
existing real-Pi driver in disposable Connected Folders. Keep app state, Pi resources and
reference fixtures separate as above; an isolated profile is not an OS sandbox.
The installed CLI addresses its running desktop host, so do not accidentally point
a development Worker at production CLI commands. Tests needing that lane
must supply a matching development broker/host. `amplefile:drive` alone does not
start the installed desktop's CLI broker.

Useful repeatable cases are narrow edits across prose and a guide with unrelated
bytes held out; CSV reconciliation with duplicates, refunds and separate currencies;
a small code repair against independent inputs; and a fresh-Chat comparison of a
saved file with current bytes. Seed known before/after files and keep expected outputs
outside model context. Check final claims as well as file bytes: a correct calculation
can still have an incorrect explanation. Record model, reasoning level, instructions,
resources and starting bytes, and change one factor at a time. Tool counts are
observations, not pass criteria. Keep live-provider results separate from deterministic
regressions and do not report one run as a measured success rate.

The deterministic harness coverage includes `local-history-review`,
`amplefile-history-review-adapters`, `conversation-context-office`, `chat-presentation`,
`history-comparison-ui`, `history-comparison-keyboard`, and `amplefile-turn-store`
test files. They cover scope, completeness, persistence and UI behavior without
requiring a paid model or production user data.

## Real-model harness acceptance

`npm run harness:autonomous -- --model openrouter/openai/gpt-6-luna --case
research --out out/autonomous-eval/research-luna` runs an outcome-based live
case in an isolated profile with an explicitly supplied `OPENROUTER_API_KEY`.
Cases are `research` (confirmed saved-edit loss with exact quotes), `reconcile`
(a policy question and a source correction), and `repair` (a validated patch
while preserving original and uncommitted files). Prompts specify deliverables
and constraints without naming tools or ordering execution. The driver answers
person-directed questions through the real CLI; parent questions remain the
parent's responsibility. Independent checks grade final bytes, source
preservation and request settlement; tool choices, compactions, recovery use,
cost and duration are observations. No tool count is required for a pass.

Each fresh output directory preserves the exact prompt, its digest, source
commit and diff digest, hidden fixture expectations, native journals, provider
usage and result. `--verify --out <saved-directory>` checks saved evidence
without another model call. Preserve failed runs and freeze prompts before
comparing models; repeated coached attempts do not establish an autonomous
success rate. The live cases are separate from deterministic regression tests.
Without compaction flags the autonomous driver uses native Pi settings (the
normal model window, 16,384 reserved tokens and 20,000 recent tokens in Pi
1.6.0). For a context-pressure variant, keep the same prompt and add `--compact-at
18000 --keep-recent 2000`; the host records those explicit compaction settings.
This is a stress configuration, not the production default.

For repeated first-attempt comparisons, commit the evaluator, then create an
immutable plan with `npm run harness:repeat -- --create-plan
out/frozen-eval/plan.json --repetitions 3`. It freezes the three cases, prompts,
answers, expected results, source-file hashes, evaluator files, dependency
lockfile, Node runtime and a copied model catalog. The 36 interleaved trials use
GLM 5.3 and GPT-6 Luna at high reasoning, both normal and stressed settings,
with three concurrent disposable hosts. Hosted model weights and provider
routing are outside this client-side freeze.

With `OPENROUTER_API_KEY` explicitly supplied, run `npm run harness:repeat --
--plan out/frozen-eval/plan.json --out out/frozen-eval/baseline`. Every phase
requires clean committed source and a fresh output directory, refuses changed
evaluation inputs, and preserves each attempt, including failures. Make product
fixes only between phases, commit them, then use the same plan and a new output
directory. `results.json` records every trial and aggregates each model/case/
context cell; no failed attempt is replaced by a retry. Source changes while a
phase is running invalidate it. Exact repeated reads with unchanged bracketed
fingerprints and repeated helper arguments are diagnostic proxies, not proof
that the work was unnecessary. A Done request with failing independent artifact
checks is flagged separately for review of its completion claims. Inspect
explanations as well as machine-graded bytes. Three repetitions per cell provide
an initial signal, not a precise production success-rate estimate.

The repair case's original small-value checker does not establish unrestricted
decimal exactness. The separate `scripts/harness-eval/precision-audit.ts` audit
applies every saved repair patch to a fresh copy and tests 40 independently
specified cases including large magnitudes and cancellation. Freeze that
checker before a comparison with `node --import tsx
scripts/harness-eval/precision-audit.ts --freeze
out/frozen-eval/precision-checker.json`, then run it with `--manifest
out/frozen-eval/precision-checker.json --results
out/frozen-eval/baseline/results.json` (and each later phase). It validates its
own hashes and writes `audited-results.json` beside the untouched original
grades. Report both grades, and apply the same audit to every cohort. It
makes no model calls and never edits a model's saved patch.

`npm run harness:check` checks the evaluation scripts without making model
requests; it is also part of `npm run check`.
Use `npm run harness:eval -- --verify --out <saved-directory> --helper-model
<the-original-helper-model>` to recheck saved evidence without model calls.
Verification resolves files from the host's working-copy identities and stops
the evaluation's own service if it is still running.

With `OPENROUTER_API_KEY` explicitly provided, run `npm run harness:eval --
--model openrouter/openai/gpt-6-luna --helper-model
openrouter/deepseek/deepseek-v4.1-flash --out out/harness-eval/luna`. This spends
real model credit. Use a fresh output directory for each run. It starts the
isolated development host, uses disposable Git folders, answers the model
question through the real CLI while the turn runs, and verifies structured
collaboration, narrow helpers, PTY input, service lifetime, working-copy
isolation/archive/recovery, and one answer continuation from native records.
It never reads personal provider credentials, installs an app, merges code, or
replays old jobs. Output includes provider usage, sessions, journals and an
independently checked summary. Host shutdown stops leftover processes.
