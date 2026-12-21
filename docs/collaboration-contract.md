# Collaboration contract

A person asks the AmpleFile Agent or a Worker for an outcome. The AmpleFile
agent and the Workers of Connected Folders divide the work, hand each other
selected results, ask each other and the person questions, and continue
exactly once when an answer arrives. Any shell-capable agent on the CLI gets
the same verbs. None of them waits for approval.

Record and command names use `connected-folder`, `agent`, and `automation`.

The person-facing presentation is in [Collaboration experience](collaboration-experience.md):
request-wide progress and Stop, addressed questions, selected files, and explicit recovery
across Chats and the AmpleFile Agent.

[Worker tools](worker-tools.md) add typed adapters over these same verbs,
asynchronous questions whose answers queue behind active work, managed Git
working copies registered as ordinary Connected Folders, and turn-scoped
read-only helpers. A synchronous collaboration question ends its turn. An asynchronous question
reads working during its asking turn and waiting afterward; an accepted answer
starts its single continuation only when the Chat is idle.

In the native preview, the AmpleFile Agent's popover reads the same
request graph as a Worker Chat for questions, child outcomes and result
files. Work Progress in the AmpleFile Agent includes the Workers reached
through handoffs and each Worker's selected result files. A Worker's own
Chat shows only its immediate children and their selected files.
The placement trail also reads the Agent request's recorded file
and Connected Folder actions. Stop uses the popover's surface identity
and reports the turns it stopped or whether the work had already ended.

## The rules

- **Send readiness.** Worker and AmpleFile Agent messages from the window,
  popover, and CLI require a ready AI agent app before turn acceptance.
  The window keeps the draft. If the Engine cannot start, the refusal asks
  the person to quit and reopen AmpleFile, then reinstall it if the retry fails.
  If no AI agent app is ready, the window opens **Connect Your AI**. A refusal
  creates no user message, turn, or request. An Automation also checks every
  explicit model pin before starting any step, as described in [Automations](automations.md).
- **Durable requests.** Every accepted agent turn belongs to a machine-local
  request record. An AmpleFile Agent turn creates a root request; a
  `chat send --parent-task` creates a child request under it; a Connected
  Folder turn with no parent creates its own root. Records live under the state
  root (`requests/`), survive restart, are reconciled against the turn journal,
  and are never replayed. `agent status` reads its projection from this store.
  The Rust preview compacts the active request and question journals past
  8 MiB. Compaction keeps the latest readable record for each identity and
  drops lines that failed to parse.
  Turn acceptance, conflict rules, History checkpoints, and kernel task records
  stay where they are, and Connected Folder transcripts carry none of it.
- **Connected Folder turns get their own context.** Every Connected Folder
  turn's hidden context names its task id and request id and, when delegated,
  an opaque parent handle and the assignment text. A compact operations guide
  is appended to the system prompt the way Connected Folder instructions are.
  It describes the verbs below and the rule that cross–Connected Folder work
  goes through them. The AmpleFile Agent transcript, the Connected Folder
  registry, and unselected results from other Connected Folders never enter a
  Connected Folder turn. Nothing is written into the Connected Folder's folder;
  `.pi/` and `.amplefile/` are untouched.
- **Report, ask, answer, handoff.** Connected Folder–scoped collaboration verbs
  and the AmpleFile Agent's `agent ask|answer` are receipted and journal-first.
  `chat report` attaches a result envelope to the caller's task; `chat ask`
  records a question and puts the task in `waiting`; `chat answer` and
  `agent answer` durably reserve one answer delivery and start exactly one
  linked continuation turn; `chat handoff` asks the host to start a new Chat in
  another Connected Folder with a message and copies of named files. Delivery
  is host-side: no AmpleFile Agent model turn is needed to move a report, an
  answer, or a handoff. The person's free-text Chat reply is still a way to
  answer. Automations are the only unattended cross–Connected Folder work on a
  trigger.
- **Live questions in a Chat.** A Worker or the AmpleFile Agent can use its
  harness’s own question tool to ask the person. Its Chat shows **Question**
  and the fields and choices the harness supplied. **Send Answer** delivers
  all the answers to the running turn. An accepted answer is saved with that
  turn in the machine-local Engine record. Stop interrupts that turn. A request
  the Engine resolves, cancels, expires, or can no longer answer leaves the
  Chat. The collaboration record stays working. The turn journal keeps a
  marker while a live answer is due. If AmpleFile or the Engine restarts,
  the interrupted Chat says the question was not answered. Nothing replays.
- **Waiting is a host state.** `chat wait` and `agent wait` return when the
  followed task reaches a terminal state, has a live harness question, or reaches durable `waiting`, and say which. For a collaboration handoff, the parent
  turn finishes when a child is waiting for input; it
  reports the request as `waiting`. When an owning Chat is idle and its
  children have settled or asked questions, the host can start one
  continuation carrying undelivered direct-child reports. This applies to
  AmpleFile Agent, Connected Folder, CLI, and automation requests. Delivery is
  recorded by child turn identity, never inferred from relative settle times.
  A continuation belongs to an explicit request; a declared automation `agent`
  step is the only trigger-driven way into the AmpleFile Agent.
- **One result shape.** A result envelope is `summary` (text, at most 4 MiB),
  optional `data` (JSON, at most 16 MiB, validated against a schema when the
  request declared one), optional `files` (Connected Folder–relative paths with
  digest and size), and `outcome` (`succeeded`, `partial`, or `failed`).
  Reports, handoff outcomes, and automation chat hops all produce it. A turn's
  `fileChanges` metadata stays as evidence; a report's `files` are the
  deliverables the agent chose.

## Delegation inside a Chat

A Worker or the AmpleFile Agent can use the Engine’s `delegate_task` to run a child
on a specific Ready harness and model. It shares the parent’s working folder.
For work in another Connected Folder, use the existing collaboration verbs.

Before the Engine launches a delegate, the host records its assignment under the
exact parent task in `requests/`. Its owner is the portable Chat (or the
machine-local AmpleFile Agent Chat). The request has an AmpleFile turn task id
and keeps the Engine’s node and thread ids for observation and delivery.
A host reservation refusal leaves the Engine command id available for retry.
A new delegated assignment on an existing child
thread has its own task id. Nested delegation follows the same rule. The child
inherits its root’s Stop fence and request limits. Its reported usage joins the
root’s accounting. The provider budget counts reported dollar amounts across the
family. Claude Code contributes the measured increase in its SDK dollar meter;
a harness that reports only tokens leaves the cost unknown. `amplefile requests list --json` includes delegated children
under their roots. `requests show` exposes each child’s parent, engine thread and
task ids, harness, model, status and bounded result summary.

The Engine owns progress, delivery, steering and runtime questions within this
thread family. A delegate’s pending question appears in the child view, where
the person can answer it. The parent can also answer through the Engine. The host
keeps the turn and its Worker History capture open through child settlement
and the associated completion delivery. Stop reaches the active child work.
Startup reads recorded engine outcomes and marks unfinished work interrupted.
A recovered task never starts another provider turn on its own.

A harness-native subagent belongs to its provider turn. Its work appears in
the parent transcript and can be opened from its row. The request graph gives
a separate child record to each Engine delegation. The complete child
transcript and runtime answers stay in machine-local engine state.

## Connected Folders inside Connected Folders

A person may register Connected Folders inside another Connected Folder (a
repository and its packages). Each inner Connected Folder's Worker owns that
part of the parent's folder. Two rules come from the person's own acts, not
from the registry:

- **Nested Connected Folders.** A Connected Folder turn's hidden context lists
  the Connected Folders registered directly inside its own folder (id, name,
  path relative to it, and the Role each has, if any) and asks the Worker to
  route work by that Role and hand it off with `chat handoff` instead of
  editing it. The Role is what the nested Connected Folder says about itself
  for others to read (a one-line purpose and optionally what to ask it for,
  what it produces, and what it accepts; [Roles](product-model.md#roles)). A
  Connected Folder with no nested Connected Folders hears nothing extra. A Worker is told its own Role in its
  system prompt, right after its Worker instructions, and keeps it true with
  `connected-folders role set`.
- **Recall across nested Connected Folders.** A parent's Worker can ask the
  indexes of the Connected Folders nested anywhere inside its folder with
  `recall` and `scope: "tree"` ([the index](index-and-recall.md#recall-for-workers)).
  It gets bounded pointers grouped by owning folder: each folder's id, name,
  path, and Role purpose, and for each hit a path, location, why it matched,
  age, freshness, and an excerpt of at most 240 characters. It may then read
  the file a hit names. It cannot change anything there (writes still stop at
  the nested root, and changes go to that folder's Worker with
  `chat handoff`), and it never searches or reads a nested Worker's Chats,
  questions, or results. Managed Git working copies are not searched.
- **Addressed Workers.** When the person writes `@Name` in a message, the
  composer sends those Connected Folder ids as `addressedConnectedFolderIds`
  (at most eight, never the sender's own; an id that is not registered is
  dropped, and the ids stay out of the request digest so a retry still
  replays). The host resolves them to id and name in that turn's context only.
  A Connected Folder Worker hands each its part with `chat handoff`; the
  AmpleFile Agent sends each its part with `chat send --parent-task`. The
  `@Name` text stays ordinary message text. A message steered into a running
  turn carries no addressed Workers; the composer queues a message that
  mentions one until the turn ends.
- **Connected Folder operations.** A parent Connected Folder cannot delete,
  move, or rename a folder that holds a nested Connected Folder, or anything
  inside one; that content is changed from the nested Connected Folder itself.

The Connected Folder registry, the AmpleFile Agent's transcript, and other
Connected Folders' results still never enter a Connected Folder turn.
`amplefile connected-folders list --json` and the AmpleFile Agent turn's
registry snapshot carry `parentConnectedFolderId` for a nested Connected
Folder, so the AmpleFile Agent can split a request by owner, and each
Connected Folder's `rolePurpose` (when it has a Role), so it can route work to
the Worker whose purpose fits. To learn which Worker holds something, it
uses `amplefile search --everywhere --ranked`, which groups the best matches
of every Connected Folder's index by Connected Folder with its Role purpose,
then hands the work there.

## Host environment and role

- **Host environment.** Every Worker and AmpleFile Agent turn context opens
  with one host-owned line: the weekday and the host's local time in ISO 8601
  with its UTC offset, the IANA time zone, and the platform. The host reads it
  when the turn starts and sends it in the per-turn context, not the system
  prompt, so it stays current and the cached prompt prefix is unchanged. The
  AmpleFile Agent resolves absolute times for `at` Automations from it.
- **How the last turn ended.** When the Chat's previous turn ended without an
  answer — it failed, was stopped, or was cut off when AmpleFile closed — the
  next turn context says so in one host-owned line with the turn's recorded
  reason, plus the start of the reply it was writing (at most 1,500
  characters), so the model knows whatever its harness kept of that reply. After a turn that answered, nothing
  is said.
- **Why a turn failed.** A failed turn records its reason in fixed words that
  name the cause and what helps: the provider refused the model for this
  account, rejected the key, limited requests, rejected an image, rejected the
  request, could not be reached, ran out of credit, the conversation outgrew
  the model's context window, or the reply hit its length limit
  (`src/local/agent/turn-failure.ts`). The provider's own error text is never
  copied, since it can carry account data and a Chat's transcript travels with
  its Connected Folder. That reason is what `chat status`, `chat wait`,
  `chat result`, `requests show`, a parent's follow-up turn, and Automation
  receipts carry.
- **Role.** A Chat's standing instructions open with its role — this
  Connected Folder's Worker, or the AmpleFile Agent — followed by the person's
  own Worker instructions, the folder's Role, and how AmpleFile works. They
  travel with the first turn's text and again after the harness compacts; the
  harness's own system prompt is left as the harness writes it.

The Rust preview sends host context to the harness and stores the actual
message in the portable Chat. The Worker receives pre-turn History coverage,
the Roles of its directly nested Connected Folders, and resolved mentions from
the composer. The AmpleFile Agent receives a current registry snapshot. The
Engine sends standing instructions through the harness's system or developer
appendix where available. Copilot gets the standing instructions in the first
prompt of a session and after compaction, a model change or an instruction edit.
Other text-only ACP adapters receive them with each turn.

## Background jobs

[Background jobs](background-jobs.md) add a request's own long-running work to
this contract without a new lifecycle:

- **A job is outstanding work of its request.** A shell command a running
  Worker or AmpleFile Agent turn starts with `job_start` or `jobs start` joins
  that turn's request, which reads `working` while it runs and `failed` if a
  restart interrupted it. Stop on the request, or any ancestor, stops it;
  settled deletion waits for it.
- **A finished job continues its request once.** Its end is delivered by a
  read in its Chat, by the next turn's context, or by one host follow-up joined
  to its request, carrying the exit status, History coverage, and the end of
  the output. Delivery is recorded by job id. A finished job does not wait for
  delegated children, and the Limits switch, Stop fences, and "restart never
  replays" all apply.
- **A service runs independently of request completion.** Its end updates
  the job record. It does not start a follow-up turn. A running service still
  blocks deletion of its owning Chat or Connected Folder and stops on Quit.
- **Output stays machine-local.** Only what a turn reads or the follow-up
  carries enters a Chat.

## Follow up, redirect, copy, checklist, compaction

Delegated work can be continued, corrected, or branched without a second
delegation system. Each verb reuses the request graph, receipts, and Stop
above.

- **Follow up.** `chat handoff --to-conversation <id>` sends the next message
  into a Chat the caller's Chat already handed work to, so that Worker keeps
  its context. It becomes a new child of the caller's request, and it is
  refused while that Chat is working. The AmpleFile Agent follows up with
  `chat send --conversation`.
- **Redirect.** `chat steer --target-task <running-task-id> --message <text>` adds one
  message to a Chat's running turn, delivered after its current step through
  the same steering path the desktop uses. With `--task`, a Worker can steer
  only a Chat its own Chat handed work to; an idle Chat is refused by name.
- **Copy.** `chat copy --conversation <id>` (and **Make a Copy** in a Chat's
  menu) creates a new Chat in the same Connected Folder with that Chat's
  visible transcript through its last finished reply. AmpleFile forks the local
  harness session when one exists. If the source has no local session, the
  copy’s first turn gives the harness its settled transcript. An Engine fork
  error leaves the copy unpublished. A turn
  still running is left out, so the copy never inherits an unanswered tool
  call. Copied messages get new ids and no turn or request identity, and the
  original is never written. With `--task` and `--message`, a Worker copies its
  own Chat, or one it handed work to, to try another direction with the same
  context; that work is a child of its request and reports back like a
  handoff. This is a host-owned copy; a harness's own session switching is not
  offered.
- **Checklist.** A Worker or the AmpleFile Agent can keep a short checklist
  for its request with the `checklist` tool, sending the whole list each time.
  The host keeps it on the request record, shows it in the Chat's work view,
  and hands it back at the start of every later turn of that request: an
  answer's continuation, a follow-up that brings results back. Only the request's running turn can
  change it. An empty list clears it. It holds at most 200 one-line items of
  2 KiB.
- **Through compaction.** A harness compacts its own session. A Chat is told
  when that happened, and its next turn carries the Chat's standing
  instructions again; the checklist and the turn's ids come with every turn's
  context.

"Handed work to" is a host check: some request in the target Chat has a
parent request owned by the caller's Chat. Nothing else about other Chats is
revealed, and the person's own CLI use, which carries no `--task`, is not
affected.

## Verbs

All are act-lane and receipted; `chat` verbs name a Connected Folder and
`agent` verbs own the AmpleFile Agent's questions. They are available to the
AmpleFile Agent, a Worker, and an outside harness alike. `help collaborate`
documents them with examples that the tests validate.

```
amplefile chat report  --connected-folder <id> --task <own-task-id> --summary "<text>" [--data <json-or-@file>] [--file <connected-folder-path>]... [--outcome succeeded|partial|failed] --json
amplefile chat ask     --connected-folder <id> --task <own-task-id> --question "<text>" [--option "<choice>"]... [--to person|parent] --json
amplefile chat answer  --connected-folder <id> --question <id> --answer "<text>" [--parent-task <id>] --json
amplefile chat handoff --connected-folder <id> --task <own-task-id> --to-connected-folder <id> [--to-conversation <id>] --message "<text>" [--file <connected-folder-path>]... --json
amplefile chat steer   --connected-folder <id> --target-task <running-task-id> [--task <own-task-id>] --message "<text>" --json
amplefile chat copy    --connected-folder <id> --conversation <id> [--task <own-task-id>] [--message "<text>"] [--title "<title>"] --json
amplefile chat wait    --connected-folder <id> --task <id> [--timeout <s>] --json     # settles on terminal OR waiting
amplefile agent ask   --task <own-task-id> --question "<text>" [--option "<choice>"]... --json
amplefile agent answer --question <id> --answer "<text>" --json
amplefile agent wait  --task <id> [--timeout <s>] --json                  # same
amplefile requests list|show --request <id> --json                          # reads of the request graph above Connected Folders
```

- A task id in `--task` must belong to the caller's own turn; the host
  validates it the way it validates `--parent-task`.
- `--option` (repeatable) offers suggested answers. Trusted surfaces show them
  as buttons beside the answer box; a click sends that choice's text through
  the same one-answer path, and a typed answer is still accepted. A question
  offers at most 64 choices of at most 4 KiB each, one line, none repeated.
- `chat ask --to parent` on a root request with no parent is delivered to the
  person. `--to person` is the default.
- `chat answer` refuses a second answer, an answer after Stop, and an answer
  from a Connected Folder that does not own the question. The continuation is
  a new turn in the same Chat, carrying the answer as an ordinary user-role
  message with the question id in machine-local metadata.
- `chat handoff` copies files through the same additive, restore-pointed path
  as `files add`, starts a new Chat in the destination through the normal
  acceptance path, and links it as a child of the caller's root request; the
  destination's report flows back to that root.
- A report to a parent whose turn is still running reaches that turn through
  `chat wait --parent-task <its own task id>`. While the parent's turn runs,
  a read that names that turn with `--parent-task` counts as the parent's
  own: reading a child's settled result with `chat result` or `agent result`
  records the returned child turn as delivered. If a wait follows an
  original task through a handoff or an answer, the returned turn can be
  a later continuation. A `chat status` or `agent status`
  that shows the child waiting only on the person's answer records those
  questions as seen (they are already in Needs you). `chat wait` ends with
  one of these reads and passes the turn it names on to it. No follow-up turn
  repeats a delivered child turn, or one whose only news is questions the
  parent has seen; anything else that turn leaves, such as a report filed
  after an asynchronous question, or a failure, still arrives. A read that
  names no turn, or another one, such as a person checking from Terminal,
  records nothing, so the parent still hears through its follow-up turn. A
  child waiting on a question put to its parent is not recorded this way:
  the follow-up turn is the parent's sure chance to answer it. A parent whose
  turn has ended sees it in `agent status`, `requests show`, the overview,
  and the continuation turn.

## Completion, delivery and recovery

A request owns the work; a turn is one execution within it. Status, waits,
and automation hops follow the request across answer and synthesis turns. An
unanswered collaboration question or an accepted answer without a linked turn remains
outstanding, including after restart. If the turn that asked is still
finishing, the answer is recorded and queued until the Chat is idle. An
asynchronous question can also queue its answer behind other work in the
Chat. After restart, sending the recorded answer explicitly resumes it.
Stop fences answer
acceptance and continuation admission through every ancestor.

The original assignment is saved separately from the latest message. Every
Connected Folder continuation rebuilds its assignment and delegated handle
from that record. Selected direct-child reports may be admitted into a new
turn's hidden context; their delivery identities are recorded. Otherwise an
idle owner can receive one synthesis turn. Children finishing before their
parent ends are eligible too, unless the parent's own turn already read that
result mid-turn, or the child turn's only news is questions that turn saw it
waiting on (a read naming that turn with `--parent-task`). Nested owners synthesize before their own parent wakes. When
compaction holds an otherwise idle owner, both successful and failed
compaction cleanup reevaluate its pending child deliveries. This releases only
results settled during the current app run; restart never replays them. The
same child turn is not delivered twice, and a continuation cannot wake itself.
A reserved continuation that fails acceptance or is interrupted by restart is
recorded as failed, without redispatch.

`chat result --connected-folder <id> --task <id>` and `agent result --task <id>`
return `request` and the completed request's selected `result` envelope
alongside its latest reply. They refuse while work remains outstanding. For a
turn that failed or was stopped they exit non-zero with the turn's reason,
followed by what it left: the report it filed before it ended, with the files
it named, or else the start of its unfinished reply, and the request to read
with `requests show`. A parent's follow-up turn names a failed child the same
way, keeping that child's report. A
Connected Folder can read a named child's released result through that child's
Connected Folder and task id; it cannot read the machine-wide request graph.
The latest turn’s latest report supplies its outcome when the turn succeeds.
A failed report fails the request. A failed turn takes precedence over a
partial or successful report. Earlier reports remain in its history.
File paths belong to the reporting Connected Folder until explicitly copied.
Synthesis selects that same latest-turn report and its files. An older success
cannot describe a failed answer turn or a new turn with no report; failed,
stopped, and partial request outcomes override an optimistic report.

Deleting a Chat, a file, or a Connected Folder refuses while its affected
request graph remains unfinished, including questions waiting for an answer
and accepted continuations. Stop closes outstanding work, but deletion waits
for its accepted turns to drain. File and Connected Folder deletion also
reserve the affected Connected Folder against new turns, compaction, and
Automation file work until the deletion completes.

`waiting` is ongoing and has no final result. Stop reaches outstanding
descendants, schema validation applies to every own continuation, and usage
totals include settled delegated work. An automation waits for the request,
not only its first turn. If it needs an answer, the automation ends at that hop
with an explicit failure; answering in the Chat continues that request but
never replays later automation effects.

## Records

- **Request:** id, kind (`agent`, `connected-folder`, `automation`, or `cli`),
  root id, parent task id, original assignment, latest message, delivered child
  turn ids, continuation reservation state, owner (a conversation id, plus the
  Connected Folder id for Connected Folder–owned work), surface, created at,
  state (`working`, `waiting`, `handed_off`, `done`, `partial`, `failed`,
  `stopped`), children, questions, results, usage, and the optional checklist
  its running turn keeps.
- **Question:** id, request id, task id, respondent (`person` or `parent`),
  text (at most 4 MiB), optional suggested choices, asked at, state (`open`,
  `answered`, `cancelled`), answer and answered at, continuation task id.
- **Result:** the envelope above plus task id, recorded at, and receipt id.
- Records are machine-local under the state root. Only the assignment text,
  the answer text, released report summaries, and copied files ever enter a
  Connected Folder Chat.

## Execution and transport bounds

Requests, questions, reports, and continuations have no built-in lifetime,
delegation-depth, or count quota. They remain explicit, durable records until
they settle, are stopped, or retention removes settled data. Each Chat runs one
turn or compaction at a time. Different Chats and Connected Folders, including
AmpleFile Agent Chats, can run at the same time; delegated children have no
separate slot limit or waiting queue. Transport fields keep resource guards
sized so ordinary work never meets them.

| Bound | Value | On hit |
|---|---|---|
| Question text | 4 MiB | the write is refused before it is recorded |
| Question choices | 64 choices, 4 KiB each | the write is refused before it is recorded |
| Answer text | 4 MiB | the write is refused before it is recorded |
| Result summary | 4 MiB | the write is refused before it is recorded |
| Result data | 16 MiB | the write is refused before it is recorded |
| Provider budget per root | no default cap; a host may set one | request fails when the configured cap is exceeded |

## Boundaries

- Every verb runs on the call that asks for it and leaves a receipt
  ([receipts, not gates](act-ledger.md#receipts-not-gates)). History, restore
  points, and Undo work as they do everywhere else.
- The AmpleFile Agent has no ambient scheduler of its own. A declared
  automation `agent` step may start an AmpleFile Agent request; its
  continuations keep the same durable identity and Stop behavior.
- Connected Folder Chats stay portable and carry no cross–Connected Folder
  state.
