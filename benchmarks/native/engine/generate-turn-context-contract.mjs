// Render fixtures by executing the pure builders from the release tag.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";

const [reference, mode] = process.argv.slice(2);
if (!reference || (mode && mode !== "--check")) {
  throw new Error("Usage: node generate-turn-context-contract.mjs RELEASE_REPO [--check]");
}
const tag = "linux-0.4.1";
const source = (path) => execFileSync("git", ["-C", reference, "show", `${tag}:${path}`], { encoding: "utf8" });
const agent = (name) => source(`src/local/agent/${name}.ts`);
function declaration(text, name) {
  const match = text.match(new RegExp(`^(?:export )?function ${name}\\b[\\s\\S]+?^}$`, "m"));
  assert.ok(match, `Missing release function ${name}`);
  return match[0].replace(/^export /, "");
}

const turn = agent("chat-turn");
const identity = agent("turn-identity");
const environment = agent("turn-environment");
const roles = agent("connected-folder-operations-guide");
const checklist = agent("checklist-tool");
const delegation = agent("connected-folder-turn-context");
const limits = source("src/shared/amplefile-limits.ts");
const contentBytes = limits.match(/maxRequestContentBytes: ([\d *]+),/)[1].split("*").reduce((a, b) => a * Number(b), 1);
const code = [
  declaration(turn, "previousTurnLines"),
  declaration(turn, "buildTurnContextMessage"),
  declaration(identity, "connectedFolderTurnIdentityLines"),
  declaration(identity, "ampleFileAgentTaskLines"),
  declaration(environment, "describeTurnEnvironment"),
  environment.match(/^const platformNames:.*$/m)[0],
  declaration(roles, "appendConnectedFolderRole"),
  declaration(roles, "ampleFileConnectedFolderOperationsGuide"),
  roles.match(/^const ampleFileConnectedFolderOperationsGuideHeading = .*$/m)[0],
  roles.match(/^const ampleFileConnectedFolderRoleHeading = .*$/m)[0],
  declaration(source("src/shared/connected-folder-role.ts"), "describeConnectedFolderRole"),
  declaration(checklist, "describeChecklist"),
  checklist.match(/^const statusMarks:.*$/m)[0],
  declaration(delegation, "buildConnectedFolderTurnContext"),
  declaration(delegation, "connectedFolderTurnParentHandle"),
  declaration(delegation, "connectedFolderTurnHistory"),
  declaration(delegation, "requireId"),
  declaration(delegation, "boundAssignment"),
  `const connectedFolderTurnAssignmentMaxBytes = ${contentBytes};`,
  turn.match(/^export const previousTurnPartialTextMaxChars = .*$/m)[0].replace("export ", ""),
].join("\n");
const released = new Function("createHash", stripTypeScriptTypes(code) +
  "\nreturn { buildTurnContextMessage, buildConnectedFolderTurnContext, connectedFolderTurnHistory, appendConnectedFolderRole, ampleFileConnectedFolderOperationsGuide };")(createHash);

const parent = "space-1111111111111111";
const nested = "space-2222222222222222";
const role = { purpose: "Work with reports", askFor: ["Reviews", "Plans"], produces: ["Briefs"], accepts: ["Notes"] };
const seed = {
  now: "2025-01-02T03:04:05-05:00",
  timeZone: "America/New_York",
  platform: "linux",
  identity: { connectedFolderId: parent, taskId: "11111111-1111-4111-8111-111111111111", requestId: "req-11111111111141118111111111111111" },
  handleSalt: "fixture-launch-secret",
  parentTaskId: "22222222-2222-4222-8222-222222222222",
  question: "que-33333333333343338333333333333333",
  assignment: "Check the draft.\nReport missing figures.",
  checkpoint: { checkpointId: "cp-20250102030405-12345678", fileCount: 7, skippedFiles: [{ reason: "too_large" }, { reason: "symbolic_link" }, { reason: "too_large" }] },
  nestedFolders: [{ connectedFolderId: nested, name: "Figures", path: "Figures", role }],
  addressedFolders: [{ connectedFolderId: nested, name: "Figures" }],
  agentFolders: [
    { id: parent, name: "Reports", connectedFolderRoot: "/example/Reports" },
    { id: nested, name: "Figures", connectedFolderRoot: "/example/Reports/Figures", parentConnectedFolderId: parent, rolePurpose: role.purpose },
  ],
  checklist: [{ status: "done", text: "Read the draft" }, { status: "doing", text: "Check the figures" }, { status: "todo", text: "Write the brief" }],
  role,
};
const env = { now: new Date(seed.now), timeZone: seed.timeZone, platform: seed.platform };
const worker = (options = {}, extras = {}) => released.buildTurnContextMessage({
  environment: env,
  connectedFolderTurn: {
    ...released.buildConnectedFolderTurnContext({ ...seed.identity, handleSalt: seed.handleSalt, ...options }),
    history: released.connectedFolderTurnHistory(extras.unavailable ? null : seed.checkpoint),
    ...(extras.nested ? { nestedFolders: seed.nestedFolders } : {}),
  },
  ...(extras.nested ? { addressedFolders: seed.addressedFolders } : {}),
  ...(extras.checklist ? { checklist: seed.checklist } : {}),
});
const outputs = {
  worker: worker({}, { nested: true }),
  agent: released.buildTurnContextMessage({
    environment: env, ampleFileAgentConnectedFolders: seed.agentFolders,
    addressedFolders: seed.addressedFolders, ampleFileAgentTaskId: seed.identity.taskId,
  }),
  delegated: worker({ parentTaskId: seed.parentTaskId, assignmentIsThisMessage: true }),
  answered: worker({ assignment: seed.assignment, answeredQuestionId: seed.question }),
  delegatedAnswer: worker({ parentTaskId: seed.parentTaskId, assignment: seed.assignment, answeredQuestionId: seed.question }),
  checklist: worker({}, { checklist: true, unavailable: true }),
  role: released.appendConnectedFolderRole([], seed.role)[0],
  workerPreference: released.ampleFileConnectedFolderOperationsGuide("amplefile-native")
    .split("\n").find((line) => line.startsWith("- Remember what lasts:")),
};

const jobs = new Function("ampleFileBackgroundJobLimits", stripTypeScriptTypes(
  declaration(agent("job-tools"), "createBackgroundJobTools"),
) + "\nreturn createBackgroundJobTools({})[0];")({
  defaultStartWaitSeconds: Number(limits.match(/defaultStartWaitSeconds: (\d+)/)[1]),
});
outputs.jobStart = { description: jobs.description, inputSchema: jobs.parameters };

const collaboration = agent("collaboration-tools");
const labels = new Function("host", "taskId", stripTypeScriptTypes([
  collaboration.match(/^const text = .*$/m)[0], collaboration.match(/^const strings = .*$/m)[0],
  collaboration.match(/^const specs: [\s\S]+?^\];/m)[0],
  declaration(collaboration, "createCollaborationTools"),
].join("\n")) + "\nreturn createCollaborationTools(host, taskId).map(({ name, label }) => [name, label]);")({}, seed.identity.taskId);
const pi = new URL("../../../crates/amplefile-engine/resources/pi/amplefile-tools.ts", import.meta.url);
const { ampleFileToolLabel } = await import(pi.href);
for (const [name, label] of labels) assert.equal(ampleFileToolLabel(name), label);

const fixture = new URL("../../../crates/amplefile-engine/tests/fixtures/linux-0.4.1-turn-context.json", import.meta.url);
const commit = execFileSync("git", ["-C", reference, "rev-parse", `${tag}^{commit}`], { encoding: "utf8" }).trim();
const json = JSON.stringify({ tag, commit, seed, outputs }, null, 2) + "\n";
if (mode === "--check") assert.equal(readFileSync(fixture, "utf8"), json);
else writeFileSync(fixture, json);
