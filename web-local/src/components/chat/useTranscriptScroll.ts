import { useCallback, useLayoutEffect, useMemo, useReducer, useRef, useState } from "react";
import type { ChatMessage } from "../../types";

/** Index of the message at this offset, including the gap below its row. */
function rowAt(offsets: number[], offset: number) {
  let low = 0, high = Math.max(0, offsets.length - 2);
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    if (offsets[mid]! <= offset) low = mid;
    else high = mid - 1;
  }
  return low;
}

function latestRows(count: number) {
  return { first: Math.max(0, count - 12), end: count, above: 0, below: 0 };
}

/** One position for both measuring rows and scrolling: the end of the whole
 * transcript (including live work), or a message and the inset the reader chose. */
export function useTranscriptScroll(conversationId: string | null, shown: boolean, messages: ChatMessage[]) {
  const viewportRef = useRef<HTMLDivElement>(null);
  const group = useRef<HTMLDivElement>(null);
  const heights = useMemo(() => new Map<string, number>(), [conversationId]);
  const width = useRef(0);
  const anchor = useRef<{ id: string; inset: number } | null>(null);
  const following = useRef(true);
  const [pinned, setPinned] = useState(true);
  const [jump, followLatest] = useReducer((n: number) => n + 1, 0);
  const [range, setRange] = useState(() => latestRows(messages.length));
  const pauseFollowing = useCallback(() => {
    following.current = false;
  }, []);

  useLayoutEffect(() => {
    const ids = new Set(messages.map(message => message.id));
    for (const id of heights.keys()) if (!ids.has(id)) heights.delete(id);
  }, [heights, messages]);
  useLayoutEffect(() => {
    if (!shown) return;
    anchor.current = null;
    following.current = true;
    setPinned(true);
  }, [conversationId, shown, jump]);

  useLayoutEffect(() => {
    const viewport = viewportRef.current;
    if (!viewport || !shown) return;
    const rows = group.current;
    const gap = parseFloat(getComputedStyle(viewport).rowGap) || 0;
    let offsets: number[] = [];
    let placedTop = viewport.scrollTop;

    const nearLatest = () => viewport.scrollHeight - viewport.scrollTop - viewport.clientHeight < 120;
    const position = (restore: boolean) => {
      if (restore && following.current) {
        viewport.scrollTop = viewport.scrollHeight;
        placedTop = viewport.scrollTop;
      }
      const height = viewport.clientHeight;
      if (!rows || (!height && typeof ResizeObserver !== "undefined")) {
        setPinned(following.current || nearLatest());
        return;
      }
      const bounds = rows.getBoundingClientRect();
      let top = viewport.getBoundingClientRect().top - bounds.top;
      if (restore && following.current && height) {
        // Use the full list for the first window, even before its spacers have mounted.
        top += offsets[messages.length]! - gap - bounds.height;
      }
      const saved = anchor.current;
      const index = restore && !following.current && saved ? messages.findIndex(message => message.id === saved.id) : -1;
      if (index >= 0 && saved) {
        // A prepend can need a taller spacer before the browser will accept the
        // scroll. Keep the requested row/inset through that next layout pass.
        const target = offsets[index]! + saved.inset;
        viewport.scrollTop += target - top;
        top = target;
      } else {
        const visible = rowAt(offsets, top);
        anchor.current = messages[visible] ? { id: messages[visible].id, inset: top - offsets[visible]! } : null;
      }
      placedTop = viewport.scrollTop;
      setPinned(following.current || nearLatest());
      const first = height ? rowAt(offsets, top - height) : 0;
      const end = height ? Math.min(messages.length, rowAt(offsets, top + 2 * height) + 1) : messages.length;
      const above = first ? offsets[first]! - gap : 0;
      const below = end < messages.length ? offsets[messages.length]! - offsets[end]! - gap : 0;
      if (range.first !== first || range.end !== end || range.above !== above || range.below !== below) {
        setRange({ first, end, above, below });
      }
    };

    const measure = () => {
      if (viewport.clientWidth && viewport.clientWidth !== width.current) {
        width.current = viewport.clientWidth;
        heights.clear();
      }
      for (const row of rows?.querySelectorAll<HTMLElement>("[data-chat-message]") ?? []) {
        const height = row.getBoundingClientRect().height;
        if (height > 0) heights.set(row.dataset.chatMessage!, height);
      }
      offsets = [0];
      for (const message of messages) offsets.push(offsets.at(-1)! + (heights.get(message.id) ?? 96) + gap);
      position(true);
    };

    const scroll = () => {
      if (viewport.clientHeight && viewport.scrollTop !== placedTop) {
        following.current = nearLatest();
        position(false);
      }
    };
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    const observe = () => {
      observer?.disconnect();
      observer?.observe(viewport);
      for (const child of viewport.children) observer?.observe(child);
      for (const row of rows?.children ?? []) observer?.observe(row);
      measure();
    };
    observe();
    const mutations = new window.MutationObserver(observe);
    mutations.observe(viewport, { childList: true });
    viewport.addEventListener("scroll", scroll, { passive: true });
    return () => {
      mutations.disconnect();
      observer?.disconnect();
      viewport.removeEventListener("scroll", scroll);
    };
  }, [conversationId, shown, jump, messages, range, heights]);

  // A hidden Chat has no viewport to measure. Keep its newest rows mounted
  // as replies arrive; showing it again measures the viewport at the end.
  const rows = { group, range: shown ? range : latestRows(messages.length) };
  return { viewportRef, rows, pinned, pauseFollowing, followLatest };
}
