import { createContext, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { ChatMessage } from "../../types";

export const TranscriptPath = createContext("");

/** Index of the row containing this vertical offset. */
function rowAt(offsets: number[], offset: number) {
  let low = 0, high = offsets.length - 1;
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    if (offsets[mid]! <= offset) low = mid;
    else high = mid - 1;
  }
  return low;
}

/** The scroll viewport also holds the earlier-page button and the live reply. */
export function TranscriptRows({ messages, children }: {
  messages: ChatMessage[];
  children: (message: ChatMessage, index: number) => ReactNode;
}) {
  const group = useRef<HTMLDivElement>(null);
  const sizes = useRef({ width: 0, heights: new Map<string, number>() }).current;
  const anchor = useRef<{ id: string; inset: number } | null>(null);
  const previousMessages = useRef(messages);
  const [range, setRange] = useState({ first: Math.max(0, messages.length - 12), end: messages.length, above: 0, below: 0 });

  useLayoutEffect(() => {
    const rows = group.current;
    const viewport = rows?.parentElement;
    if (!rows || !viewport) return;
    const gap = parseFloat(getComputedStyle(viewport).rowGap) || 0;
    let offsets: number[] = [];
    const showViewport = (restore: boolean) => {
      const height = viewport.clientHeight;
      if (!height && typeof ResizeObserver !== "undefined") return;
      const top = viewport.getBoundingClientRect().top - rows.getBoundingClientRect().top;
      let position = top;
      if (restore && anchor.current) {
        const index = messages.findIndex(message => message.id === anchor.current!.id);
        if (index >= 0) {
          position = offsets[index]! + anchor.current.inset;
          viewport.scrollTop += position - top;
        }
      }
      const visible = rowAt(offsets, position);
      anchor.current = messages[visible] ? { id: messages[visible].id, inset: position - offsets[visible]! } : null;
      // Mount one extra viewport on either side. Wheel events only look up two offsets.
      const first = height ? Math.min(messages.length - 1, rowAt(offsets, position - height)) : 0;
      const end = height ? Math.min(messages.length, rowAt(offsets, position + 2 * height) + 1) : messages.length;
      const above = first ? offsets[first]! - gap : 0;
      const below = end < messages.length ? offsets[messages.length]! - offsets[end]! - gap : 0;
      setRange(old => old.first === first && old.end === end && old.above === above && old.below === below
        ? old : { first, end, above, below });
    };
    const measure = (restore: boolean) => {
      if (viewport.clientWidth && viewport.clientWidth !== sizes.width) {
        sizes.width = viewport.clientWidth;
        sizes.heights.clear();
      }
      for (const row of rows.querySelectorAll<HTMLElement>("[data-chat-message]")) {
        const height = row.getBoundingClientRect().height;
        if (height > 0) sizes.heights.set(row.dataset.chatMessage!, height);
      }
      offsets = [0];
      for (const message of messages) offsets.push(offsets.at(-1)! + (sizes.heights.get(message.id) ?? 96) + gap);
      showViewport(restore);
    };
    const changed = previousMessages.current !== messages;
    if (changed) {
      const ids = new Set(messages.map(message => message.id));
      for (const id of sizes.heights.keys()) if (!ids.has(id)) sizes.heights.delete(id);
    }
    measure(changed);
    previousMessages.current = messages;
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => measure(true));
    observer?.observe(viewport);
    for (const row of rows.children) observer?.observe(row);
    const scroll = () => showViewport(false);
    viewport.addEventListener("scroll", scroll, { passive: true });
    return () => { observer?.disconnect(); viewport.removeEventListener("scroll", scroll); };
  }, [messages, range.first, range.end, sizes]);

  if (!messages.length) return null;
  return <div ref={group} style={{ display: "flex", flexDirection: "column", gap: "inherit", flexShrink: 0, overflowAnchor: "none" }}>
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
