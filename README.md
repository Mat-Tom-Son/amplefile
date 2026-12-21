<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="desktop/assets/brand/amplefile-lockup-dark.svg" />
    <img src="desktop/assets/brand/amplefile-lockup.svg" alt="AmpleFile" width="420" />
  </picture>
</p>

<p align="center">Workers for the folders you work in.</p>

AmpleFile is a local-first file manager for the ordinary folders you already use. Connect a folder to give it a **Worker**, its own Chats and file History. Ask the Worker to compare vendor quotes and write a decision brief beside the originals. Open the same folder in any file manager and return to the Chat later.

## Install

The [released AmpleFile](https://github.com/Mat-Tom-Son/amplefile/releases) is available for Apple-silicon Macs and as a Linux prerelease. This checkout builds **AmpleFile Rust Development**. The GPUI desktop opens files and folders. A separate Rust Engine owns accepted Worker turns and Automations. The shell CLI connects to that Engine for acts and can read the Connected Folder registry when the desktop is closed.

On Apple silicon, [the native Mac build](docs/native-macos.md) requires macOS 14.0 or later. The development app has its own profile and `amplefile-native` command. The separately named structural package verifies the installer and ZIP without subscribing to updates. Only the signed distribution is designed to replace the Mac installation. The in-app Browser pane is deferred in Rust.

On Linux, the preview package is `amplefile-native-local`, its desktop app ID is `com.amplefile.desktop.rust-development`, and its installed command is `/usr/bin/amplefile-native`. It runs beside the release with its own profile, credential store entries, desktop registrations and outside-agent Skill. Settings lets you choose which app handles folders and file dialogs. The in-app Browser pane is deferred. [Linux preview build and installation](docs/native-linux.md)

Open a folder and use **Connect This Folder** in Info. **Settings → AI Providers** checks the AI agent apps installed on your computer. Choose a ready model in **Settings → AI Models**. Chats use the account connected to the chosen app. Files stay on your computer and content the Worker uses goes to that AI agent app and its model provider. [Privacy](PRIVACY.md)

## Work in AmpleFile

- **Files and Chats.** Open, search and organize ordinary folders. Add a Worker by connecting one. Each Chat stays with its Connected Folder. Answer a question in its owning Chat or use the sidebar to return to working Chats.
- **AmpleFile Agent.** Ask what needs attention or hand work across Connected Folders. See how the request links its tasks, questions and results. [Collaboration](docs/collaboration-experience.md)
- **Automations.** Run declared, ordered steps on a schedule or after selected files change. A file step can deliver the exact files from a previous Worker step. [Automations](docs/automations.md)
- **History and Recently Deleted.** Restore versions of files and recover items the app moved to Recently Deleted. CLI acts return receipts you can look up after a wait ends. [Act ledger](docs/act-ledger.md)
- **Other agents.** **Settings → Command Line** makes the preview's `amplefile-native` command available in Terminal and can add a preview Skill for supported shell agents. Run `amplefile-native context --json` to see the Connected Folder for your working directory. [CLI guide](docs/amplefile-agent-and-cli.md#rust-preview)

## Build from source

Install the [platform prerequisites](CONTRIBUTING.md#prerequisites). The default build embeds the document reader’s models. The first command downloads them once and checks the cached files on later runs.

```sh
python3 scripts/fetch-reader-models.py
cargo build --workspace --locked -j 3
scratch=$(mktemp -d /tmp/af-dev.XXXXXX) &&
  mkdir "$scratch/folder" &&
  AMPLEFILE_DESKTOP_STATE_DIR="$scratch/profile" target/debug/amplefile-desktop "$scratch/folder"
```

Pass a file path to `target/debug/amplefile-desktop` to open its containing folder with that file selected. Run `target/debug/amplefile help` to inspect the development CLI, installed as `amplefile-native`. On Linux, closing the last file window leaves the Engine available for accepted work and enabled Automations. **File → Quit** saves the desktop session and stops the Engine.

[Contributing](CONTRIBUTING.md) covers system libraries, isolated profiles and verification. For a Mac app with Smart Search, [build the Apple silicon preview](docs/native-rust.md#build-the-apple-silicon-preview). [Security](SECURITY.md) describes how to report a vulnerability. [MIT license](LICENSE)
