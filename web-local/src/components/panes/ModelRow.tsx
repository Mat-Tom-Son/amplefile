import type { ReactNode } from "react";

export function ModelRow({ id, label, target, children, action, detail }: {
  id: string; label: string; target?: string; children: ReactNode; action?: ReactNode; detail?: ReactNode;
}) {
  return <tr data-model-defaults-row={target}>
    <th scope="row" id={`${id}-label`}>{label}</th>
    <td>
      <div className="settings-model-choice">{children}{action}</div>
      {detail}
    </td>
  </tr>;
}
