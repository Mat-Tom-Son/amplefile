import type { CSSProperties, ReactNode, RefObject } from "react";
import { useModalDialog, type ModalDialogOptions } from "../hooks/useModalDialog";

/** A sheet and its backdrop share dismissal, keyboard containment and focus restoration. */
export function ModalShell({ children, labelledBy, describedBy, className, backdropClassName = "", style, surfaceRef, ...options }: ModalDialogOptions & {
  children: ReactNode;
  labelledBy: string;
  describedBy?: string;
  className: string;
  backdropClassName?: string;
  style?: CSSProperties;
  surfaceRef?: RefObject<HTMLElement | null>;
}) {
  const ref = useModalDialog(options, surfaceRef);
  return <div className={`modal-backdrop ${backdropClassName}`.trim()} role="presentation" onMouseDown={(event) => {
    if (event.target === event.currentTarget && !options.blocked) options.onClose();
  }}>
    <section ref={ref} className={className} style={style} tabIndex={-1} role="dialog" aria-modal="true" aria-labelledby={labelledBy} aria-describedby={describedBy}>
      {children}
    </section>
  </div>;
}
