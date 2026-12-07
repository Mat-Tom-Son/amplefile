<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="desktop/assets/brand/amplefile-lockup-dark.svg" />
    <img src="desktop/assets/brand/amplefile-lockup.svg" alt="AmpleFile" width="420" />
  </picture>
</p>

<p align="center">Workers for the folders you work in.</p>

<p align="center">
  <a href="https://github.com/Mat-Tom-Son/amplefile/releases/latest">Download for Mac</a> ·
  <a href="https://www.amplefile.com/">Website</a> ·
  <a href="docs/README.md">Docs</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

<p align="center">
  <img src="docs/images/amplefile-window.png" alt="The AmpleFile window: a sidebar of Standard Folders and Connected Folders, a folder's files, and a right panel with the Worker's recent changes, Automations, and the message box." width="860" />
</p>

AmpleFile is an open-source desktop file manager for the ordinary folders
you already work in, with an AI **Worker** for each one. It is for people who
keep their work in folders—research, writing, planning, paperwork, code—and
want an assistant that works on the actual files, beside the originals,
instead of copies pasted into a chat.

For example: open a folder of vendor quotes, ask for a comparison, and have the
Worker write a decision brief next to them. Come back tomorrow and pick up the
same conversation.

A Chat can delegate work in its folder to another Ready AI agent app and model.
Open the disclosure beside its title to inspect a child or answer a question.
Delegated tasks appear in the [request record](docs/collaboration-contract.md#delegation-inside-a-chat).

## Install

1. [Download the latest release](https://github.com/Mat-Tom-Son/amplefile/releases/latest)
   for an Apple-silicon Mac running macOS 13.5 or later and drag AmpleFile to Applications.
2. Open it. First run connects your AI: it lists the AI agent apps on your
   Mac (Claude Code, Codex, Antigravity, GitHub Copilot, or Pi). Pick a ready app or use its
   setup row in the tour or **Settings → AI Providers**. Chats use the account
   connected to that app and may incur charges. Change the model anytime in
   **Settings → AI Models**.
3. On the card that appears, choose **Set Up for Me** to have the Worker
   organize the folder and give it a look, or just start a Chat.

Files stay on your computer. Content a Worker uses goes to the AI agent app
you choose and the model provider behind it; see [Privacy](PRIVACY.md).

Linux x64 previews provide RPM, DEB and AppImage packages, including Computer Control.
Download the [Linux 0.3.5 prerelease](https://github.com/Mat-Tom-Son/amplefile/releases/tag/linux-0.3.5);
see [Linux builds](docs/linux-build.md) for setup and verification. Earlier
previews are tagged `linux-test-*` and new ones `linux-*`. On Fedora,
an RPM signed for AmpleFile's package repository adds that repository when it
is installed, so later previews arrive with the system's software updates
([Package repository](docs/linux-build.md#package-repository)).

## Run from source

You need Git, **Node 24**, and **npm 11.16 or newer** (check `npm --version`;
some Node 24 releases bundle an older npm).

```sh
git clone https://github.com/Mat-Tom-Son/amplefile.git
cd amplefile
npm ci
npm run engine:build
npm run local:dev
```

`engine:build` builds the AmpleFile Engine, which runs every Chat; the first
build needs a network connection. Open **http://localhost:5173** for the app
in a browser, or
**http://localhost:5173/?fixture=connected-folder** for a preview with sample
data that needs no model or folder. [Contributing](CONTRIBUTING.md) covers the
native app, tests, and what to do when the toolchain is wrong.

## How it works

- **Connected Folders.** Each Connected Folder is an ordinary folder you chose,
  with its own Worker and Chats. It is never moved or converted; it stays usable
  in Finder and your other tools. Connected Folders can nest, and `@` in a
  message box addresses a Worker. Open a Worker Chat with one click under **Chats** in the sidebar.
  Its row shows when the Worker has a question or a new reply. Answer a live harness question in the Chat to continue the same turn.
- **Any folder.** The window also opens your Desktop, Documents, Downloads,
  and any other folder on your computer, from Go to Folder, the path bar, or
  Finder, as plain folders with no Worker until you connect one.
- **The AmpleFile Agent** lives in the menu bar, above all your Connected
  Folders. Ask it what needs attention, or have it hand work to a Worker; the
  Worker reports back, and asks rather than guesses when it needs something.
  See the [collaboration experience](docs/collaboration-experience.md).
- **Automations** run fixed steps on a schedule or after chosen files change.
  They are deterministic, optional, and can be turned off.
  A step can keep its own model, and a files step can deliver the exact files
  another step saved in History. See
  [Automations](docs/automations.md).
- **Nothing is lost.** What a Worker or the AmpleFile Agent does happens right
  away and leaves a record you can read in the app. **History** keeps versions
  of your files, and anything History cannot keep waits in
  **Recently Deleted** for 30 days.
- **Tools.** Workers can use a [built-in browser](docs/built-in-browser.md),
  run long commands as [background jobs](docs/background-jobs.md), use
  [collaboration and Git tools](docs/worker-tools.md), and, once you allow it
  in **Settings → Computer Control**, see the screen and use the mouse and
  keyboard ([details](docs/extension-foundation.md#computer-control)).
- **Other agents.** **Settings → Command Line** adds the `amplefile` command so
  Claude Code, Codex, and other shell agents can hand work to your Workers and
  follow it. Use `amplefile tasks list --connected-folder <id>` to see running work
  in one Connected Folder. A correction can be sent to the running turn by its task ID.
  Each accepted act returns a receipt id for `amplefile receipts show --id <id>`.
  Search covers file, folder, and link names, file text, and Chats.
  Each Connected Folder starts with Smart Search off. Choose **Smart Search** in its **Info** tab to index it.
  In Settings → Search, turn off **Smart Search** to delete
  this computer’s search indexes and keep searching by name and file text.
  When Smart Search is off for an individual Connected Folder, ranked search
  across folders names the folder it skipped.
  See [the AmpleFile Agent and CLI](docs/amplefile-agent-and-cli.md).

Built with Electron, React, and TypeScript. Chats run on the AI agent apps
already on your computer through the AmpleFile Engine, built from
[T3 Code](https://github.com/pingdotgg/t3code)'s server.
The [docs map](docs/README.md) covers architecture, product contracts, and
release procedures.

## Help build AmpleFile

AmpleFile is an actively developed independent project, and help building and
maintaining it is welcome: UI polish, reliable tests, clearer onboarding, and
real-world bug reports. [Open an issue](https://github.com/Mat-Tom-Son/amplefile/issues/new/choose)
or start with the [contributing guide](CONTRIBUTING.md).

[MIT License](LICENSE) · [Security](SECURITY.md) · [Privacy](PRIVACY.md) · [Development](docs/development.md)
