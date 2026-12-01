import { useEffect, useId, useRef, useState, type ReactNode } from "react";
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
  const buttonRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    const dialog = buttonRef.current?.closest('[role="dialog"]');
    // Hover can leave focus on a different control. Handle Escape before the dialog does.
    function dismiss(event: KeyboardEvent) {
      if (event.key !== "Escape" || event.isComposing || event.keyCode === 229 || event.defaultPrevented || !(event.target instanceof Element)) return;
      if (event.target.closest('[role="dialog"]') !== dialog) return;
      event.preventDefault();
      event.stopPropagation();
      setMode("closed");
    }
    window.addEventListener("keydown", dismiss, true);
    return () => window.removeEventListener("keydown", dismiss, true);
  }, [open]);
  return <span className="info-tip" onMouseEnter={preview} onMouseLeave={close}>
    <button
      ref={buttonRef}
      type="button"
      className="info-tip-button"
      aria-label={label}
      aria-describedby={noteId}
      aria-expanded={open}
      onFocus={preview}
      onBlur={close}
      onClick={() => setMode(current => current === "clicked" ? "closed" : "clicked")}
    ><Info16Regular /></button>
    <span role="tooltip" id={noteId} className="info-tip-note" hidden={!open}>{children}</span>
  </span>;
}
