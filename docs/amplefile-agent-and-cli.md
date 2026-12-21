# The AmpleFile Agent and CLI

The **AmpleFile Agent** is the agent above all Connected Folders. In the
product, people see **Connected Folders**, **Workers**, and **Automations**;
technical contracts, commands, paths, schemas, and code identifiers use
`amplefile-agent`, `agent`, `management/`, `connected-folder`, and
`automation`.

This document covers the shared read authority (`AmpleFileKernel`), the
installed `amplefile` command and its act lane, the AmpleFile Agent, durable
requests, and the renderer transport. Per-verb classification, receipts, and
Recently Deleted are in [the act ledger](act-ledger.md); completion across
turns is governed by
[the collaboration contract](collaboration-contract.md#completion-delivery-and-recovery).


## Rust preview

Use `amplefile-native` with the Rust preview running. The preview and the
release have independent commands, profiles, desktop identities, and
outside-agent Skills. In existing scripts, change the command explicitly for
work you want to do in the preview, and resolve the Connected Folder in that
profile first. The release command `amplefile` keeps addressing the release.

The [Mac distribution](native-macos.md) uses `amplefile`. Its bundled
`Contents/bin/amplefile` links to `Contents/MacOS/amplefile-cli`. The app
can recognize an existing `/etc/paths.d/amplefile` entry for its own
bundle. **Add to Terminal** creates a per-user link in `~/.local/bin` if
needed. The setup view offers guidance if that directory is missing from
PATH. Removal applies to the matching user link only. The native app leaves
system entries alone. The structural Mac package uses
`amplefile-local-smoke` with its own profile.

The Rust CLI reads its Connected Folder registry locally for `context` and
`connected-folders list`. For acts it connects to the Engine over a local Unix
socket. The Engine writes an owner-only `native-host/cli-session` token under
the preview profile and accepts only the CLI command allowlist on that token.
The window uses its own token. A packaged Mac window or CLI checks the
running Engine’s version before attaching. An earlier Engine can finish
its existing work if the desktop crashed. Open AmpleFile again after the
earlier Engine exits. The [Mac restart check](native-macos.md#update-and-restart)
uses the desktop session only. On Linux, the preview can keep the Engine and
its CLI session alive after the last file window closes. Quit ends that
session. The file broker and `act-token.json` protocol
described below are part of the Electron release. The preview uses the same
request UUID and receipt model, including recovery with
`amplefile-native receipts show --id <uuid> --json`.

CLI socket requests are fresh for five minutes, with up to one minute of
clock skew into the future. The Engine checks freshness before dispatch
and again before journal admission. A command that expires waiting for
admission leaves a rejected receipt. An admitted command keeps its receipt
and finishes even if the caller stops waiting. The Engine gives each accepted
socket 15 seconds to receive its complete request frame. Up to 32 general
requests run at once. Additional clients can wait in the Unix listener's
backlog and receive a busy error when it fills. The desktop uses a separate
listener with four reserved handlers.

The preview's `connected-folders worker model --provider` names an AI agent
app such as `pi` or `codex`. For Pi, pass its provider and model together
in `--model`, for example `--provider pi --model anthropic/<model-id>`.
The release's provider argument names Pi's model provider directly.

For file-backed collaboration inputs, give `chat report --summary-file`,
`chat ask --question-file` or `chat answer --answer-file` a path relative to
the calling directory or an absolute path. Agent questions and answers take
the same file flags. Each text file is bounded at 4 MiB. Use
`chat report --data @result.json` for JSON data up to 16 MiB. The host
reads the summary, question or answer before admitting the act, so an
unreadable or invalid text file leaves no receipt. The host reads
`--data @file` after admitting the report and verifying the live task. A
data-file failure on that report has a rejected receipt.

The `--instructions-file` and `--command-file` flags take paths to files. A
file named `-` can be passed as `./-`. These flags do not read standard input.

Run `amplefile-native help <family>` for command-family examples. In Terminal, receipted commands print a readable response
and `Receipt: <uuid>`. Scripts can keep using the versioned envelope with
`--json`.

In long Automation journals, the preview's `automations receipts` prints
the newest 50 rows in append order. The shipped 0.4.1 Terminal command
selects the oldest 50 rows in its window.

`jobs output --wait <seconds>` accepts fractional seconds and caps the wait
at ten minutes.

These commands are preview-only. The shipped 0.4.1 CLI uses its original command set.

- `requests checklist --task <id> --items <json>` updates the live task's
  checklist. Each item has `text` and a `status` of `todo`, `doing`, or
  `done`. Pass `--connected-folder <id>` for a Worker task.
- `automations restore --receipt <uuid>` restores the declaration removed
  by an earlier delete receipt.

The release shim's `AMPLEFILE_CLI_APP` setting selects an Electron app
executable. The preview looks up its Engine socket under the selected
profile. Set `AMPLEFILE_CLI_STATE_DIR` to select a different preview
profile, and start that profile's desktop before running an act.

[Native CLI build and installation](native-linux.md) · [Paired CLI checks](../benchmarks/native/contracts/README.md)

## What the AmpleFile Agent is

The AmpleFile Agent is one conversation scope above all Connected Folders,
reached through the menu-bar popover and `amplefile agent …`. It is the door
to every Connected Folder: material comes in through it (drops, attachments,
`files add`), what a person asks for gets done with a receipt, and nothing it
does is permanent at the moment it happens.

- **It is not a Connected Folder.** Its transcript is machine-local
  application state under the app profile's `management/` root and never
  travels with a folder. It has no Files or History of its own.
- **It is not a second persona.** It is the place and the conversation's
  name. Copy writes "the AmpleFile Agent", with "agent" lowercase and an
  article or possessive, never plural.
- **Its contract terms are fixed:** the CLI group `agent`, the
  `amplefile-agent` scope id, the `/api/amplefile-agent/*` routes, and the
  `management/` application-state root.
- **It is full trust, taught rather than caged.** See
  [its authority](#the-amplefile-agent-conversation) below. An enforced,
  tool-restricted management agent would be a separate, deliberate design.
- **It runs only when asked.** A continuation turn belongs to a request a
  person started and happens once per settle batch, within that request's
  limits. The only scheduled AmpleFile Agent turn is a declared Automation's
  `agent` step ([Automations](automations.md)). It is not a schedule, a
  watcher, or an event bus.

`amplefile automations models --json` lists each ready harness's models. In
each model entry, `seesImages` is true for reported image support, false for
reported text-only input, and null when the harness does not report it.

Terms used across these documents:

- **A request:** the machine-local record that owns one outcome: who asked,
  the turns and Connected Folders it spans, its questions, its results, and
  its usage. It lives under the state root's `requests/` directory, is
  reconciled against the turn journal after a restart, and is never
  replayed.
- **A question:** a durable record of one agent asking the person or its
  parent for something. One accepted answer delivers exactly one
  continuation turn in the asking Chat; a second answer, an answer after
  Stop, and an answer from a Connected Folder that does not own the question
  are refused.
- **A result envelope:** the one shape every report, handoff outcome, and
  Automation Chat hop produces: a summary, optional structured data,
  optional chosen files, and an outcome of succeeded, partial, or failed.
- **Waiting:** a host state, not a blocked process. `chat wait` and
  `agent wait` return when the task they follow settles or starts waiting,
  and say which; a parent turn finishes rather than sitting on a waiting
  child; and one continuation turn per settle batch carries the collected
  reports back.
- **A prepared act:** host-prepared typed facts, identity pins, an
  effect-time recheck, journal-first consumption, fenced execution, at most
  once, never auto-retried, run on the call that asks and answered with a
  receipt.
- **Setup-only authority:** act-token machinery, provider credentials, and
  settings administration. These have no model or CLI verb and never become a
  mid-task wait.
- **The overview:** a deterministic digest of running work, open questions,
  and changes since the person last looked, composed by app code from
  recorded state with no model call
  ([the overview](amplefile-agent-overview.md)).

The taught behavior lives in `src/local/amplefile-agent-instructions.ts`;
prepared acts in `src/local/prepared-acts.ts`; Recently Deleted in
`src/local/recently-deleted-store.ts`; Automations under
`src/local/automations/`; the overview in `src/local/overview.ts` and
`src/local/overview-seen-store.ts`; and the verb families in
`src/local/cli/act-commands.ts` and `src/local/cli/act-facade.ts`.

## Why the kernel exists

The renderer, the command line, test harnesses, and scripts all
need the same answers:

- Which Connected Folder applies to this actor and working directory?
- Which Connected Folders are registered?
- Which agent turns or Chat compactions are still running?

Those answers should not be reimplemented by every consumer. `AmpleFileKernel`
is the shared in-process read authority that produces them. It is
infrastructure, not another navigation item: **AmpleFile**, **Connected
Folder**, **Files**, **Chats**, and **History** stay the user-facing nouns.

```mermaid
flowchart LR
  domains["Connected Folder, task, and Chat domain services"] --> kernel["AmpleFileKernel<br/>versioned read snapshots"]
  kernel --> api["Local API / renderer"]
  kernel --> adapter["AmpleFileCliKernelAdapter"]
  adapter --> host["Desktop CLI host and file broker"]
  host --> command["amplefile command"]
  api -- "act facade<br/>(per-launch token)" --> host
  api --> driver["amplefile:drive test harness"]
```

Domain services own writes. The kernel does not bypass registered Connected
Folder authorization, the active-work reservation, History behavior, or any
other mutation policy.

## Kernel contract

`src/local/amplefile-kernel.ts` defines `ampleFileKernelSnapshotVersion` and
a normalized actor context:

```ts
interface AmpleFileActor {
  kind: "human" | "assistant" | "cli" | "renderer" | "extension" | "system";
  cwd?: string;
  connectedFolderId?: string;
  conversationId?: string;
}
```

Connected Folder resolution is deterministic:

1. An explicit `connectedFolderId` wins.
2. Otherwise, the most specific registered Connected Folder whose root
   contains `cwd` wins. This matters when Connected Folders are nested.
3. Otherwise, the result has no Connected Folder context.

The kernel exposes three version 1 read models.

| Snapshot | What it contains |
|---|---|
| `amplefile.context` | Normalized actor, resolution method, and resolved Connected Folder or `null`. |
| `amplefile.connected-folders` | Registered Connected Folder identities, roots, ownership and location metadata, and timestamps. |
| `amplefile.tasks` | Running `assistant_turn` and `compaction` records, optionally scoped to one Connected Folder. |

The local API and the desktop CLI share one kernel instance. Agent turns and
Chat compactions register a task when work is accepted and finish it in
success and failure cleanup paths. A harness's own mid-turn compaction stays inside its turn's task. Computer
Control setup that asks macOS or restarts the helper is blocked while affected
work is active, so it cannot silently end a background turn.

Trusted Chat streams also carry throttled `runtime` snapshots while a turn
works, from what the harness reports; reconnect refreshes the current runtime. A successful
compaction appends a presentation-only `system` message with kind
`context_compaction`, then publishes `context_compacted` with that saved
message. A compaction asked for by hand and one the harness makes share this path. The
notice contains no summary text, does not become a model message or result,
and stays visible in the window and the popover. Failure and cancellation
leave no success notice.

The kernel and its adapters read only AmpleFile's own profile and
`.amplefile/` data.

## Renderer transport

The desktop and local browser renderer share one authenticated
`POST /api/events` SSE connection per renderer across Chat, AmpleFile Agent
Chat, Connected Folder file-monitoring, and control subscriptions. The
request carries at most 128 uniquely identified subscriptions to exact
supported local stream paths, within a 64 KiB body. Each Chat consumer keeps
its own event sequence, including two consumers of the same Chat. The
connection's first frame names it, and a subscription opened or closed later
is added or removed on it with `POST /api/events/<id>/subscriptions`
(`{ add, remove }`, the same exact paths and limits, under the same session
and origin checks): only the added subscription is opened and sent `ready`,
so the others are not reopened. A file watcher cannot replay what it missed,
so its `ready` lists the folder again; that happens only on a real reconnect.
A change made before the connection's first frame waits for it, up to one
second. A subscription the server closed, because it failed to open or its
Connected Folder went, is opened again by the next change; a folder whose
watcher failed is listed without waiting for a `ready`. Closed subscriptions
leave nothing on the connection. When a change is refused or the connection
is gone, the renderer aborts and drains the old connection before its
replacement opens with the whole set;
late frames cannot reach the new subscription generation. This keeps start,
answer, and Stop requests clear of Chromium's HTTP/1.1 connection limit even
with many background Chats.

The direct GET streams remain available. The closed `reset`,
`connected-folders`, `assistant`, and `activity` control hints contain no
content or authority; renderers re-read the relevant service after a hint and
reset on reconnect. `GET /api/connected-folders/activity` returns only the
Connected Folder and Chat ids of running Worker turns in `running`, including
turns no window shows. When Workers have open questions for the person,
`questions` lists each asking Chat’s Connected Folder and Chat ids. The
renderer records unseen replies locally. `GET /api/connected-folders/outline` reads registered ids,
names, and roots without rewriting portable manifests; composers use it to
address Workers. File watchers have no replay log and refresh the file list
after every ready signal, covering changes during reconnection; a folder shown
with a new watcher waits up to 300 ms for that ready and is listed once. A reconnecting Chat receives the current turn’s snapshot, then live events.

A removed or failed subscription closes independently; removing a Connected
Folder also closes its file watchers. Parent disconnect disposes every child
watcher and timer. The host caps physical connections, sends heartbeats, and
bounds the aggregate queued output to 512 KiB. Origin and renderer-session
checks still apply before admission. This is explicit renderer transport, not
a model or workflow event bus, an act verb, or arbitrary HTTP forwarding.

Successful agent configuration changes emit `assistant` after idle-client
invalidation, whether they came from Settings or the CLI. Empty composers
re-read the saved choice, and a Chat reads its choice before every message.
Settings refreshes clean forms while keeping unsaved edits. Connected Folder
hints first reconcile the registry, then refresh catalogs only for surviving
registrations, so an obsolete request cannot restore a removed Connected
Folder or report a late error from it.

## The amplefile command

The Mac bundle places the extensionless `amplefile` shim and
`amplefile-cli.jxa.js` under `AmpleFile.app/Contents/bin`; AmpleFile adds that
directory to child-process `PATH` for a harness's shell tools without editing a
person's Terminal profile.

### Other AI agents (Settings → Command Line)

For [Rust on Apple silicon](native-macos.md), see [the Rust CLI](#rust-preview).
The administrator authorization and JXA launcher below describe Electron.

Claude Code, Codex, or any agent that runs shell commands can drive AmpleFile
through this command. **Settings → Command Line**
has two parts, and nothing changes until the person clicks:

- **Add to Terminal** writes one line, the app's own `Contents/bin`, to
  `/etc/paths.d/<command>`, which every login shell reads. macOS asks for the
  person's password once. The launcher finds the app from its own folder, so
  the PATH names that folder rather than a symlink. It is offered only by an
  installed Mac app running from its own place (not a translocated download
  copy); the row says when another copy's entry is there, and **Remove**
  deletes the line.
- **AI Agents** writes the Skill to `~/.claude/skills/<command>/SKILL.md`
  (Claude Code) or `~/.codex/skills/<command>/SKILL.md` (Codex), shows when an
  app update changed it, and removes only a Skill whose front matter names
  this one. **Show Skill** and **Copy Skill** also work in the browser preview.
  **Copy Skill** hands the instructions to any other agent. `amplefile skill`
  prints the same file.

The Skill (`src/shared/outside-agent-skill.ts`) is short on purpose: the
rules (`--json`, an explicit `--connected-folder`, receipts over raw edits,
tracing a cut-off act by its `--request-id`, no secrets, no polling), how to
look around, handing work to a Worker and
waiting for its result, asking the AmpleFile Agent to work across Connected
Folders, files and undo, and Automations, with `amplefile help <command>` for
the rest. Its product name, command, and folder come from
`src/shared/product-identity.json`, and `tests/outside-agent-skill.test.ts`
checks every command it cites against the help.

The native Linux preview supports two explicit additions. `chat send` and
`agent send` accept `--harness` and `--model` to choose which AI agent app
and model run the turn. `automations restore --receipt <id>` restores a
deleted Automation using the deletion receipt. See [native Command Line
setup](native-rust.md#command-line-and-outside-agents) for coexistence with the
released Linux app.

### The read lane

```sh
amplefile context --json
amplefile connected-folders list
amplefile tasks list --connected-folder "Home"
amplefile version
amplefile help connected-folders
```

`connected-folders list --json` adds `parentConnectedFolderId` to a Connected
Folder registered inside another Connected Folder's folder, and `rolePurpose`
to a Connected Folder whose [Role](product-model.md#roles) has a purpose. The
purpose is one line the person or the Worker wrote for others to read; it is
the only Role text on the read lane (`connected-folders role show` is an act
read).

`context --json` reports `cwd` and the resolved `connectedFolder`, plus
`selectedPath` and `activeSurface`, which are always `null`. They stay in the
v1 shape for compatibility. The kernel knows nothing of the windows, their
tabs, or their selection, so no command reports what a person is looking at;
context comes only from `--connected-folder` or the working directory.

`tasks list` shows running Worker turns and Chat compactions in the resolved
Connected Folder. Its JSON includes `connectedFolderId` alongside `tasks` and
`total`. Outside every Connected Folder the id is `null` and the list is empty.
Pass `--connected-folder <id-or-name>` to select the folder from there.

`--connected-folder <id-or-exact-name>` selects a Connected Folder
explicitly. Without it, Connected Folder–aware read commands resolve the
terminal's current working directory. Duplicate exact names are refused as
ambiguous; use the stable id in scripts. An absolute path selects the
Connected Folder whose own folder it names, and the collaboration tools accept
the same three forms. `--json` emits the stable protocol
projection and is the preferred interface for scripts and shell-capable
agents.

Read commands are read-only and carry no file contents, Chat text, or
results: Connected Folder names, paths, and Role purposes (the one
person-written line they carry), and task metadata; no credentials or
provider tokens.

### The act lane

The same command carries the **act lane**, the separately versioned,
per-launch-authenticated surface through which a shell-capable agent
operates the product while the app is running:

```sh
amplefile chat create --connected-folder "Home"
amplefile chat send --connected-folder "Home" --new --message "File the material I dropped."
amplefile chat send --connected-folder "Home" --conversation <id> --message-file notes.md
amplefile chat status --connected-folder "Home" --task <task-id> --json
amplefile chat wait --connected-folder "Home" --task <task-id> --timeout 900 --json
amplefile chat result --connected-folder "Home" --conversation <id> --messages 5 --json
amplefile chat abort --connected-folder "Home" --conversation <id>
amplefile chats list --connected-folder "Home" --json
amplefile connected-folders create --name "Vendor Audits"
amplefile connected-folders register --path /Users/me/Projects/existing-folder
amplefile files add --connected-folder "Vendor Audits" --from ./report.pdf --to "Inbox" --json
amplefile agent send --message "File everything I dropped into the right Connected Folders."
amplefile agent send --message "Put this where it belongs and start a review." --attach ./report.pdf --attach https://example.com/owner/project
amplefile agent wait --task <task-id> --json
amplefile agent status --task <task-id> --json
amplefile agent stop --task <task-id> --json
amplefile chat report --connected-folder "Home" --task <own-task-id> --summary "Filed three invoices." --file "Invoices/2026-09.pdf" --json
amplefile chat ask --connected-folder "Home" --task <own-task-id> --question "Which quarter?" --to parent --json
amplefile chat answer --connected-folder "Home" --question <question-id> --answer "Q3." --json
amplefile chat handoff --connected-folder "Home" --task <own-task-id> --to-connected-folder "Vendor Audits" --message "Review the filed invoices." --file "Invoices/2026-09.pdf" --json
amplefile requests list --json
amplefile requests show --request <request-id> --json
amplefile jobs start --connected-folder "Home" --task <own-task-id> --command "npm run build" --name "Build" --json
amplefile jobs output --connected-folder "Home" --job <job-id> --until "ready|listening" --wait 120 --json
amplefile jobs stop --connected-folder "Home" --job <job-id> --json
amplefile recently-deleted list --json
amplefile recently-deleted restore --entry <recently-deleted-id> --json
amplefile files rename --connected-folder "Home" --path draft.md --name final.md --request-id "$(uuidgen)" --json
amplefile receipts show --id <request-id> --json
```

Computer Control has no act verb: its setup and macOS permissions stay with
the person, in Settings → Computer Control. See
[Extensions and computer work](extension-foundation.md#computer-control).

`chat steer --target-task <running-task-id>` delivers to that turn. Retrying the same
steer returns its saved message, including after the turn ends.

The four collaboration verbs are Connected Folder–scoped, receipted, and
delivered by the host: `chat report` attaches one result envelope to the
caller's own running turn; `chat ask` records a question and puts that task's
request in `waiting` without suspending the turn; `chat answer` records
exactly one answer and starts exactly one linked continuation turn in the
same Chat (the turn store dedups it under `answer-<question-id>`, so a
replayed answer returns the same turn); and `chat handoff` copies the named
files into the destination through the same additive, restore-pointed path
as `files add` and then starts a new Chat there as a child of the caller's
request. `requests list|show` read the request graph, and `chat wait` and
`agent wait` settle on a terminal turn **or** on a task that is waiting,
saying which; the status documents carry `waiting` and the request reference
beside the turn state. See
[Durable requests, questions, and continuation](#durable-requests-questions-and-continuation).

`amplefile jobs …` drives **background jobs** ([Background jobs](background-jobs.md))
with the same service and records as the `job_start`, `job_output`, and
`job_stop` tools every Worker and the AmpleFile Agent carry. `jobs start` runs
a shell command for the caller's own running turn (`--task`, checked like
`chat report`) in its own process group, journaled before it spawns and never
re-run; the job joins that turn's request, which reads `working` while it
runs. Every verb names the job's Connected Folder, so a Worker reaches only
its own Connected Folder's jobs; the AmpleFile Agent's own jobs are reached
through its tools and listed by `requests show`. `jobs output` reads the end
of the output or a page from `--offset`, can `--wait` for the job to end or
for `--until` to match a line (one call waits at most 600 seconds; read again
to keep waiting), and with `--task` naming a running turn in the job's own
Chat counts as the job's delivery. When a job ends, the host captures History
for its Connected Folder and brings the exit status, that coverage, and the
end of the output back to its Chat once: through a read,
the next turn's context, or one follow-up turn. Stop on the request and
quitting AmpleFile stop jobs; a restart records a running job `interrupted`
and wakes nothing. Output lives under the state root's `jobs/` directory and
follows the request retention window. Deletion, disconnecting, and
whole–Connected Folder History restore wait for running jobs.

`amplefile recently-deleted …` reads and restores
[Recently Deleted](act-ledger.md#recently-deleted). Like `automations` it
sits above Connected Folders, so neither verb takes `--connected-folder`;
each item names the Connected Folder it came from. `recently-deleted list` is
content-free: ids, kinds, paths, sizes, and dates. `recently-deleted restore`
puts one item back where it came from, renaming it when something else took
the name. Nothing
empties the store but the retention window set in
Settings → Recently Deleted.

### Act command behavior

Connected Folder–targeted act commands never resolve a Connected Folder from
the working directory; every write names its Connected Folder.
`connected-folders worker show` is a content-bearing act read that returns
the current default, only already-connected model choices, and instruction
text. `connected-folders worker model` sets the model for the next turn of each
Chat following that Connected Folder’s choice, and
`connected-folders worker instructions` changes subsequent turns. Both
setters reserve the Connected Folder–scoped agent mutation fence across
validation, write, and client invalidation, and their receipts contain model
identifiers or an instruction character count, never instruction text.
Provider credentials and connection setup have no act verb.

`connected-folders role show` is a content-bearing act read of the Connected
Folder's `.amplefile/role.json`; `role set` changes only the fields it is
given (`--purpose`, and `--ask-for`, `--produces`, and `--accepts`, each
repeatable; an empty value clears a field) and `role clear` removes the file.
Both are receipted, take `--parent-task`, and record the previous Role in the
receipt's `role` undo reference. The same change path serves the window's
`GET`, `PUT`, and `DELETE /api/connected-folders/:id/role`, and a change
rebuilds the Connected Folder's Chats at their next turn the way Worker
instructions do. Each Worker is told its own Role in its system prompt; the
AmpleFile Agent's snapshot carries each folder's `rolePurpose`.

`files move`, `files rename`, and `files delete` take the item inside the
Connected Folder as `--path`. Move takes its destination folder as `--to`.
`files add` takes one or more outside sources as `--from`.

CLI file and History paths preserve spaces anywhere in an item name. Quote
paths and new names with spaces so the shell passes them as a single argument.

`chat send` accepts a CLI-started agent turn through the same acceptance path
as the window: conflict checks, stable request identity, durable acceptance
before the transcript append, a kernel task record with a `cli` actor,
portable transcript persistence, and pre- and post-turn History checkpoints.
It returns a task id. The act envelope's request id is the turn's idempotency
key, so an uncertain delivery cannot create a second agent run. Terminal
failures and explicit stops append a typed, sanitized agent result before
the task settles, including setup failures that happen before a provider can
answer; the same rule covers the machine-local AmpleFile Agent transcript and
the popover, while raw provider diagnostics stay in the host.

That task id is how a caller follows exactly its own turn. AmpleFile keeps
recent terminal outcomes (`succeeded`, `failed`, or `aborted`, with the
persisted response message id or failure message) in a bounded machine-local
journal across restarts. `chat status --task` and `chat result --task` read
it, and `chat wait --task` is a poll in the shim that finishes with that
turn's own result: a failed or aborted turn exits non-zero instead of
presenting an older transcript message as success (a wait timeout exits 7).
Task status includes `waitState` (`running`, `waiting`, or `settled`). A live harness question in the followed Chat yields `waitState: "waiting"` and `waitingForRuntimeAnswer: true` while the turn runs. Answer it in that Chat. The `waiting` question reference is reserved for collaboration answers. After Stop,
wait follows the request through its final turn's cleanup and reports the stop (exit 5).
The failure message names its cause in fixed words, never the provider's own
text, and is followed by the report the turn filed before it ended or the
start of its unfinished reply ([collaboration contract](collaboration-contract.md#host-environment-and-role)).
`chat status|result --conversation` are the transcript-scoped views.

On startup, an accepted turn that reached its transcript but never settled is
recorded as interrupted and is not rerun automatically, because completed
tools may already have changed something. Quitting AmpleFile mid-turn records
the turn the same way (interrupted, reported as failed), never as a Stop the
person asked for. In a Worker Chat or the AmpleFile Agent popover, **Continue**
on that reply sends the visible message "Continue where you left off." as a
new turn. The composer keeps its draft and staged files. A startup failure
offers **Try Again**. Sign-in and model access errors direct the person to Settings. A tool call that never recorded a result reaches the model as an
honest error saying it may have partly happened and its effects should be
checked.

`files add` copies outside material in with a targeted restore point that
succeeds or fails together with the placement. It copies as the window's
Copy does ([What a copy carries](product-model.md#the-file-manager-window)):
links inside a folder stay links as written, a folder's `.amplefile/` (another
Connected Folder's identity and Chats) is left behind, a name already taken
gets Finder's " copy" name, and a source that is itself a link is refused, as
is one whose name is longer than 240 characters, which a copy never shortens.
`chat handoff --file` and an Automation's `files` step copy the same way.
`connected-folders create`
and `connected-folders register` grant the same runtime authorization as the
window's actions. Content-bearing Chat and agent-preference reads
(`chat status|result`, `chats list`, `connected-folders worker show`) belong
to the act lane, so the read lane carries no Chat text or results. When the interactive
app is not running, act commands fail fast with "Open AmpleFile…" and exit
code 6. On macOS, local CLI errors with `--json` also use stderr for a single
`{"ok":false,"error":{"code":"…","message":"…"}}` document. A usage error
is `usage` (exit 2), a missing act token, an app that could not start, and
an app that exited before answering are `unavailable` (exit 6),
and a wait timeout is `timeout` (exit 7 for a command wait, 124 for
the shim's transport wait). A malformed or incompatible app reply is
`protocolError` (exit 8). Other local failures exit 1 with `failure`.

Deleting a Worker Chat moves its portable transcript into Recently Deleted
and records the Connected Folder, Chat, and Recently Deleted entry identities
in its receipt.

### Following an act after the wait ends

Every act has a request id, and its receipts are journaled under that id. A
caller that stops waiting (a shell timeout, a lost connection, a killed
process) does not stop the act: the desktop host claims a request on arrival
and can still run it after the shim is gone, as late as the five-minute
freshness window allows behind other commands in its queue. So the caller
names the id: every act command takes `--request-id <uuid>` (`uuidgen` makes
one), and the host journals the act under it. Without the flag, the act's id
is the request's own. The top-level `receiptId` JSON field or the terminal's
`Receipt` line identifies the journal entry for a success, an accepted act
that failed, or a refusal recorded by the host. Supply the id in advance if a timeout could cut off the response.

The id names the act, not the request file. The shim checks it, lowercases
it, and leaves it in argv, where the host reads it, whichever shim sent it.
Every try still travels as a request file of its own, with its own random id
and its own answer, which the shim removes once it has read it. So a caller
only ever reads the answer the host decided for the request it sent, never
one decided for another caller or an earlier try.

`amplefile receipts show --id <request-id>` reads what became of it, from the
receipt journals and from what the host still holds:

| `state` | Meaning |
|---|---|
| `queued` | The host holds the request (its file waits to be claimed, or it waits in line) and has not started it. By `decideBy` it will have run or been refused. |
| `accepted` | It started. `running` says whether the host is still on it; `false` means it was interrupted or its outcome could not be written, so check what it changes before running it again. An act the window or the popover started reports `running: null`. |
| `ok`, `error` | It ran; `receipt` is its outcome receipt. |
| `rejected` | It was refused without running: the app's token did not match, it waited too long in line, or its `--parent-task` was no longer active. Nothing changed. |
| `not_found` | No receipt and nothing held under the id, so it never ran. `journalSince` says how far back the journals are known to reach once one has rotated. |

Every act journals `accepted` before it runs, so an id without one never ran.
The read runs beside the host's serial queue, as `jobs output` and
`chat compact` do, because it is usually asked while the act it names still
waits in that queue. It journals itself in `act-reads.jsonl`.

The same id also makes a retry safe, because the host decides each try on
its own against the journal. A try under an id that never ran (`rejected`, or
refused before it was journaled, such as a usage error) runs. A try under an
id that already ran, for the same command or any other, is refused with exit
5 and told what the id ran and how it ended; it is never run again and never
handed that run's output. Two callers waiting under one id at once each get
an answer: one runs the act, and the other is refused the same way. That
refusal reaches as far back as the journals still hold the id's `accepted`
line: at least the five-minute freshness window, and in practice the last 8
to 16 MB of act receipts, which `journalSince` reports. A retry under an id
older than that runs again. Every new command needs a new id. `chat wait`,
`agent wait`, and `automations wait` refuse `--request-id`, because they run
in the shim and each of their polls is a read of its own. The shim gives the app
up to ten seconds to claim a request. A shorter configured timeout also shortens
that wait. Once claimed, the request has the rest of its configured deadline.
When the shim's own wait (`AMPLEFILE_CLI_TIMEOUT_MS`) runs out, it exits 124 and names
the act's id with the `receipts show` command that answers for it.

## The AmpleFile Agent conversation

`amplefile agent …` talks to the AmpleFile Agent. It reuses the same
acceptance path, engine, kernel task records, and task-scoped outcome
semantics as Connected Folder Chats, under the scope id `amplefile-agent`
instead of a Connected Folder id. Its transcript lives under the app
profile's `management/` root: it describes this computer's registry, so it is
not portable Connected Folder data. Its Chat runs in that root, and
AmpleFile sends its standing instructions with the Chat itself, as it does a
Worker's, so every harness is told the same thing; AmpleFile writes no
instruction files there. It gets no user Connected Folder's project
configuration and no History checkpoints (History belongs to Connected
Folders).

If AmpleFile cannot prepare that root as a safe app-owned folder, ordinary
Connected Folders and the window may still start, but AmpleFile Agent
commands fail closed until it can; AmpleFile never runs this full-trust scope as an unidentified, uninstructed
agent.

Its authority, precisely: the AmpleFile Agent is **full trust, taught rather
than caged**. Like every agent in AmpleFile it keeps its harness's ordinary
file and shell tools, which accept absolute paths anywhere this user
can reach. Its instructions teach it to prefer the `amplefile` read and act
commands for anything that touches Connected Folders, because those carry the
restore points, receipts, and conflict rules. That preference
is instruction, not an enforced boundary.

Without `--conversation`, agent commands target the most recent active
AmpleFile Agent Chat, `agent send` creates it on first use, and `--new`
starts another thread. Use `agent status --task <id>` to follow an AmpleFile Agent turn. The popover offers the same choice as **New Chat**: the
view becomes a clean slate at once, the first send creates the new
machine-local transcript, and the previous transcript stays saved. A person
can rename or delete an idle AmpleFile Agent Chat there; deletion moves its
transcript into Recently Deleted under its Chat title, and restoring it keeps
that Chat identity. Running, compacting, or unsettled Chats refuse deletion.

### Attachments, request lineage, and the popover

`agent send --attach <path-or-link>` (repeatable, at most 16) attaches
**references, not copies**: absolute or working-directory-relative file and
folder paths, or http(s) links. A Connected Folder Chat stages dropped
material inside the Connected Folder because its transcripts travel with the
folder; the AmpleFile Agent's transcript is machine-local, so its attachments
carry absolute paths, missing sources are refused at send time, and the only
copy in the flow is the restore-pointed `files add` into a destination
Connected Folder. Readable files are inlined into the turn within the shared
context budget; folders, binaries, and oversized files stay path-only
references; links arrive as a typed list, never as fake files. The typed
references persist on the user message, and `--attach` rides in ordinary act
argv.

Every accepted AmpleFile Agent turn is a **request**. Its hidden turn context
supplies that request's task id and, like every Worker turn's, the host's
local time, time zone, and platform. Its instructions require
`--parent-task <id>` on `chat.send`, `files.add`, `connected-folders.create`,
and `connected-folders.register`. The act host checks that the named parent
is active before journaling or running the action; attributed actions become
the request's action trail, delegated turns become its children, and act
receipts gain the same `parentTaskId`. An unrelated CLI action is therefore
never credited merely because an AmpleFile Agent turn happens to be running,
and concurrent AmpleFile Agent turns stay unambiguous. This is lineage, not
caller authentication.

`agent status --task` reports a `request` object beside the turn:
per-attachment **dispositions** computed from recorded actions (`placed`,
`registered`, or honestly `unrecorded`), recorded actions with restore-point
ids, child turns with their own states, the reply, and a **phase**:
`working`, `needs_you` (an open question, or a reply whose final line asks
one), `handed_off` (the AmpleFile Agent turn finished but a delegated
Connected Folder turn still runs), `done`, `failed`, or `stopped`. The
record's own `state` travels beside the phase (`partial` reads as `done`
there), with the request id, root id, kind, and
bounded question and result references. Done requires the AmpleFile Agent
turn and every child to succeed; a failed or lost child fails the request,
and an aborted child or an accepted request-level Stop stays stopped. A
popover reply to `needs_you` joins the same request as a further turn,
carrying the prior attachments and action trail without replaying them into
model context, and it is recorded as the answer to any open question waiting
on the person. `agent stop --task` aborts the AmpleFile Agent turn and every
turn still running under that request, withdraws its open questions, and
names each turn it touched.

The **menu-bar popover** talks to the `/api/amplefile-agent/*` local API
routes (send with attachments, summary, request status, request stop,
transcript, per-conversation runtime and reasoning-level changes, and the
event stream) through the same acceptance path, conflict rules, and kernel
task records as every other surface. It is a separate window. Its transcript
is a compact conversation: the person's messages are colored bubbles on the
right, agent replies are unboxed on the left, and there are no speaker labels
or divider lines. It follows streamed text while pinned near the bottom but
respects deliberate scrollback. The header shows the current Chat title with
**Chats** and **New Chat**. The stream renders replay-safe
`turn_snapshot`, incremental `assistant_delta`, and final
`assistant_message` text in place; when the request settles, the persisted
transcript replaces that projection. **Model for Next Message** offers the
AmpleFile Agent's models and their supported reasoning levels. **Model Settings**
opens **Settings → AI Models** at its row. Before the first send a reasoning
level is saved with the model choice. A level set in an existing Chat holds
for that Chat until the app restarts. While a request runs, the send action
becomes **Stop**. **Steer** (Return) sends text to the displayed turn.
A draft with references or addressed Workers stays in the composer for the
next send. Progress appears with the steps and stays visible if the turn ends
without a final answer. Dropping on the menu-bar icon
stages bounded references, and dragging over the popover turns its whole
surface into the drop target; neither sends anything. Its sandboxed renderer
has a dedicated preload exposing only the local API session, dropped-file
path resolution, hide and show of the main window, opening AI Models settings
(`openAiModelsSettings`), and window-material actions.

The authenticated renderer lists saved AmpleFile Agent Chats at
`GET /api/amplefile-agent/conversations` and pins
`GET /api/amplefile-agent/summary?conversationId=<id>` to a selected Chat. The
transcript and latest request always come from that same id. The popover asks
for the summary with `view=popover`. The response includes the Chat list and
the selected transcript’s revision. Reply text comes from the transcript.
While visible, the popover fetches it when the selected Chat or its revision
changes. Showing the popover again refreshes the summary and picks up work
that settled while it was hidden.

A Worker Chat reads its transcript at
`GET /api/connected-folders/:connectedFolderId/conversations/:conversationId`,
which carries the same `transcriptRevision`. A read that offers the revision
it already shows (`?revision=<revision>`) is answered `{ unchanged: true }`
instead of the whole transcript, so a reconnect, a tab brought to the front,
or a turn start with nothing new costs one file check.

The AmpleFile Agent has one machine-local provider and model preference,
separate from every Connected Folder's. Settings → AI Models shows it in the
**AmpleFile Agent** row, following the default until it is given its own. Each registered Connected Folder may also keep
bounded machine-local **Worker instructions**, keyed by its portable identity
and carried in the Chat's standing instructions without changing portable
`.amplefile/` content. Saving them never waits on or interrupts work: idle Chats
pick them up at once, and a Chat that is mid-turn or compacting, including
the Worker that saved them, picks them up as soon as that work ends. Image-provider
API keys are machine-wide and kept in AmpleFile's own credential store; each AI
agent app keeps its own sign-in.

## Durable requests, questions, and continuation

[The collaboration contract](collaboration-contract.md) makes the request an
owned record. Every accepted turn (AmpleFile Agent, Connected Folder, CLI, or
Automation hop) joins one. An AmpleFile Agent turn creates a root;
`chat send --parent-task` creates a child under it; a Connected Folder turn
with no parent is its own root; a person's reply to a request waiting on
their answer joins that record. Records live under the state root's
`requests/` directory, survive restart, and are never replayed: after the
turn journal repairs itself at startup, every request still believed live is
reconciled against it, settled, and stamped as recovered so nothing continues
it. Settled request graphs are kept for 30 days. Transcripts and act receipts
are the long-lived content records, while the bounded machine-local turn
journal keeps acceptance identity, stream checkpoints, and recent terminal
outcomes.

A **request** carries its id, kind (`agent`, `connected-folder`,
`automation`, or `cli`), root id, parent task id, owner (a conversation id,
plus the Connected Folder id for Connected Folder work), initiating surface,
created-at, state, its turns, child request ids, question ids, results,
rolled-up usage, the assignment text, attachment references, and the
attributed action trail. Its state comes from one vocabulary: `working`,
`waiting`, `handed_off`, `done`, `partial`, `failed`, `stopped`. A
**question** carries its id, request id, task id, respondent (`person` or
`parent`), text, optional suggested choices (`--option`), asked-at, state
(`open`, `answered`, `cancelled`), the answer and answered-at, and the
continuation task id. A **result** is the envelope: `summary`, optional
`data`, optional `files` as Connected Folder–relative paths with a
fingerprint and size, and an `outcome` of `succeeded`, `partial`, or
`failed`, plus its task id, recorded-at, and receipt id.

`requests list` and `requests show --request <id>` read that graph. Like
`recently-deleted` and `automations` they sit above Connected Folders and
refuse `--connected-folder`. The graph carries every Connected Folder's
results and the AmpleFile Agent's own assignment text, so a caller whose
directory resolves to a registered Connected Folder (a Worker, or a harness
working inside one) is refused by name; a Connected Folder follows its own
work with `chat status`, `chat wait`, and `chat report`.

The four collaboration verbs refuse rather than gate. A `--task` must name
the caller's own turn. `chat ask --to parent` on a root with no parent goes
to the person, and `--to person` is the default; the asking turn ends rather
than suspending, and its request reads `waiting`. `chat answer` delivers
exactly one answer and starts exactly one linked continuation turn in the
same Chat; a second answer, a cancelled question, a stopped request, an
answer from a Connected Folder that does not own the question, and a busy
Chat are each refused by name. `chat handoff` copies the named files through
the same additive, restore-pointed path as `files add`, starts the
destination Chat through the ordinary acceptance path, and links it as a
child of the caller's root so its report flows back there. Delivery is the
host's job throughout: no AmpleFile Agent model turn is needed to move a
report, an answer, or a handoff.

Waiting is a host state. `chat wait` and `agent wait` settle when the
followed turn reaches a terminal state **or** when its task is waiting on an
answer, and say which; a waiting settle exits 0 and prints the status
document. A live harness question leaves the collaboration record working and has no collaboration question id. A parent
turn never blocks on a child that is waiting for input: it finishes and
reports the request as `waiting`. When the owning Chat is idle, its children
have settled, and selected child results have not been delivered, the host
composes one deterministic follow-up turn in that conversation: a
`system`-actor turn joined to the root, naming each settled child, its
outcome, the files it chose, and any question still open beneath it.
Delivered child turns are recorded so a result is not delivered twice. A
child result the parent's still-running turn reads with `chat result` or
`agent result` counts as delivered too, and a status read that shows a
child waiting only on the person's answer (the last step of `chat wait`
either way) records those questions as seen, so a child turn whose only
news is those questions gets no follow-up turn, while a report it files
afterward still does. Both count only when the read names that turn with
`--parent-task`:
`chat status`, `chat result`, `agent status`, and `agent result` accept it,
and `chat wait` and `agent wait` pass it on to the reads they make. A read
without it, or naming another turn, records nothing. A child waiting on a
question for its parent still gets the follow-up turn, where the parent
answers it.
Continuations never follow a root Stop, a configured spending-cap failure, or
a restart, and a person can turn them off in Settings → Automations → Limits.
Compaction cleanup reevaluates deliveries the Chat deferred, including when
compaction fails. Synthesis uses the latest child turn's selected report and
files, or its failure or no-report status; older successes stay historical,
and partial or failed graph outcomes take precedence.

File deletion and Connected Folder removal use the same reservation against
active turns, compaction, and Automation file work, in the window and on the
CLI. Unfinished requests, waiting questions, and accepted continuations also
refuse deletion; after Stop, accepted turns must drain first. Deleting a
managed parent requires disconnecting nested Connected Folders first. A
refused delete changes no content and creates no safety checkpoint. See
[Recently Deleted](act-ledger.md#recently-deleted) for interrupted folder
and History moves.

Only the assignment text, answer text, released report summaries, and copied
files ever enter a Connected Folder Chat. The request graph itself, other
Connected Folders' results, and the AmpleFile Agent's transcript stay above
Connected Folders.

Requests have no lifetime, child-count, delegation-depth, or
continuation-count quota. One Chat runs one turn or compaction at a time;
different Chats and Connected Folders, including AmpleFile Agent Chats, can
run at the same time. Delegated children have no separate slot limit or
waiting queue.

Settings → Automations → Limits (`src/shared/amplefile-limits.ts`) shows the
request transport bounds, the optional spending budget, and retention:

| Limit | Default | On hit |
|---|---|---|
| Provider budget per root | unlimited (a host may set a cap) | request `failed`, names the cap |
| Question text | 4 MiB | the write is refused before it is recorded |
| Answer text | 4 MiB | the write is refused before it is recorded |
| Result summary | 4 MiB | the write is refused before it is recorded |
| Result data | 16 MiB | the write is refused before it is recorded |

Structured details are validated against the declared schema when there is
one. Long text rides `--summary-file`, `--question-file`, and
`--answer-file`. Named result files have no separate count quota; the
transport envelope still has its byte bound.

Engine delegates share their owning Chat’s working folder. `requests list --json`
adds `delegatedChildren` to each root that has them. `requests show --request <request-id> --json` includes an `engineChild` on each delegated request. Its task and thread
ids identify the assignment, including later assignments in the same thread.
The owner names the Chat. The id in `turns[].taskId` names the AmpleFile task
for request commands such as `agent stop --task`. The record also carries the
harness, model, status and a result summary. The Chat
opens the child transcript and pending runtime questions on this Mac.
See [delegation inside a Chat](collaboration-contract.md#delegation-inside-a-chat).

### Work presentation for trusted surfaces

`src/shared/request-presentation.ts` defines the version-1 work view. It
projects one request and its linked descendants into labels, available
actions, exact person questions, and selected results with file references
owned by their Connected Folder. It contains no sibling transcripts or
general request-graph access. Questions are shown four at a time, with the
remaining count; answering reveals the next ones.

The authenticated local API reads it through
`GET /api/connected-folders/:connectedFolderId/conversations/:conversationId/work`,
`GET /api/amplefile-agent/conversations/:conversationId/work`, and
`GET /api/tasks/:taskId/work`. A Chat re-reads its work every two seconds
only while that work is working, waiting on an answer, or handed off and the
Chat is shown; otherwise control hints, focus, visibility, and a 45-second
safety read keep it current, and a Chat brought to the front reads at once.
Reading less never touches the turn: a reply in a tab behind keeps running.
Journaled
`POST /api/requests/:requestId/answer|stop|continue` uses the shared answer,
Stop, and turn-admission paths. Answers carry `questionId` and `answer`;
explicit continuations carry a stable `deliveryId`. A lost-response retry
acknowledges the accepted answer or turn rather than starting another one. A
continuation carries the selected child reports and records their delivery
before prompting. See
[Collaboration experience](collaboration-experience.md) for rendering,
recovery, keyboard, and privacy behavior.

[Worker tools](worker-tools.md) documents the structured collaboration
adapters, `chat ask --asynchronous`, `jobs start --interactive|--service`,
`jobs input`, and `worktrees manage`. These use this facade and explicit
Connected Folder and task lineage. Answer as soon as `chat wait` or
`agent wait` reports a question. If the asking turn is still finishing, the
answer returns `continuation: null` and `queued: true`. The Chat starts the
question's one continuation once the asking turn finishes. Asynchronous
questions can also queue their answers behind other work in the Chat.

### Observed turn files

The optional `fileChanges` field in `amplefile.turn.v1` records full pre- and
post-turn History checkpoint ids and at most 64 changed or new file paths,
hashes, and sizes. It contains no file bytes and is admitted only on terminal
turns. AmpleFile Agent requests project at most 12 currently visible
child-file paths. The request trail is bounded by the same per-request limits
and 30-day retention as the rest of the record; turn metadata alone does not
reconstruct a request that retention removed.

## Bounded History review and durable turn evidence

`history read --connected-folder <id> --path <relative-file> --checkpoint <id> --json`
reads a selected saved file.
`history diff --connected-folder <id> --path <relative-file> --from-checkpoint <id> [--to-checkpoint <id>] --json`
compares two saved versions, or compares with the current file when the
second checkpoint is omitted. Both are authenticated act-lane reads with
metadata-only receipts. Local GET routes at
`/api/connected-folders/:id/history/read` and
`/api/connected-folders/:id/history/diff` take `path` plus `checkpointId` or
`fromCheckpointId`/`toCheckpointId` and call the same `history-review.ts`
service.

The service checks that the checkpoint belongs to the selected Connected
Folder and that the relative path is exact before opening an object. It
refuses internal paths, symlink traversal, and paths that belong to nested
Connected Folders. Read results distinguish text, binary, too-large, absent,
uncaptured, and unavailable content. Saved digests are verified against the
bytes read; `hashVerified: false` marks metadata that was not reverified.
Current reads carry `observedAt` and refuse detected changes during reading;
they are not transactional filesystem snapshots. Review never captures,
restores, or edits files. Interval differences do not attribute edits to a
Worker.

Each version-1 result states its complete-file budgets: 4 MiB per complete
text observation (and per read page), 4 MiB of difference output, 200,000
lines, 64 KiB per line, and sixteen million diff work cells. Unsupported or
incomplete comparison stays explicit in JSON and human output. Connected
Folder History and file Version History offer the same read-only comparison,
including coverage explanations and available saved and current text.
Version History stays with the file and Connected Folder it opened for.
**Compare** opens the selected version against the current
file. Choose another saved version to compare two snapshots. **Back to Versions**
or Escape returns focus to the selected version’s Compare button.

Search and History retrieval budgets are per call, with explicit
continuation. `history list` and `history versions` accept `--limit`
(1–1,000) and `--cursor`; their arrays come with `total`, `sourceVersion`,
and `nextCursor`. Pass `nextCursor` with the same selection until it is null.
A changed retained ledger or a cursor from another selection is refused
instead of silently moving the page boundary. The matching checkpoint and
file-version GET routes accept `limit` and `cursor`.

For a large saved UTF-8 file, use
`history read --connected-folder <id> --path <file> --checkpoint <id> --offset-bytes 0 --length-bytes 65536 --json`.
The `range` field contains text, actual byte offset and length,
`totalBytes`, `hashSha256`, `hashVerified`, and `nextOffsetBytes`. Repeat
with that next offset and `--expected-sha256 <hash>` until the next offset is
null. Each call streams and verifies the whole checkpoint-owned object with
fixed buffers before releasing any selected text, so corruption outside the
requested range is caught. Ranges keep UTF-8 character boundaries; offsets
inside a character are refused. `range.complete` means the one returned range
covers the whole file. `observation.text` always means complete content; a
large observation can be `too_large` while its separate range is available.
HTTP uses `offsetBytes`, `lengthBytes`, and `expectedSha256`. Binary and
uncaptured content stay explicit.

`search --connected-folder <id> --query <text> [--scope files|chats|all] [--path <file-or-folder>] [--limit <n>] [--cursor <cursor>] --json`
matches a case-insensitive substring in names and streams ordinary text
files regardless of size. It reads UTF-8 and identifiable UTF-16 in either byte order. The cursor keeps byte offsets, including for multi-byte characters. `path` narrows the file portion. Repeat the same
selection with `nextCursor` until it is null to find every match: each page
is bounded, and the cursor carries both walks on from where the page stopped.

`names` comes from a walk of file metadata, depth first and by name, that
visits up to 20,000 eligible entries and returns up to 500 matches per page,
ahead of that page's text. Later pages continue it, and no name is returned
twice. Matches carry `path`, `name`, and `kind`. Matching symbolic links
include the listing's `link` detail. The walk skips link targets, ignored
items, nested Connected Folders, Office lock files, and internal metadata.

`files` contains text line matches and `chats` contains Chat matches.
Their page budgets are 200 matches by default (`--limit`), 5,000 visited
entries or files, 8 MiB of file or transcript scanning, and 512 KiB of match payload.
A page can advance without returning a match. Chat search reads transcripts
in id order, first to identify authored Chats and their saved titles, then to
find messages. A JSONL record spanning pages is decoded when its end is found.
A record over 16 MiB counts as unreadable, and the search continues with the next record.

Search reflects live observations. A folder resumes by name after the last
entry a page finished, so items added or removed between pages never end the
search; an item added behind that point is not seen. A folder removed,
replaced, or turned into a link since a page entered it, a file that changed
partway through its scan, and a Chat removed or rewritten since, are
skipped: the text and Chat search counts each in `coverage.changed`, and the
name walk leaves `coverage.names.complete` false. Neither walk follows a link.
`coverage.names` reports this page's name-walk entry count and whether the
whole walk has finished with nothing unreadable or changed (`null` in
Chats-only scope). `coverage.textComplete` reports whether the file text and
Chat search reached its end without unreadable or changed content.
`coverage.complete` covers both walks, and `truncated` is its inverse. Text
coverage counters describe each page, including excluded roots and skipped
entries. Cursors bind the query, selection, ignore rules, and nested
Connected Folders (another search's cursor is refused with a conflict), and
expire on host restart. Local Search GET uses `q`, `scope`, `path`, `limit`,
and `cursor` with the same service and request cancellation.

`search … --ranked` also asks the Connected Folder's index
([the index and ranked search](index-and-recall.md)) and adds one field to
the first page, `ranked`: `hits` ranked by words and meaning, each with its
path (or Chat conversation, message, and role), `location`, a bounded
`excerpt`, `score`, `reasons`, `sha256`, `indexedAt`, and `fresh`, plus
`coverage` saying what is indexed, which embedder ranked, and what is not
covered yet. `--limit` also caps the ranked hits (default 10, at most 50);
`--path` and `--scope` narrow them. Every other field keeps its meaning, and
continuation pages carry no `ranked`. A stale hit (`fresh: false`) means the
file changed since it was indexed: read the file itself. Indexing and
embedding happen on this computer. Local Search GET takes `ranked=1` and
`rankedLimit` for the same result, and `GET /api/connected-folders/:id/index`
reports the index's status.

`search --everywhere --ranked --query <text> [--scope files|chats|all] [--limit <n>] --json`
is the one search that names no Connected Folder: it asks every registered
Connected Folder's index at once and returns `{ everywhere, scope, query,
ranked }`, where `ranked.groups` holds the merged best hits grouped by
Connected Folder (each with `id`, `name`, `connectedFolderRoot`, and
`rolePurpose`), best first. `ranked.notIndexed` lists enabled folders asked to
build their first index. When Smart Search is off for individual folders,
`ranked.disabledFolders` names them and `ranked.coverage.folders.disabled`
gives their count. `ranked.leftOut.workingCopies` counts
managed Git working copies, which are never searched. It is the command form
of the AmpleFile Agent's own `recall` tool (scope `everywhere`), for shell
agents outside AmpleFile: the Agent itself calls the tool, whose other scopes
are one Connected Folder by id or name and `my-chats`, its own earlier Chats,
indexed in machine-local state beside its transcripts and never in a
Connected Folder ([recall for the AmpleFile Agent](index-and-recall.md#recall-for-the-amplefile-agent)).
Either way the Agent finds which Worker knows about something, then hands the
work there. `--everywhere` without `--ranked`, or with `--connected-folder`,
`--path`, or `--cursor`, is a usage error; every other Connected
Folder–scoped rule of the act lane is unchanged. Its receipt names no
Connected Folder, like the `agent`, `requests`, and `receipts` families, and
records the scope and `everywhere`, never the query
([everywhere search](index-and-recall.md#everywhere-search)).

A Connected Folder turn's hidden context includes the actual pre-turn History
capture: checkpoint id (including deduplicated reuse), captured file count,
and skipped counts by reason, or an unavailable status. It does not claim
skipped bytes are backed up. AmpleFile Agent turns do not imply a checkpoint
covers arbitrary external files or every Connected Folder. The instructions
distinguish ordinary content work from managed product operations,
and keep explicit History saves for useful intermediate milestones.

Turn-store retention applies a 1,000-record default to recent terminal
records; all accepted and running records stay through replay and
compaction. The transient `TurnCheckpointWriter` owns batching and draining
stream writes, including task-id fencing and shutdown, while the turn store
owns durable records.

Optional `assistantPresentation` on saved assistant messages records at most
256 native segment boundaries as UTF-16 offsets into the unchanged `content`,
classified as progress, final, or command. A successful native stop without
tool calls can mark a final segment; stopped or incomplete turns keep
progress, and malformed metadata is ignored. Selected native edit evidence is
described in
[the feedback contract](tool-feedback.md#selected-edit-evidence-and-presentation).

## Desktop handoff

The public command does not run Electron as Node; the `RunAsNode` fuse stays
disabled. It uses a bounded protocol-v1 file handoff instead:

1. The shim writes an atomic UUID-named request under the owning app's
   profile, with the arguments, current working directory, protocol version,
   and timestamp. Each try has its own random id; an act command's own
   `--request-id` travels in its arguments. An installed production app uses
   `~/Library/Application Support/AmpleFile/cli/requests`, and the separately
   identified local smoke app uses its own product directory. Packaged child
   commands receive that exact root through the CLI-only
   `AMPLEFILE_CLI_STATE_DIR`; desktop state selection never reads it.
2. It starts or contacts the exact installed app executable with that request
   id. Electron's single-instance handoff routes the request to the running
   desktop host when the app is already open. That launch loads only the
   desktop entry (`desktop/src/bootstrap.ts` and `desktop/src/early-launch.ts`),
   which takes the single-instance lock and exits once it has handed the id
   over; only a process that holds the lock loads the rest of the app. The
   executable gets none of the caller's standard streams, as from the Dock:
   it may be the app itself, printing its own diagnostics and running on
   after the command returns, so the command's output is the response's
   alone and the caller's streams close when the shim exits. A launch that
   hands the id over exits 0, and the shim waits on. One that exits non-zero
   or is stopped by a signal before an answer arrives ends the wait at once
   with `unavailable` (exit 6), naming the status; for an act it also names
   `receipts show --id`, since the act may have run. A host that cannot start
   answers each request it was handed with `AmpleFile could not start:
   <reason>` (exit 6), then exits non-zero.
3. The desktop host claims the request on arrival, executes it through
   `AmpleFileCliKernelAdapter` or the act executor in one serial queue, and
   atomically writes stdout, stderr, structured result, and exit code under
   `responses`. No command holds that queue while it waits on agent work,
   because agent work uses the same command: `chat send` and
   `automations run` return as soon as the turn or run is accepted, and
   `chat wait`, `agent wait`, and `automations wait` wait in the shim by
   repeating a quick status read. `jobs output` and `chat compact`, which can
   take minutes and are fenced by their own services, run beside that queue
   so they never stall other commands; so does `receipts show`, which answers
   about acts still waiting in it. An act that reaches the front of the queue more
   than five minutes after the shim created it is refused without running
   and journaled as `rejected`, so a caller that gave up never sees it land
   late.
4. The shim returns that output and removes its request and response files.
   When a command is stopped before it reads its response, AmpleFile removes
   the response once it is five minutes old, if it is running then, whether
   or not it has restarted in between, or else when it next starts. The
   broker also removes stale bounded files during initialization.

A CLI-only launch can start the host, process its queue, and
exit without showing the window. If the window is already open, the command
uses the same kernel and live task registry. A headless request coexists with
the running single-instance app, returns bounded stdout, stderr, and exit
status, and never opens or steals focus from the window.

The broker refuses unsafe roots, symbolic-link or non-regular request files,
path escapes, oversized payloads, stale timestamps, future clock skew,
duplicate claims, and unsupported fields. These checks make the handoff
bounded; they do not authenticate the caller.

## Security boundary

The CLI directory is a same-user coordination channel, not a public API or
authenticated caller boundary. Another process running as the same user may
be able to submit requests and read the resulting local metadata. Protocol v1
therefore stays read-only; mutations are never added to it.

The act lane is the separately versioned write surface
(`src/local/cli/act-protocol.ts`, protocol version 3), in the smallest form
that is honest for a personal, local product:

- **Per-launch request authentication.** The interactive app mints a random
  act token every run, writes it to `cli/act-token.json` (mode 0600), and
  removes it on shutdown. Shims attach the token to each act request; the
  desktop host compares it in constant time. On a single-account Mac the OS
  user is the principal: the token binds requests to *this app run* and keeps
  stale or crash-residue requests inert; it does not pretend to distinguish
  same-user callers. An older shim is refused with the typed version error.
- **Freshness and at-most-once execution.** Act requests reuse the broker's
  bounded, atomic, freshness-checked claim path; a pending request id returns
  its recorded response, and after the shim cleans up, the journal's
  `accepted` records refuse a duplicated id outright. The broker refuses
  requests older than its freshness window, and journal rotation holds
  entries at least that long, so for one request file the two compose into a
  durable at-most-once guarantee. The host reads the journal once, keeps the
  accepted ids in memory, cuts an unfinished final line at startup, and
  refuses acts while an unreadable line could still name a request file the
  broker would accept. A caller may name an act's id with `--request-id`,
  which the host reads from argv and journals the act under. A retry under
  that id is a new request file with a new creation time, so the freshness
  window no longer bounds it: it is refused, never run twice, for as long as
  the journals still hold the id's `accepted` line, and an id whose line has
  rotated out, or sits in an unreadable line past that line's window, runs
  again. `receipts show` reports how far back the journals
  reach as `journalSince`.
- **Explicit scope.** Every act command names its Connected Folder; writes
  never resolve from the working directory. Chat commands also name their
  conversation or task.
- **Journal-first receipts.** Every authorized act command appends an
  `accepted` line to `cli/receipts/act.jsonl` **before** its mutation runs
  (an unwritable journal refuses the command) and a terminal `ok` or `error`
  line after. Status, list, show, and overview reads journal the same pair
  in `cli/receipts/act-reads.jsonl` instead, so a `chat wait` poll never
  crowds real acts out of the journal or the overview. `receipts show`
  reads one request id's lines back from both journals, and journals itself
  with the reads. Receipts record the
  initiating surface (`cli`, `popover`,
  `main-window`) and typed undo references, including Recently Deleted entry
  ids: identifiers and digests only, never content. A crash can separate the
  pair, but an applied action can never be missing its `accepted` trace; a
  missing terminal record is itself the honest signal that the outcome was
  interrupted.
- **Existing domain checks.** Act execution goes through an in-process facade
  the interactive local API exposes, reusing the same route internals as the
  window: the Connected Folder registry, the active-work reservation,
  turn-conflict refusal, History checkpoints, and kernel task records.
  Without the running app there is no facade and nothing changes. Errors
  keep the window's meaning: a name another item already has is a conflict
  (exit 5), a disk refusal (locked, no permission, no room) reads as the
  window says it, naming the item but never its full path, and any other
  failed system call is a plain failure that names only its error code.
- **Prepared acts.** Standing-power and destruction acts
  prepare a fully pinned record, recheck every pin at effect time, consume it
  journal-first, and execute at most once through a fenced kernel task,
  immediately on the call that asks. There is no pending state, card, expiry,
  denial, or authority mode; failed and interrupted executions are never
  auto-retried; destruction is reversible through History or Recently
  Deleted. The act facade exposes no secret entry.

## Agent harness versus management CLI

The management CLI inspects and operates the running product.
`amplefile:drive` serves a different purpose: it starts the engine
`npm run engine:build` built and runs one real turn through the same local
API, tools, persistence, and event stream as the app, on the harness chosen
for the Chat.

```sh
npm run amplefile:drive -- --connected-folder-root /path/to/folder --prompt "Summarize the files in this Connected Folder"
npm run amplefile:drive -- --connected-folder-root /path/to/folder --prompt "..." --json
npm run amplefile:drive -- --connected-folder-id <id> --attach http://127.0.0.1:4327 --prompt "..."
```

Useful options include `--prompt-file`, repeatable `--context`,
`--conversation`, `--attach`, `--timeout`, `--json`, and
`--quiet`. In-process runs use temporary AmpleFile application state unless
`AMPLEFILE_STATE_DIR` is set, so image-provider keys saved there are the run's
own. The harness uses its own sign-in.

Use the CLI to assert management snapshots. Use `amplefile:drive` to test
actual agent behavior end to end.

`amplefile:appearance` is a third, inert development primitive. It creates
and validates a bounded Connected Folder appearance proposal that Codex or
Claude Code can hand to a person for import in the window. It does not
contact the running product or change state, so it is not a protocol-v1
command. See [Connected Folder customization](connected-folder-customization.md).

## Not provided

This layer does **not** provide:

- a headless act lane (act commands need the running app, where the turn
  runtime lives);
- Chat-scoped or individually revocable authorization beyond the per-launch
  act token;
- a tool-restricted or independently permissioned agent above Connected
  Folders beyond the full-trust, taught AmpleFile Agent;
- event subscriptions for all state changes;
- a verified registry that binds a Connected Folder–local service to a
  process AmpleFile launched.

New features of this kind should extend the kernel's read authority instead
of reaching around it.

## Implementation and verification map

| Area | Source | Primary tests |
|---|---|---|
| Versioned snapshots and context resolution | `src/local/amplefile-kernel.ts` | `tests/amplefile-kernel.test.ts` |
| Compact CLI projection | `src/local/amplefile-cli-adapter.ts` | `tests/amplefile-cli-adapter.test.ts` |
| Protocol, parsing, output, and exit codes | `src/local/cli/protocol.ts`, `src/local/cli/commands.ts` | `tests/amplefile-cli-protocol.test.ts` |
| Act request schema and envelope dispatch | `src/local/cli/act-protocol.ts` | `tests/amplefile-cli-act-protocol.test.ts` |
| Per-launch act token file | `src/local/cli/act-token.ts` | `tests/amplefile-cli-act-token.test.ts` |
| Act receipts | `src/local/cli/act-receipts.ts` | `tests/amplefile-cli-act-receipts.test.ts` |
| Act argv parsing and executor | `src/local/cli/act-commands.ts` | `tests/amplefile-cli-act-protocol.test.ts`, `tests/desktop-amplefile-cli-host.test.ts` |
| Act facade over route internals | `src/local/api/act-lane.ts`, `src/local/cli/act-facade.ts` | `tests/amplefile-act-facade.test.ts` |
| Atomic bounded file broker | `src/local/cli/broker.ts` | `tests/amplefile-cli-broker.test.ts` |
| Electron single-instance host | `desktop/src/bootstrap.ts`, `desktop/src/early-launch.ts`, `desktop/src/launch-arguments.ts`, `desktop/src/amplefile-cli-host.ts`, `desktop/src/main.ts` | `tests/desktop-amplefile-cli-host.test.ts`, `tests/desktop-startup.test.ts`, `tests/automation-run-cli-reentry.test.ts` |
| CLI shims and child-process PATH | `desktop/cli/`, `desktop/src/main.ts` | `tests/desktop-cli-packaging.test.ts`, `tests/desktop-cli-request-id.test.ts`, `tests/desktop-cli-automation-wait.test.ts`, `tests/desktop-cli-launch-output.test.ts`, `tests/desktop-cli-launch-failure.test.ts` |
| `--request-id` and `receipts show` | `src/local/cli/act-commands.ts`, `src/local/cli/act-receipts.ts`, `src/local/cli/broker.ts`, `desktop/cli/amplefile-cli.jxa.js` | `tests/amplefile-cli-receipts-show.test.ts`, `tests/amplefile-cli-act-receipts.test.ts`, `tests/desktop-amplefile-cli-host.test.ts`, `tests/desktop-cli-request-id.test.ts` |
| Real turn driver | `scripts/amplefile-drive.ts` | Run against the local API when an AI agent app is ready on this Mac. |
| Machine-wide Automation scheduling | `src/local/automations/amplefile-scheduler-service.ts` | `tests/amplefile-scheduler-service.test.ts` |
| Prepared acts | `src/local/prepared-acts.ts` | `tests/prepared-acts.test.ts`, `tests/amplefile-cli-act-receipts.test.ts` |
| Recently Deleted | `src/local/recently-deleted-store.ts` | `tests/amplefile-recently-deleted-store.test.ts`, `tests/amplefile-cli-recently-deleted-verbs.test.ts`, `tests/recently-deleted-settings.test.ts` |
| Durable requests | `src/local/requests/request-records.ts`, `src/local/requests/request-store.ts` | `tests/amplefile-request-store.test.ts`, `tests/agent-requests.test.ts`, `tests/amplefile-request-integration.test.ts` |
| Connected Folder turn context and operations guide | `src/local/agent/connected-folder-turn-context.ts`, `src/local/agent/connected-folder-operations-guide.ts` | `tests/connected-folder-turn-context.test.ts`, `tests/amplefile-agent-turn-context.test.ts` |
| Turn environment line and role preamble | `src/local/agent/turn-environment.ts`, `src/local/agent/role-preamble.ts` | `tests/turn-environment.test.ts`, `tests/engine-conversation-client.test.ts` |
| Report, ask, answer, handoff, waiting, and continuation | `src/local/cli/act-commands.ts`, `src/local/cli/act-facade.ts`, `src/local/api/act-lane.ts`, `src/local/api/request-records.ts`, `src/local/api/request-routes.ts` | `tests/amplefile-collaboration-verbs.test.ts`, `tests/collaboration-result-envelope.test.ts`, `tests/amplefile-collaboration-journeys.test.ts` |
| Why a turn failed, and the next turn's notice of it | `src/local/agent/turn-failure.ts`, `src/local/api/turn-run.ts`, `src/local/api/plain-file-error.ts` | `tests/turn-failure-visibility.test.ts` |
| Automation declarations, authoring guide, store, and executor | `src/local/automations/` | `tests/amplefile-automation-declarations.test.ts`, `tests/amplefile-automation-authoring-guide.test.ts`, `tests/amplefile-automation-store.test.ts`, `tests/amplefile-automation-service.test.ts` |
| Overview composition and seen markers | `src/local/overview.ts`, `src/local/overview-seen-store.ts` | `tests/amplefile-overview.test.ts`, `tests/amplefile-overview-seen-store.test.ts` |

See [Architecture](architecture.md) for the surrounding process boundaries,
[Product model](product-model.md) for the user-facing mental model, and
[macOS build lanes](macos-build.md) for packaging and release verification.
