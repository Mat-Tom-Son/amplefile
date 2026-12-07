---
name: amplefile
description: Work with AmpleFile Connected Folders, Workers, Chats, History, and Automations through the installed amplefile command.
---

# AmpleFile

A Connected Folder is an ordinary folder with its own Worker. The AmpleFile Agent coordinates across Connected Folders. The desktop app must be running to perform an act.

Run `amplefile context --json` to find the Connected Folder containing your working directory. Use `amplefile connected-folders list --json` to see the registered folders. Specify the folder's id using `--connected-folder` for every act inside it.

Use `--json` and inspect the exit status and response. Use AmpleFile's verbs for file changes so the person can trace and undo the effect. Keep the request UUID for any act whose outcome you need to recover. A timeout can leave the act running. Use `amplefile receipts show --id <uuid> --json` to check its receipt before taking further action. Respect a refusal when work is busy.

To ask the folder's Worker, run `amplefile chat send --connected-folder <id> --new --message <text> --request-id <uuid> --json`. Follow its task with `amplefile chat wait --connected-folder <id> --task <task-id> --json`. Address a pending question explicitly. Use `amplefile requests show --request <request-id> --json` for the durable request record where your scope permits it. Use `amplefile agent send --new --message <text> --json` for work that spans Connected Folders.

Use `amplefile help <command> --json` for the arguments and actions available on this computer. The person manages provider credentials through the installed harness. Keep credentials out of messages and command lines.
