# Parity register: shared audit brief

This folder holds the register of places where the Rust rebuild does not match the current Linux prerelease. Each audit session writes one JSON file here for its slice, and the files are merged into `register.json` and `register.md`.

## What is compared

- **Reference:** the shipped Linux prerelease `linux-0.4.1` (tag commit `a11465b3`), installed on this machine as the RPM `amplefile-desktop-0.4.1-1` under `/opt/AmpleFile`.
  - Read-only source export: `/tmp/claude-1000/-home-mat-Documents-Dev-amplefile/0e469e59-aa15-49c5-b7cd-e0152543a9a9/scratchpad/ref-linux-0.4.1`. It contains `src/`, `desktop/`, `web-local/`, `docs/`, `scripts/vocabulary/`, `package.json`, `README.md` and `AGENTS.md`.
  - Anything else, including `tests/`, `scripts/` and `electron-builder.desktop.cjs`, can be read with `git -C /home/mat/Documents/Dev/amplefile show linux-0.4.1:<path>` or `git -C /home/mat/Documents/Dev/amplefile grep <pattern> linux-0.4.1 -- <path>`.
  - If the export is missing, use those git commands for everything.
- **Rebuild:** the GPUI and Rust app in `/home/mat/Documents/Dev/amplefile-rust-rebuild`, branch `codex/rust-rebuild`. Audit the working tree as it is, including uncommitted and untracked files.
  - Crates: `amplefile-desktop` (window), `amplefile-core`, `amplefile-engine`, `amplefile-host`, `amplefile-cli`, `amplefile-computer`, `amplefile-platform`, `amplefile-clipboard`. Also `native/linux-wayland`.
  - Its own parity notes are `docs/native-rust.md`, `benchmarks/native/status.json` and `benchmarks/native/product-parity/README.md`. Use them as leads, never as proof.

The question for every finding: **where does the rebuild not match what linux-0.4.1 does for a person, an agent, or the system?** That covers:
- something missing
- something partly there
- something that behaves differently
- something only the rebuild does
- a doc in the rebuild that claims something its code doesn't do

## Rules

- **Read-only.** Another agent is editing the rebuild right now, and the owner is closing findings while you work.
  - Do not run `cargo`, `npm`, builds or tests.
  - Do not launch either app or the installed `amplefile` command.
  - Do not edit, move or delete anything in either tree.
  - Use only git commands that read: `log`, `show`, `grep`, `diff`, `ls-tree`, `status`.
  - The one file you write is your own register JSON in this folder.
- **Line numbers move.** Re-check every Rust `file:line` just before you write the file. If a finding you were given as a lead is already fixed, leave it out and list its title under `closedOnArrival`.
- **This is a 14 GB machine with several sessions running.** Keep shell output small and don't start anything long-running. You may use subagents for breadth; give them these same rules.
- **Excluded from the register:**
  - **The built-in Browser pane.** It is a declared scope cut. Record it as exactly one `scope-cut` finding in the session that owns it. Workers' browser tools belong to the engine session.
  - **macOS-only behavior.**

## Depth

Be exhaustive within your slice. Each distinct mismatch is its own finding; do not bundle "five context-menu items are missing" into one row. A thorough slice usually has 40 to 120 findings.

Work in two passes:
1. **Reference first.** List what linux-0.4.1 offers from its source: components, menus and their items, IPC handlers, routes, settings, keyboard shortcuts, user-visible strings, error and refusal messages, limits and defaults. Then find each one in the rebuild.
2. **Rebuild second.** Walk the rebuild for behavior that linux-0.4.1 doesn't have.

Count differences in wording, defaults, limits and ordering, but rank them low.

## Finding format

Write `/home/mat/Documents/Dev/amplefile-rust-rebuild/benchmarks/native/parity-register/<slice-id>.json`:

```json
{
  "slice": "FE-WIN",
  "auditedAt": "2026-12-08T…",
  "rebuildHead": "<git rev-parse --short HEAD> plus 'dirty' when the tree has changes",
  "scope": "one sentence on what this slice covered",
  "notCovered": ["areas you could not reach, and why"],
  "closedOnArrival": ["titles of leads that are already fixed"],
  "findings": [
    {
      "id": "FE-WIN-001",
      "title": "Short imperative-free statement of the gap, e.g. 'Trash opens in its own window instead of the tab'",
      "area": "Sidebar",
      "severity": "P1",
      "kind": "missing",
      "reference": { "behavior": "What 0.4.1 does, concretely.", "evidence": ["web-local/src/components/file-manager/TrashView.tsx:42"] },
      "rust": { "state": "What the rebuild does instead, or 'none'.", "evidence": ["crates/amplefile-desktop/src/trash.rs:175"] },
      "closeWhen": "An observable check that would show the gap is closed.",
      "confidence": "verified",
      "related": ["BE-DOM-014"],
      "status": "open"
    }
  ]
}
```

- `severity`:
  - **P0** — data loss, security or safety, profile or upgrade compatibility, or anything that blocks the rebuild from replacing the prerelease.
  - **P1** — something a person, agent or script uses in 0.4.1 is missing or works differently.
  - **P2** — partial support, secondary paths, edge cases or limits.
  - **P3** — wording, layout or cosmetic differences.
- `kind`:
  - `missing`
  - `partial`
  - `different` — the same feature behaves differently
  - `rust-only` — the rebuild does something 0.4.1 doesn't
  - `doc` — a rebuild doc claims something its code doesn't do
  - `scope-cut`
- `confidence`:
  - `verified` — you saw both sides in code.
  - `likely` — you saw one side and searched thoroughly for the other.
  - `unverified` — use it sparingly and say why in `rust.state`.
- Evidence paths:
  - Reference paths are relative to the export root, or prefixed `linux-0.4.1:` for files read through git.
  - Rust paths are relative to the rebuild root.
- `related` is optional. Use it for an ID in another slice when you know of one.
- Number IDs in order, with three digits.

## Slices

| Slice | Covers |
| --- | --- |
| `FE-WIN` | File window: sidebar, folder tabs, windows, file list views, path bar, search UI, Trash/Recents/Drives views, toolbar, menus and context menus, keyboard shortcuts, selection, drag and drop and clipboard as the person experiences them, previews and thumbnails, file jobs progress |
| `FE-PANEL` | Right panel and conversation UI: Info, History panel, Customize Connected Folder, Worker Chat (composer, attachments, mentions, model and reasoning pickers, context and compaction, titles, lifecycle, child Chats, questions), AmpleFile Agent window or popover, overview, Set Up for Me, suggestions, product tour |
| `FE-SET` | Settings (every pane), modal dialogs and sheets (conflicts, Go to Folder, rename, delete confirmations), the AmpleFile file chooser, visual design and theming, user-visible copy and terminology, accessibility across all surfaces |
| `BE-ENG` | Engine and harnesses: each vendor protocol, runtime and permission modes, discovery, install, sign-in and updates, model catalog and choices, turn lifecycle, Stop, steering, compaction, titles, the Worker tool catalog (every tool name, schema and behavior, browser tools included), delegation and child work, image providers, Computer Control, instructions and context given to Workers |
| `BE-DOM` | Domain services: Connected Folder identity, registry, nesting, Role, ignore rules; file operations and cross-disk moves; History capture and restore; Recently Deleted; system Trash; conflicts; search, Smart Search indexing, OCR and recall; requests, questions, answers, handoff and waiting; Automations (declarations, schedules, folder triggers, follow-up rules, limits); receipts and the act ledger; jobs and worktrees |
| `BE-PLAT` | CLI (every verb, flag, JSON shape, exit code and error message), act lane, tokens and protocol, Settings → Command Line effects, the outside-agent Skill, host lifecycle (single instance, open paths, quit, tray, still-running notice, sleep and wake), secrets storage, profile and state-directory compatibility and upgrade, OS integration (FileManager1, portal, MIME, desktop entries, icons, terminal), packaging, signing, updates, About, and test-suite coverage gaps |
