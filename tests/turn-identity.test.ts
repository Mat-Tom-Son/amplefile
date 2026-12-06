import assert from "node:assert/strict";
import test from "node:test";

import { buildTurnContextMessage } from "../src/local/agent/chat-turn.js";
import { buildConnectedFolderTurnContext } from "../src/local/agent/connected-folder-turn-context.js";

const connectedFolderId = "space-0123456789abcdef";

test("a Worker's turn context opens with its exact identity, and the AmpleFile Agent's with its task id", () => {
  const connectedFolderTurn = buildConnectedFolderTurnContext({ connectedFolderId, taskId: "turn-a", requestId: "req-a", handleSalt: "salt" });
  const text = buildTurnContextMessage({ connectedFolderTurn });
  assert.match(text, /This turn's AmpleFile identity \(host-owned; use these exact ids\):\n\{\n {2}"connectedFolderId": "space-0123456789abcdef",\n {2}"taskId": "turn-a",\n {2}"requestId": "req-a"\n\}\nPass --connected-folder with that Connected Folder id and --task with that task id/);
  const agent = buildTurnContextMessage({ ampleFileAgentTaskId: "agent-task-1" });
  assert.match(agent, /This AmpleFile Agent request's task id is:\nagent-task-1\nAdd --parent-task with that exact id/);
});
