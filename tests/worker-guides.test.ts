import assert from "node:assert/strict";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

import { installWorkerGuides, workerGuidesNote } from "../src/local/agent/worker-guides.js";
import { parseAmpleFileCliActArgv } from "../src/local/cli/act-commands.js";

/**
 * Set up for me reorganizes a person's folder, so it has to follow the rule
 * the Worker guide teaches: moves, renames, and new folders go through the
 * restore-pointed `amplefile files` verbs, never raw tools. And it promises
 * only the undo History actually reports.
 */
const skillPath = fileURLToPath(new URL("../resources/guides/set-up-connected-folder.md", import.meta.url));

test("a start puts this build's guides where any harness can read them, and the Worker's instructions say where", async (t) => {
  const stateRoot = await mkdtemp(join(tmpdir(), "amplefile-worker-guides-"));
  t.after(() => rm(stateRoot, { recursive: true, force: true }));
  await installWorkerGuides(stateRoot);
  const installed = join(stateRoot, "guides", "set-up-connected-folder.md");
  assert.equal(await readFile(installed, "utf8"), await readFile(skillPath, "utf8"));
  const note = workerGuidesNote(stateRoot);
  assert.ok(note.includes(`\`${installed}\``), "the note names the file by its full path");
  assert.match(note, /read that guide in full/);
  assert.match(note, /Set Up for Me and Organize/);
});

test("Set up for me organizes with the AmpleFile file verbs, never raw mkdir or mv", async () => {
  const skill = await readFile(skillPath, "utf8");
  assert.doesNotMatch(skill, /mkdir -p|mv -n/, "no raw folder or move commands");
  for (const verb of ["files mkdir", "files move", "files rename"]) {
    assert.ok(skill.includes(`amplefile ${verb} --connected-folder <id>`), `the guide shows ${verb} with --connected-folder`);
  }
  assert.match(skill, /refuse rather\s+than overwrite/);
  assert.match(skill, /next free ` \(2\)`/, "a name clash still becomes \" (2)\", chosen by the Worker");
  assert.match(skill, /`fromPath` and `path`/, "the receipts supply the list of moves");

  // Every example command parses with the CLI's own act parser, so the guide
  // never teaches a flag the verbs do not take.
  const examples = skill.split("\n").map((line) => line.trim()).filter((line) => line.startsWith("amplefile files "));
  assert.ok(examples.length >= 3);
  for (const example of examples) {
    const argv = shellWords(example.replace("<id>", "connected-folder-1")).slice(1);
    const parsed = parseAmpleFileCliActArgv(argv);
    assert.equal(parsed.connectedFolder, "connected-folder-1", example);
    assert.equal(parsed.output, "json", example);
  }
});

test("Set up for me promises only the undo History reports", async () => {
  const skill = await readFile(skillPath, "utf8");
  assert.doesNotMatch(skill, /every change here can be undone/);
  assert.match(skill, /History took a\s+restore point before this turn \(check its coverage in your turn context/);
  assert.match(skill, /when your turn context shows History captured a restore point/);
  assert.match(skill, /each move and rename has its own restore point/);
});

test("Set up for me also writes the Role, with a command the CLI's own parser accepts", async () => {
  const skill = await readFile(skillPath, "utf8");
  assert.match(skill, /## 4\. Say what it is for/);
  const examples = skill.split("\n").map((line) => line.trim()).filter((line) => line.startsWith("amplefile connected-folders role set "));
  assert.equal(examples.length, 1);
  const parsed = parseAmpleFileCliActArgv(shellWords(examples[0]!.replace("<this connected-folder's id>", "connected-folder-1")).slice(1));
  assert.equal(parsed.name, "connected-folders.role.set");
  assert.equal(parsed.connectedFolder, "connected-folder-1");
  assert.deepEqual(Object.keys(parsed.role ?? {}).sort(), ["accepts", "askFor", "produces", "purpose"]);
  // A look-only request leaves the folder's description alone.
  assert.match(skill, /not write Worker instructions or a Role/);
});

function shellWords(line: string): string[] {
  return [...line.matchAll(/"([^"]*)"|(\S+)/g)].map((match) => match[1] ?? match[2]!);
}
