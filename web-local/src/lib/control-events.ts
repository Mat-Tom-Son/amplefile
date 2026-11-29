import { createEventSource } from "./api";
import type { LocalEventStream } from "../types";

export type ControlHint = "connected-folders" | "models" | "activity" | "reset" | "index-started" | "index-setting";
const listeners = new Set<(hint: ControlHint, connectedFolderId?: string) => void>();
let stream: LocalEventStream | null = null;

function connectWhenVisible(): void {
  if (!listeners.size || document.visibilityState === "hidden") {
    stream?.close();
    stream = null;
    return;
  }
  if (stream) return;
  stream = createEventSource("/api/amplefile-agent/control-events");
  stream.onmessage = ({ data }) => {
    let event: { type?: unknown; connectedFolderId?: string };
    try { event = JSON.parse(data); } catch { return; }
    const type = event?.type;
    if (type !== "connected-folders" && type !== "models" && type !== "activity" && type !== "reset" && type !== "index-started" && type !== "index-setting") return;
    for (const listener of listeners) listener(type, event.connectedFolderId);
  };
}

/** One visible-window connection; consumers always re-read authoritative state. */
export function subscribeControlEvents(listener: (hint: ControlHint, connectedFolderId?: string) => void): () => void {
  listeners.add(listener);
  if (listeners.size === 1) {
    document.addEventListener("visibilitychange", connectWhenVisible);
    connectWhenVisible();
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size) return;
    document.removeEventListener("visibilitychange", connectWhenVisible);
    stream?.close();
    stream = null;
  };
}
