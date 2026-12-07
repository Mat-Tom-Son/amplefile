import { createContext, useState, type ReactNode, type RefObject } from "react";
import type { ChatMessage } from "../../types";

export const TranscriptPath = createContext("");

/** The mounted slice and its spacers use the same measurements as the viewport. */
export function TranscriptRows<T extends ChatMessage>({ messages, children, group, range }: {
  messages: T[];
  children: (message: T, index: number) => ReactNode;
  group: RefObject<HTMLDivElement | null>;
  range: { first: number; end: number; above: number; below: number };
}) {
  if (!messages.length) return null;
  return <div ref={group} style={{ display: "flex", flexDirection: "column", gap: "inherit", flexShrink: 0 }}>
    {range.first > 0 && <div aria-hidden="true" style={{ height: range.above }} />}
    {messages.slice(range.first, range.end).map((message, index) =>
      <div data-chat-message={message.id} key={message.id} style={{ display: "flex", flexDirection: "column" }}>
        {children(message, range.first + index)}
      </div>)}
    {range.end < messages.length && <div aria-hidden="true" style={{ height: range.below }} />}
  </div>;
}

/** Repeated clicks while an earlier page is loading share the pending read. */
export function EarlierMessages({ load }: { load: () => Promise<void> }) {
  const [pending, setPending] = useState(false);
  return <button type="button" className="fm-btn chat-earlier-messages" disabled={pending} onClick={async () => {
    setPending(true);
    try { await load(); } finally { setPending(false); }
  }}>{pending ? "Loading Earlier Messages…" : "Load Earlier Messages"}</button>;
}
