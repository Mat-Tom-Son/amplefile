import { useCallback, useEffect, useLayoutEffect, useReducer, useRef, useState, type UIEvent } from "react";

/** Keep streamed text, late images and expanding rows in view until the reader scrolls back. */
export function useTranscriptScroll(conversationId: string | null, shown: boolean) {
  const [viewport, setViewport] = useState<HTMLElement | null>(null);
  const [pinned, setPinnedState] = useState(true);
  const pinnedRef = useRef(true);
  const setPinned = useCallback((next: boolean) => {
    pinnedRef.current = next;
    setPinnedState(next);
  }, []);
  useEffect(() => { setPinned(true); }, [conversationId, setPinned]);

  // A send can mount a viewport or change its height. Jump after its rows commit,
  // before a pending scroll event from the old layout can unpin the transcript.
  const [jump, requestJump] = useReducer((value: number) => value + 1, 0);
  const lastJump = useRef(0);
  const followLatest = useCallback(() => { requestJump(); }, []);
  useLayoutEffect(() => {
    if (!viewport || !shown || jump === lastJump.current) return;
    lastJump.current = jump;
    viewport.scrollTop = viewport.scrollHeight;
    setPinned(true);
  }, [viewport, shown, jump, setPinned]);

  useEffect(() => {
    if (!viewport || !shown) return;
    let frame: number | undefined;
    const follow = () => {
      if (!pinnedRef.current || frame !== undefined) return;
      frame = window.requestAnimationFrame(() => {
        frame = undefined;
        if (pinnedRef.current) viewport.scrollTop = viewport.scrollHeight;
      });
    };
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(follow);
    const observeRows = () => {
      observer?.disconnect();
      observer?.observe(viewport);
      for (const row of viewport.children) observer?.observe(row);
      follow();
    };
    observeRows();
    const mutations = new window.MutationObserver(observeRows);
    mutations.observe(viewport, { childList: true });
    return () => {
      mutations.disconnect();
      observer?.disconnect();
      if (frame !== undefined) window.cancelAnimationFrame(frame);
    };
  }, [viewport, shown, conversationId]);

  function onScroll(event: UIEvent<HTMLElement>) {
    const node = event.currentTarget;
    if (node.clientHeight) setPinned(node.scrollHeight - node.scrollTop - node.clientHeight < 120);
  }
  return { attach: setViewport, onScroll, pinned, setPinned, followLatest };
}
