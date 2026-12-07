import { useId, useState, type ReactNode } from "react";
import { ChevronRight16Regular } from "@fluentui/react-icons";

/**
 * Every disclosure in Settings and the tour: a quiet row whose chevron points
 * right while closed and turns down as the body opens, the label to its right.
 * The Info panel's Automations heading is drawn the same way. A closed body
 * stays in the page, inert, so it can animate open.
 */
export function Disclosure({ label, heading, className, defaultOpen = false, forceOpen = false, children }: {
  label: ReactNode;
  /** Wraps the control in a heading of this level, for a section that folds. */
  heading?: "h3" | "h4";
  className?: string;
  defaultOpen?: boolean;
  /** Holds the body open, for example while it shows an error. */
  forceOpen?: boolean;
  children: ReactNode;
}) {
  const [shown, setShown] = useState(defaultOpen);
  const open = shown || forceOpen;
  const bodyId = useId();
  const control = <button type="button" className="ui-disclosure-toggle" aria-expanded={open} aria-controls={bodyId} onClick={() => setShown(!open)}>
    <ChevronRight16Regular className="ui-disclosure-chevron" aria-hidden="true" />
    <span className="ui-disclosure-label">{label}</span>
  </button>;
  const Heading = heading;
  return <div className={["ui-disclosure", className].filter(Boolean).join(" ")} data-open={open}>
    {Heading ? <Heading className="ui-disclosure-title">{control}</Heading> : control}
    <div className="ui-disclosure-body" id={bodyId} inert={!open}><div className="ui-disclosure-inner">{children}</div></div>
  </div>;
}
