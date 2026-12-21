# Extensions and computer work

AmpleFile's Chats run on agent harnesses (Claude Code, Codex, Antigravity, GitHub Copilot,
Pi) through the AmpleFile Engine. Each harness brings its own file and shell
tools. AmpleFile adds its own tools to every Chat through one host tool server,
so they work the same whichever harness runs the Chat: the collaboration verbs,
the [built-in browser](built-in-browser.md)'s `browser_*` tools, generated
images, recall, and **Computer Control**.

## Product contract

People ask for an outcome in a Chat. The agent does the work with the tools it
has, shows the result, and asks in that Chat when a decision is missing.
Missing setup is named precisely; it does not produce an approval queue or a
turn suspended on a secret.

AmpleFile has no surface for installing or managing Skills, Extensions, or
packages. A harness's own configuration belongs to that harness: what it
loads from a folder it works in, such as project instructions or Skills, is the
harness's own behavior, as it is in Terminal. Full-trust native code keeps
full-user authority; the host cannot sandbox arbitrary shell access.

The engine serves its delegation tools alongside the host tools on the Chat’s
authenticated MCP session. `orchestrator_capabilities` lists Ready AI agent
apps and models. A Chat can delegate a task, inspect or cancel it, wait, read
a child thread, send or steer a message, and read or answer its pending request.
Native subagents use the harness’s own tools. Deferred discovery and invocation
follow the harness adapter. When a proxy search omits an input schema to fit
its result budget, the result names the exact query that retrieves it. Pi
carries the MCP JSON Schema through both its TypeBox and compatibility paths.
Each Engine child uses its own browser tab identity. Children work in the same folder and can use host
tools for that scope. Request-bound collaboration and checklist tools belong
to the owning Chat turn.

## Responsibilities

| Layer | Owns |
|---|---|
| Harness | Its own tools, model conversion, sessions and native cancellation |
| AmpleFile host | Chat and request identity, the host tool server, Computer Control setup and status, the active-work reservation |
| Computer Control | Observations, input, the helper protocol, readiness evidence, bounded results and cleanup |
| Desktop | Presentation and input for the exact owning Chat; identity, secret and OS setup |

## Computer Control

The Rust Mac preview uses a separately signed helper for Accessibility, single-window screenshots with optional local text recognition, and foreground pointer and keyboard input. [Rust Mac setup and limits](native-rust.md#build-the-apple-silicon-preview) describe its supported actions. A Worker loads [Pi Skills and Extensions](native-rust.md#pi-skills-and-extensions) from its Connected Folder and the user’s Pi profile. The Swift helper described below belongs to the Electron build.

Computer Control lets a Worker or the AmpleFile Agent see the screen and use
the mouse and keyboard when asked. It has two parts: the host service in
`src/local/computer-control/`, compiled with the app, and a native helper,
**AmpleFile Computer**, built from the Swift in `native/computer-control/` and
signed with the app. It runs on Apple-silicon macOS 14 or later. It makes
requested observations and actions; it is no continuous recorder. Both parts
are adapted from [pi-computer-use](https://github.com/injaneity/pi-computer-use)
0.5.1 under the MIT License; the licence sits beside each part's code, ships
in the helper's Resources as `LICENSE`, and is repeated in
[the third-party notices](../THIRD_PARTY_NOTICES.md).

The service (`createComputerControl` in `src/local/computer-control/index.ts`)
is its one owner in the host. It hands each Chat its tools (`find_roots`, `observe_ui`, `search_ui`, `expand_ui`,
`inspect_ui`, `act_ui`, `read_text`, `wait_for`), keeps the last thing learned
about macOS's permissions, and runs setup for the window. Every Chat is
offered the tools through the host tool server as plain JSON Schema. If the
tools cannot load, the Chat still runs without them. When the person takes the computer back, the Chat's turn stops.

Setup lives in **Settings → Computer Control**. The window reads
`GET /api/computer-control` and acts through
`POST /api/computer-control/setup`. Setup is one **Allow Computer Control**
button: it asks macOS for Accessibility and Screen Recording, then watches every
two seconds for up to five minutes, with a checklist that shows each permission
and opens its System Settings pane, and the one sentence that names
**AmpleFile Computer** as what to turn on. Once macOS reports Screen Recording
allowed but the running helper cannot capture yet, setup restarts the helper
once. If a Chat is busy, setup shows the refusal, offers **Retry Restart**, and
tries again while it watches. Allow finishes
at once when both are already allowed.

The status is one Title Case word: **Ready**, **Setup Needed**, **Unavailable**,
**Not Checked**, or **Last Check Passed**. It records actual helper and
permission evidence after use or an explicit **Check**. A System Settings toggle
alone does not prove capture works. After five minutes a successful observation
becomes the neutral **Last Check Passed**, keeping its timestamp, until another
observation replaces it. An idle helper is unverified. On macOS earlier than
14, the initial status is **Unavailable**. Reading this status uses the OS version.
A check that started earlier never replaces a later one, and starting a check
drops earlier evidence even when the check fails. **Check** never starts,
repairs, or restarts the helper; the actions that ask macOS or restart the
helper run under the shared active-work reservation, so they refuse while
accepted work runs.

The packaged Computer helper runs from a private, versioned directory outside
the enclosing AmpleFile app bundle so macOS attributes its Screen Recording
permission to `AmpleFile Computer`. On first requested setup or tool execution,
the host copies the exact signed bundle, verifies its bytes and signature, and
preserves its identity and icon. Reading the status creates no helper copy or process.
An update creates a new version without replacing a running helper; the host
still owns its launch, socket and shutdown. A Settings toggle alone does not
prove capture works; readiness uses the actual helper's permission evidence.
Changed helper bytes fail ordinary tool execution. Explicit Computer Control
setup can repair them from the verified app copy after accepted work has
stopped; the shared active-work reservation holds through idle-helper shutdown
and repair.

Gatekeeper can run that quarantined helper from a temporary, randomized
location. A different executable path is admitted only beneath the current
user's AppTranslocation directory and only when its complete bounded bundle
(regular files, permissions and bytes, without symlinks) matches the current
expected helper. Both signatures must validate independently; protocol
compatibility is still required. Quarantine is preserved. Other locations,
changed resources and invalid seals fail without weakening Gatekeeper or
accepting a signing-team or filename shortcut. A failed inspection reports an
error without restarting a possibly busy helper.

On macOS, Computer Control retains the original accessibility control, process
instance and parent chain and rechecks what it could read at input time.
A window reference stays bound to the native root the person’s Chat selected.
If it closes, the next observation requires a new selection from `find_roots`.
Computer Control resolves every action in a batch against the starting
observation before issuing input. If a later action fails, the result identifies
where input stopped and the outcomes of earlier actions.
Changed targets require a new observation; the helper never substitutes a nearby
matching control. Optional identity fields are pinned individually when readable,
so a native text area that omits one remains usable without weakening the fields
it did expose. Ambiguous accessibility dispatch errors stop the transaction
with an uncertain outcome, without replay or physical fallback; a write the app
refuses before acting is reported as not applied. Text results wait out a short
settle window, and a field that still lacks its text stops the batch. Readable
successor values that show a lost or reverted write override a claimed success;
the helper reads a control’s value or selected text only when its role and subrole identify it as safe to read. Password fields and failed classification yield no text. Incomplete trees and failed reads
remain incomplete through scoped observations and cannot establish that a
condition disappeared, while number-valued controls do not count as failed
reads. The service and the helper's protocol (version 7, one JSON line per
request over a Unix socket) own observations and effects.

Reobserve stale or uncertain state before acting. Physical input is coordinated
across the machine. Stop withdraws queued work and signals owned operations,
but external input may already have happened. A failed observation is not proof
the preceding effect failed, and a disconnect never authorizes an automatic
duplicate action. The [feedback contract](tool-feedback.md) applies.

## Worker guides

A guide is an ordinary Markdown file that tells a Worker how to do a job the
window offers, such as **Set Up for Me** and **Organize**. The guides ship in
`resources/guides/`. At each start `src/local/agent/worker-guides.ts` writes
them to the `guides/` folder of the app's state root, outside every Connected
Folder, and the Worker's standing instructions name each file and the work it
covers. Whichever harness runs the Chat reads the guide with its own tools
before starting that work.

## Sources and verification

`npm run desktop:computer-helper` compiles the helper from
`native/computer-control/` and records each source's digest in the helper's
`Resources/source.json`; the packaged-app check refuses a helper not built from
the tree being packaged.

Relevant suites under `tests/` include `computer-control`,
`computer-control-native`, `computer-control-setup`, `computer-helper-identity`,
`computer-helper-installation`, `worker-guides` and
`engine-conversation-client`.

Passing isolated fixtures does not certify the signed installed user journey
or a model's judgment. Release acceptance still requires live model work in
disposable Connected Folders, real desktop setup and recovery, computer-use
inspection, repository and desktop checks, and the normal signed/notarized
candidate lane. Record that evidence for the exact candidate rather than
inferring it from source or a previous build.

## Primary references

- [pi-computer-use](https://github.com/injaneity/pi-computer-use), the origin of Computer Control
