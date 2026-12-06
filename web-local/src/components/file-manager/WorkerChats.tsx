import { useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type MouseEvent } from "react";
import { Add16Regular, Checkmark16Regular, ChevronDown16Regular, ChevronRight16Regular, MoreHorizontal16Regular } from "@fluentui/react-icons";

import { untitledChatLabel } from "../../constants";
import { readStoredJsonValue, writeStoredJsonValue } from "../../lib/storage";
import { ActivityDot } from "../chrome/ActivityDot";
import type { ChatActivityStatus, ConnectedFolderSummary, ConversationSummary } from "../../types";
import { chatActivityKey } from "../../lib/chat-lifecycle";
import type { FolderLook } from "./FileEntries";
import { TintedFolder } from "./file-manager-folder";
import type { QuickMenuState } from "./file-manager-menus";

type ChatStatus = ChatActivityStatus | "question";
export interface WorkerChatRow {
  folder: ConnectedFolderSummary;
  chat: ConversationSummary;
  key: string;
  status?: ChatStatus;
}

const foldedKey = "amplefile.file-manager.chats-folded.v1";
const labels = { question: "Question", attention: "New Reply", running: "Working" };
const priority = { question: 0, attention: 1, running: 2 };
const newest = (a: WorkerChatRow, b: WorkerChatRow) => Date.parse(b.chat.updatedAt) - Date.parse(a.chat.updatedAt) || a.key.localeCompare(b.key);

/** Both lists use the same scoped identities, titles and status. The sidebar also sorts by attention. */
export function workerChatRows(folders: readonly ConnectedFolderSummary[], conversations: Record<string, ConversationSummary[]>, statuses: Readonly<Record<string, ChatActivityStatus>>, questions: ReadonlySet<string>) {
  return folders.flatMap(folder => (conversations[folder.id] ?? []).map(chat => {
    const key = chatActivityKey(folder.id, chat.id);
    return { folder, chat, key, status: questions.has(key) ? "question" as const : statuses[key] };
  })).sort((a, b) => (a.status ? priority[a.status] : 3) - (b.status ? priority[b.status] : 3) || newest(a, b));
}

function StatusBadge({ status, exitKey }: { status: ChatStatus; exitKey?: string }) {
  return <span className={`fm-chat-badge is-${status}`} data-exit-motion={exitKey ? "fade" : undefined} data-exit-key={exitKey} aria-hidden="true">{status === "question" ? "?" : <ActivityDot status={status} />}</span>;
}

function StatusWords({ status }: { status: ChatStatus }) {
  return <span className={`fm-chat-status is-${status}`}>{labels[status]}</span>;
}

type ShowMenu = (menu: QuickMenuState) => void;

function anchorMenu(event: MouseEvent<HTMLButtonElement>, items: QuickMenuState["items"], run: QuickMenuState["run"], show: ShowMenu) {
  event.preventDefault();
  const trigger = event.currentTarget;
  const bounds = trigger.getBoundingClientRect();
  const pointer = event.type === "contextmenu" && (event.clientX !== 0 || event.clientY !== 0);
  show({ trigger, x: pointer ? event.clientX : bounds.left, y: pointer ? event.clientY : bounds.bottom + 3, items, run });
}

export function SidebarChats({ rows, selectedKey, folderLook, onNew, onOpen, onRename, onDelete, showMenu }: {
  rows: WorkerChatRow[];
  selectedKey: string | null;
  folderLook: (folder: ConnectedFolderSummary) => FolderLook;
  onNew?: () => void;
  onOpen: (row: WorkerChatRow) => void;
  onRename: (row: WorkerChatRow) => void;
  onDelete: (row: WorkerChatRow) => void;
  showMenu: ShowMenu;
}) {
  const [folded, setFolded] = useState(() => readStoredJsonValue(foldedKey, value => value === true, false));
  const [expanded, setExpanded] = useState(false);
  const section = useRef<HTMLElement>(null);
  const pointerInside = useRef(false);
  const [heldKeys, setHeldKeys] = useState<string[] | null>(null);
  const ordered = useMemo(() => {
    if (!heldKeys) return rows;
    const remaining = new Map(rows.map(row => [row.key, row]));
    const kept: WorkerChatRow[] = [];
    for (const key of heldKeys) {
      const row = remaining.get(key);
      if (row) {
        kept.push(row);
        remaining.delete(key);
      }
    }
    return [...kept, ...remaining.values()];
  }, [heldKeys, rows]);

  function holdOrder() {
    setHeldKeys(keys => keys ?? rows.map(row => row.key));
  }
  useLayoutEffect(() => {
    if (!heldKeys) return;
    // Removing a focused row or the whole section can bypass its leave events.
    if (!section.current) pointerInside.current = false;
    if (!pointerInside.current && !section.current?.contains(document.activeElement)) setHeldKeys(null);
    else if (heldKeys.length !== ordered.length || ordered.some((row, i) => row.key !== heldKeys[i])) {
      setHeldKeys(ordered.map(row => row.key));
    }
  }, [heldKeys, ordered]);
  if (!rows.length) return null;
  const visible = expanded ? ordered : ordered.slice(0, 6);
  const selectedIndex = visible.findIndex(row => row.key === selectedKey);
  const attention = rows.filter(row => row.status === "question" || row.status === "attention").length;
  function actions(event: MouseEvent<HTMLButtonElement>, row: WorkerChatRow) {
    anchorMenu(event, [{ label: "Rename…", command: "rename" }, { label: "Delete…", command: "delete" }], command => {
      if (command === "rename") onRename(row);
      if (command === "delete") onDelete(row);
    }, showMenu);
  }
  return <section ref={section} className="fm-chats" aria-label="Chats" data-exit-motion="collapse" data-exit-key="sidebar-chats"
    onPointerEnter={() => { pointerInside.current = true; holdOrder(); }}
    onPointerLeave={event => {
      pointerInside.current = false;
      if (!event.currentTarget.contains(document.activeElement)) setHeldKeys(null);
    }}
    onFocus={holdOrder} onBlur={event => {
      if (!pointerInside.current && !event.currentTarget.contains(event.relatedTarget)) setHeldKeys(null);
    }}>
    <div className="fm-sidebar-heading">
      <button type="button" className="fm-chats-disclosure" aria-expanded={!folded}
        onClick={() => { setFolded(!folded); writeStoredJsonValue(foldedKey, !folded); }}>
        Chats<ChevronRight16Regular aria-hidden="true" />
        {folded && attention > 0 ? <span className="fm-chats-count" aria-label={`${attention} needing attention`}>{attention}</span> : null}
      </button>
      {onNew && <button type="button" className="fm-heading-add" aria-label="New Chat" title="New Chat" onClick={onNew}><Add16Regular /></button>}
    </div>
    <div className="fm-chats-body" inert={folded} aria-hidden={folded || undefined}>
      <div className="fm-chats-clip">
        <ul className="fm-sidebar-list fm-chat-list" data-selected={selectedIndex >= 0}
          style={{ "--fm-chat-count": visible.length, "--fm-selected-row": Math.max(0, selectedIndex) } as CSSProperties}>
          {visible.map((row, index) => {
            const { folder, chat, key, status } = row;
            const { color, symbol: SymbolIcon } = folderLook(folder);
            const title = chat.title || untitledChatLabel;
            const current = selectedKey === key;
            const statusKey = status && JSON.stringify([key, status]);
            const description = status === "question" ? "Asked You a Question" : status && labels[status];
            const label = `${title} — ${folder.name}${description ? " · " + description : ""}`;
            return <li className="fm-chat-row" key={key} data-exit-motion="fade" data-exit-key={key} style={{ "--fm-chat-index": index } as CSSProperties}>
              <button type="button" className={`fm-sidebar-item${current ? " is-current" : ""}`} aria-current={current ? "page" : undefined}
                title={label} aria-label={label} onClick={() => onOpen(row)} onContextMenu={event => actions(event, row)}>
                <span className={`fm-sidebar-icon${SymbolIcon ? " fm-chat-symbol" : ""}`}
                  style={SymbolIcon ? { "--fm-chat-symbol-color": color } as CSSProperties : undefined} aria-hidden="true">
                  {SymbolIcon ? <SymbolIcon filled /> : <TintedFolder color={color} />}
                  {status && <StatusBadge key={status} status={status} exitKey={statusKey} />}
                </span>
                <span className="fm-chat-lines"><span className="fm-chat-name">{title}</span>
                  <span className="fm-chat-detail">
                    <span className="fm-chat-words" aria-hidden="true">{status && <span key={status} data-exit-motion="fade" data-exit-key={statusKey}><StatusWords status={status} />{" · "}</span>}</span>
                    <span className="fm-chat-folder">{folder.name}</span>
                  </span>
                </span>
              </button>
              <button type="button" className="fm-heading-add fm-chat-more" title="Chat Actions" aria-label={`Actions for ${title} in ${folder.name}`} aria-haspopup="menu"
                onClick={event => actions(event, row)}><MoreHorizontal16Regular /></button>
            </li>;
          })}
        </ul>
        {rows.length > 6 && <button type="button" className="fm-chats-limit" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>{expanded ? "Show Less" : "Show All"}</button>}
      </div>
    </div>
  </section>;
}

export function ChatTitleMenu({ title, rows, selectedId, onNew, onOpen, showMenu, menu }: {
  title: string; rows: WorkerChatRow[]; selectedId: string | null;
  onNew: () => void; onOpen: (row: WorkerChatRow) => void; showMenu: ShowMenu; menu: QuickMenuState | null;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  function open(event: MouseEvent<HTMLButtonElement>) {
    const chats = [...rows].sort(newest);
    const items: QuickMenuState["items"] = [{ label: "New Chat", command: "new" }];
    if (chats.length) items.push({ command: "-", label: "" });
    for (const { chat, key, status } of chats) {
      const checked = chat.id === selectedId;
      const name = chat.title || untitledChatLabel;
      items.push({ command: key, label: name, checked, content: <>
        <span className="fm-menu-check">{checked && <Checkmark16Regular aria-hidden="true" />}</span>
        <span className="fm-chat-name" title={name}>{name}</span>
        {status && <span className="fm-menu-status"><StatusBadge status={status} /><StatusWords status={status} /></span>}
      </> });
    }
    anchorMenu(event, items, command => {
      if (command === "new") onNew();
      const row = chats.find(chat => chat.key === command);
      if (row) onOpen(row);
    }, showMenu);
  }
  return <button ref={trigger} type="button" className="fm-ph-t" title={title} aria-haspopup="menu" aria-expanded={!!menu && menu.trigger === trigger.current} onClick={open}>
    <span className="fm-chat-name">{title}</span><ChevronDown16Regular aria-hidden="true" />
  </button>;
}
