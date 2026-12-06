import { useMemo, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import type { TreeEntry } from "../../types";
import { EntryIcon } from "./FileEntries";
import { FileManagerRows } from "./FileManagerRows";
import { listItemDomId } from "./file-manager-view-helpers";

type ListKind = "recent" | "result";

/** Recents and Search both show a single chosen result in a virtual list. */
export function useResultSelection<T>(kind: ListKind, key: string | null, choose: (key: string | null) => void, items: readonly T[], keyOf: (item: T) => string, grid: RefObject<HTMLDivElement | null>) {
  const index = useMemo(() => key === null ? -1 : items.findIndex(item => keyOf(item) === key), [items, key, keyOf]);
  const item = items[index];
  function select(key: string) {
    choose(key);
    const id = listItemDomId(kind, key);
    window.requestAnimationFrame(() => {
      if (grid.current?.getAttribute("aria-activedescendant") === id) document.getElementById(id)?.scrollIntoView?.({ block: "nearest" });
    });
  }
  function handleKey(event: KeyboardEvent, command: boolean, open: (item: T) => void, options: { enclosing?: (item: T) => void; emptyReturn?: () => void; escape?: () => void }) {
    if (event.key === "Enter" || (command && event.key === "ArrowDown")) {
      event.preventDefault();
      if (item) open(item);
      else if (event.key === "Enter") options.emptyReturn?.();
    } else if (command && event.key === "ArrowUp" && options.enclosing) {
      event.preventDefault();
      if (item) options.enclosing(item);
    } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      event.preventDefault();
      if (!items.length) return;
      const step = event.key === "ArrowUp" ? -1 : 1;
      const next = index < 0 ? (step > 0 ? 0 : items.length - 1) : Math.max(0, Math.min(items.length - 1, index + step));
      select(keyOf(items[next]!));
    } else if (event.key === "Escape") {
      event.preventDefault();
      if (item) choose(null);
      else options.escape?.();
    }
  }
  return { index, item, activeId: item && listItemDomId(kind, keyOf(item)), select, clear: () => choose(null), handleKey };
}

export function FileResultList<T extends TreeEntry>({ kind, items, keyOf, chosenIndex, grid, select, open, columns, detail, where, children }: {
  kind: ListKind;
  items: readonly T[];
  keyOf: (item: T) => string;
  chosenIndex: number;
  grid: RefObject<HTMLDivElement | null>;
  select: (key: string) => void;
  open: (item: T) => void;
  columns: [string, string];
  detail: (item: T) => ReactNode;
  where: (item: T) => string;
  children?: ReactNode;
}) {
  return <>
    <div className="fm-list-head" role="row">
      <span role="columnheader" className="fm-col fm-col-name">Name</span>
      <span role="columnheader" className="fm-col fm-col-match">{columns[0]}</span>
      <span role="columnheader" className="fm-col fm-col-where">{columns[1]}</span>
    </div>
    {children}
    <FileManagerRows items={items} chosenIndex={chosenIndex} scrollRef={grid} renderRow={(item, index, top) => {
      const key = keyOf(item);
      const location = where(item);
      return <div key={key} id={listItemDomId(kind, key)} role="row" aria-rowindex={index + 2} aria-selected={index === chosenIndex}
        data-fm-result={kind === "result" ? key : undefined}
        className={`fm-row${index % 2 ? " is-odd" : ""}${index === chosenIndex ? " is-selected" : ""}`}
        style={{ transform: `translateY(${top}px)` }} onDoubleClick={() => open(item)}
        onClick={event => { event.stopPropagation(); grid.current?.focus({ preventScroll: true }); select(key); }}>
        <span role="gridcell" className="fm-cell fm-col-name" title={item.path}>
          <span className="fm-row-icon"><EntryIcon entry={item} /></span>
          <span className="fm-row-name">{item.name}</span>
        </span>
        <span role="gridcell" className="fm-cell fm-col-match">{detail(item)}</span>
        <span role="gridcell" className="fm-cell fm-col-where" title={location}>{location}</span>
      </div>;
    }} />
  </>;
}
