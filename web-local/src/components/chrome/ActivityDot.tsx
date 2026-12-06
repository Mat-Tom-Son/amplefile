import { useRef } from "react";
import { useFinishCelebration } from "../../hooks/useFinishCelebration";
import type { ChatActivityStatus } from "../../types";

/** The one activity mark: a pulse while a Worker runs, green when its reply waits to be seen. */
export function ActivityDot({ status }: { status: ChatActivityStatus }) {
  const dotRef = useRef<HTMLSpanElement | null>(null);
  useFinishCelebration(dotRef, status);
  const label = status === "running" ? "Working" : "New Reply";
  return (
    // Not a live region: these dots sit inside buttons and list rows, and a
    // status role there makes every row an announcement.
    <span className={`chat-activity-indicator ${status}`} title={label}>
      <span ref={dotRef} className="chat-activity-dot" aria-hidden="true" />
      <span className="sr-only">{label}</span>
    </span>
  );
}

export function ChatStatusBadge({ status, exitKey }: { status: ChatActivityStatus | "question"; exitKey?: string }) {
  return <span className={`fm-chat-badge is-${status}`} data-exit-motion={exitKey ? "fade" : undefined} data-exit-key={exitKey} aria-hidden="true">{status === "question" ? "?" : <ActivityDot status={status} />}</span>;
}
