import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Dismiss12Regular } from "@fluentui/react-icons";

import { useModalDialog } from "../../hooks/useModalDialog";
import { errorText } from "../../lib/api";
import { fileManagerIcon } from "./file-manager-model";
import type { FileManagerPlace } from "./file-manager-places";

/** What the host (or the preview's sample folders) found for a typed path. */
export interface GoToFolderLookup {
  target: { place: FileManagerPlace; path: string; select: string | null } | null;
  suggestions: Array<{ name: string; kind: "folder" | "file"; path: string }>;
  message: string | null;
}

/**
 * Go to Folder, as Finder's ⇧⌘G: type or paste a
 * path ("~/Documents/Taxes", "/Users/you/Downloads", or a name inside the
 * folder shown) and go straight there. Names that complete the path are listed
 * as you type: Tab completes the chosen one, the arrow keys choose, Return
 * goes, Escape closes. A file's path opens its folder with the file selected.
 */
export function GoToFolderSheet({ initialPath, currentFolder, lookup, onGo, onClose }: {
  /** The folder shown, as its path on this computer; the field starts with it. */
  initialPath: string;
  /** Where a name without a leading "/" or "~" is looked for. */
  currentFolder: string;
  lookup: (path: string, signal: AbortSignal) => Promise<GoToFolderLookup>;
  onGo: (target: NonNullable<GoToFolderLookup["target"]>) => void;
  onClose: () => void;
}) {
  const [value, setValue] = useState(initialPath);
  const [result, setResult] = useState<GoToFolderLookup | null>(null);
  const [active, setActive] = useState(-1);
  const [message, setMessage] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const pending = useRef<AbortController | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const suggestions = result?.suggestions ?? [];

  function dismiss() {
    pending.current?.abort();
    onClose();
  }
  const dialogRef = useModalDialog({ onClose: dismiss, initialFocusRef: inputRef, restoreFocus: false });
  useEffect(() => { inputRef.current?.select(); }, []);

  function beginLookup() {
    pending.current?.abort();
    const controller = new AbortController();
    pending.current = controller;
    return controller;
  }

  function changePath(next: string) {
    if (next === value) return;
    pending.current?.abort();
    setResult(null);
    setActive(-1);
    setMessage(null);
    setValue(next);
  }

  // The lookup belongs to this spelling of the path and this open sheet.
  useEffect(() => {
    const controller = beginLookup();
    const timer = window.setTimeout(() => {
      if (!value.trim() || controller.signal.aborted) return;
      void lookup(absolute(value, currentFolder), controller.signal).then(found => {
        if (!controller.signal.aborted) {
          setResult(found);
          setMessage(found.message);
        }
      }).catch(caught => {
        if (!controller.signal.aborted) setMessage(errorText(caught));
      });
    }, 90);
    return () => {
      window.clearTimeout(timer);
      pending.current?.abort();
    };
  }, [value, currentFolder]); // eslint-disable-line react-hooks/exhaustive-deps

  async function go(path: string) {
    if (!path.trim()) return;
    const controller = beginLookup();
    setMessage("Opening…");
    try {
      const found = await lookup(absolute(path, currentFolder), controller.signal);
      if (controller.signal.aborted) return;
      if (found.target) { onGo(found.target); return; }
      setResult(found);
      setActive(-1);
      setMessage(found.message ?? "There’s no folder or file at that path.");
    } catch (caught) {
      if (!controller.signal.aborted) setMessage(errorText(caught));
    }
  }

  function complete(index: number) {
    const chosen = suggestions[index];
    if (!chosen) return;
    changePath(`${chosen.path}${chosen.kind === "folder" ? "/" : ""}`);
    window.requestAnimationFrame(() => {
      const input = inputRef.current;
      if (input) input.setSelectionRange(input.value.length, input.value.length);
    });
  }

  function keyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!suggestions.length) return;
      const step = event.key === "ArrowDown" ? 1 : -1;
      const next = active < 0 ? (step > 0 ? 0 : suggestions.length - 1) : (active + step + suggestions.length) % suggestions.length;
      setActive(next);
      listRef.current?.children[next]?.scrollIntoView?.({ block: "nearest" });
      return;
    }
    if (event.key === "Tab" && !event.shiftKey && suggestions.length) {
      event.preventDefault();
      complete(active >= 0 ? active : 0);
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      const chosen = active >= 0 ? suggestions[active] : null;
      void go(chosen ? chosen.path : value);
    }
  }

  return <section ref={dialogRef} className="fm-goto-back" role="dialog" aria-modal="true" aria-label="Go to Folder"
    onMouseDown={event => { if (event.target === event.currentTarget) dismiss(); }}>
    <div className="fm-goto" data-exit-motion="menu">
      <div className="fm-goto-field">
        <input
          ref={inputRef}
          type="text"
          value={value}
          spellCheck={false}
          autoComplete="off"
          aria-label="Folder or file path"
          role="combobox"
          aria-expanded={suggestions.length > 0}
          data-tab-completes={suggestions.length ? "" : undefined}
          aria-autocomplete="list"
          aria-controls="fm-goto-list"
          aria-activedescendant={active >= 0 ? `fm-goto-item-${active}` : undefined}
          placeholder="Type a path, like ~/Documents"
          onChange={event => changePath(event.target.value)}
          onKeyDown={keyDown}
        />
        {value ? <button type="button" className="fm-goto-clear" aria-label="Clear" onMouseDown={(event) => event.preventDefault()} onClick={() => { changePath(""); inputRef.current?.focus(); }}><Dismiss12Regular /></button> : null}
      </div>
      <div className="fm-goto-list" ref={listRef} id="fm-goto-list" role="listbox" aria-label="Completions">
        {suggestions.map((item, index) => {
          const icon = item.kind === "folder" ? { className: "fm-ic fm-ic-folder", label: "" } : fileManagerIcon({ name: item.name, kind: "file" });
          return <button
            type="button"
            key={item.path}
            id={`fm-goto-item-${index}`}
            role="option"
            tabIndex={-1}
            aria-selected={index === active}
            className={`fm-goto-row${index === active ? " is-active" : ""}`}
            onMouseDown={(event) => event.preventDefault()}
            onMouseEnter={() => setActive(index)}
            onClick={() => void go(item.path)}
          >
            <span className={icon.className} data-label={icon.label} aria-hidden="true" />
            <span className="fm-goto-name">{item.name}</span>
            {/* Left-to-right marks keep the slashes where they belong while the path is trimmed from its start. */}
            <span className="fm-goto-path" title={item.path}>{`\u200E${item.path}\u200E`}</span>
          </button>;
        })}
      </div>
      {message ? <p className="fm-goto-message" role="status">{message}</p> : suggestions.length
        ? <p className="fm-goto-message">Tab completes a name · Return opens it</p>
        : result?.target ? <p className="fm-goto-message">Press Return to open</p> : null}
    </div>
  </section>;
}

/** A name without "/" or "~" in front is inside the folder shown, as in Finder. */
export function absolute(typed: string, currentFolder: string): string {
  const value = typed.trim();
  if (!value || value.startsWith("/") || value === "~" || value.startsWith("~/") || /^[A-Za-z]:[\\/]/.test(value)) return value;
  return `${currentFolder.replace(/[\\/]+$/, "")}/${value}`;
}
