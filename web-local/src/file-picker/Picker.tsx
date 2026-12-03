import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { createRoot } from "react-dom/client";
import { AmpleFileLockup } from "../components/brand/AmpleFileBrand";
import { FileEntries, rowDomId, type EntriesLayout } from "../components/file-manager/FileEntries";
import { defaultFileManagerSort, fileKindLabel, nextFileManagerSort, rangeSelection, sortFileManagerEntries, typeSelectMatch, type FileManagerSortKey } from "../components/file-manager/file-manager-model";
import type { TreeEntry } from "../types";
import "../brand.css";
import "../components/file-manager/file-manager.css";
import "./picker.css";

interface RequestInfo {
  method: "OpenFile" | "SaveFile" | "SaveFiles";
  title: string; acceptLabel: string; folder: string; name: string; files: string[];
  directory: boolean; multiple: boolean; filter: number; filters: string[];
  choices: [string, string, [string, string][], string][];
  places: { label: string; path: string; connected?: boolean }[];
}
interface Listing { path: string; entries: TreeEntry[]; focus: string | null }
declare global {
  interface Window { webkit: { messageHandlers: { picker: { postMessage(value: string): Promise<string> } } } }
}
async function request<T>(op: string, args: object = {}): Promise<T> {
  return JSON.parse(await window.webkit.messageHandlers.picker.postMessage(JSON.stringify({ op, ...args })));
}
const columns: [FileManagerSortKey, string][] = [["name", "Name"], ["modified", "Date Modified"], ["size", "Size"], ["kind", "Kind"]];
const message = (error: unknown) => error instanceof Error ? error.message : String(error);
const joined = (folder: string, name: string) => folder.replace(/\/$/, "") + "/" + name;

function Picker({ info }: { info: RequestInfo }) {
  const [folder, setFolder] = useState(info.folder);
  const [address, setAddress] = useState(info.folder);
  const [listing, setListing] = useState<Listing | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [focus, setFocus] = useState("");
  const anchor = useRef("");
  const prefix = useRef({ text: "", time: 0 });
  const [name, setName] = useState(info.name);
  const [filter, setFilter] = useState(info.filter);
  const [choices, setChoices] = useState(() => Object.fromEntries(info.choices.map(([id, , values, initial]) => [id, initial || values[0]?.[0] || "false"])));
  const [hidden, setHidden] = useState(false);
  const [sort, setSort] = useState(defaultFileManagerSort);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [reload, setReload] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);
  const layout = useRef<EntriesLayout | null>(null);
  const pathField = useRef<HTMLInputElement>(null);
  const save = info.method === "SaveFile";
  const accept = info.acceptLabel || (info.method === "SaveFiles" || save ? "Save" : info.directory ? "Select Folder" : "Open");
  const entries = useMemo(() => sortFileManagerEntries(listing?.entries ?? [], sort), [listing, sort]);
  const paths = useMemo(() => entries.map(entry => entry.path), [entries]);
  const files = useMemo(() => new Set(entries.filter(entry => entry.kind === "file").map(entry => entry.path)), [entries]);
  const picked = useMemo(() => new Set(selected), [selected]);

  useEffect(() => {
    let live = true;
    setListing(null); setSelected([]); setFocus(""); setError(""); anchor.current = "";
    request<Listing>("list", { folder, hidden, filter }).then(next => {
      if (!live) return;
      setListing(next); setAddress(next.path);
      if (next.focus && next.entries.some(entry => entry.path === next.focus)) {
        setSelected([next.focus]); setFocus(next.focus); anchor.current = next.focus;
        if (save) setName(next.focus);
      }
      if (scroller.current) scroller.current.scrollTop = 0;
    }, caught => { if (live) setError(message(caught)); });
    return () => { live = false; };
  }, [folder, hidden, filter, reload, save]);

  useEffect(() => {
    function shortcut(e: globalThis.KeyboardEvent) {
      if (e.key === "Escape") { e.preventDefault(); void request("cancel"); }
      if (e.ctrlKey && e.key.toLowerCase() === "l") { e.preventDefault(); pathField.current?.select(); }
      if (e.ctrlKey && e.key.toLowerCase() === "h") { e.preventDefault(); setHidden(value => !value); }
    }
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, []);

  function navigate(path: string) {
    setListing(null); setFolder(path); setAddress(path); setReload(n => n + 1);
  }
  async function finish(items = selected) {
    if (!listing || busy) return;
    setBusy(true); setError("");
    try { await request("accept", { folder: listing.path, selected: items, name, filter, choices }); }
    catch (caught) { setError(message(caught)); }
    finally { setBusy(false); }
  }
  function select(entry: TreeEntry, extend = false, toggle = false) {
    const path = entry.path;
    setFocus(path);
    if (extend && info.multiple) setSelected(rangeSelection(paths, anchor.current || path, path));
    else {
      anchor.current = path;
      setSelected(before => info.multiple && toggle ? before.includes(path) ? before.filter(p => p !== path) : [...before, path] : [path]);
    }
    if (save && entry.kind === "file") setName(entry.name);
  }
  function open(entry: TreeEntry) {
    if (entry.kind === "folder" && listing) navigate(joined(listing.path, entry.name));
    else if (!info.directory && !save) void finish([entry.path]);
  }
  function keyboard(event: KeyboardEvent<HTMLDivElement>) {
    if (event.target instanceof HTMLButtonElement) return;
    const index = paths.indexOf(focus);
    let target: TreeEntry | undefined;
    switch (event.key) {
      case "ArrowDown": target = entries[Math.min(entries.length - 1, index + 1)]; break;
      case "ArrowUp": target = entries[Math.max(0, index - 1)]; break;
      case "Home": target = entries[0]; break;
      case "End": target = entries.at(-1); break;
      case "Backspace": if (listing) navigate(joined(listing.path, "..")); break;
      case "Enter": {
        const entry = entries[index];
        if (entry?.kind === "folder" && (!info.directory || !event.ctrlKey)) open(entry);
        else if (canAccept) void finish();
        break;
      }
      case " ": if (entries[index]) select(entries[index], false, info.multiple); break;
      default: {
        if (event.ctrlKey && event.key === "a" && info.multiple) {
          setSelected(entries.filter(e => info.directory || e.kind === "file").map(e => e.path));
        } else if (!event.ctrlKey && !event.metaKey && !event.altKey && event.key.length === 1) {
          const now = Date.now();
          prefix.current = { text: (now - prefix.current.time < 700 ? prefix.current.text : "") + event.key, time: now };
          const path = typeSelectMatch(entries, prefix.current.text, focus);
          target = entries.find(entry => entry.path === path);
        } else return;
      }
    }
    event.preventDefault();
    if (target) {
      select(target, event.shiftKey);
      const id = rowDomId(target.path);
      requestAnimationFrame(() => document.getElementById(id)?.scrollIntoView({ block: "nearest" }));
    }
  }
  const canAccept = listing && !busy && (save ? Boolean(name) : info.directory || (selected.length > 0 && selected.every(p => files.has(p))));
  return <div className="app-shell layout-file-manager"><main className="fm-shell picker">
    <aside className="fm-sidebar"><AmpleFileLockup />
      {[false, true].map(connected => {
        const places = info.places.filter(p => !!p.connected === connected);
        return places.length > 0 && <section key={String(connected)}><h2>{connected ? "Connected Folders" : "Places"}</h2>
          {places.map(place => <button key={place.path} className={place.path === listing?.path ? "active" : ""} title={place.path}
            onClick={() => navigate(place.path)}>{place.label}</button>)}</section>;
      })}
    </aside>
    <div className="picker-body"><header><button aria-label="Parent folder" title="Parent folder" disabled={!listing || listing.path === "/"} onClick={() => listing && navigate(joined(listing.path, ".."))}>↑</button>
      <input aria-label="Folder path" ref={pathField} value={address} onChange={e => setAddress(e.target.value)} onKeyDown={e => { if (e.key === "Enter") navigate(address); }} />
      <label><input type="checkbox" checked={hidden} onChange={e => setHidden(e.target.checked)} /> Hidden files</label>
    </header>
    <div className="fm-content" ref={scroller} role="grid" aria-label="Folder contents" aria-multiselectable={info.multiple}
      tabIndex={0} aria-activedescendant={focus ? rowDomId(focus) : undefined} onKeyDown={keyboard}>
      <div className="fm-list-head" role="row">{columns.map(([key, label]) => <button role="columnheader" className={"fm-col fm-col-" + key} key={key}
        aria-sort={sort.key === key ? (sort.ascending ? "ascending" : "descending") : undefined}
        onClick={() => setSort(before => nextFileManagerSort(before, key))}>{label}</button>)}</div>
      <FileEntries view="list" entries={entries} selected={picked} focusIndex={paths.indexOf(focus)} dropTarget={null} markedPaths={null}
        day={new Date().toDateString()} kindLabel={fileKindLabel} tintFor={() => undefined} scrollRef={scroller} layoutRef={layout}
        handlers={{ click: (entry, e: MouseEvent) => { scroller.current?.focus(); select(entry, e.shiftKey, e.ctrlKey || e.metaKey); },
          open, contextMenu: (_, e) => e.preventDefault(), dragStart: (_, e) => e.preventDefault() }} />
      {!entries.length && !error && <p className="picker-empty" role="status">{listing ? "No matching items" : "Loading…"}</p>}
    </div>
    <footer>{error && <div role="alert">{error}</div>}
      {save && <label>File name<input className="name" autoFocus value={name} onFocus={e => e.target.select()} onChange={e => setName(e.target.value)}
        onKeyDown={e => { if (e.key === "Enter" && canAccept) void finish(); }} /></label>}
      {info.files.length > 0 && <div className="batch-names">{info.files.join(", ")}</div>}
      <div className="picker-actions">{info.filters.length > 0 && <select aria-label="File type" value={filter} onChange={e => setFilter(Number(e.target.value))}>
        {info.filters.map((label, i) => <option key={i} value={i}>{label}</option>)}</select>}
      {info.choices.map(([id, label, values]) => <label key={id}>{values.length ? <>{label}<select value={choices[id]}
        onChange={e => setChoices(o => ({ ...o, [id]: e.target.value }))}>{values.map(([value, text]) => <option key={value} value={value}>{text}</option>)}</select></>
        : <><input type="checkbox" checked={choices[id] === "true"} onChange={e => setChoices(o => ({ ...o, [id]: String(e.target.checked) }))} />{label}</>}</label>)}
      <button className="cancel" onClick={() => void request("cancel")}>Cancel</button><button className="primary" disabled={!canAccept} onClick={() => void finish()}>{accept}</button></div>
    </footer></div>
  </main></div>;
}
const theme = matchMedia("(prefers-color-scheme: dark)");
function syncTheme() {
  document.documentElement.dataset.theme = theme.matches ? "dark" : "light";
  document.documentElement.dataset.appearancePalette = "original";
}
syncTheme(); theme.addEventListener("change", syncTheme);
const root = createRoot(document.getElementById("root")!);
request<RequestInfo>("init").then(info => root.render(<Picker info={info} />), error => root.render(<p role="alert">{message(error)}</p>));
