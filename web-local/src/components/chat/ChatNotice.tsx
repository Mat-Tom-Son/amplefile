import { X } from "../chrome/icons";

export function ChatNotice({ text, onRetry, onDismiss }: { text: string; onRetry?: () => void; onDismiss?: () => void }) {
  return <div className="chat-notice" role="alert">
    <span>{text}</span>
    {onDismiss && <button type="button" aria-label="Dismiss" onClick={onDismiss}><X size={14} /></button>}
    {onRetry && <button className="chat-notice-retry" type="button" onClick={onRetry}>Try Again</button>}
  </div>;
}
