import { childAttention, childBranches, childDetail, type ChatChildBranch, type ChatChildLink } from "../../../../src/shared/chat-child";
import { childModelLabel } from "../../lib/model-display";
import { ChildMark, ChildStatus } from "../chat/ChildChatRow";
import { ChildDisclosure } from "../chat/ChildDisclosure";
import { useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type MouseEvent, type RefObject } from "react";
import { Add16Regular, Checkmark16Regular, ChevronDown16Regular, ChevronRight16Regular, MoreHorizontal16Regular } from "@fluentui/react-icons";

import { untitledChatLabel } from "../../constants";
import { readStoredJsonValue, writeStoredJsonValue } from "../../lib/storage";
import { ChatStatusBadge } from "../chrome/ActivityDot";
import type { ChatActivityStatus, ConnectedFolderSummary, ConversationSummary } from "../../types";
import { chatActivityKey } from "../../lib/chat-lifecycle";
import type { FolderLook } from "./FileEntries";
import { TintedFolder } from "./file-manager-folder";
import type { QuickMenuState } from "./file-manager-menus";

type ChatStatus = ChatActivityStatus | "question";
export interface WorkerChatRow {
  child?: ChatChildLink;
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
    return { folder, chat, key, status: questions.has(key) ? "question" as const : childAttention(chat.children) ?? statuses[key] };
  })).sort((a, b) => (a.status ? priority[a.status] : 3) - (b.status ? priority[b.status] : 3) || newest(a, b));
}

interface ChatBranch { row: WorkerChatRow; children: ChatBranch[] }

function chatBranches(rows: WorkerChatRow[]): ChatBranch[] {
  return rows.map(row => {
    const branchFor = ({ child, children }: ChatChildBranch): ChatBranch => ({
      row: { ...row, child, key: JSON.stringify([row.key, ...child.path]), status: undefined },
      children: children.map(branchFor),
    });
    return { row, children: childBranches(row.chat.children).map(branchFor) };
  });
}

function visibleBranches(branches: ChatBranch[], opened: Set<string>): ChatBranch[] {
  return branches.flatMap(branch => [branch, ...(opened.has(branch.row.key) ? visibleBranches(branch.children, opened) : [])]);
}

function ChildDetail({ child }: { child: ChatChildLink }) {
  return <span className="fm-chat-detail fm-child-detail"><ChildStatus status={child.status} />
    {child.model && <span className="fm-child-model">{" · "}{childModelLabel(child.model)}</span>}
  </span>;
}

/** Parent rows use one shared height. Reserve any extra lines a child's
 * model needs when the person narrows the sidebar or enlarges the type. */
function useChildRowHeights(list: RefObject<HTMLUListElement | null>, layout: string) {
  useLayoutEffect(() => {
    const element = list.current;
    if (!element) return;
    const rows = [...element.querySelectorAll<HTMLElement>(":scope > li:not([inert])")];
    const measure = () => {
      const base = rows[0]?.getBoundingClientRect().height ?? 0;
      const heights = rows.map(row => row.classList.contains("is-child") ? row.getBoundingClientRect().height : base);
      let extra = 0;
      for (const [index, row] of rows.entries()) {
        const height = heights[index]!;
        row.style.setProperty("--fm-row-extra", extra + "px");
        if (row.querySelector("[aria-current]")) {
          element.style.setProperty("--fm-selected-extra", extra + "px");
          element.style.setProperty("--fm-selected-height", height === base ? "var(--fm-chat-height)" : height + "px");
        }
        extra += height - base;
      }
      element.style.setProperty("--fm-list-extra", extra + "px");
    };
    measure();
    if (typeof ResizeObserver === "undefined" || !rows.some(row => row.classList.contains("is-child"))) return;
    const observer = new ResizeObserver(measure);
    rows.forEach(row => observer.observe(row));
    return () => observer.disconnect();
  }, [list, layout]);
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

export function SidebarChats({ touring = false, rows, selectedKey, folderLook, onNew, onOpen, onRename, onDelete, showMenu }: {
  touring?: boolean;
  rows: WorkerChatRow[];
  selectedKey: string | null;
  folderLook: (folder: ConnectedFolderSummary) => FolderLook;
  onNew?: () => void;
  onOpen: (row: WorkerChatRow) => void;
  onRename: (row: WorkerChatRow) => void;
  onDelete: (row: WorkerChatRow) => void;
  showMenu: ShowMenu;
}) {
  const [storedFolded, setFolded] = useState(() => readStoredJsonValue(foldedKey, value => value === true, false));
  const [expanded, setExpanded] = useState(false);
  const [opened, setOpened] = useState(new Set<string>());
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
  const list = useRef<HTMLUListElement>(null);
  const visible = visibleBranches(chatBranches(expanded ? ordered : ordered.slice(0, 6)), opened);
  const selectedIndex = visible.findIndex(({row}) => row.key === selectedKey);
  useChildRowHeights(list, JSON.stringify([selectedKey, ...visible.map(branch => branch.row.key)]));
  const folded = storedFolded && !touring;
  if (!rows.length && !touring) return null;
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
        <ul ref={list} className="fm-sidebar-list fm-chat-list" data-selected={selectedIndex >= 0}
          style={{ "--fm-chat-count": visible.length, "--fm-selected-row": Math.max(0, selectedIndex) } as CSSProperties}>
          {visible.map(({row, children}, index) => {
            const { folder, chat, key, status, child } = row;
            const { color, symbol: SymbolIcon } = folderLook(folder);
            const title = row.child?.title || chat.title || untitledChatLabel;
            const current = selectedKey === key;
            const statusKey = status && JSON.stringify([key, status]);
            const description = row.child ? childDetail(row.child) : (status === "question" ? "Asked You a Question" : status && labels[status]);
            const label = `${title} — ${folder.name}${description ? " · " + description : ""}`;
            return <li className={`fm-chat-row${child ? " is-child" : ""}`} key={key} data-exit-motion="fade" data-exit-key={key} style={{ "--fm-chat-index": index, "--child-depth": Math.min(child?.path.length ?? 0, 3) } as CSSProperties}>
              {children.length > 0 && <ChildDisclosure title={title} open={opened.has(key)} onToggle={() => setOpened(previous => {
                const next = new Set(previous);
                if (next.has(key)) next.delete(key); else next.add(key);
                return next;
              })} />}
              <button type="button" className={`fm-sidebar-item${current ? " is-current" : ""}`} aria-current={current ? "page" : undefined}
                title={label} aria-label={label} onClick={() => onOpen(row)} onContextMenu={row.child ? undefined : event => actions(event, row)}>
                {child ? <ChildMark /> : <span className={`fm-sidebar-icon${SymbolIcon ? " fm-chat-symbol" : ""}`}
                  style={SymbolIcon ? { "--fm-chat-symbol-color": color } as CSSProperties : undefined} aria-hidden="true">
                  {SymbolIcon ? <SymbolIcon filled /> : <TintedFolder color={color} />}
                  {status && <ChatStatusBadge key={status} status={status} exitKey={statusKey} />}
                </span>}
                <span className="fm-chat-lines"><span className="fm-chat-name">{title}</span>
                  {child ? <ChildDetail child={child} /> : <span className="fm-chat-detail">
                    <span className="fm-chat-words" aria-hidden="true">{status && <span key={status} data-exit-motion="fade" data-exit-key={statusKey}><StatusWords status={status} />{" · "}</span>}</span>
                    <span className="fm-chat-folder">{folder.name}</span>
                  </span>}
                </span>
              </button>
              {!row.child && <button type="button" className="fm-heading-add fm-chat-more" title="Chat Actions" aria-label={`Actions for ${title} in ${folder.name}`} aria-haspopup="menu"
                onClick={event => actions(event, row)}><MoreHorizontal16Regular /></button>}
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
    const byKey = new Map<string, WorkerChatRow>();
    const itemFor = ({ row, children }: ChatBranch): QuickMenuState["items"][number] => {
      const { chat, key, status, child } = row;
      byKey.set(key, row);
      const checked = child ? key === selectedId : chat.id === selectedId;
      const name = child?.title || chat.title || untitledChatLabel;
      return { command: key, label: name, description: child ? `${name} · ${childDetail(child)}` : undefined, checked, children: children.map(itemFor), content: <>
        <span className="fm-menu-check">{checked && <Checkmark16Regular aria-hidden="true" />}</span>
        {child && <ChildMark />}
        <span className="fm-chat-lines"><span className="fm-chat-name" title={name}>{name}</span>
          {child && <ChildDetail child={child} />}
        </span>
        {status && <span className="fm-menu-status"><ChatStatusBadge status={status} /><StatusWords status={status} /></span>}
      </> };
    };
    const items: QuickMenuState["items"] = [{ label: "New Chat", command: "new" }];
    if (rows.length) items.push({ command: "-", label: "" }, ...chatBranches([...rows].sort(newest)).map(itemFor));
    anchorMenu(event, items, command => {
      if (command === "new") onNew();
      const row = command && byKey.get(command);
      if (row) onOpen(row);
    }, showMenu);
  }
  return <button ref={trigger} type="button" className="fm-ph-t" title={title} aria-haspopup="menu" aria-expanded={!!menu && menu.trigger === trigger.current} onClick={open}>
    <span className="fm-chat-name">{title}</span><ChevronDown16Regular aria-hidden="true" />
  </button>;
}
