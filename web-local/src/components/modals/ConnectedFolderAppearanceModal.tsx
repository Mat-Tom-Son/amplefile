import { useEffect, useRef } from "react";
import { Dismiss20Regular, ChevronLeft20Regular } from "@fluentui/react-icons";

import { useModalDialog } from "../../hooks/useModalDialog";
import { connectedFolderIdentityStyle } from "../../lib/connected-folder-identity";
import { ConnectedFolderAppearancePanel, ConnectedFolderNameEditor } from "../panes/connectedFolderChrome";
import type { ConnectedFolderSummary } from "../../types";

/** Where Customize opens: the top ("banner" or "title"), or one of its sections. */
export type ConnectedFolderAppearanceSection = "banner" | "title" | "icon" | "color" | "worker" | "role" | "search";

/**
 * Customize Connected Folder: one scrolling page of sections (Icon and Color
 * here; the host adds Worker, Role, and Smart Search as children) under the
 * folder and its name, which stay in view.
 */
export function ConnectedFolderAppearanceModal({ onRenameConnectedFolder, onClose, onBack, initialSection = "banner", ...appearance }: Omit<Parameters<typeof ConnectedFolderAppearancePanel>[0], "nameEditor"> & {
  onRenameConnectedFolder: (connectedFolder: ConnectedFolderSummary, name: string) => Promise<void>;
  onClose: () => void;
  onBack?: () => void;
  initialSection?: ConnectedFolderAppearanceSection;
}) {
  const closeRef = useRef<HTMLButtonElement>(null);
  const dialogRef = useModalDialog({ onClose, onBack, initialFocusRef: closeRef });
  // One scrolling page: opening at a section scrolls to it. The sections above
  // read their settings after the dialog opens and grow as they arrive, so the
  // section asked for is kept in place until they settle or the person scrolls.
  useEffect(() => {
    if (initialSection === "banner" || initialSection === "title") return;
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
    <div className="modal-backdrop connected-folder-appearance-backdrop" role="presentation" onMouseDown={onClose}>
      <section
        ref={dialogRef}
        tabIndex={-1}
        className="connected-folder-appearance-surface professional-appearance-surface connected-folder-appearance-modal"
        style={connectedFolderIdentityStyle(appearance.identity)}
        role="dialog"
        aria-modal="true"
        aria-labelledby="connected-folder-appearance-title"
        onMouseDown={(event) => event.stopPropagation()}
      >
        <header className="connected-folder-appearance-modal-title">
          {onBack && <button className="ui-control" onClick={onBack}><ChevronLeft20Regular /> Back</button>}
          <h2 id="connected-folder-appearance-title">Customize Connected Folder</h2>
          <button ref={closeRef} className="ui-control ui-control--icon" type="button" onClick={onClose} aria-label="Close Customize Connected Folder"><Dismiss20Regular /></button>
        </header>
        <div className="connected-folder-appearance-modal-body">
          <ConnectedFolderAppearancePanel
            {...appearance}
            nameEditor={<ConnectedFolderNameEditor connectedFolder={appearance.connectedFolder} onRenameConnectedFolder={onRenameConnectedFolder} />}
          />
        </div>
      </section>
    </div>
  );
}
