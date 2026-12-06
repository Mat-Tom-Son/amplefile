import { useRef, useState, type MouseEvent } from "react";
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
const labels = { question: "Asked You a Question", attention: "New Reply", running: "Working" };
const priority = { question: 0, attention: 1, running: 2 };
const newest = (a: WorkerChatRow, b: WorkerChatRow) => Date.parse(b.chat.updatedAt) - Date.parse(a.chat.updatedAt) || a.key.localeCompare(b.key);

/** Both lists use the same scoped identities, titles and status. The sidebar also sorts by attention. */
export function workerChatRows(folders: readonly ConnectedFolderSummary[], conversations: Record<string, ConversationSummary[]>, statuses: Readonly<Record<string, ChatActivityStatus>>, questions: ReadonlySet<string>) {
  return folders.flatMap(folder => (conversations[folder.id] ?? []).map(chat => {
    const key = chatActivityKey(folder.id, chat.id);
    return { folder, chat, key, status: questions.has(key) ? "question" as const : statuses[key] };
  })).sort((a, b) => (a.status ? priority[a.status] : 3) - (b.status ? priority[b.status] : 3) || newest(a, b));
}

function StatusBadge({ status }: { status: ChatStatus }) {
  return <span className={`fm-chat-badge is-${status}`} aria-hidden="true">{status === "question" ? "?" : <ActivityDot status={status} />}</span>;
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
  if (!rows.length) return null;
  const attention = rows.filter(row => row.status === "question" || row.status === "attention").length;
  function actions(event: MouseEvent<HTMLButtonElement>, row: WorkerChatRow) {
    anchorMenu(event, [{ label: "Rename…", command: "rename" }, { label: "Delete…", command: "delete" }], command => {
      if (command === "rename") onRename(row);
      if (command === "delete") onDelete(row);
    }, showMenu);
  }
  return <section aria-label="Chats">
    <div className="fm-sidebar-heading">
      <button type="button" className="fm-chats-disclosure" aria-expanded={!folded}
        onClick={() => { setFolded(!folded); writeStoredJsonValue(foldedKey, !folded); }}>
        Chats{folded && attention > 0 ? <span aria-label={`${attention} needing attention`}>{attention}</span> : null}
        {folded ? <ChevronRight16Regular aria-hidden="true" /> : <ChevronDown16Regular aria-hidden="true" />}
      </button>
      {onNew && <button type="button" className="fm-heading-add" aria-label="New Chat" title="New Chat" onClick={onNew}><Add16Regular /></button>}
    </div>
    {!folded && <ul className="fm-sidebar-list">
      {(expanded ? rows : rows.slice(0, 6)).map(row => {
        const { folder, chat, key, status } = row;
        const title = chat.title || untitledChatLabel;
        const current = selectedKey === key;
        const label = `${title} — ${folder.name}${status ? " · " + labels[status] : ""}`;
        return <li className="fm-chat-row" key={key}>
          <button type="button" className={`fm-sidebar-item${current ? " is-current" : ""}`} aria-current={current ? "page" : undefined}
            title={label} aria-label={label} onClick={() => onOpen(row)} onContextMenu={event => actions(event, row)}>
            <span className="fm-sidebar-icon"><TintedFolder {...folderLook(folder)} />{status && <StatusBadge status={status} />}</span>
            <span className="fm-chat-lines"><span className="fm-chat-name">{title}</span>
              <span className="fm-chat-detail"><span className="fm-chat-folder">{folder.name}</span>{status && <> · <StatusWords status={status} /></>}</span>
            </span>
          </button>
          <button type="button" className="fm-heading-add fm-chat-more" title="Chat Actions" aria-label={`Actions for ${title} in ${folder.name}`} aria-haspopup="menu"
            onClick={event => actions(event, row)}><MoreHorizontal16Regular /></button>
        </li>;
      })}
      {rows.length > 6 && <li><button type="button" className="fm-chats-limit" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>{expanded ? "Show Less" : "Show All"}</button></li>}
    </ul>}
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
      items.push({ command: key, label: chat.title || untitledChatLabel, checked, content: <>
        <span className="fm-menu-check">{checked && <Checkmark16Regular aria-hidden="true" />}</span>
        <span className="fm-chat-name">{chat.title || untitledChatLabel}</span>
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
