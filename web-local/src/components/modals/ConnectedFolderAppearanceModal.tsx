import { useEffect, useRef } from "react";
import { Dismiss20Regular, ChevronLeft20Regular } from "@fluentui/react-icons";

import { CustomizeFields } from "./CustomizeTextField";
import { ModalShell } from "../../ui/ModalShell";
import { connectedFolderIdentityStyle } from "../../lib/connected-folder-identity";
import { ConnectedFolderAppearancePanel } from "../panes/connectedFolderChrome";

/** Where Customize opens: at the top by default, or at one of its sections. */
export type ConnectedFolderAppearanceSection = "icon" | "color" | "worker" | "role" | "search";

/**
 * Customize Connected Folder: one scrolling page of sections (Icon and Color
 * here; the host adds Worker, Role, and Smart Search as children) under the
 * folder and its name, which stay in view.
 */
export function ConnectedFolderAppearanceModal({ onClose, onBack, initialSection, ...appearance }: Parameters<typeof ConnectedFolderAppearancePanel>[0] & {
  onClose: () => void;
  onBack?: () => void;
  initialSection?: ConnectedFolderAppearanceSection;
}) {
  const closeRef = useRef<HTMLButtonElement>(null);
  const dialogRef = useRef<HTMLElement>(null);
  const fields = useRef(new Set<() => Promise<boolean>>());
  const leaving = useRef(false);
  async function leave(exit: () => void) {
    if (leaving.current) return;
    leaving.current = true;
    try {
      for (const finish of fields.current) if (!await finish()) return;
      exit();
    } finally { leaving.current = false; }
  }
  // One scrolling page: opening at a section scrolls to it. The sections above
  // read their settings after the dialog opens and grow as they arrive, so the
  // section asked for is kept in place until they settle or the person scrolls.
  useEffect(() => {
    if (!initialSection) return;
    const place = () => document.getElementById(`folder-appearance-section-${initialSection}`)?.scrollIntoView?.({ block: "start" });
    place();
    const scroller = dialogRef.current?.querySelector<HTMLElement>(".connected-folder-appearance-sections");
    if (!scroller || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(place);
    for (const section of scroller.children) observer.observe(section);
    const settle = () => observer.disconnect();
    const timer = window.setTimeout(settle, 1500);
    const leave = ["wheel", "pointerdown", "keydown", "touchstart"] as const;
    for (const type of leave) scroller.addEventListener(type, settle, { passive: true });
    return () => {
      settle();
      window.clearTimeout(timer);
      for (const type of leave) scroller.removeEventListener(type, settle);
    };
  }, [initialSection]);

  return (
    <ModalShell labelledBy="connected-folder-appearance-title" className="connected-folder-appearance-surface professional-appearance-surface connected-folder-appearance-modal"
      backdropClassName="connected-folder-appearance-backdrop" style={connectedFolderIdentityStyle(appearance.identity)} surfaceRef={dialogRef}
      onClose={() => void leave(onClose)} onBack={onBack && (() => void leave(onBack))} initialFocusRef={closeRef}>
        <header className="connected-folder-appearance-modal-title">
          {onBack && <button className="ui-control" onClick={() => void leave(onBack)}><ChevronLeft20Regular /> Back</button>}
          <h2 id="connected-folder-appearance-title">Customize Connected Folder</h2>
          <button ref={closeRef} className="ui-control ui-control--icon" type="button" onClick={() => void leave(onClose)} aria-label="Close Customize Connected Folder"><Dismiss20Regular /></button>
        </header>
        <div className="connected-folder-appearance-modal-body">
          <CustomizeFields.Provider value={fields.current}><ConnectedFolderAppearancePanel {...appearance} /></CustomizeFields.Provider>
        </div>
    </ModalShell>
  );
}
