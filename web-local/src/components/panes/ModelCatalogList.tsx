import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { nextMenuItemIndex, type MenuNavigationKey } from "../../lib/menu-navigation";
import type { AgentModel } from "../../types";

type CatalogModel = Pick<AgentModel, "id" | "name" | "provider" | "providerName" | "group"> & Partial<Pick<AgentModel, "authConfigured">>;

/** Under its group heading, a model is displayed without a repeated name prefix. */
export function modelDisplayName(model: Pick<CatalogModel, "id" | "name">): string {
  const name = model.name.trim() || model.id;
  const colon = name.indexOf(":");
  return colon > 0 && colon <= 40 ? name.slice(colon + 1).trim() || name : name;
}

const modelNameOrder = new Intl.Collator(undefined, { numeric: true });

function modelCatalogGroups(models: CatalogModel[]) {
  const groups = new Map<string, CatalogModel[]>();
  for (const model of models) {
    if (model.authConfigured === false) continue;
    const label = model.group || model.providerName || model.provider;
    const list = groups.get(label) ?? [];
    list.push(model);
    groups.set(label, list);
  }
  return [...groups]
    .sort(([left], [right]) => left.localeCompare(right))
    .map(([label, models]) => ({ label, models: models.sort((a, b) => modelNameOrder.compare(modelDisplayName(a), modelDisplayName(b))) }));
}

function filterCatalogGroups(groups: ReturnType<typeof modelCatalogGroups>, query: string) {
  const needle = query.trim().toLowerCase();
  if (!needle) return groups;
  return groups.flatMap(({ label, models }) => {
    if (label.toLowerCase().includes(needle)) return [{ label, models }];
    const matches = models.filter(model => [model.name, model.id, model.provider, model.providerName || ""]
      .some(text => text.toLowerCase().includes(needle)));
    return matches.length ? [{ label, models: matches }] : [];
  });
}

/** Model ids are unique within a provider, not across connected providers. */
export function modelCatalogKey(model: Pick<AgentModel, "provider" | "id">): string {
  return JSON.stringify([model.provider, model.id]);
}

type FocusTarget = "search" | "start" | "end";

/**
 * A searchable dropdown grouped by AI agent app or image provider.
 */
export function ModelCatalogList({ id, labelledBy, models, value, disabled = false, floatInWindow = false, onChange }: {
  id: string;
  labelledBy: string;
  models: CatalogModel[];
  value: string;
  disabled?: boolean;
  /** Let the menu extend beyond a small, scrollable dialog. */
  floatInWindow?: boolean;
  onChange: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const allGroups = useMemo(() => open ? modelCatalogGroups(models) : [], [open, models]);
  const groups = useMemo(() => filterCatalogGroups(allGroups, query), [allGroups, query]);
  const selected = useMemo(() => models.find(model => modelCatalogKey(model) === value) ?? null, [models, value]);
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const popoverRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const pendingFocus = useRef<FocusTarget | null>(null);
  const listId = `${id}-options`;

  useLayoutEffect(() => {
    if (!open || !floatInWindow) return;
    const trigger = triggerRef.current!, menu = popoverRef.current!;
    const place = () => {
      const rect = trigger.getBoundingClientRect();
      const above = rect.top > window.innerHeight - rect.bottom;
      Object.assign(menu.style, {
        position: "fixed", width: `${rect.width}px`, left: `${rect.left}px`, right: "auto",
        top: above ? "auto" : `${rect.bottom + 4}px`,
        bottom: above ? `${window.innerHeight - rect.top + 4}px` : "auto",
        maxHeight: `${Math.max(0, (above ? rect.top : window.innerHeight - rect.bottom) - 12)}px`,
      });
    };
    place();
    const sizes = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(place);
    sizes?.observe(trigger);
    const dialog = trigger.closest('[role="dialog"]');
    if (dialog) sizes?.observe(dialog);
    window.addEventListener("resize", place);
    document.addEventListener("scroll", place, true);
    return () => {
      sizes?.disconnect();
      window.removeEventListener("resize", place);
      document.removeEventListener("scroll", place, true);
    };
  }, [open, floatInWindow]);

  useEffect(() => {
    if (disabled) setOpen(false);
  }, [disabled]);

  useEffect(() => {
    if (!open) setQuery("");
  }, [open]);

  // The Settings window closes on Escape from a document listener, so the
  // open list claims the key first, on the window, and stops it there.
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing || event.keyCode === 229) return;
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
      triggerRef.current?.focus();
    };
    const onPointerDown = (event: PointerEvent) => {
      if (event.target instanceof Node && rootRef.current && !rootRef.current.contains(event.target)) setOpen(false);
    };
    window.addEventListener("keydown", onKeyDown, true);
    document.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      document.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [open]);

  useLayoutEffect(() => {
    if (!open || !pendingFocus.current) return;
    const target = pendingFocus.current;
    pendingFocus.current = null;
    if (target === "search") {
      searchRef.current?.focus();
      listRef.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.scrollIntoView?.({ block: "nearest" });
      return;
    }
    focusOption(target);
  }, [open]);

  function options(): HTMLButtonElement[] {
    return Array.from(listRef.current?.querySelectorAll<HTMLButtonElement>('[role="option"]:not(:disabled)') ?? []);
  }

  function focusOption(target: Exclude<FocusTarget, "search">) {
    const items = options();
    if (!items.length) return;
    const index = target === "start" ? 0 : items.length - 1;
    items[index]?.focus();
    items[index]?.scrollIntoView?.({ block: "nearest" });
  }

  function show(target: FocusTarget) {
    if (disabled) return;
    pendingFocus.current = target;
    setOpen(true);
  }

  function choose(modelId: string) {
    onChange(modelId);
    setOpen(false);
    triggerRef.current?.focus();
  }

  function triggerKeys(event: KeyboardEvent<HTMLButtonElement>) {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (open) focusOption(event.key === "ArrowDown" ? "start" : "end");
      else show(event.key === "ArrowDown" ? "start" : "end");
    }
  }

  function searchKeys(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === "Enter") {
      // Keep Enter in the picker when it sits inside a form.
      event.preventDefault();
      const first = query.trim() ? groups[0]?.models[0] : undefined;
      if (first) choose(modelCatalogKey(first));
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      focusOption(event.key === "ArrowDown" ? "start" : "end");
    }
  }

  function listKeys(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp" && event.key !== "Home" && event.key !== "End") return;
    const items = options();
    const next = nextMenuItemIndex(items.findIndex((option) => option === document.activeElement), items.length, event.key as MenuNavigationKey);
    if (next === null) return;
    event.preventDefault();
    items[next]?.focus();
    items[next]?.scrollIntoView?.({ block: "nearest" });
  }

  const providerLabel = selected?.providerName || selected?.provider;
  const label = selected ? modelDisplayName(selected) : models.length ? "Choose a Model" : "No Models Available";
  return (
    <div
      className="model-catalog"
      ref={rootRef}
      onBlurCapture={(event) => {
        const next = event.relatedTarget;
        if (open && !(next instanceof Node && rootRef.current?.contains(next))) setOpen(false);
      }}
    >
      <button
        ref={triggerRef}
        id={id}
        type="button"
        className={open ? "model-catalog-trigger open" : "model-catalog-trigger"}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        aria-labelledby={`${labelledBy} ${id}`}
        data-model-id={selected?.id}
        data-provider={selected?.provider}
        title={selected?.id}
        disabled={disabled}
        onClick={() => (open ? setOpen(false) : show("search"))}
        onKeyDown={triggerKeys}
      >
        <span className="model-catalog-trigger-text">
          <span className="model-catalog-name">{label}</span>
          {providerLabel && providerLabel !== label && <span className="model-catalog-id">{providerLabel}</span>}
        </span>
        <svg className="model-catalog-chevron" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true" focusable="false"><path d="M4 6l4 4 4-4" strokeLinecap="round" strokeLinejoin="round" /></svg>
      </button>
      {open ? (
        <div className="model-catalog-popover" ref={popoverRef}>
          <label className="model-catalog-search">
            <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true" focusable="false"><circle cx="7" cy="7" r="4.5" /><path d="M10.5 10.5L14 14" strokeLinecap="round" /></svg>
            <input ref={searchRef} type="search" value={query} placeholder="Search models" aria-label="Search models" autoComplete="off" spellCheck={false} onChange={(event) => setQuery(event.target.value)} onKeyDown={searchKeys} />
          </label>
          <div className="model-catalog-list" role="listbox" id={listId} aria-labelledby={labelledBy} ref={listRef} tabIndex={-1} onKeyDown={listKeys}>
            {groups.map((group) => (
              <div className="model-catalog-group" role="group" aria-label={group.label} key={group.label}>
                <div className="model-catalog-vendor" aria-hidden="true">{group.label}</div>
                {group.models.map((model) => {
                  const key = modelCatalogKey(model);
                  const isSelected = key === value;
                  return (
                    <button key={key} type="button" role="option" aria-selected={isSelected} data-model-id={model.id} data-provider={model.provider} className={isSelected ? "model-catalog-option selected" : "model-catalog-option"} onClick={() => choose(key)}>
                      <span className="model-catalog-name">{modelDisplayName(model)}</span>
                      {model.id !== (model.name.trim() || model.id) ? <span className="model-catalog-id">{model.id}</span> : null}
                    </button>
                  );
                })}
              </div>
            ))}
            {!groups.length ? <div className="model-catalog-empty" role="status">{models.length ? "No Matching Models" : "No Models Available"}</div> : null}
          </div>
        </div>
      ) : null}
    </div>
  );
}
