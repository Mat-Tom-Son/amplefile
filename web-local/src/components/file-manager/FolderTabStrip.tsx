import { useEffect, useRef, useState, type DragEvent, type MouseEvent } from "react";

import { desktopShortcutModifierKey, desktopShortcutText } from "../../lib/keyboard";
import { TabStrip, type TabStripItem } from "./TabStrip";

/** One tab as the strip draws it. */
export interface FolderTabItem extends Pick<TabStripItem, "id" | "title" | "icon"> {
  /** Where the tab is, in full, for its tooltip. */
  tooltip: string;
  /** Files can be dropped into the tab's folder (not its Trash or Recents). */
  takesDrop: boolean;
}

/** What the window puts on a tab dragged inside the strip. */
const folderTabDragType = "application/x-amplefile-folder-tab";
/** How long a drag of items rests over a tab before that tab comes to the front, as Finder's spring-loaded tabs do. */
const tabSpringDelayMs = 600;

/** Dragging a tab reorders the strip. Resting dragged items on a tab opens it for a drop. */
export function FolderTabStrip({ tabs, activeId, onSelect, onClose, onMenu, onNew, onMove, isItemDrag, onItemDragOver, onItemDrop }: {
  tabs: readonly FolderTabItem[];
  activeId: string;
  onSelect: (id: string) => void;
  onClose: (id: string) => void;
  onMenu: (id: string, event: MouseEvent<HTMLDivElement>) => void;
  onNew: () => void;
  /** `toIndex` is where the tab lands among the tabs as they are after it is taken out. */
  onMove: (id: string, toIndex: number) => void;
  isItemDrag: (event: DragEvent<HTMLElement>) => boolean;
  /** A drag of items over a tab: the effect it would have there ("copy", "move", or "none"). */
  onItemDragOver: (id: string, event: DragEvent<HTMLElement>) => void;
  onItemDrop: (id: string, event: DragEvent<HTMLElement>) => void;
}) {
  const draggingRef = useRef<string | null>(null);
  const [dropMark, setDropMark] = useState<{ id: string; side: "before" | "after" } | null>(null);
  const [itemOver, setItemOver] = useState<string | null>(null);
  const springRef = useRef<{ id: string; timer: number } | null>(null);

  function cancelSpring() {
    if (springRef.current) window.clearTimeout(springRef.current.timer);
    springRef.current = null;
  }
  useEffect(() => cancelSpring, []);

  function tabDragStart(id: string, event: DragEvent<HTMLElement>) {
    draggingRef.current = id;
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData(folderTabDragType, id);
  }

  function tabDragEnd() {
    draggingRef.current = null;
    setDropMark(null);
  }

  function dragOver(id: string, event: DragEvent<HTMLElement>) {
    if (event.dataTransfer.types.includes(folderTabDragType)) {
      if (!draggingRef.current) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = "move";
      const box = event.currentTarget.getBoundingClientRect();
      const side = event.clientX < box.left + box.width / 2 ? "before" : "after";
      setDropMark((current) => current?.id === id && current.side === side ? current : { id, side });
      return;
    }
    if (!isItemDrag(event)) return;
    setItemOver((current) => current === id ? current : id);
    // Resting on another tab brings it to the front, so the drop can go into a folder inside it.
    if (id !== activeId && springRef.current?.id !== id) {
      cancelSpring();
      springRef.current = { id, timer: window.setTimeout(() => { springRef.current = null; onSelect(id); }, tabSpringDelayMs) };
    }
    onItemDragOver(id, event);
  }

  function dragLeave(id: string, event: DragEvent<HTMLElement>) {
    if (event.currentTarget.contains(event.relatedTarget as Node | null)) return;
    setDropMark((current) => current?.id === id ? null : current);
    setItemOver((current) => current === id ? null : current);
    if (springRef.current?.id === id) cancelSpring();
  }

  function drop(id: string, event: DragEvent<HTMLElement>) {
    cancelSpring();
    setItemOver(null);
    if (event.dataTransfer.types.includes(folderTabDragType)) {
      // Tab ids belong to this window. Only a drag started in this strip can reorder it.
      const moved = draggingRef.current;
      if (!moved) return;
      draggingRef.current = null;
      event.preventDefault();
      const mark = dropMark;
      setDropMark(null);
      const from = tabs.findIndex((tab) => tab.id === moved);
      const over = tabs.findIndex((tab) => tab.id === id);
      if (from < 0 || over < 0 || moved === id) return;
      const after = mark?.id === id ? mark.side === "after" : false;
      // Positions among the tabs once the moved one is taken out.
      const toIndex = (from < over ? over - 1 : over) + (after ? 1 : 0);
      onMove(moved, toIndex);
      return;
    }
    if (!isItemDrag(event)) return;
    onItemDrop(id, event);
  }

  return <TabStrip label="Folder Tabs" activeId={activeId} onSelect={onSelect}
    onClose={tabs.length > 1 ? onClose : undefined} onNew={onNew}
    newTooltip={`New Tab (${desktopShortcutText([desktopShortcutModifierKey(), "T"])})`}
    tabs={tabs.map(tab => ({
      ...tab,
      closeTooltip: tab.id === activeId ? `Close Tab (${desktopShortcutText([desktopShortcutModifierKey(), "W"])})` : undefined,
      rowProps: {
        className: dropMark?.id === tab.id ? `is-drop-${dropMark.side}` : itemOver === tab.id && tab.takesDrop ? "is-drop-target" : undefined,
        draggable: true,
        onDragStart: event => tabDragStart(tab.id, event),
        onDragEnd: tabDragEnd,
        onDragOver: event => dragOver(tab.id, event),
        onDragLeave: event => dragLeave(tab.id, event),
        onDrop: event => drop(tab.id, event),
        onContextMenu: event => onMenu(tab.id, event),
      },
    }))} />;
}
