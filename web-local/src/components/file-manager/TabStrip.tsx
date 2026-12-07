import { Add16Regular, Dismiss12Regular } from "@fluentui/react-icons";
import { useLayoutEffect, useRef, type HTMLAttributes, type ReactNode } from "react";

import { createTabChromeMotion } from "../../lib/tab-chrome-motion";
import { navigateTabList } from "./navigate-tab-list";
import "./file-manager-tabs.css";

export interface TabStripItem {
  id: string;
  title: string;
  icon: ReactNode;
  marks?: ReactNode;
  accessibleName?: string;
  tooltip?: string;
  closeTooltip?: string;
  rowProps?: Pick<HTMLAttributes<HTMLDivElement>, "className" | "draggable" | "onDragStart" | "onDragEnd" | "onDragOver" | "onDragLeave" | "onDrop" | "onContextMenu">;
}

/** Folder and browser tabs share their controls. A folded pane keeps a focusable tab while showing no selection. */
export function TabStrip({ label, tabs, activeId, collapsed = false, onSelect, onClose, onNew, newTooltip = "New Tab", children }: {
  label: string;
  tabs: readonly TabStripItem[];
  activeId: string | null;
  collapsed?: boolean;
  onSelect: (id: string) => void;
  onClose?: (id: string) => void;
  onNew: () => void;
  newTooltip?: string;
  children?: ReactNode;
}) {
  const stripRef = useRef<HTMLDivElement>(null);
  const chromeRef = useRef<HTMLSpanElement>(null);
  const activeRef = useRef<HTMLDivElement>(null);
  const motionRef = useRef<ReturnType<typeof createTabChromeMotion> | null>(null);

  useLayoutEffect(() => {
    const motion = createTabChromeMotion(stripRef.current!, chromeRef.current!);
    motionRef.current = motion;
    return () => { motion.dispose(); motionRef.current = null; };
  }, []);

  useLayoutEffect(() => {
    motionRef.current?.select(activeRef.current, !collapsed);
  }, [activeId, collapsed]);

  return <header className="fm-tab-bar">
    <div className="fm-tab-list" role="tablist" aria-label={label} ref={stripRef} onKeyDown={navigateTabList}>
      <span className="fm-tab-frame" aria-hidden="true" ref={chromeRef} />
      {tabs.map(tab => {
        const active = tab.id === activeId;
        const selected = active && !collapsed;
        const { className, ...rowProps } = tab.rowProps ?? {};
        return <div key={tab.id} ref={active ? activeRef : undefined} {...rowProps}
          className={["fm-tab", selected && "is-on", className].filter(Boolean).join(" ")}
          role="presentation" data-exit-motion="collapse-inline" data-exit-key={tab.id}
          onMouseDown={event => { if (event.button === 1) event.preventDefault(); }}
          onAuxClick={event => { if (event.button === 1 && onClose) { event.preventDefault(); onClose(tab.id); } }}>
          <button type="button" role="tab" className="fm-tab-main" aria-selected={selected}
            aria-label={tab.accessibleName ?? tab.title} title={tab.tooltip ?? tab.title}
            tabIndex={active ? 0 : -1} onClick={() => onSelect(tab.id)}>
            <span className="fm-tab-icon" aria-hidden="true">{tab.icon}</span>
            <span className="fm-tab-title">{tab.title}</span>
            {tab.marks}
          </button>
          {onClose && <button type="button" className="fm-tab-close" aria-label={`Close ${tab.title}`}
            title={tab.closeTooltip ?? "Close Tab"} tabIndex={-1} onClick={() => onClose(tab.id)}><Dismiss12Regular /></button>}
        </div>;
      })}
    </div>
    <button type="button" className="fm-round-tool" aria-label="New Tab" title={newTooltip} onClick={onNew}><Add16Regular /></button>
    {children}
  </header>;
}
