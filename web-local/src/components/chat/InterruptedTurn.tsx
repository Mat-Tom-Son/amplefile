import { unansweredRuntimeQuestion } from "../../../../src/shared/runtime-question";
import type { WorkRequestView } from "../../../../src/shared/request-presentation";
import type { ChatMessage, ChatMessageInterruption } from "../../types";

export const continueInterruptedTurnMessage = "Continue where you left off.";

/** Compaction notes can follow a reply without starting another turn. Recovery
 * belongs to the latest exchange and yields to the request's own actions. */
export function recoverableReply(messages: readonly ChatMessage[], work: WorkRequestView | null, busy: boolean) {
  if (busy || work?.canStop || work?.canContinue || work?.state === "waiting") return;
  for (let i = messages.length - 1; i >= 0; i--) {
    const message = messages[i]!;
    if (message.kind === "context_compaction") continue;
    return message.role === "assistant" && message.interruption ? message : undefined;
  }
}

interface RecoveryActions {
  onContinue?: () => void;
  onOpenProviders?: () => void;
  onOpenModels?: () => void;
  onSetUp?: () => void;
}

type Recovery = { heading: string; detail?: string; action?: "continue" | "retry" | "providers" | "models" };

/** The saved reason predates structured provider causes. Its public detail
 * distinguishes sign-in, model access, and Engine startup on older Chats too. */
function recoveryFor({ reason, message = "", partialResponse }: ChatMessageInterruption): Recovery {
  if (reason === "cancelled") return { heading: "Response Stopped" };
  if (reason === "app_interrupted") return {
    heading: "AmpleFile Closed During This Reply", detail: message.startsWith(unansweredRuntimeQuestion) ? unansweredRuntimeQuestion : "Check any file changes before continuing.", action: "continue",
  };
  if (reason === "setup_error" && message.startsWith("The AmpleFile Engine ")) return {
    heading: "The Engine Couldn’t Start", detail: "If it happens again, quit and reopen AmpleFile.", action: "retry",
  };
  if (/sign.in|authentication|HTTP 401/i.test(message)) return { heading: "Sign In Needed", action: "providers" };
  if (/HTTP 40[34]|does not exist|account cannot use|model (?:was )?not found/i.test(message)) return {
    heading: "Model Unavailable", detail: "Choose a model your account can use.", action: "models",
  };
  if (reason === "setup_error") return { heading: "AI Setup Needed", action: "providers" };
  if (/reached its response length limit/i.test(message)) return { heading: "Reply Length Limit Reached", action: "continue" };
  if (/too long for this model.s context/i.test(message)) return {
    heading: "Chat Too Long for This Model", detail: "Choose a model with more room or start a new Chat.", action: "models",
  };
  if (/credit or billing limit/i.test(message)) return {
    heading: "Provider Credit Limit Reached", detail: "Check your balance with the model provider.", action: "retry",
  };
  if (/limiting requests|HTTP 429/i.test(message)) return {
    heading: "Provider Usage Limit Reached", detail: "Wait a moment before trying again.", action: "retry",
  };
  if (/failed or could not be reached/i.test(message)) return { heading: "Provider Unavailable", action: "retry" };
  if (/took too long to respond/i.test(message)) return { heading: "Reply Timed Out", action: "retry" };
  if (/rejected an image/i.test(message)) return {
    heading: "Model Couldn’t Read the Image", detail: "Choose a model that accepts images.", action: "models",
  };
  if (/rejected the request as invalid/i.test(message)) return {
    heading: "Model Rejected the Message", detail: "Shorten your message or choose another model.", action: "models",
  };
  const generic = /^(The turn ended on an unexpected error|The model provider returned an error AmpleFile does not recognize|The harness interrupted this turn)/;
  return {
    heading: reason === "provider_error" ? "Response Interrupted" : "Response Failed",
    detail: message && !generic.test(message) ? message : undefined,
    action: partialResponse ? "continue" : "retry",
  };
}

export function InterruptedTurn({ interruption, onContinue, onOpenProviders, onOpenModels, onSetUp, content }: RecoveryActions & {
  interruption: ChatMessageInterruption;
  content: string;
}) {
  const { heading, detail, action } = recoveryFor(interruption);
  if (!action) return <p className="turn-stopped">{heading}</p>;
  let label = action === "retry" && !replyContent(content, interruption).trim() ? "Try Again" : "Continue";
  let run = onContinue;
  let guide = detail;
  if (action === "providers") {
    run = onOpenProviders ?? onSetUp ?? onOpenModels;
    label = onOpenProviders ? "Open AI Providers" : onSetUp ? "Set Up AI" : "Open Settings";
    if (!onOpenProviders && !onSetUp) guide = "In Settings, choose AI Providers to check your AI agent app.";
  } else if (action === "models") {
    run = onOpenModels;
    label = "Open AI Models";
  }
  return <section className="turn-interruption" aria-label={heading}>
    <h3>{heading}</h3>
    {guide && <span>{guide}</span>}
    {run && <button type="button" onClick={() => run()}>{label}</button>}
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
