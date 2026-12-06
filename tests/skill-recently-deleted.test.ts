import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, readdir, readFile, rename, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { AmpleFileCliActReceipts, createAmpleFileCliActRequest, executeAmpleFileCliActRequest } from "../src/local/cli/index.js";
import { startLocalApi, type LocalApiHandle } from "../src/local/server.js";
import { ampleFileAgentScopeId } from "../src/local/state-paths.js";

/**
 * AmpleFile no longer installs or removes Skills, but a Skill an earlier build
 * moved into Recently Deleted stays restorable (docs/act-ledger.md): restoring
 * puts the whole folder back into the scope it came from, from Settings and
 * from the act lane alike. These tests keep such an entry the way that build
 * did, then restore it.
 */
async function skillHarness(t: test.TestContext): Promise<{
  api: LocalApiHandle;
  agentDir: string;
  connectedFolder: { id: string; name: string; connectedFolderRoot: string };
  skillDir: (scope: "global" | "project", name: string) => string;
  writeSkill: (scope: "global" | "project", name: string, markdown: string) => Promise<void>;
  keepSkill: (scope: "global" | "project", name: string) => Promise<string>;
  execute: (argv: string[]) => ReturnType<typeof executeAmpleFileCliActRequest>;
}> {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-skill-recently-deleted-"));
  // Everywhere Skills live in Pi's profile folder; this one is the test's own.
  const agentDir = join(sandbox, "agent");
  const piAgentDir = process.env.PI_CODING_AGENT_DIR;
  process.env.PI_CODING_AGENT_DIR = agentDir;
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
  });
  t.after(async () => {
    process.env.PI_CODING_AGENT_DIR = piAgentDir;
    await api.close();
    await rm(sandbox, { recursive: true, force: true });
  });
  const connectedFolder = (await api.actFacade.createConnectedFolder({ name: "Skill notes" })).connectedFolder;
  const skillDir = (scope: "global" | "project", name: string) =>
    scope === "project" ? join(connectedFolder.connectedFolderRoot, ".pi", "skills", name) : join(agentDir, "skills", name);
  const token = "a".repeat(64);
  const receipts = new AmpleFileCliActReceipts({ stateRoot: join(sandbox, "state") });
  return {
    api,
    agentDir,
    connectedFolder,
    skillDir,
    async writeSkill(scope, name, markdown) {
      await mkdir(skillDir(scope, name), { recursive: true });
      await writeFile(join(skillDir(scope, name), "SKILL.md"), markdown);
    },
    async keepSkill(scope, name) {
      const entry = await api.recentlyDeleted.moveTreeToRecentlyDeleted({
        kind: "skill",
        reason: "skills.remove",
        sourcePath: skillDir(scope, name),
        ...(scope === "project"
          ? { connectedFolderId: connectedFolder.id, connectedFolderName: connectedFolder.name }
          : { connectedFolderId: ampleFileAgentScopeId, connectedFolderName: "Everywhere" }),
        displayName: name,
        originalPath: name,
        receiptId: null,
        skill: { scope: scope === "project" ? "connected-folder" : "everywhere", skillName: name },
      });
      return entry.id;
    },
    execute: (argv) => executeAmpleFileCliActRequest(
      createAmpleFileCliActRequest({ id: randomUUID(), argv, cwd: sandbox, actToken: token }),
      {
        version: "test",
        getActFacade: () => ({ facade: api.actFacade, token }),
        resolveLineageParent: (taskId) => api.resolveAmpleFileAgentLineageParent(taskId),
        receipts,
      },
    ),
  };
}

const restoreInSettings = (h: { api: LocalApiHandle }, entryId: string) => fetch(`${h.api.origin}/api/settings/recently-deleted/${entryId}/restore`, {
  method: "POST",
  headers: { "content-type": "application/json" },
  body: "{}",
});

test("a Skill kept in Recently Deleted is listed with its scope and restores into it, from Settings and from the act lane", async (t) => {
  const h = await skillHarness(t);
  const writer = "---\nname: writer\ndescription: Writes things\n---\nWrite clearly.\n";
  await h.writeSkill("global", "writer", writer);
  await h.writeSkill("project", "notes", "---\nname: notes\ndescription: Keeps notes\n---\nKeep notes.\n");
  const everywhere = await h.keepSkill("global", "writer");
  const local = await h.keepSkill("project", "notes");
  assert.equal(existsSync(h.skillDir("global", "writer")), false);
  assert.equal(existsSync(h.skillDir("project", "notes")), false);

  const listing = await json(`${h.api.origin}/api/settings/recently-deleted`) as { entries: Array<Record<string, unknown>> };
  const byId = new Map(listing.entries.map((entry) => [entry.id, entry]));
  assert.deepEqual(pick(byId.get(everywhere)!), {
    kind: "skill", reason: "skills.remove", scope: "everywhere", connectedFolderId: "amplefile-agent", connectedFolderName: "Everywhere",
    originalPath: "writer", name: "writer", restorable: "in-place",
  });
  assert.deepEqual(pick(byId.get(local)!), {
    kind: "skill", reason: "skills.remove", scope: "connected-folder", connectedFolderId: h.connectedFolder.id, connectedFolderName: "Skill notes",
    originalPath: "notes", name: "notes", restorable: "in-place",
  });

  // The act lane lists the same items in its own words.
  const human = await h.execute(["recently-deleted", "list"]);
  assert.equal(human.exitCode, 0, human.stderr);
  assert.match(human.stdout, new RegExp(`${everywhere} — Skill "writer" from Everywhere`));
  assert.match(human.stdout, new RegExp(`${local} — Skill "notes" from Skill notes \\[${h.connectedFolder.id}\\]`));

  const undone = await restoreInSettings(h, everywhere);
  assert.equal(undone.status, 200, await undone.clone().text());
  assert.deepEqual((await undone.json() as { restored: Record<string, unknown> }).restored, {
    kind: "skill", entryId: everywhere, scope: "everywhere", name: "writer", path: h.skillDir("global", "writer"),
  });
  assert.equal(await readFile(join(h.skillDir("global", "writer"), "SKILL.md"), "utf8"), writer);

  const restored = await h.execute(["recently-deleted", "restore", "--entry", local, "--json"]);
  assert.equal(restored.exitCode, 0, restored.stderr);
  const restoredJson = JSON.parse(restored.stdout) as { data: { restored: Record<string, unknown> } };
  assert.equal(restoredJson.data.restored.kind, "skill");
  assert.equal(restoredJson.data.restored.scope, "connected-folder");
  assert.equal(restoredJson.data.restored.path, h.skillDir("project", "notes"));
  assert.equal((restoredJson.data.restored.connectedFolder as { id: string }).id, h.connectedFolder.id);
  assert.equal(existsSync(join(h.skillDir("project", "notes"), "SKILL.md")), true);
  assert.deepEqual((await h.api.recentlyDeleted.list()).entries, []);
});

test("Put Back keeps a project Skill in Recently Deleted when .pi or skills is a link", async t => {
  const h = await skillHarness(t);
  const root = h.connectedFolder.connectedFolderRoot;
  await h.writeSkill("project", "notes", "# Notes");
  const id = await h.keepSkill("project", "notes");
  const outside = await mkdtemp(join(tmpdir(), "amplefile-other-skills-"));
  t.after(() => rm(outside, { recursive: true, force: true }));
  for (const dir of [join(root, ".pi"), join(root, ".pi", "skills")]) {
    await rename(dir, dir + "-held");
    await symlink(outside, dir);
    assert.equal((await restoreInSettings(h, id)).status, 409);
    assert.deepEqual(await readdir(outside), []);
    assert.equal((await h.api.recentlyDeleted.get(id))?.kind, "skill");
    await rm(dir);
    await rename(dir + "-held", dir);
  }
  assert.equal((await restoreInSettings(h, id)).status, 200);
});

test("a Skill of the same name in that scope blocks the restore, and the kept one stays", async (t) => {
  const h = await skillHarness(t);
  await h.writeSkill("global", "writer", "---\nname: writer\ndescription: The first writer\n---\nFirst.\n");
  const kept = await h.keepSkill("global", "writer");
  await h.writeSkill("global", "writer", "---\nname: writer\ndescription: The second writer\n---\nSecond.\n");

  const refused = await restoreInSettings(h, kept);
  assert.equal(refused.status, 409);
  assert.match(await refused.text(), /A Skill named \\?"writer\\?" is already installed Everywhere/);
  const cli = await h.execute(["recently-deleted", "restore", "--entry", kept, "--json"]);
  assert.notEqual(cli.exitCode, 0);
  assert.equal((JSON.parse(cli.stderr) as { error: { code: string } }).error.code, "conflict");

  // The Skill on disk is untouched and the kept one is still waiting.
  assert.match(await readFile(join(h.skillDir("global", "writer"), "SKILL.md"), "utf8"), /The second writer/);
  assert.equal((await h.api.recentlyDeleted.get(kept))?.kind, "skill");

  // Once the other one is out of the way, the first one comes back.
  await rm(h.skillDir("global", "writer"), { recursive: true });
  const back = await restoreInSettings(h, kept);
  assert.equal(back.status, 200);
  assert.match(await readFile(join(h.skillDir("global", "writer"), "SKILL.md"), "utf8"), /The first writer/);
});

function pick(entry: Record<string, unknown>): Record<string, unknown> {
  const { kind, reason, scope, connectedFolderId, connectedFolderName, originalPath, name, restorable } = entry;
  return { kind, reason, scope, connectedFolderId, connectedFolderName, originalPath, name, restorable };
}

async function json(url: string, init?: RequestInit): Promise<unknown> {
  const response = await fetch(url, init);
  const text = await response.text();
  assert.equal(response.ok, true, `${response.status} ${text}`);
  return JSON.parse(text) as unknown;
}
