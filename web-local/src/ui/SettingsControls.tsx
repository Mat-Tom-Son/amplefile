import { useId, type HTMLAttributes, type ReactNode } from "react";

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

/**
 * One app or provider in AI Providers and the tour: its name with a line
 * about its account under it (or beside it when compact), its status at the
 * right (Ready in green), and its action in one right-hand column. Anything
 * else the row needs, such as a key field or an error, spans the row below.
 */
export function ProviderRow({ name, nameTitle, detail, detailTitle, status, ready = false, action, more, layout = "full", ...attributes }: {
  name?: ReactNode; nameTitle?: string; detail: ReactNode; detailTitle?: string; status?: ReactNode; ready?: boolean;
  action?: ReactNode; more?: ReactNode; layout?: "full" | "compact" | "embedded";
} & Omit<HTMLAttributes<HTMLDivElement>, "className">) {
  return <div className="provider-row" data-layout={layout} {...attributes}>
    <div className="provider-row-name">
      {name ? <strong title={nameTitle}>{name}</strong> : null}
      <small title={detailTitle}>{detail}</small>
    </div>
    <span className={ready ? "provider-row-status is-ready" : "provider-row-status"} role="status">{status}</span>
    <span className="provider-row-action">{action}</span>
    {more}
  </div>;
}
