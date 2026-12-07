import { workRequestLabel } from "../../../src/shared/request-presentation";
import type { useWorkRequest } from "../hooks/useWorkRequest";
import type { ChatMessage } from "../types";
import { interruptedReply, WorkRequest } from "../components/chat/WorkRequest";

/** Fields the popover reads from the AmpleFile Agent request projection. */
export interface AmpleFileAgentRequestView {
  taskId: string;
  conversationId: string;
  phase: "working" | "needs_you" | "handed_off" | "done" | "failed" | "stopped";
  error: string | null;
  dispositions: Array<{
    attachment: { kind: "file" | "folder" | "url"; target: string; name: string };
    status: "placed" | "registered" | "unrecorded";
    connectedFolderName?: string;
  }>;
  actions: Array<{
    command: "files.add" | "connected-folders.create" | "connected-folders.register" | "chat.send";
    connectedFolderName: string;
    rootPath?: string;
    taskId?: string;
  }>;
  children: Array<{
    taskId: string;
    connectedFolderName: string;
    state: "running" | "succeeded" | "failed" | "aborted" | "unknown";
    error: string | null;
  }>;
}

export const activePhases = new Set<AmpleFileAgentRequestView["phase"]>(["working", "handed_off"]);

/** The durable work record owns questions, results and recovery. The summary
 * supplies attachment placements and child status when the work read is unavailable. */
export function AgentRequestDetails({ request, workState, messages }: {
  request: AmpleFileAgentRequestView | null;
  workState: ReturnType<typeof useWorkRequest>;
  messages: readonly ChatMessage[];
}) {
  const { work } = workState;
  const settled = request && !activePhases.has(request.phase);
  const fallback = !work && request && !interruptedReply(messages, request.taskId);
  // The summary can arrive before /work. Show each known child, including a
  // handoff recorded before its child's outcome was available.
  const children = work || !request ? [] : request.children.slice();
  for (const action of request?.actions ?? []) {
    if (work || action.command !== "chat.send" || !action.taskId || children.some(child => child.taskId === action.taskId)) continue;
    children.push({ taskId: action.taskId, connectedFolderName: action.connectedFolderName, state: "unknown", error: null });
  }
  const folderActions = settled ? request.actions.filter(action =>
    action.command === "connected-folders.create" || action.command === "connected-folders.register" &&
    !request.dispositions.some(item => item.status === "registered" && item.attachment.target === action.rootPath)) : [];
  const placements = settled ? request.dispositions : [];
  return <>
    {fallback && request.phase === "failed" && <p className="error-line">{request.error && !children.some(child => child.error === request.error)
      ? request.error : workRequestLabel("failed")}</p>}
    {fallback && request.phase === "stopped" && <p className="turn-stopped">{workRequestLabel("stopped")}</p>}
    {children.length > 0 && <ul className="trail trail-workers" aria-label="Delegated Work">
      {children.map(child => <li key={child.taskId}>
        <span>{child.connectedFolderName}</span>
        <span>{childStateLabel[child.state]}{child.error && <small> · {child.error}</small>}</span>
      </li>)}
    </ul>}
    {(placements.length > 0 || folderActions.length > 0) && <ul className="trail" aria-label="Files and Connected Folders">
      {placements.map(({ attachment, status, connectedFolderName }) => <li key={`${attachment.kind}:${attachment.target}`}>
        {status === "placed" ? `Copied ${attachment.name} to ${connectedFolderName}`
          : status === "registered" ? `Connected ${attachment.name} as ${connectedFolderName}` : `${attachment.name} · No recorded placement`}
      </li>)}
      {folderActions.map((action, i) => <li key={`${action.rootPath}:${i}`}>
        {action.command === "connected-folders.create" ? "Created" : "Connected"} {action.connectedFolderName}
      </li>)}
    </ul>}
    <WorkRequest {...workState} messages={messages} showProgress={request?.phase !== "working"} showStop={!request || !activePhases.has(request.phase)} />
  </>;
}

const childStateLabel: Record<AmpleFileAgentRequestView["children"][number]["state"], string> = {
  running: "Working", succeeded: "Finished", failed: "Couldn’t Finish", aborted: "Stopped", unknown: "Outcome Unknown",
};
