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
      {setup && onSetUp ? <button className="ui-control ui-control--primary" type="button" onClick={onSetUp}>Set Up AI</button> : null}
      {canContinue ? <button className="ui-control" type="button" onClick={onContinue}>Continue</button> : null}
    </section>
  );
}
