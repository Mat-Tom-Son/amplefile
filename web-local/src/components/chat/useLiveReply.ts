import { useEffect, useMemo, useRef, useState } from "react";
import type { ChatStreamEvent, RuntimePreviewEntry } from "../../types";
import { emptyLiveReply, liveReplyReducer, type LiveReply, type LiveReplyAction } from "./live-reply-model";

export interface LiveReplyHandle {
  /** The reply as it is on screen. */
  reply: LiveReply;
  /** Streamed reply and thinking text show on the next animation frame. */
  apply: (event: ChatStreamEvent) => void;
  clear: () => void;
  clearText: () => void;
  clearSteps: () => void;
  show: (next: { text?: string; steps?: RuntimePreviewEntry[] }) => void;
  /** Call from the cleanup that closes the surface's event stream. */
  streamClosed: () => void;
}

/** A Chat surface's live reply (live-reply-model.ts), with streamed text batched to animation frames. */
export function useLiveReply(): LiveReplyHandle {
  const [reply, setReply] = useState<LiveReply>(emptyLiveReply);
  const replyRef = useRef<LiveReply>(emptyLiveReply);
  const frameRef = useRef<number | null>(null);

  const actions = useMemo(() => {
    const dispatch = (action: LiveReplyAction) => {
      const next = liveReplyReducer(replyRef.current, action);
      if (next === replyRef.current) return;
      replyRef.current = next;
      const event = action.type === "event" ? action.event : undefined;
      const streamingText = event?.type === "assistant_delta"
        || (event?.type === "assistant_thinking" && (event.thinkingPhase ?? "delta") === "delta");
      if (streamingText) {
        if (frameRef.current === null) {
          frameRef.current = window.requestAnimationFrame(() => {
            frameRef.current = null;
            replyRef.current = liveReplyReducer(replyRef.current, { type: "flush" });
            setReply(replyRef.current);
          });
        }
        return;
      }
      setReply(next);
    };
    return {
      apply: (event: ChatStreamEvent) => dispatch({ type: "event", event, now: Date.now() }),
      clear: () => dispatch({ type: "clear" }),
      clearText: () => dispatch({ type: "clearText" }),
      clearSteps: () => dispatch({ type: "clearSteps" }),
      show: (next: { text?: string; steps?: RuntimePreviewEntry[] }) => dispatch({ type: "show", ...next }),
      streamClosed: () => dispatch({ type: "streamClosed" }),
    };
  }, []);

  useEffect(() => () => {
    if (frameRef.current !== null) window.cancelAnimationFrame(frameRef.current);
    frameRef.current = null;
  }, []);

  return useMemo(() => ({ reply, ...actions }), [reply, actions]);
}
