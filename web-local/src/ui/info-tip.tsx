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
  const [mode, setMode] = useState<"closed" | "preview" | "clicked">("closed");
  const open = mode !== "closed";
  const preview = () => setMode(current => current === "closed" ? "preview" : current);
  const close = () => setMode("closed");
  const noteId = useId();
  return <span className="info-tip" onMouseEnter={preview} onMouseLeave={close}>
    <button
      type="button"
      className="info-tip-button"
      aria-label={label}
      aria-describedby={noteId}
      aria-expanded={open}
      data-escape-cancels={open ? "" : undefined}
      onFocus={preview}
      onBlur={close}
      onClick={() => setMode(current => current === "clicked" ? "closed" : "clicked")}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || !open) return;
        event.preventDefault();
        event.stopPropagation();
        close();
      }}
    ><Info16Regular /></button>
    <span role="tooltip" id={noteId} className="info-tip-note" hidden={!open}>{children}</span>
  </span>;
}
