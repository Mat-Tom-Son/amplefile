# Architecture

AmpleFile has three runtime layers, the AmpleFile Engine that runs Chats, and
one shared in-process management plane:

1. The React renderer draws the file manager window (sidebar, toolbar,
   contents, path bar, and the right panel with Info, History, and the Chat),
   the Settings dialog, and, as a separate renderer,
   the AmpleFile Agent's menu-bar popover.
2. The local Node host owns filesystem access, conversations, each Chat's
   client on the engine, the tool server that gives every Chat AmpleFile's own
   tools, and the domain services that authorize changes.
3. Electron supplies native windows, menus, dialogs, secure storage,
   lifecycle, and packaging.

The AmpleFile Engine is a separate process the app starts and stops. It runs
the AI agent apps on this Mac (Claude Code, Codex, Antigravity, GitHub Copilot, Pi) as outside
processes behind one protocol, and every Chat's turns run on it
([Development](development.md#amplefile-engine)).

In the packaged app, the local Node host runs inside Electron's main process;
development mode can run it as a separate local process beside Vite. Inside
that host, `AmpleFileKernel` is the read-only control plane shared by the
local API, the renderer, and the CLI. It resolves actor context and returns
versioned Connected Folder and task snapshots. It is not another
process, database, public HTTP service, or mutation authority.

The renderer never receives provider secrets or unrestricted filesystem
access. Native and filesystem operations cross typed API or preload
boundaries. Every desktop IPC channel, and what each preload exposes, is
declared once in `src/shared/desktop-ipc.ts`
([Development](development.md#desktop-ipc)).

## Shared management plane

The desktop host creates one `AmpleFileKernel` and passes it to both
`startLocalApi` and `AmpleFileCliKernelAdapter`. The renderer, the local API,
and the installed CLI therefore share one live registry of agent work.
Scripts such as `amplefile:drive` use the same semantics and code path but
normally create their own temporary host unless they attach to a running
development API.

```mermaid
flowchart LR
  renderer["React renderer"] --> api["Session-token local API"]
  cli["amplefile CLI"] --> broker["Bounded app-data broker"]
  broker --> adapter["CLI adapter"]
  api --> kernel["AmpleFileKernel"]
  adapter --> kernel
  kernel --> folders["Connected Folder registry"]
  kernel --> tasks["Turn / compaction tasks"]
  api --> mutations["Owning domain services"]
```

An actor includes its kind and may include a current directory, Connected
Folder id, or conversation id. An explicit Connected Folder id wins;
otherwise the deepest registered Connected Folder root containing the
actor's current directory wins. Snapshots carry a compatibility version and
cover context, registered Connected Folders, and running agent turns and Chat
compactions.

The kernel observes and projects domain state; it does not own writes.
Renderer changes still pass through local API handlers, the Connected
Folder registry, the active-work reservation, filesystem safety, and
History. Agent turns and compactions register a kernel task at acceptance and
finish it in cleanup paths. Computer Control setup that asks macOS or restarts
the helper is refused while affected work is active.

The public `amplefile` command uses a compact adapter that omits content. Its
protocol-v1 request and response files live under
`~/Library/Application Support/AmpleFile/cli`; Electron's single-instance
handoff lets a command contact the running app or start a headless host. The
channel is bounded and same-user, but not authenticated, so it stays
read-only; changes go through the separately authenticated act lane. See
[the AmpleFile Agent and CLI](amplefile-agent-and-cli.md) for the full
snapshot, adapter, CLI, and security contracts.

## Product model and navigation

**AmpleFile** is the product. A **Connected Folder** is its unit of work: an
understandable context for an activity, backed by one ordinary folder.
**New Connected Folder** creates a managed folder; **Connect Folder**
registers an existing folder in place. Neither converts the person's files to
an application-specific format.

The window is a file manager ([product model](product-model.md#the-file-manager-window)).
The sidebar lists Recents, the Standard Folders, and every Connected Folder,
with nested ones indented under their parent. For the Connected Folder shown:

- **Files** are its ordinary folder contents, in list or icon view.
- **Chats** open in the right panel. The sidebar lists Chats across Connected
  Folders, and the panel title menu lists the Chats of its Connected Folder.
- **History** lists its restore points and recoverable changes, or one
  file's versions.

What runs Chats lives in **Settings → AI Providers** (the AI agent apps and
the image providers) and **Settings → AI Models** (which model each Worker and
the AmpleFile Agent uses).

**Settings → Computer Control** sets up the one tool that needs macOS's
permission. `src/local/computer-control/` owns it in the host: it talks to
the AmpleFile Computer helper built from `native/computer-control/`, hands each
Chat its own tools through the host tool server (`src/local/engine/host-tools.ts`) to whichever
harness runs the Chat, keeps the last permission evidence, and serves setup to
the window over `GET /api/computer-control` and
`POST /api/computer-control/setup`. `src/local/agent/worker-guides.ts` writes
the Worker guides from `resources/guides/` to the state root at each start
([Extensions and computer work](extension-foundation.md)).

Ordinary files are passive. A harness's own configuration, and what it loads
from a folder it works in, can run code or reach other systems; AmpleFile neither
installs nor manages them. Nothing is silently added to a Chat's context.

Every Chat belongs to one Connected Folder. An accepted turn keeps running
in the app-owned local API while another folder is shown, the window is
minimized, or the last window is closed and later recreated from the Dock.
Event-stream reconnects use the server's turn-state snapshots and the saved
transcript, so renderer sleep, window recreation, or wake does not lose the
result.

AmpleFile can show several file manager windows
([Windows](product-model.md#windows)). Each loads the same renderer over the
same local API and event streams, so a change made in one shows in the
others. The desktop host keeps them in one registry
(`desktop/src/file-manager-windows.ts`) that answers which window something
goes to: a menu command to the window the menu was used in, else the front
(most recently focused) window; a reply, dialog, or native menu to the window
that asked; a folder handed to the app to the front window, and a request's
further folders to new windows; a Worker's browser page to the window showing
its Connected Folder (`desktop/src/browser-page-homes.ts`). Each window keeps
its own menu state, its Connected Folder shown (its title and Open Recent read
it; the kernel's CLI context and the AmpleFile Agent follow no window), and a
slot number that names its saved place in `window-state.json`
(`desktop/src/window-placements.ts`) and its per-window renderer storage
(`web-local/src/lib/window-storage.ts`). Every file manager window's top
frame is trusted the same way; the popover, browser pages, and pop-ups are
never file manager windows. All of them share one Chromium session, whose
limit of six connections to a host would let a few windows' event streams
starve the next window's requests, so the desktop lifts that limit for the
local API's loopback address alone, and each window carries its event
streams over one multiplexed `/api/events` connection where the server offers
it.

The AmpleFile Agent popover is a small separate frameless window
(`popover.html`, its own lean renderer entry) owned by the menu-bar
integration. It loads through the same app protocol, session-authenticated
local API, and navigation guards as the main renderer, but has its own narrow
preload bridge rather than the main renderer's desktop powers. It keeps the
AmpleFile Agent reachable when no file manager window is open. The same local API
serves the AmpleFile Agent's renderer-only needs-you routes (agent questions
and due snoozes, which the CLI act facade does not expose) and the
app-composed overview digest.

### Drives and the system Trash

The local API knows which drives are mounted and what the system Trash holds,
for the file manager window's Drives and Trash. The routes
are in `src/local/api/volume-trash-routes.ts`, over `src/local/volumes.ts` and
`src/local/system-trash.ts`. A drive or Trash item is named only by the
opaque id its listing minted; the host finds it again for every act.

- `GET /api/volumes` lists the drives a system file manager would show, each
  with a name, mount path, total and free bytes, file system, and whether
  AmpleFile offers Eject. The startup disk is the computer place, not a drive.
  On Linux the list comes from `/proc/self/mountinfo`: mounts under
  `/run/media/<user>`, `/media`, `/mnt`, or a visible folder in the home
  folder, and other real block-device mounts outside the system's own folders.
  Kernel and pseudo filesystems, loop mounts such as snaps, bind mounts, and
  every other mount of the root disk (Fedora's btrfs `/home` subvolume) are
  left out. Labels come from `/dev/disk/by-label`. Eject is offered for mounts
  udisks made under `/run/media/<user>` or `/media`, and for removable disks.
  On macOS the list is the mounts directly inside `/Volumes`, from the
  system's mount table as `/sbin/mount` prints it. The startup disk is not
  one of them: its entry in `/Volumes` is a link, not a mount. On both
  systems, finding the drives asks no drive anything, so a share whose server
  has gone cannot hold the list up. If the mount table cannot be read on
  macOS, the route fails rather than answering with no drives.
- Measuring a drive's space does ask the drive, and a share whose server has
  gone, or a failing disk, may never answer. One guard stands between the
  host and every drive (`MountCalls` in `src/local/volumes.ts`), for the
  drives list and for the macOS Trash alike. It lets one call be out on a
  mount at a time. Listings that overlap share it, and another reader waits
  for it, within its own limit, before making its own. A drive that has not
  answered within 1.5 seconds is listed with unknown space and marked
  stalled: no other call is started on it until that one has returned,
  however often the list is read. A disk's volume (a `/dev` device) is asked
  in the host's own process, one after another, and no such call is started
  while two are still out, so the guarded readers never hold more than two of
  the four file threads that all the host's file routes share. Anything else
  (an SMB or NFS share, a FUSE mount) is asked by `df -kP` in a process of
  its own, which is killed at the limit; no other is started for that mount
  until that process has gone.

  Not bounded: `GET /api/volume-space` and the routes that read, copy, or
  search a folder call the file system directly for a folder the person
  opens, and so does the Trash on Linux for each mount's trash folders. On
  macOS the Trash is bounded up to a drive's first answer and no further
  (below).
- `GET /api/volumes/events` streams the whole list again whenever a drive
  appears, goes, or is renamed. The first event is the current list. It is also
  a subscription path on `POST /api/events`. A monitor runs only while someone
  listens. On Linux it is `findmnt --poll`, which waits on the kernel's
  mount-table notification; without it, AmpleFile watches the folders drives
  appear in and checks every 30 seconds. On macOS it watches `/Volumes` and
  checks every 60 seconds.
- `GET /api/volume-space?placeKind=&placeId=&path=` reports the total and free
  bytes of the volume holding a place's folder.
- `POST /api/volumes/eject` ejects a listed drive with the system's own tool,
  run without a shell: `gio mount -e`, then `gio mount -u`, then `udisksctl
  unmount` on Linux, and `diskutil eject`, then `diskutil unmount` on macOS. It
  refuses a drive the listing does not mark ejectable. For a drive holding a
  registered Connected Folder, it holds that Connected Folder's History and
  the shared Connected Folder reservation through the eject. It refuses, as a
  deletion does and with the same `busy` refusal, while a turn or compaction
  runs there, a request is unsettled, or a background job or Automation run
  may be writing there. Work in a Connected Folder on a drive that stays does
  not hold the eject up.
  The host compares registered roots as written and follows linked ancestors
  under the shared drive guard when it needs the resolved location. If a
  location cannot be checked, Eject refuses.

  On macOS `diskutil eject` takes the drive's whole physical disk, so those
  holds and refusals cover every mount that leaves with it, whether or not
  the drives list shows it: a partition mounted outside `/Volumes`, under a
  hidden name, or inside another volume leaves just the same. The host reads
  the whole mount table and asks `diskutil info -plist` which physical disks
  each mount is on, whatever its device is called (a FUSE driver's or a
  snapshot's is no device node). An APFS volume's are the disks its
  container's physical stores are partitions of, so every volume of the
  container and every other partition of those disks counts. Two kinds of
  mount are not asked about. One whose file system the kernel names as a
  server's (`smbfs`, `nfs`, `afpfs`, `webdav`, `ftp`) is on no disk and is
  unmounted alone; asking about a share whose server has gone would hold up
  the eject that gets rid of it. The running system's own (`/`, `/System`,
  `/dev`) cannot leave. A drive diskutil knows no disk under leaves alone
  too.

  When diskutil cannot say which disk a mount is on (it is missing, fails,
  takes more than 10 seconds, or answers something the host cannot read),
  the host assumes the worst. A mount it cannot place counts as leaving with
  the drive being ejected, and when it is the ejected drive it cannot place,
  every mount that is on some disk counts. Refusing an eject that would have
  been fine costs a second try; taking a disk from under running work cannot
  be taken back. A refusal names the drive being ejected, the Connected
  Folder, and the drive that Connected Folder is on when it is another one.
  If the mount table cannot be read, the eject does not go ahead. A
  CoreStorage volume and an AppleRAID set are untested: there diskutil names
  the logical disk, not the disks under it. On Linux each drive is checked
  alone: the mount table names a partition rather than its disk, and which
  partitions `gio mount -e` takes with it depends on the drive.

  A busy drive and a missing tool each get a plain message. When the rest of
  a disk will not go, the message names the drives the disk holds, and says
  "may" of one the host could not place. By then diskutil has unmounted the
  volume that was asked for, and the list is read again.
- `GET /api/trash` lists the system Trash: each item's name, original path,
  deletion date, kind, size, and whether Put Back can return it.
  `POST /api/trash/put-back` returns one item to its original path. On Linux
  both follow the FreeDesktop Trash specification: the home trash at
  `$XDG_DATA_HOME/Trash`, and each volume's `.Trash/<uid>` (only under a sticky,
  non-link `.Trash`) and `.Trash-<uid>`. Trash records are untrusted: info files
  are opened without following links and read only up to 64 KiB, and `Path` is
  percent-decoded strictly. A record that names `.` or `..` or holds a control
  character is refused. A drive's item goes back only onto that drive. Folders
  are measured within a bound, without following links. Put Back never replaces
  anything; a taken name gets Finder's " copy" names. It recreates a missing
  parent folder only below an existing folder in the home folder, a Connected
  Folder, or the item's own drive. It refuses a recorded folder now reached
  through a link the person owns. Into a registered Connected Folder it records
  a History restore point that removes the item again. If that point cannot be
  recorded, the item returns to the Trash. On macOS there is no Put Back:
  AmpleFile cannot read where Finder recorded an item came from. Reading
  `~/.Trash` needs Full Disk Access, and a refusal says so. A drive's Trash
  there is `.Trashes/<uid>` on each disk volume mounted directly inside
  `/Volumes`, taken from the mount table; a share's is never read. Finding
  and reading that folder are the first calls on a drive, and they go through
  the drives guard with an 8-second limit. A drive that does not answer in
  that time, or that the guard has already marked stalled, is left out of
  the listing and of Empty Trash without another call, and keeps its Trash
  until it answers. A further drive is skipped while two file calls are
  still out. The listing and Empty Trash name skipped drives in
  `unavailableVolumes`. Sizing a drive's items and removing them, once it has
  answered, are not bounded.

- `POST /api/trash/delete` (Delete Immediately) and `POST /api/trash/empty`
  (Empty Trash) remove items from the system Trash for good. They are
  irreversible, so the window asks first. Delete Immediately acts only on ids a
  current listing minted for that disk item. A later item with the same name
  has its own id. Empty Trash takes everything in the home and drive
  trashes, recorded or not, plus leftover records and the folder-size cache.
  At the moment of each removal the host checks again that the item's trash
  folder is a real folder that resolves where it did, so a link swapped in is
  refused. A linked item is removed as the link, and a folder whatever its
  modes, without following anything inside it. The item goes before its
  record. The answer lists what was removed, what failed and why, and the ids
  no listing holds. With an `operationId` each runs as a `delete` file
  operation: it reports progress (stage `removing`, items, the item in hand)
  on `/api/file-transfer/events`, and `POST /api/file-transfer/cancel` stops it
  between items, when the answer adds `cancelled` and the ids still in the
  Trash as `notDone`. On macOS they need Full
  Disk Access for `~/.Trash`, leave Finder's `.DS_Store`, and cannot remove
  a locked item.

AmpleFile's own Recently Deleted keeps its rules; only the system Trash can be
emptied. These routes have no CLI verbs: the act lane's verbs are Connected
Folder files and the AmpleFile Agent's families, and Standard Folder routes
have none either.

Technical types, routes, and storage paths use `connected-folder`, `project`,
or `resource` where those are the precise domain terms. User-facing
copy says **Connected Folder** for the working context.

### Child threads

The pinned engine owns subagent threads, their runtime requests, and completion
delivery. Its local MCP endpoint composes the delegation toolkit with the active
Chat’s host tools. The engine reserves each delegated task in the host request
graph before launch. The host tracks the task in the kernel and holds the
Connected Folder turn’s History boundary through settlement. Child detail reads
start from a registered Chat and follow engine-recorded parent edges. Portable
Chat steps carry compact display metadata. The transcript stays in engine state.

## Storage

Every Connected Folder is backed by an ordinary content folder. Its small
portable data layer lives under `.amplefile/`: `connected-folder.json`
carries a stable, versioned identity, and `conversations/` carries
append-only Chat logs. AmpleFile reuses a valid manifest id when a moved
folder is relinked. `.amplefile/` and `.pi/` are hidden from the file list and
excluded from History capture.

Operational state stays outside the folder. Electron user data holds the
Connected Folder registry, content-addressed History objects, ignore rules,
provider credentials, and application preferences. The development API and
unpackaged Electron default to a distinct `AmpleFile Development`
application-data root, with `AMPLEFILE_STATE_DIR` and
`AMPLEFILE_DESKTOP_STATE_DIR` as explicit overrides, so development never
touches the installed app's state. A production-signed candidate uses normal
AmpleFile state by default even outside `/Applications`; it needs an explicit
`AMPLEFILE_DESKTOP_STATE_DIR` for separate app data, and that does not
isolate Keychain. The separate `AMPLEFILE_CLI_STATE_DIR` exact root keeps
packaged child CLI requests on the owning app's broker without granting a
later desktop process access to that state. A registry version newer than the
running binary stays byte-for-byte untouched and routes packaged startup to
update recovery instead of a destructive downgrade; malformed state fails
closed.

The engine keeps its sessions and the harness choices in an `engine` folder
under the app's state root. Each AI agent app keeps its own sign-in and
settings where it normally does. Image-provider API keys are in AmpleFile's
own encrypted credential store in the application profile. A harness's project
configuration, such as `.pi/` or `.claude/`, stays in the Connected Folder as
the person's own files.

Disconnecting a linked Connected Folder keeps its ordinary files and
`.amplefile/`. Deleting a managed Connected Folder moves the managed folder,
with its machine-local History, into Recently Deleted. Removal first records
a machine-local intent and installs a whole–Connected Folder runtime fence
before final cleanup. Interrupted intents stay hidden until startup recovery. Managed deletion atomically claims the
exact canonical directory under a random, transaction-bound path on the same
filesystem, revalidates and records that claim, and moves only the claim,
never a later replacement at the registered path
([Recently Deleted](act-ledger.md#recently-deleted)).

File change streams keep the logical Connected Folder root as the
access-policy boundary but pass a `realpath`-canonical root to native
`fs.watch`. Where the host does not support recursive watching, the watcher
falls back to non-recursive watching.

Folders synchronized by Google Drive for desktop or other desktop sync tools
can become Connected Folders like any other local folder. Native cloud-provider
mirroring is a separate feature and should use a provider-neutral adapter
with stable remote ids and explicit conflict handling.

## Connected Folder authorization

Creating or connecting a Connected Folder is the single act that lets Chats
run in that exact folder; there is no trust prompt on top of it. The Connected
Folder registry is the one source, so the renderer, local API, kernel, and CLI
projection cannot drift, and a disconnected folder gets no more Chats.
Registration is not code review: the harness that runs a Chat works with the
current user's permissions and may load project configuration from the folder
by its own rules, and synchronized or source-controlled content can change
later.

## Packaging

The packaged app contains the compiled Electron and local API runtime, the
renderer, Pi production dependencies, the AmpleFile Engine with the Node that
runs it, icons, and the external CLI shims. The engine sits in the app's
resources (`engine/`), outside the archive. The
runtime, the dependencies, and the renderer for the file manager windows and the
AmpleFile Agent popover are archived in `app.asar`; the main process serves
the renderer from the archive (`dist/web-local`) through the internal
`amplefile-desktop://app` scheme, so no window code ships as loose files. The
shims stay outside `app.asar` while Electron keeps the `RunAsNode`, Node
options, and CLI inspect fuses disabled, loads the app only from the archive,
and validates embedded ASAR integrity.

Electron Builder packages the Apple-silicon Mac app. The structural lane
creates an ad hoc signed `AmpleFile Local Smoke.app`, DMG, ZIP, both
blockmaps, `latest-mac.yml`, and checksums, then verifies the bundle, fuses,
packaged JXA CLI helper, and mounted image. The local smoke has a distinct
bundle id, build channel, and application-data directory, and its runtime
never starts the production updater. Developer ID signing, notarization, and
production-identity interactive testing are a separate release mode.

macOS uses a hidden-inset native title bar with traffic lights and native
application, File, Edit, View, Window, and Help menus. Sidebar vibrancy is
limited to structural chrome when reduced transparency is off; content
surfaces stay opaque with a theme-matched solid fallback. Packaged child
processes inherit `AmpleFile.app/Contents/bin`, so the CLI can address the
exact app without changing a shell profile.

`desktop:prepare` builds the engine and the production renderer, compiles
Electron, and runs the desktop preflight. The package contains no private Skill catalog, provider key, or signing
material. See
[macOS build lanes](macos-build.md) for verification and publishing.

## Linux desktop candidate

[Linux builds](linux-build.md) documents the native CLI, encrypted credential
backends, XDG Standard Folders and portal Computer Control. Read v1 and act v3
keep their existing semantics; the native Rust transport introduces no new
product verbs. The app owns one optional ComputerSessionService and shares
its native facilities only with explicit full-trust Chat identities. Renderer
setup sees status and start/stop actions, never native leases or screen data.
