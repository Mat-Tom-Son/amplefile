import type { ChatMessageInterruption } from "../../types";
import { interruptionCopy } from "./interruption-copy";

export function InterruptedTurn({ interruption, steps, actor, onContinue, onSetUp }: {
  interruption: ChatMessageInterruption;
  steps: boolean;
  actor?: string;
  onContinue?: () => void;
  onSetUp?: () => void;
}) {
  const setup = interruption.reason === "setup_error";
  const canContinue = Boolean(onContinue) && !setup && interruption.reason !== "cancelled";
  const copy = interruptionCopy(interruption, { steps, canContinue, actor });
  return (
    <section className="turn-interruption" role="status" aria-label={copy.heading}>
      <strong>{copy.heading}</strong>
      <span>{copy.text}</span>
      {/* What went wrong, as the host saved it. A person's own Stop needs no second line. */}
      {interruption.reason !== "cancelled" && interruption.message && interruption.message !== copy.text ? <span>{interruption.message}</span> : null}
      {setup && onSetUp ? <button className="ui-control ui-control--primary" type="button" onClick={onSetUp}>Set Up AI</button> : null}
      {canContinue ? <button className="ui-control" type="button" onClick={onContinue}>Continue</button> : null}
    </section>
  );
}

/** The host can save the card's detail as the transcript placeholder when there is no reply text. */
export function replyContent(content: string, interruption?: ChatMessageInterruption): string {
  if (!interruption || interruption.partialResponse) return content;
  const text = content.trim();
  if (text === interruption.message?.trim()) return "";
  if (interruption.reason === "cancelled" && text === "The agent was stopped before it completed a response.") return "";
  return content;
}
