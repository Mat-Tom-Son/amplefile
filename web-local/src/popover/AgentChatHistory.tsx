import { ChildDisclosure } from "../components/chat/ChildDisclosure";
import { childAttention, childBranches, childDetail, type ChatChildBranch } from "../../../src/shared/chat-child";
import { Fragment, useEffect, useRef, useState } from "react";
import { MoreHorizontal, Search } from "../components/chrome/icons";
import { errorText } from "../lib/api";
import { groupChatsByRecency } from "../lib/chat-recency";

export interface AmpleFileAgentChat {
  children?: import("../../../src/shared/chat-child").ChatChildLink[];
  id: string;
  title: string;
  updatedAt: string;
  archivedAt?: string | null;
  snoozedUntil?: string | null;
  requestState: string | null;
  needsAnswer?: boolean;
}

export function AgentChatHistory({ chats, conversationId, busy, hasDraft, onSelect, onChangeChat, error, refresh }: {
  chats: AmpleFileAgentChat[];
  conversationId: string | null;
  busy: boolean;
  hasDraft: (id: string | null) => boolean;
  onSelect: (id: string | null, path?: string[]) => void;
  onChangeChat: (id: string, title?: string) => Promise<void>;
  error: string;
  refresh: () => Promise<void>;
}) {
  const [opened, setOpened] = useState(new Set<string>());
  const [historyQuery, setHistoryQuery] = useState("");
  const [chatAction, setChatAction] = useState<{ id: string; mode: "menu" | "rename"; title: string; error?: string } | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const triggers = useRef(new Map<string, HTMLButtonElement>());
  const query = historyQuery.trim().toLocaleLowerCase();
  const chatsByRecency = groupChatsByRecency(query ? chats.filter(chat => chat.title.toLocaleLowerCase().includes(query)) : chats);
  const showNewDraft = hasDraft(null) && "new chat".includes(query);
  const now = Date.now();
  useEffect(() => { searchRef.current?.focus(); }, []);

  function toggle(id: string) {
    setOpened(previous => {
      const next = new Set(previous);
      if (next.has(id)) next.delete(id); else next.add(id);
      return next;
    });
  }

  function childRow(chatId: string, { child, children }: ChatChildBranch): React.ReactNode {
    const key = JSON.stringify([chatId, ...child.path]);
    return <Fragment key={key}><div className="agent-child-row" data-exit-motion="fade" data-exit-key={key}
      style={{ paddingInlineStart: child.path.length * 12 }}>
      {children.length > 0 && <ChildDisclosure title={child.title} open={opened.has(key)} onToggle={() => toggle(key)} />}
      <button type="button" className="agent-chat-row" disabled={busy} onClick={() => onSelect(chatId, child.path)}>
        <span className="agent-chat-text"><span>{child.title}</span><small>{childDetail(child)}</small></span>
      </button>
    </div>{opened.has(key) && children.map(branch => childRow(chatId, branch))}</Fragment>;
  }

  function closeChatAction() {
    if (!chatAction || busy) return;
    triggers.current.get(chatAction.id)?.focus();
    setChatAction(null);
  }

  async function changeChat(action: "rename" | "delete") {
    if (!chatAction || busy) return;
    const { id } = chatAction;
    const title = chatAction.title.replace(/\s+/g, " ").trim();
    if (action === "rename" && !title) return;
    try {
      await onChangeChat(id, action === "rename" ? title : undefined);
      setChatAction(null);
      window.requestAnimationFrame(() => (triggers.current.get(id) ?? searchRef.current)?.focus());
    } catch (caught) {
      setChatAction(current => current?.id === id ? { ...current, error: errorText(caught) } : current);
    }
  }

  return (
    <section className="agent-chat-history" id="agent-chat-history" aria-label="Saved AmpleFile Agent Chats"
      onKeyDown={event => {
        if (event.key !== "Escape" || event.nativeEvent.isComposing) return;
        if (chatAction) { event.preventDefault(); closeChatAction(); }
        else if (query) { event.preventDefault(); setHistoryQuery(""); searchRef.current?.focus(); }
      }}>
      <label className="agent-chat-search"><Search aria-hidden="true" size={14} /><input ref={searchRef} type="search" aria-label="Search chats" placeholder="Search Chats" value={historyQuery} onChange={(event) => { setChatAction(null); setHistoryQuery(event.target.value); }} /></label>
      {error ? <p className="error-line" role="alert">{error} <button type="button" onClick={() => void refresh()}>Try Again</button></p> : null}
      <div className="agent-chat-list">
        {showNewDraft ? <div className="agent-chat-card">
          <div className="agent-chat-item">
            <button className="agent-chat-row" type="button" disabled={busy} onClick={() => onSelect(null)}>
              <span className="agent-chat-text"><span>New Chat</span><small>Draft</small></span>
            </button>
          </div>
        </div> : null}
        {chatsByRecency.map(([label, groupedChats]) => <section className="agent-chat-group" key={label} aria-label={label}>
          <h2>{label}</h2>
          <div className="agent-chat-card">
          {groupedChats.map((chat) => {
            const attention = childAttention(chat.children);
            const working = attention === "running" || chat.requestState === "working" || chat.requestState === "handed_off";
            const liveQuestion = attention === "question" || (chat.needsAnswer && chat.requestState === "working");
            const status = liveQuestion ? "Question" : chat.needsAnswer ? "Needs Your Answer" : working ? "Working" : chat.archivedAt ? "Archived" : chat.snoozedUntil && Date.parse(chat.snoozedUntil) > now ? "Snoozed" : hasDraft(chat.id) ? "Draft" : null;
            return (
            <div key={chat.id} className="agent-chat-item">
            {!!chat.children?.length && <ChildDisclosure title={chat.title} open={opened.has(chat.id)} onToggle={() => toggle(chat.id)} />}
            <button className="agent-chat-row" type="button" aria-current={chat.id === conversationId ? "page" : undefined} disabled={busy} onClick={() => onSelect(chat.id)}>
              <span className="agent-chat-text">
                <span title={chat.title || "Untitled Chat"}>{chat.title || "Untitled Chat"}</span>
                <small><time dateTime={chat.updatedAt}>{chatDateLabel(chat.updatedAt)}</time>{status ? <em>{` · ${status}`}</em> : null}</small>
              </span>
              {/* The file manager's activity dots: pulsing while it works, green when it needs you. */}
              {chat.needsAnswer || liveQuestion ? <span className="popover-dot is-done" aria-hidden="true" /> : working ? <span className="popover-dot is-run" aria-hidden="true" /> : null}
            </button>
            <button className="agent-chat-options" ref={element => { if (element) triggers.current.set(chat.id, element); else triggers.current.delete(chat.id); }} type="button" aria-label={`Actions for ${chat.title || "Untitled Chat"}`} aria-expanded={chatAction?.id === chat.id} disabled={busy || working} onClick={() => setChatAction(chatAction?.id === chat.id ? null : { id: chat.id, mode: "menu", title: chat.title })}><MoreHorizontal aria-hidden="true" /></button>
            {opened.has(chat.id) && childBranches(chat.children).map(branch => childRow(chat.id, branch))}
            {chatAction?.id === chat.id ? <div className="agent-chat-actions">
              {chatAction.error && <p className="error-line" role="alert">{chatAction.error}</p>}
              {chatAction.mode === "rename" ? <form onSubmit={(event) => { event.preventDefault(); void changeChat("rename"); }}>
                <input aria-label="Chat Title" autoFocus maxLength={80} value={chatAction.title} disabled={busy} onChange={(event) => setChatAction({ ...chatAction, title: event.target.value })} />
                <button type="submit" className="is-primary" disabled={busy || !chatAction.title.trim()}>Save</button>
                <button type="button" disabled={busy} onClick={closeChatAction}>Cancel</button>
              </form> : <><button type="button" autoFocus onClick={() => setChatAction({ ...chatAction, mode: "rename" })}>Rename</button><button type="button" disabled={busy || chat.requestState === "waiting"} title={chat.requestState === "waiting" ? "Answer or stop this Chat before deleting it" : "Move this Chat to Recently Deleted"} onClick={() => void changeChat("delete")}>Delete Chat</button></>}
            </div> : null}
            </div>
            );
          })}
          </div>
        </section>)}
        {!chatsByRecency.length && !showNewDraft && !error ? <p className="agent-history-empty">{historyQuery ? "No matching Chats. Try another name." : "Send a message to start your first Chat."}</p> : null}
      </div>
    </section>
  );
}

/** Today's and yesterday's chats show their time, since the group already names the day; older ones their date. */
function chatDateLabel(value: string): string {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "";
  const now = new Date();
  const dayStart = (when: Date) => new Date(when.getFullYear(), when.getMonth(), when.getDate()).getTime();
  const daysAgo = Math.round((dayStart(now) - dayStart(date)) / 86_400_000);
  if (daysAgo === 0 || daysAgo === 1) return date.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  return date.toLocaleDateString(undefined, { month: "short", day: "numeric", ...(date.getFullYear() !== now.getFullYear() ? { year: "numeric" } : {}) });
}

