import type { useWorkRequest } from "../hooks/useWorkRequest";
import type { ChatMessage } from "../types";
import { WorkRequest } from "../components/chat/WorkRequest";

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
    checkpointId?: string | null;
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
export function AgentRequestDetails({ request, workState, lastMessage, interruptedReply }: {
  request: AmpleFileAgentRequestView | null;
  workState: ReturnType<typeof useWorkRequest>;
  lastMessage?: ChatMessage;
  interruptedReply: boolean;
}) {
  return <>
    {request && request.phase === "handed_off" && !workState.work ? (
      <article className="popover-entry">
        <ul className="trail">
          {request.children.map((child) => (
            <li key={child.taskId}>
              {child.state === "running" ? <span className="popover-dot is-run" aria-hidden="true" /> : <Tick state={child.state} />}
              <span>{child.connectedFolderName}: {childStateLabel(child.state)}</span>
            </li>
          ))}
        </ul>
      </article>
    ) : null}
    {request && !activePhases.has(request.phase) ? (
      <ResultEntry request={request} showChatActions={!workState.work} showStatus={!workState.work && !interruptedReply} />
    ) : null}
    <WorkRequest {...workState} lastMessage={lastMessage} showProgress={request?.phase !== "working"} showStop={request?.phase === "needs_you"} />
  </>;
}

/**
 * The settled request's inline conversation entry: its host-recorded outcome,
 * told inside the one narrator.
 */
function ResultEntry({ request, showStatus, showChatActions }: { request: AmpleFileAgentRequestView; showStatus: boolean; showChatActions: boolean }) {
  const actions = showChatActions ? request.actions : request.actions.filter((action) => action.command !== "chat.send");
  const status = showStatus && (request.phase === "failed" || request.phase === "stopped") ? request.phase : null;
  if (!status && !request.dispositions.length && !actions.some((action) => action.command !== "files.add")) return null;
  return (
    <article className="popover-entry">
      {status === "failed" ? (
        <p className="error-line">Couldn't finish{request.error ? `: ${request.error}` : "."}</p>
      ) : null}
      {status === "stopped" ? <p>Stopped before it finished.</p> : null}
      <DispositionTrail request={{ ...request, actions }} />
    </article>
  );
}

/**
 * Host-recorded trail: dispositions come from explicitly attributed act-lane
 * actions, not the agent's prose. An attachment with no recorded action is shown
 * as exactly that — nothing silently disappears from the story.
 */
function DispositionTrail({ request }: { request: AmpleFileAgentRequestView }) {
  const extraActions = request.actions.filter((action) =>
    action.command === "connected-folders.create" || action.command === "connected-folders.register" || action.command === "chat.send");
  if (!request.dispositions.length && !extraActions.length) return null;
  return (
    <ul className="trail">
      {request.dispositions.map((disposition) => (
        <li key={`${disposition.attachment.kind}:${disposition.attachment.target}`}>
          {disposition.status === "unrecorded" ? <span className="dot" aria-hidden="true" /> : <Tick state="succeeded" />}
          <span>
            {disposition.status === "placed"
              ? <>Copied {disposition.attachment.name} to {disposition.connectedFolderName}{disposition.checkpointId ? <span className="muted small"> · restore point {shortId(disposition.checkpointId)}</span> : null}</>
              : disposition.status === "registered"
                ? <>Registered {disposition.attachment.name} as the folder {disposition.connectedFolderName}</>
                : <>{disposition.attachment.name}: no recorded placement</>}
          </span>
        </li>
      ))}
      {extraActions.map((action, index) => {
        const child = action.command === "chat.send"
          ? request.children.find((candidate) => candidate.taskId === action.taskId)
          : undefined;
        const state = action.command === "chat.send" ? child?.state ?? "unknown" : "succeeded";
        return (
          <li key={`${action.command}:${action.taskId ?? action.rootPath ?? index}`}>
            {state === "running" ? <span className="popover-dot is-run" aria-hidden="true" /> : <Tick state={state} />}
            <span>
              {action.command === "chat.send"
                ? <>Work in {action.connectedFolderName}: {childStateLabel(state)}</>
                : action.command === "connected-folders.create"
                  ? <>Created the folder {action.connectedFolderName}</>
                  : <>Registered the folder {action.connectedFolderName}</>}
              {child?.error ? <span className="muted small"> · {child.error}</span> : null}
            </span>
          </li>
        );
      })}
    </ul>
  );
}

function Tick({ state }: { state: "running" | "succeeded" | "failed" | "aborted" | "unknown" }) {
  if (state === "succeeded") return <span className="tick" aria-hidden="true">✓</span>;
  if (state === "failed") return <span className="cross" aria-hidden="true">✕</span>;
  return <span className="dot" aria-hidden="true" />;
}

function childStateLabel(state: "running" | "succeeded" | "failed" | "aborted" | "unknown"): string {
  switch (state) {
    case "running": return "still working";
    case "succeeded": return "finished";
    case "failed": return "failed";
    case "aborted": return "stopped";
    default: return "state unknown";
  }
}

function shortId(value: string): string {
  return value.length > 8 ? value.slice(0, 8) : value;
}
