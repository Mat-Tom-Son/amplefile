---
name: amplefile-native
description: Drive the AmpleFile native preview through its own amplefile-native command and AmpleFile Rust Development profile. Use when the person asks you to work with Connected Folders or Workers in the native preview.
---

# AmpleFile

AmpleFile gives folders on this computer their own AI Worker. A **Connected Folder** is an ordinary folder with a Worker of its own, and Connected Folders can sit inside other Connected Folders. The **AmpleFile Agent** sits above all of them: it sees every Connected Folder, hands work to their Workers, and follows it to the end. The `{{command}}` command drives all of it, and the AmpleFile app must be open for any command that does work.

## Rules

- Add `--json` to every command and read the result. Exit code 0 means it worked.
- Name the Connected Folder on every command that acts inside one: `--connected-folder <id or exact name>`. Worker and History commands need a Connected Folder. No command reaches the computer's Trash.
- Every command that changes something runs at once and leaves a receipt. Prefer these commands to your own file tools inside a Connected Folder: they keep History restore points and Recently Deleted, and raw edits do not. When one is refused, report the refusal instead of working around it.
- Never enter, read, or pass on API keys or passwords. The person sets those up in AmpleFile's Settings.
- A command cut off before it answers (a shell timeout, say) may still run. Give an act you may need to trace its own id. Save it with `id=$(uuidgen)` and pass `--request-id "$id"`; then `{{command}} receipts show --id <that id> --json` says whether it ran. To retry, send the same command under the same id: it never runs twice while the receipt journal still holds that id (at least five minutes; `journalSince` says how far back). Never use a new id while it may still run.
- Don't loop, poll, or sleep. Wait once with the wait commands below.
- `{{command}} help <command>` has exact usage, for example `{{command}} help chat`, `{{command}} help collaborate`, `{{command}} help automations`.

## Look around

- `{{command}} context --json`: the Connected Folder for the current directory, if there is one.
- `{{command}} connected-folders list --json`: every Connected Folder with its id, name, folder, and the Connected Folder it sits inside.
- `{{command}} chats list --connected-folder <id> --json`: that folder's Chats.
- `{{command}} requests list --json`: work in flight across Connected Folders.
- `{{command}} agent overview --json`: what is running, what needs the person, and what changed.

## Hand work to a Worker

1. `{{command}} chat send --connected-folder <id> --new --message "<task>" --json` starts a Chat and returns a task id. Use `--message-file <path>` for a long task, or `--conversation <id>` instead of `--new` to continue a Chat.
2. `{{command}} chat wait --connected-folder <id> --task <task id> --json` returns when the turn ends or when the Worker is waiting on an answer, and says which. Add `--timeout <seconds>` to bound it.
3. `{{command}} chat result --connected-folder <id> --task <task id> --json` reads the reply.

If the Worker asked a question, `{{command}} chat answer --connected-folder <id> --question <question id> --answer "<text>" --json` answers it, and the Worker continues once.

## Work across Connected Folders

- Ask the AmpleFile Agent: `{{command}} agent send --new --message "<what you need>" --json`, then `{{command}} agent wait --task <task id> --json` and `{{command}} agent result --task <task id> --json`. It hands each part to the right Worker.
- `{{command}} requests show --request <id> --json` follows one piece of work: the Workers it went to, their questions, and each result.
- Preview addition: `{{command}} requests checklist --task <id> --items '[{"text":"Review files","status":"doing"}]' --json` updates your live task's checklist. Use `todo`, `doing`, or `done` for each item's status. Include `--connected-folder <id>` for a Worker task.
- A Connected Folder inside another belongs to its own Worker. Send each part of a task to the Connected Folder that owns it.

## Files, History, and undo

- `{{command}} files add --connected-folder <id> --from "<absolute path>" --to "<folder>" --json` copies material in with a restore point. `{{command}} files move --connected-folder <id> --path "<item>" --to "<folder>" --json` moves an item inside the Connected Folder. `{{command}} files rename --connected-folder <id> --path "<item>" --name "<new name>" --json` renames it. `{{command}} files delete --connected-folder <id> --path "<item>" --json` removes it with recovery.
- `{{command}} search --connected-folder <id> --query "<text>" --json` searches a Connected Folder's files and Chats.
- `{{command}} history list --connected-folder <id> --json` lists restore points, and `{{command}} history restore --connected-folder <id> --checkpoint <id> --json` goes back to one.
- `{{command}} recently-deleted list --json` and `{{command}} recently-deleted restore --entry <id> --json` bring back what was deleted.

## Automations

- `{{command}} automations list --json` lists them; `{{command}} automations show --automation <id> --json`, `{{command}} automations run --automation <id> --json`, and `{{command}} automations receipts --automation <id> --json` inspect and run one.
- `automations run` returns the run's id as soon as it starts, without waiting; while another run of it is still going, it says it started nothing. `{{command}} automations status --automation <id> --run <run-id> --json` reads that run, and `{{command}} automations wait --automation <id> --run <run-id> --json` holds until it finishes.
- Turning one on, and writing a new one, are in `{{command}} help automations`. Only do either when the person asks.

The native CLI also accepts `--harness` and `--model` on `chat send` and `agent send` for an explicit model choice.

Preview addition: `{{command}} automations restore --receipt <delete receipt id> --json` restores a deleted Automation from its deletion receipt.

## Report

Say what you did in plain words, which Connected Folders and Workers it touched, and anything still running or waiting on the person. If you changed or deleted something, say how to undo it.
