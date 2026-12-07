import type { ReactNode } from "react";

/**
 * One row of Settings → AI Models: what runs (with an icon and a line saying
 * where its model comes from), then its model and an action such as Use Default.
 */
export function ModelRow({ id, label, target, children, action, detail, icon, note }: {
  id: string; label: string; target?: string; children: ReactNode; action?: ReactNode;
  /** Under the model, for example why a choice is unavailable. */
  detail?: ReactNode;
  icon?: ReactNode;
  /** Under the name, for example whether it follows the Worker Model. */
  note?: ReactNode;
}) {
  return <tr data-model-defaults-row={target}>
    <th scope="row">
      <span className="settings-model-name">
        {icon ? <span className="settings-model-icon" aria-hidden="true">{icon}</span> : null}
        <span className="settings-model-label"><span id={`${id}-label`}>{label}</span>{note ? <small>{note}</small> : null}</span>
      </span>
    </th>
    <td>
      <div className="settings-model-choice">{children}{action}</div>
      {detail}
    </td>
  </tr>;
}
