# Extensions and computer work

AmpleFile's Chats run on agent harnesses (Claude Code, Codex, Antigravity,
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
packages. A harness's own configuration belongs to that harness. When a Chat
runs on the Pi runtime, a Connected Folder's own `.pi` configuration loads with
it, as executable configuration the person put there, together with AmpleFile's
built-in Pi Extensions. Full-trust native code keeps full-user authority; the
host cannot sandbox arbitrary shell access.

## Responsibilities

| Layer | Owns |
|---|---|
| Harness | Its own tools, model conversion, sessions and native cancellation |
| AmpleFile host | Chat and request identity, the host tool server, Computer Control setup and status, the active-work reservation |
| Computer Control | Observations, input, the helper protocol, readiness evidence, bounded results and cleanup |
| Desktop | Presentation and input for the exact owning Chat; identity, secret and OS setup |

## Computer Control

Computer Control lets a Worker or the AmpleFile Agent see the screen and use
the mouse and keyboard when asked. It is `@injaneity/pi-computer-use` 0.5.1
with reviewed helper lifecycle changes, loaded from `resources/computer-control`,
and a native helper, **AmpleFile Computer**, built from source and signed with
the app. It runs on Apple-silicon macOS 14 or later. It makes requested
observations and actions; it is no continuous recorder.

`src/local/agent/computer-control.ts` is its one owner in the host. It hands
each Chat its tools (`find_roots`, `observe_ui`, `search_ui`, `expand_ui`,
`inspect_ui`, `act_ui`, `read_text`, `wait_for`), keeps the last thing learned
about macOS's permissions, and runs setup for the window. A Chat that runs on
the AmpleFile Engine is offered the tools through the host tool server, as the
packaged app's Chats always are. If the tools cannot load, the Chat still runs
without them. When the person takes the computer back, the Chat's turn stops.

Setup lives in **Settings → Computer Control** and in the welcome's Computer
Control step, and never enters a turn. The window reads
`GET /api/computer-control` and acts through
`POST /api/computer-control/setup`. Setup is one **Allow Computer Control**
button: it asks macOS for Accessibility and Screen Recording, then watches every
two seconds for up to five minutes, with a checklist that shows each permission
and opens its System Settings pane, and the one sentence that names
**AmpleFile Computer** as what to turn on. Once macOS reports Screen Recording
allowed but the running helper cannot capture yet, setup restarts the helper
once, because macOS applies the permission only after a restart. Allow finishes
at once when both are already allowed.

The status is one Title Case word: **Ready**, **Setup Needed**, **Unavailable**,
**Not Checked**, or **Last Check Passed**. It records actual helper and
permission evidence after use or an explicit **Check**. A System Settings toggle
alone does not prove capture works. After five minutes a successful observation
becomes the neutral **Last Check Passed**, keeping its timestamp, until another
observation replaces it. An idle helper is unverified rather than unavailable.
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
Changed targets require a new observation; the helper never substitutes a nearby
matching control. Optional identity fields are pinned individually when readable,
so a native text area that omits one remains usable without weakening the fields
it did expose. Ambiguous accessibility dispatch errors stop the transaction
with an uncertain outcome, without replay or physical fallback; a write the app
refuses before acting is reported as not applied. Text results wait out a short
settle window, and a field that still lacks its text stops the batch. Readable
successor values that show a lost or reverted write override a claimed success;
password values are never read into evidence. Incomplete trees and failed reads
remain incomplete through scoped observations and cannot establish that a
condition disappeared, while number-valued controls do not count as failed
reads. The shared Pi tools and helper protocol continue to own observations and
effects.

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

## Live Extension interactions

Native Pi `select`, `confirm`, `input` and `editor` calls appear inline in their
owning Chat. Questions queue independently, survive switching Chats and reconnect,
and validate typed answers before one callback settles. Wrong-owner,
duplicate, expired or invalid replies cannot advance them. Failed delivery
keeps the field available for retry; Stop and the composer remain reachable.

These are transient callbacks, not durable collaboration questions. Stop, timeout,
session disposal and shutdown cancel them. Restart does not reconstruct or
auto-answer them. A question that ends its turn and resumes after an answer
uses the existing collaboration verbs. Native third-party confirmations keep
their meaning; AmpleFile's own tools add no recurring action confirmations.

While a turn is live, async context carries its explicit task identity. A
later question from a settled turn or a reused transport remains Chat-owned
without borrowing a newer turn's task. Session-start and reload callbacks also
retain session ownership. Stop cancels pending questions and rejects callbacks
while that native prompt drains. Once it drains, a surviving transport may ask
a new Chat-owned question; session disposal permanently cancels its UI access.
Unattributed questions remain local to their Chat.
The host never guesses a question's task from whichever turn is currently running.

The UI adapter bounds pending questions and text, scopes editor state by root
and conversation, and keeps live values outside the portable transcript and
replay journal. Native Extensions may themselves record their inputs. Standard
Pi input has no secret classification, so credentials and OAuth codes belong
in trusted setup, never ordinary Chat questions.
Unsupported terminal component factories are diagnosed; arbitrary TUI or HTML
is not rendered as a desktop component.

## Reviewed sources and verification

[The integration manifest](../patches/included-tools/manifest.json) pins source,
license, version, patch hash and each before/after file digest. Preparation
rejects unknown or partial source states. [Integration notes](../patches/included-tools/README.md)
record compatibility constraints and dependency mitigations.

Relevant suites under `tests/` include `computer-control`,
`computer-control-native`, `computer-control-setup`, `computer-semantics`,
`computer-helper-installation`, `worker-guides`, `engine-conversation-client`,
`extension-interactions` and `extension-questions-rendering`.

Passing isolated fixtures does not certify the signed installed user journey
or a model's judgment. Release acceptance still requires live model work in
disposable Connected Folders, real desktop setup and recovery, computer-use
inspection, repository and desktop checks, and the normal signed/notarized
candidate lane. Record that evidence for the exact candidate rather than
inferring it from source or a previous build.

## Primary references

- [pi-computer-use](https://github.com/injaneity/pi-computer-use)
- [Pi Extensions](https://pi.dev/docs/latest/extensions)
