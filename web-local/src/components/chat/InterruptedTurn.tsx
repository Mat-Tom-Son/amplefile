import type { ChatMessageInterruption } from "../../types";

/** Keep the host's reason and the action available on this Chat together. */
export function InterruptedTurn({ interruption, onContinue, onSetUp, setupLabel }: {
  interruption: ChatMessageInterruption;
  onContinue?: () => void;
  onSetUp?: () => void;
  setupLabel?: string;
}) {
  if (interruption.reason === "cancelled") return <p className="turn-stopped" role="status">Response Stopped</p>;
  const setup = interruption.reason === "setup_error";
  const engineUnavailable = setup && interruption.message?.startsWith("The AmpleFile Engine ");
  const heading = {
    setup_error: engineUnavailable ? "Engine Unavailable" : "AI Setup Needed",
    provider_error: "Response Interrupted",
    assistant_error: "Response Failed",
    app_interrupted: "AmpleFile Closed During This Reply",
  }[interruption.reason];
  return <section className="turn-interruption" role="status" aria-label={heading}>
    <strong>{heading}</strong>
    {interruption.message && <span>{interruption.message}</span>}
    {interruption.reason === "app_interrupted" && <span>Check any file changes before continuing.</span>}
    {interruption.retryAttempts > 0 && <span>{interruption.retryAttempts === 1 ? "1 automatic retry" : `${interruption.retryAttempts} automatic retries`}</span>}
    {setup && !engineUnavailable && onSetUp && <button className="ui-control ui-control--primary" type="button" onClick={onSetUp}>{setupLabel || "Set Up AI"}</button>}
    {!setup && onContinue && <button className="ui-control" type="button" onClick={onContinue}>Continue</button>}
  </section>;
}

/** A turn with no model text can have the host's own placeholder in its transcript. */
export function replyContent(content: string, interruption?: ChatMessageInterruption): string {
  if (!interruption || interruption.partialResponse) return content;
  const text = content.trim();
  if (text === interruption.message?.trim()) return "";
  if (interruption.reason === "cancelled" && text === "The agent was stopped before it completed a response.") return "";
  return content;
}
