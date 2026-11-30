import { useId, useState, type ReactNode } from "react";
import { Info16Regular } from "@fluentui/react-icons";

import "./info-tip.css";

/**
 * A small ⓘ beside a label that explains it. Pointing at it, focusing it, or
 * clicking it shows the note; leaving, Tab, a second click, or Escape hides
 * it, and Escape then leaves the dialog around it open. The note is the
 * button's description, so a screen reader reads it without opening it.
 */
export function InfoTip({ label, children }: { label: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const noteId = useId();
  return <span className="info-tip" onMouseEnter={() => setOpen(true)} onMouseLeave={() => setOpen(false)}>
    <button
      type="button"
      className="info-tip-button"
      aria-label={label}
      aria-describedby={noteId}
      aria-expanded={open}
      data-escape-cancels={open ? "" : undefined}
      onFocus={() => setOpen(true)}
      onBlur={() => setOpen(false)}
      onClick={() => setOpen((shown) => !shown)}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || !open) return;
        event.preventDefault();
        event.stopPropagation();
        setOpen(false);
      }}
    ><Info16Regular /></button>
    <span role="tooltip" id={noteId} className="info-tip-note" hidden={!open}>{children}</span>
  </span>;
}
