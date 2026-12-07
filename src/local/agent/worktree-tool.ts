import type { HostTool } from "../engine/host-tools.js";
export interface WorktreeToolHost { invoke(taskId: string, input: { action: "create" | "list" | "archive" | "restore"; id?: string; ref?: string }): Promise<unknown> }
export function createWorktreeTool(host: WorktreeToolHost, taskId: string): HostTool {
  return {
    name: "worktree",
    description: "Create an isolated Git working copy from a committed revision (default HEAD), registered as a new Connected Folder. Delegate edits to its returned connectedFolderId with chat_handoff. Source files stay unchanged. List copies; archive an idle copy without deleting any files or Git history; restore it later. Only the creating Connected Folder manages these copies: keep archive/restore here, and delegate only file work to children. Changes are never automatically merged. Requires this Connected Folder to be a Git repository root.",
    parameters: { type: "object", properties: { action: { type: "string", enum: ["create", "list", "archive", "restore"] }, ref: { type: "string", description: "Committed Git revision; local uncommitted changes are not copied." }, id: { type: "string", description: "Managed working copy id for archive or restore." } }, required: ["action"], additionalProperties: false } as any,
    async execute(input) {
      const result = await host.invoke(taskId, input as any);
      return { content: [{ type: "text", text: JSON.stringify(result, null, 2) }], details: result };
    },
  };
}
