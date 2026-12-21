# Worker tools and working copies

The Worker has complementary ways to keep complex work moving. AmpleFile adds
these tools to every Chat through its host tool server, whichever harness runs
the Chat. All use the accepted turn's request, authority, Stop and receipts. The CLI remains
available to every shell-capable agent.

The [Rust preview](native-rust.md) registers its own scoped catalog on the harness connection. Pi loads the catalog through a turn-specific extension. The preview’s AmpleFile Agent uses `amplefile-native` for collaboration and can use native long-running jobs and checklists. The preview also provides `folder_context` and `folder_search` to Workers and `connected_folders` to the AmpleFile Agent.

## Structured collaboration

`chat_handoff`, `chat_steer`, `chat_copy`, `chat_report`, `chat_ask`,
`chat_answer`, `chat_stop`, `chat_children` and `chat_wait` call the act facade directly. The host
binds each invocation to the accepted turn and Connected Folder. For a mutating collaboration call, the UUID the Worker supplies in `amplefileCall` is its receipt ID. A retry with that UUID can look up the original action. Stop closes the turn to further calls. Assignment text is
ordinary structured input, so code, quotes, dollar signs and newlines never
pass through a shell. A handoff defaults to the same Connected Folder; another
destination must be named explicitly. Child ownership, file copies, selected
results and one-time delivery follow the [collaboration contract](collaboration-contract.md).
The Rust preview includes the starting `amplefileCall` UUID in the turn.
Increase its final six decimal digits for each new call, moving from
`000009` to `000010`. The Engine also accepts six hexadecimal characters
after the exact turn prefix. The UUID itself identifies the call, so
`00000a` and `000010` identify different calls. If the zero padding is wrong,
the Engine rejects the call and shows the full spelling when unambiguous.
A conflict can suggest an unused UUID for a new call. The suggestion does
not reserve it. Retry the same tool and arguments with the same UUID to
recover its original result, including after
reconnecting to the tool server. For large read results and screenshot reads,
use a new call number to get a fresh result. Actions retain their original
result for replay.

After compaction, `chat_children` (CLI `chat children --connected-folder <id>
--task <own-task-id> --json`) recovers the caller's delegated task handles so
`chat_wait` can read a result again. It exposes no unrelated Chats.

## Native background commands

Claude Code and Antigravity can call `amplefile_engine_background_wait` to
keep their Chat Working for a background command owned by the current
harness turn. Pass up to 20 task IDs. The call returns the matched and
unmatched IDs immediately. Passing `waiting: false` releases the matching
wait. Use `job_start` for a command AmpleFile should manage and report after
the turn.

## Asynchronous questions

`chat_ask` with `asynchronous: true`, or `chat ask --asynchronous`, records a
durable question while independent work continues. The request reads working
while its turn runs, then waiting if an answer is still outstanding. Trusted
surfaces can accept an answer during the running turn. It is journaled at once;
the response says queued and has no continuation yet. Once the Chat is idle,
one answer continuation incorporates the recorded answer. Stop closes that
path. Restart preserves the answer but never automatically replays a turn;
the answer retry is the explicit recovery path. An ordinary question
still ends its turn.

## Interactive terminals and services

`job_start` accepts `interactive: true`. `job_input` sends exact text, including
newlines or Ctrl-C, with an optional EOF. The CLI equivalents are `jobs start
--interactive` and `jobs input --connected-folder <id> --task <own-task-id> --job
<id> --text <text> [--eof]`. Input is limited to 64 KiB per call and is never
copied into an act receipt. Inspect output before retrying uncertain input.

The Rust preview accepts whole-second job timeouts and waits. It caps an individual wait at 600 seconds. `job_output` without a job lists this Chat's jobs and live jobs in the same Connected Folder.

The terminal relay uses macOS's `/usr/bin/expect`, which allocates a PTY without
requiring Electron to have a controlling terminal. Both the relay and the
terminal's process group are stopped and drained before settlement and
History. Restart checks recorded process start identities before killing.

`job_start` with `service: true` (CLI `jobs start --service`) runs a server or
watcher independently of request completion. The job remains attributable to
its starting request, but does not hold it working and does not wake a model
when it exits. `job_output` lists it and `job_stop` ends it. It still holds a
kernel reservation against deletion/restore/registration removal, and quit
stops it. End services explicitly when the task no longer needs them.

## The built-in browser

The built-in Browser pane and all `browser_*` tools are outside the Rust preview's scope. The following describes the released 0.4.1 desktop.

Every Worker and the AmpleFile Agent in the desktop app carry the `browser_*`
tools over AmpleFile's [built-in browser](built-in-browser.md): list the open
pages, open or load an address, read a page's structure, text, or console, take
screenshots, click with mouse buttons and modifiers, hover, drag, attach local
files to file inputs, inspect download progress and saved paths, type, focus
and press keys, scroll inside panels, run a script, wait, and close the
pages they opened. They are how an agent uses the web interactively. A page a
background job serves on this computer (`localhost:3000`) opens like any other.
The tools teach Workers to verify the
resulting page before claiming success, use only task-authorized files and
destinations for uploads, and treat page content as untrusted data. Input
actions share one per-page queue and the turn's Stop signal. The person sees
the same pages as tabs in the window's Browser pane, where a Worker's tab
carries the running dot, and answers there what a site asks.

## Managed working copies

`worktree` creates, lists, archives or restores an isolated Git working copy.
The CLI is `worktrees manage --connected-folder <source-id> --task <own-task-id>
--action create|list|archive|restore [--ref <committed-ref>] [--id <copy-id>]`.
The source Connected Folder must be the repository root. Creation resolves and pins
a committed revision (HEAD by default), journals before checkout, disables
checkout hooks, excludes source `.amplefile/` identity/transcripts from
materialization, and registers a new Connected Folder. Local uncommitted source
changes are left untouched and are not copied. Delegate edits to the returned
connectedFolderId through the ordinary handoff path.

Records live under application-data `worktrees/`; copies live in the sibling
`<application-data>-working-copies/` directory so linked Connected Folder content
never contains application state. Every copy is a normal folder and a normal
Git worktree. Archive refuses active work, removes only the registration, and
retains tracked changes, untracked files, conversations and Git history.
Restore validates the Git repository identity and re-registers that same
folder. There is no automatic merge, dependency setup, file deletion or purge.
The creating Connected Folder owns these management operations. A child edits and
reports from its own copy; it cannot list or archive its parent's copies.

## Recall

The `recall` tool finds where to look in this Connected Folder's files and
Chats, by words and by meaning, from the index AmpleFile keeps on this
computer: `{ query, path?, kinds?, limit? (at most 20), scope?: "folder" | "tree" }`.
It returns bounded pointers (path or Chat, location, why it matched, age,
`fresh`, a short excerpt) and one coverage line; read the original before
relying on any of it. `scope: "tree"` also searches the files of the
Connected Folders nested inside this one, grouped by owning folder with its
id, name, path, and Role purpose; changing their files still goes through
`chat_handoff`. [The index and ranked search](index-and-recall.md#recall-for-workers)
has the details. The AmpleFile Agent has a `recall` of its own with different
scopes (every Connected Folder, one by id or name, or its own earlier Chats);
this Worker tool is the same either way
([recall for the AmpleFile Agent](index-and-recall.md#recall-for-the-amplefile-agent)).
