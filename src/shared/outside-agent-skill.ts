import { productIdentity } from "./product-identity.js";

/** The names the skill speaks; the identity file supplies both, so a rename changes them here too. */
export interface OutsideAgentSkillIdentity {
  productName: string;
  cliCommand: string;
}

/** The skill's own name and the folder it lives in under another agent's skills folder. */
export function outsideAgentSkillName(identity: OutsideAgentSkillIdentity = productIdentity): string {
  return identity.cliCommand;
}

/**
 * The skill another AI agent (Claude Code, Codex, or any agent that reads
 * SKILL.md) uses to drive this app through its command. It stays short on
 * purpose: the rules, how to look around, and
 * the few recipes an outside agent needs, each a real command line. For
 * anything more it sends the agent to the command's own help, which is always
 * current, so the skill never becomes a second copy that drifts.
 * tests/outside-agent-skill.test.ts checks every command it cites against
 * that help.
 */
export function outsideAgentSkill(identity: OutsideAgentSkillIdentity = productIdentity): string {
  const product = identity.productName;
  const cli = identity.cliCommand;
  const agent = `${product} agent`;
  return `---
name: ${outsideAgentSkillName(identity)}
description: Drive ${product} on this computer from the command line. List Connected Folders, hand work to a folder's Worker and wait for the result, ask the ${agent} to coordinate across folders, follow requests, undo changes, and run Automations. Use when the person asks you to do something in their ${product} Connected Folders or with their Workers.
---

# ${product}

${product} gives folders on this computer their own AI Worker. A **Connected Folder** is an ordinary folder with a Worker of its own, and Connected Folders can sit inside other Connected Folders. The **${agent}** sits above all of them: it sees every Connected Folder, hands work to their Workers, and follows it to the end. The \`${cli}\` command drives all of it, and the ${product} app must be open for any command that does work.

## Rules

- Add \`--json\` to every command and read the result. Exit code 0 means it worked.
- Name the Connected Folder on every command that acts inside one: \`--connected-folder <id or exact name>\`. Worker and History commands need a Connected Folder. No command reaches the computer's Trash.
- Every command that changes something runs at once and leaves a receipt. Prefer these commands to your own file tools inside a Connected Folder: they keep History restore points and Recently Deleted, and raw edits do not. When one is refused, report the refusal instead of working around it.
- Never enter, read, or pass on API keys or passwords. The person sets those up in ${product}'s Settings.
- A command cut off before it answers (a shell timeout, say) may still run. Give an act you may need to trace its own id. Save it with \`id=$(uuidgen)\` and pass \`--request-id "$id"\`; then \`${cli} receipts show --id <that id> --json\` says whether it ran. To retry, send the same command under the same id: it never runs twice while the receipt journal still holds that id (at least five minutes; \`journalSince\` says how far back). Never use a new id while it may still run.
- Don't loop, poll, or sleep. Wait once with the wait commands below.
- \`${cli} help <command>\` has exact usage, for example \`${cli} help chat\`, \`${cli} help collaborate\`, \`${cli} help automations\`.

## Look around

- \`${cli} context --json\`: the Connected Folder for the current directory, if there is one.
- \`${cli} connected-folders list --json\`: every Connected Folder with its id, name, folder, and the Connected Folder it sits inside.
- \`${cli} chats list --connected-folder <id> --json\`: that folder's Chats.
- \`${cli} requests list --json\`: work in flight across Connected Folders.
- \`${cli} agent overview --json\`: what is running, what needs the person, and what changed.

## Hand work to a Worker

1. \`${cli} chat send --connected-folder <id> --new --message "<task>" --json\` starts a Chat and returns a task id. Use \`--message-file <path>\` for a long task, or \`--conversation <id>\` instead of \`--new\` to continue a Chat.
2. \`${cli} chat wait --connected-folder <id> --task <task id> --json\` returns when the turn ends or when the Worker is waiting on an answer, and says which. Add \`--timeout <seconds>\` to bound it.
3. \`${cli} chat result --connected-folder <id> --task <task id> --json\` reads the reply.

If the Worker asked a question, \`${cli} chat answer --connected-folder <id> --question <question id> --answer "<text>" --json\` answers it, and the Worker continues once.

## Work across Connected Folders

- Ask the ${agent}: \`${cli} agent send --new --message "<what you need>" --json\`, then \`${cli} agent wait --task <task id> --json\` and \`${cli} agent result --task <task id> --json\`. It hands each part to the right Worker.
- \`${cli} requests show --request <id> --json\` follows one piece of work: the Workers it went to, their questions, and each result.
- A Connected Folder inside another belongs to its own Worker. Send each part of a task to the Connected Folder that owns it.

## Files, History, and undo

- \`${cli} files add --connected-folder <id> --from "<absolute path>" --to "<folder>" --json\` copies material in with a restore point. \`${cli} files move --connected-folder <id> --path "<item>" --to "<folder>" --json\` moves an item inside the Connected Folder. Rename and delete also select the item with \`--path\`; see \`${cli} help files\`.
- \`${cli} search --connected-folder <id> --query "<text>" --json\` searches a Connected Folder's files and Chats.
- \`${cli} history list --connected-folder <id> --json\` lists restore points, and \`${cli} history restore --connected-folder <id> --checkpoint <id> --json\` goes back to one.
- \`${cli} recently-deleted list --json\` and \`${cli} recently-deleted restore --entry <id> --json\` bring back what was deleted.

## Automations

- \`${cli} automations list --json\` lists them; \`${cli} automations show --automation <id> --json\`, \`${cli} automations run --automation <id> --json\`, and \`${cli} automations receipts --automation <id> --json\` inspect and run one.
- \`automations run\` returns the run's id as soon as it starts, without waiting; while another run of it is still going, it says it started nothing. \`${cli} automations status --automation <id> --run <run-id> --json\` reads that run, and \`${cli} automations wait --automation <id> --run <run-id> --json\` holds until it finishes.
- Turning one on, and writing a new one, are in \`${cli} help automations\`. Only do either when the person asks.

## Report

Say what you did in plain words, which Connected Folders and Workers it touched, and anything still running or waiting on the person. If you changed or deleted something, say how to undo it.
`;
}
