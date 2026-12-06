import { useId, type ReactNode } from "react";

export function SettingsHeading({ id, children, action }: { id?: string; children: ReactNode; action?: ReactNode }) {
  return <header className="settings-group-heading"><h3 id={id}>{children}</h3>{action}</header>;
}

export function SettingsRow({ label, detail, children }: { label: ReactNode; detail?: ReactNode; children: ReactNode }) {
  const labelId = useId();
  return <div className="settings-list-row" role="group" aria-labelledby={labelId}>
    <div><strong id={labelId}>{label}</strong>{detail}</div>
    <div className="settings-actions">{children}</div>
  </div>;
}

export function SettingsStatus({ children, announce = false }: { children: ReactNode; announce?: boolean }) {
  return <span className="settings-value-status" role={announce ? "status" : undefined}>{children}</span>;
}

export function SettingsError({ children, onRetry }: { children: ReactNode; onRetry?: () => void }) {
  return <span className="settings-error-line" role="alert">
    <span>{children}</span>{onRetry && <button type="button" className="ui-control" onClick={onRetry}>Try Again</button>}
  </span>;
}

export function SettingsEmpty({ children }: { children: ReactNode }) {
  return <p className="settings-empty">{children}</p>;
}
