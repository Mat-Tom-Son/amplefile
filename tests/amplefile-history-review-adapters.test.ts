import assert from "node:assert/strict";
import { createHash, randomUUID } from "node:crypto";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test, { type TestContext } from "node:test";

import {
  createAmpleFileCliActRequest,
  executeAmpleFileCliActRequest,
  parseAmpleFileCliActArgv,
  parseAmpleFileCliArgv,
  AmpleFileCliActReceipts,
  ampleFileCliHelp,
} from "../src/local/cli/index.js";
import { createConnectedFolderCheckpoint } from "../src/local/history.js";
import { startLocalApi } from "../src/local/server.js";
import { configureAmpleFileStateRoot, connectedFolderHistoryRoot } from "../src/local/state-paths.js";

const actToken = "a".repeat(64);
const sessionToken = "history-review-test-session";
const firstText = "Heading\nPRIVATE_FIRST_CONTENT\nEnd\n";
const secondText = "Heading\nPRIVATE_SECOND_CONTENT\nEnd\n";
const currentText = "Heading\nPRIVATE_CURRENT_CONTENT\nEnd\n";

async function fixture(t: TestContext) {
  const sandbox = await mkdtemp(join(tmpdir(), "history-review-adapters-"));
  const stateRoot = join(sandbox, "state");
  const agentDir = join(sandbox, "agent");
  await mkdir(agentDir);
  const api = await startLocalApi({
    port: 0, stateBase: stateRoot, connectedFolderBase: join(sandbox, "folders"), sessionToken, loadEnv: false,
    piRuntimeProvider: { async resolveRuntime() { return { agentDir }; } },
  });
  t.after(async () => {
    await api.close();
    configureAmpleFileStateRoot(undefined);
    await rm(sandbox, { recursive: true, force: true });
  });
  const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Review Connected Folder" });
  const { connectedFolder: other } = await api.actFacade.createConnectedFolder({ name: "Other Connected Folder" });
  const file = join(connectedFolder.connectedFolderRoot, "note.txt");
  await writeFile(file, firstText);
  await mkdir(join(connectedFolder.connectedFolderRoot, "child"));
  await writeFile(join(connectedFolder.connectedFolderRoot, "child", "private.txt"), "PRIVATE_NESTED_CONTENT");
  const first = await createConnectedFolderCheckpoint(connectedFolder.connectedFolderRoot);
  await writeFile(file, secondText);
  const second = await createConnectedFolderCheckpoint(connectedFolder.connectedFolderRoot);
  await writeFile(file, currentText);
  await writeFile(join(other.connectedFolderRoot, "note.txt"), "PRIVATE_OTHER_CONTENT");
  const otherCheckpoint = await createConnectedFolderCheckpoint(other.connectedFolderRoot);
  const receipts = new AmpleFileCliActReceipts({ stateRoot });
  const request = (argv: string[], token = actToken) => createAmpleFileCliActRequest({ id: randomUUID(), argv, cwd: sandbox, actToken: token });
  const execute = (value: ReturnType<typeof request>) => executeAmpleFileCliActRequest(value, {
    version: "test", getActFacade: () => ({ facade: api.actFacade, token: actToken }), receipts,
  });
  const fetchReview = (verb: "read" | "diff", params: Record<string, string>, options: { authenticated?: boolean; connectedFolderId?: string } = {}) =>
    fetch(`${api.origin}/api/connected-folders/${options.connectedFolderId ?? connectedFolder.id}/history/${verb}?${new URLSearchParams(params)}`, {
      headers: options.authenticated === false ? {} : { "x-amplefile-session": sessionToken },
    });
  return { sandbox, api, connectedFolder, other, first, second, otherCheckpoint, receipts, request, execute, fetchReview };
}

async function historySnapshot(root: string): Promise<Array<[string, string]>> {
  const base = connectedFolderHistoryRoot(root);
  const entries = await readdir(base, { recursive: true, withFileTypes: true });
  const files = entries.filter((entry) => entry.isFile()).map((entry) => join(entry.parentPath, entry.name)).sort();
  return Promise.all(files.map(async (path): Promise<[string, string]> => [path, createHash("sha256").update(await readFile(path)).digest("hex")]));
}

test("History read/diff parse only in the act lane with an explicit Connected Folder and exact selectors", () => {
  assert.deepEqual(parseAmpleFileCliActArgv(["history", "read", "--connected-folder", "folder", "--path", "note.txt", "--checkpoint", "cp-first", "--json"]), {
    name: "history.read", output: "json", connectedFolder: "folder", path: "note.txt", checkpoint: "cp-first",
  });
  for (const to of [[], ["--to-checkpoint", "cp-second"]]) {
    assert.deepEqual(parseAmpleFileCliActArgv(["history", "diff", "--connected-folder", "folder", "--path", "note.txt", "--from-checkpoint", "cp-first", ...to]), {
      name: "history.diff", output: "human", connectedFolder: "folder", path: "note.txt", fromCheckpoint: "cp-first",
      ...(to.length ? { toCheckpoint: "cp-second" } : {}),
    });
  }
  for (const verb of ["read", "diff"]) {
    const selector = verb === "read" ? "--checkpoint" : "--from-checkpoint";
    assert.throws(() => parseAmpleFileCliActArgv(["history", verb, "--path", "note.txt", selector, "cp-first"]), /explicit --connected-folder/);
    assert.throws(() => parseAmpleFileCliActArgv(["history", verb, "--connected-folder", "folder", "--path", "note.txt"]), /Provide --/);
    assert.throws(() => parseAmpleFileCliActArgv(["history", verb, "--connected-folder", "folder", selector, "cp-first"]), /--path/);
    assert.throws(() => parseAmpleFileCliActArgv(["history", verb, "--connected-folder", "folder", "--path", "a", "--path", "b", selector, "cp-first"]), /--path may be provided only once/);
    assert.throws(() => parseAmpleFileCliActArgv(["history", verb, "--connected-folder", "folder", "--path", "a", selector, "cp-first", "--parent-task", "task"]), /--parent-task/);
    assert.throws(() => parseAmpleFileCliArgv(["history", verb, "--connected-folder", "folder"]), /Unknown command/);
  }
  assert.throws(() => parseAmpleFileCliActArgv(["history", "read", "--connected-folder", "folder", "--path", "a", "--checkpoint", "cp", "--to-checkpoint", "other"]), /--to-checkpoint/);
  assert.throws(() => parseAmpleFileCliActArgv(["history", "diff", "--connected-folder", "folder", "--path", "a", "--from-checkpoint", "cp", "--checkpoint", "other"]), /--checkpoint/);
  assert.match(ampleFileCliHelp("AmpleFile", "history"), /authenticated act lane/);
});

test("authenticated CLI History reads/diffs use the facade without changing files, and receipts exclude content", async (t) => {
  const setup = await fixture(t);
  const { connectedFolder, first, second, request, execute, receipts } = setup;
  const baseline = await historySnapshot(connectedFolder.connectedFolderRoot);
  const readArgv = ["history", "read", "--connected-folder", connectedFolder.id, "--path", "note.txt", "--checkpoint", first.checkpointId, "--json"];
  const unauthorized = await execute(request(readArgv, "b".repeat(64)));
  assert.notEqual(unauthorized.exitCode, 0);
  assert.doesNotMatch(JSON.stringify(unauthorized), /PRIVATE_/);
  const acceptedRead = request(readArgv);
  const read = await execute(acceptedRead);
  assert.equal(read.exitCode, 0, read.stderr);
  const saved = JSON.parse(read.stdout).data;
  assert.equal(saved.connectedFolder.id, connectedFolder.id);
  assert.equal(saved.review.observation.text, firstText);
  assert.equal(saved.review.observation.checkpointId, first.checkpointId);
  assert.equal(saved.review.observation.hashVerified, true);
  const replayed = await execute(acceptedRead);
  assert.notEqual(replayed.exitCode, 0);
  assert.match(replayed.stderr, /already executed/);
  assert.doesNotMatch(replayed.stdout, /PRIVATE_/);

  const baseDiff = ["history", "diff", "--connected-folder", connectedFolder.id, "--path", "note.txt", "--from-checkpoint", first.checkpointId];
  const savedDiff = await execute(request([...baseDiff, "--to-checkpoint", second.checkpointId, "--json"]));
  assert.equal(savedDiff.exitCode, 0, savedDiff.stderr);
  const comparison = JSON.parse(savedDiff.stdout).data.comparison;
  assert.equal(comparison.after.source, "checkpoint");
  assert.equal(comparison.after.checkpointId, second.checkpointId);
  assert.match(comparison.diff.text, /-PRIVATE_FIRST_CONTENT\n\+PRIVATE_SECOND_CONTENT/);
  assert.doesNotMatch(savedDiff.stdout, /PRIVATE_CURRENT_CONTENT/);
  const currentDiff = await execute(request([...baseDiff, "--json"]));
  assert.equal(currentDiff.exitCode, 0, currentDiff.stderr);
  const current = JSON.parse(currentDiff.stdout).data.comparison;
  assert.equal(current.after.source, "current");
  assert.ok(current.after.observedAt);
  assert.equal(current.after.checkpointId, undefined);
  assert.match(current.diff.text, /\+PRIVATE_CURRENT_CONTENT/);
  const humanRead = await execute(request(readArgv.filter((value) => value !== "--json")));
  assert.equal(humanRead.exitCode, 0, humanRead.stderr);
  assert.match(humanRead.stdout, /note.txt/);
  assert.match(humanRead.stdout, /PRIVATE_FIRST_CONTENT/);
  const humanDiff = await execute(request(baseDiff));
  assert.equal(humanDiff.exitCode, 0, humanDiff.stderr);
  assert.match(humanDiff.stdout, /modified/);
  assert.match(humanDiff.stdout, /\+PRIVATE_CURRENT_CONTENT/);

  assert.equal(await readFile(join(connectedFolder.connectedFolderRoot, "note.txt"), "utf8"), currentText);
  assert.deepEqual(await historySnapshot(connectedFolder.connectedFolderRoot), baseline, "review creates no checkpoint or content objects");
  const journal = await readFile(receipts.path, "utf8");
  assert.doesNotMatch(journal, /PRIVATE_|Heading|End|hashVerified|observedAt|\"text\"|\"diff\"/);
  const records = journal.trim().split("\n").map((line) => JSON.parse(line));
  const accepted = records.filter((record) => record.requestId === acceptedRead.id);
  assert.deepEqual(accepted.map((record) => record.outcome), ["accepted", "ok", "rejected"]);
  assert.equal(accepted[1].connectedFolderId, connectedFolder.id);
});

test("History API requires the renderer session and preserves selected checkpoint and current-file meaning", async (t) => {
  const { connectedFolder, first, second, fetchReview } = await fixture(t);
  const baseline = await historySnapshot(connectedFolder.connectedFolderRoot);
  const params = { path: "note.txt", checkpointId: first.checkpointId };
  const unauthorized = await fetchReview("read", params, { authenticated: false });
  assert.equal(unauthorized.status, 401);
  assert.doesNotMatch(await unauthorized.text(), /PRIVATE_/);
  const read = await fetchReview("read", params);
  assert.equal(read.status, 200);
  assert.equal((await read.json()).review.observation.text, firstText);
  const saved = await fetchReview("diff", { path: "note.txt", fromCheckpointId: first.checkpointId, toCheckpointId: second.checkpointId });
  assert.equal(saved.status, 200);
  const savedData = (await saved.json()).comparison;
  assert.equal(savedData.before.text, firstText);
  assert.equal(savedData.after.text, secondText);
  assert.equal(savedData.after.source, "checkpoint");
  const current = await fetchReview("diff", { path: "note.txt", fromCheckpointId: first.checkpointId });
  assert.equal(current.status, 200);
  const currentData = (await current.json()).comparison;
  assert.equal(currentData.after.source, "current");
  assert.equal(currentData.after.text, currentText);
  assert.equal(currentData.after.checkpointId, undefined);
  assert.equal(await readFile(join(connectedFolder.connectedFolderRoot, "note.txt"), "utf8"), currentText);
  assert.deepEqual(await historySnapshot(connectedFolder.connectedFolderRoot), baseline);
});

test("human History diff reports a bounded prefix as incomplete instead of implying a complete comparison", async (t) => {
  const { connectedFolder, request, execute } = await fixture(t);
  const path = join(connectedFolder.connectedFolderRoot, "large-diff.txt");
  // Every line changes and the diff text outgrows its budget while staying inside the file and cell budgets.
  const lines = 3_000;
  await writeFile(path, Array.from({ length: lines }, (_, index) => `before ${index} ${"a".repeat(1_000)}\n`).join(""));
  const before = await createConnectedFolderCheckpoint(connectedFolder.connectedFolderRoot);
  await writeFile(path, Array.from({ length: lines }, (_, index) => `after ${index} ${"b".repeat(1_000)}\n`).join(""));
  const argv = ["history", "diff", "--connected-folder", connectedFolder.id, "--path", "large-diff.txt", "--from-checkpoint", before.checkpointId];
  const json = await execute(request([...argv, "--json"]));
  assert.equal(json.exitCode, 0, json.stderr);
  const diff = JSON.parse(json.stdout).data.comparison.diff;
  assert.equal(diff.status, "limited");
  assert.equal(diff.reason, "output_limit");
  assert.equal(diff.truncated, true);
  assert.ok(diff.text, "this case must exercise a partial diff, not a refusal without text");
  const human = await execute(request(argv));
  assert.equal(human.exitCode, 0, human.stderr);
  assert.equal(/truncated|incomplete|output_limit/i.test(human.stdout), true, "human output must disclose the partial diff");
});

test("History API and CLI reject cross-Folder checkpoints, unsafe paths, nested ownership, and missing selectors", async (t) => {
  const { api, connectedFolder, first, otherCheckpoint, request, execute, fetchReview } = await fixture(t);
  for (const params of [
    { path: "note.txt", checkpointId: otherCheckpoint.checkpointId },
    { path: "note.txt", checkpointId: "cp-does-not-exist" },
    { path: "note.txt", checkpointId: first.files[0]!.hashSha256 },
  ]) {
    const response = await fetchReview("read", params);
    assert.equal(response.status, 404);
    assert.doesNotMatch(await response.text(), /PRIVATE_/);
    const cli = await execute(request(["history", "read", "--connected-folder", connectedFolder.id, "--path", params.path, "--checkpoint", params.checkpointId, "--json"]));
    assert.notEqual(cli.exitCode, 0);
    assert.equal(JSON.parse(cli.stderr).error.code, "notFound");
    assert.doesNotMatch(JSON.stringify(cli), /PRIVATE_/);
  }
  for (const path of ["../outside.txt", ".amplefile/connected-folder.json", ".pi/settings.json"]) {
    const response = await fetchReview("read", { path, checkpointId: first.checkpointId });
    assert.equal(response.status, 400, await response.text());
  }
  for (const [verb, params] of [
    ["read", { path: "note.txt" }], ["read", { checkpointId: first.checkpointId }],
    ["diff", { path: "note.txt" }], ["diff", { fromCheckpointId: first.checkpointId }],
  ] as const) {
    assert.equal((await fetchReview(verb, params)).status, 400);
  }
  const wrongTarget = await fetchReview("diff", { path: "note.txt", fromCheckpointId: first.checkpointId, toCheckpointId: otherCheckpoint.checkpointId });
  assert.equal(wrongTarget.status, 404);
  assert.doesNotMatch(await wrongTarget.text(), /PRIVATE_/);
  await api.actFacade.registerConnectedFolder({ connectedFolderRoot: join(connectedFolder.connectedFolderRoot, "child") });
  const nested = await fetchReview("read", { path: "child/private.txt", checkpointId: first.checkpointId });
  assert.equal(nested.status, 403);
  assert.doesNotMatch(await nested.text(), /PRIVATE_NESTED_CONTENT/);
  const nestedCli = await execute(request(["history", "read", "--connected-folder", connectedFolder.id, "--path", "child/private.txt", "--checkpoint", first.checkpointId, "--json"]));
  assert.notEqual(nestedCli.exitCode, 0);
  assert.doesNotMatch(JSON.stringify(nestedCli), /PRIVATE_NESTED_CONTENT/);
});

test("CLI and HTTP expose working History pages/ranges and narrowed Search continuation", async (t) => {
  const {api,connectedFolder,request,execute}=await fixture(t);
  const saved="😀saved line\n".repeat(20000);
  await writeFile(join(connectedFolder.connectedFolderRoot,"large.txt"),saved);
  const checkpoint=await createConnectedFolderCheckpoint(connectedFolder.connectedFolderRoot, { label: "Before editing large.txt" });
  const first=JSON.parse((await execute(request(["history","list","--connected-folder",connectedFolder.id,"--limit","1","--json"]))).stdout).data;
  assert.equal(first.checkpoints.length,1); assert.ok(first.total>1); assert.ok(first.nextCursor);
  const next=JSON.parse((await execute(request(["history","list","--connected-folder",connectedFolder.id,"--limit","1","--cursor",first.nextCursor,"--json"]))).stdout).data;
  assert.notEqual(next.checkpoints[0].checkpointId,first.checkpoints[0].checkpointId);
  const rangeArgs=["history","read","--connected-folder",connectedFolder.id,"--path","large.txt","--checkpoint",checkpoint.checkpointId,"--offset-bytes","0","--length-bytes","65536"];
  const range=JSON.parse((await execute(request([...rangeArgs,"--json"]))).stdout).data.review.range;
  assert.equal(range.hashVerified,true); assert.ok(range.nextOffsetBytes>0); assert.ok(saved.startsWith(range.text));
  const human=await execute(request(rangeArgs)); assert.match(human.stdout,/Continue with --offset-bytes/);
  const readResponse=await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}/history/read?${new URLSearchParams({path:"large.txt",checkpointId:checkpoint.checkpointId,offsetBytes:String(range.nextOffsetBytes),lengthBytes:"65536",expectedSha256:range.hashSha256})}`,{headers:{"x-amplefile-session":sessionToken}});
  assert.equal(readResponse.status,200); const read=await readResponse.json() as any; assert.equal(read.review.range.offsetBytes,range.nextOffsetBytes);
  const listResponse=await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}/history/checkpoints?limit=1`,{headers:{"x-amplefile-session":sessionToken}});
  const listed=await listResponse.json() as any; assert.ok(listed.nextCursor); assert.equal(listed.total,first.total);
  const panelUrl = new URL(listResponse.url);
  panelUrl.searchParams.set("view", "panel");
  const panelPage = async () => (await fetch(panelUrl, { headers: { "x-amplefile-session": sessionToken } })).json();
  const panel = await panelPage();
  const { checkpointId, createdAt, label, reason, fileCount } = listed.checkpoints[0];
  assert.equal(label, "Before editing large.txt");
  assert.ok(Array.isArray(listed.checkpoints[0].files));
  assert.deepEqual(panel, { ...listed, checkpoints: [{ checkpointId, createdAt, label, reason, fileCount }] });
  panelUrl.searchParams.set("cursor", listed.nextCursor);
  assert.equal((await panelPage()).checkpoints[0].checkpointId, next.checkpoints[0].checkpointId);
  const searchArgs=["search","--connected-folder",connectedFolder.id,"--query","saved","--path","large.txt","--scope","files","--limit","1","--json"];
  const searchRun=await execute(request(searchArgs)); assert.equal(searchRun.exitCode,0,searchRun.stderr);
  const search=JSON.parse(searchRun.stdout).data; assert.equal(search.files[0].line,1); assert.ok(search.nextCursor);
  const continued=await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}/search?${new URLSearchParams({q:"saved",path:"large.txt",scope:"files",limit:"1",cursor:search.nextCursor})}`,{headers:{"x-amplefile-session":sessionToken}});
  assert.equal(continued.status,200); const page=await continued.json() as any; assert.equal(page.files[0].line,2);
  const mismatch=await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}/search?${new URLSearchParams({q:"different",path:"large.txt",scope:"files",cursor:search.nextCursor})}`,{headers:{"x-amplefile-session":sessionToken}});
  assert.equal(mismatch.status,409);
});

test("History reads and per-file restore select the exact spaced name", async (t) => {
  const { connectedFolder, request, execute, fetchReview } = await fixture(t);
  const root = connectedFolder.connectedFolderRoot;
  const path = " note.txt ";
  await writeFile(join(root, path), firstText);
  const checkpoint = await createConnectedFolderCheckpoint(root);
  await writeFile(join(root, path), secondText);
  const selector = ["--connected-folder", connectedFolder.id, "--path", path, "--json"];
  const read = await execute(request(["history", "read", ...selector, "--checkpoint", checkpoint.checkpointId]));
  assert.equal(read.exitCode, 0, read.stderr);
  assert.equal(JSON.parse(read.stdout).data.review.observation.text, firstText);
  const response = await fetchReview("read", { path, checkpointId: checkpoint.checkpointId });
  assert.equal(response.status, 200);
  assert.equal((await response.json()).review.observation.text, firstText);
  const versions = await execute(request(["history", "versions", ...selector]));
  assert.equal(versions.exitCode, 0, versions.stderr);
  const [version] = JSON.parse(versions.stdout).data.versions;
  assert.equal(version.hashSha256, createHash("sha256").update(firstText).digest("hex"));
  const restored = await execute(request(["history", "restore-file", ...selector, "--version", version.hashSha256]));
  assert.equal(restored.exitCode, 0, restored.stderr);
  assert.equal(await readFile(join(root, path), "utf8"), firstText);
  assert.equal(await readFile(join(root, "note.txt"), "utf8"), currentText);
});

test("CLI and the window search endpoint share file name matches", async (t) => {
  const { api, connectedFolder, request, execute } = await fixture(t);
  const path = "sales & ops.txt";
  await writeFile(join(connectedFolder.connectedFolderRoot, path), "unrelated");
  const cli = await execute(request(["search", "--connected-folder", connectedFolder.id, "--scope", "files", "--query", "Sales & Ops", "--json"]));
  assert.equal(cli.exitCode, 0, cli.stderr);
  const { names, files } = JSON.parse(cli.stdout).data;
  assert.deepEqual(files, []);
  assert.deepEqual(names.map(({ path, name, kind }: { path: string; name: string; kind: string }) => ({ path, name, kind })), [{ path, name: path, kind: "file" }]);
  const query = new URLSearchParams({ q: "Sales & Ops", scope: "files" });
  const response = await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}/search?${query}`, { headers: { "x-amplefile-session": sessionToken } });
  assert.equal(response.status, 200);
  assert.deepEqual((await response.json()).names, names);
});
