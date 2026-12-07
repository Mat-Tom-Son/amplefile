

/** The identity lines a Worker turn's context opens with. */
export function connectedFolderTurnIdentityLines(turn: { connectedFolderId: string; taskId: string; requestId: string }): string[] {
  return [
    "This turn's AmpleFile identity (host-owned; use these exact ids):",
    JSON.stringify({ connectedFolderId: turn.connectedFolderId, taskId: turn.taskId, requestId: turn.requestId }, null, 2),
    "Pass --connected-folder with that Connected Folder id and --task with that task id on chat report, chat ask, and chat handoff. A task id is accepted only while that exact turn is yours and running.",
  ];
}

/** The lines that give an AmpleFile Agent request its own task id. */
export function ampleFileAgentTaskLines(taskId: string): string[] {
  return [
    "This AmpleFile Agent request's task id is:",
    taskId,
    "Add --parent-task with that exact id to each chat send, connected-folders create/register, or files add command you run for this request. Do not reuse it in a later request.",
  ];
}
