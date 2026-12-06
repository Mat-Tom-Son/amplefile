import type { ComponentProps } from "react";

import { historyTimeLabel, fileManagerSuggestions } from "./file-manager-model";
import { FileManagerComposer } from "./FileManagerPanel";
import { workerChangesSummary, type useWorkerChanges } from "./useWorkerChanges";

/**
 * The Worker's receipt at the top of History: how many items its last reply
 * changed and how, the first few by name (each shows itself in the list), and
 * Undo or Done.
 */
export function WorkerReceipt({ changes, onShow, onUndo, onDone }: {
  changes: NonNullable<ReturnType<typeof useWorkerChanges>["changes"]>;
  onShow: (path: string) => void;
  onUndo: () => void;
  onDone: () => void;
}) {
  const limit = 4;
  const total = changes.added.length + changes.moved.length + changes.changed.length;
  const rows = changes.added.slice(0, limit).map(path => ({ path, verb: "Added" }));
  rows.push(...changes.moved.slice(0, limit - rows.length).map(move => ({ path: move.to, verb: "Moved" })));
  rows.push(...changes.changed.slice(0, limit - rows.length).map(path => ({ path, verb: "Changed" })));
  return <section className="fm-receipt" data-exit-motion="collapse" aria-label="What the Worker changed">
    <div className="fm-receipt-head">
      <span className="fm-dot is-done" aria-hidden="true" />
      <span className="fm-receipt-title">The Worker changed {total === 1 ? "1 item" : `${total} items`}</span>
      <span className="fm-receipt-time">{historyTimeLabel(changes.createdAt)}</span>
    </div>
    <div className="fm-receipt-sum">{workerChangesSummary(changes)}</div>
    <div className="fm-receipt-list">
      {rows.map((row) => <button type="button" key={`${row.verb}:${row.path}`} className="fm-receipt-row" title={row.path} onClick={() => onShow(row.path)}>
        <span className="fm-receipt-name">{row.path.slice(row.path.lastIndexOf("/") + 1)}</span>
        <span className="fm-receipt-verb">{row.verb}</span>
      </button>)}
      {total > rows.length ? <div className="fm-receipt-more">and {total - rows.length} more, marked in the list</div> : null}
    </div>
    <div className="fm-receipt-actions">
      <button type="button" className="fm-btn is-small" onClick={onUndo}>Undo</button>
      <button type="button" className="fm-btn is-small" onClick={onDone}>Done</button>
    </div>
  </section>;
}

/** The one place Set Up for Me is offered: a card at the top of Info, right after a folder is connected. Either button closes it for good. */
export function SetUpOffer({ name, onSetUp, onDismiss }: { name: string; onSetUp: () => void; onDismiss: () => void }) {
  return <section className="fm-receipt fm-setup-offer" data-exit-motion="collapse" aria-label={`Set up ${name}`}>
    <div className="fm-receipt-head">
      <span className="fm-receipt-title">Set Up This Folder</span>
    </div>
    <p className="fm-setup-offer-s">Your Worker can look this folder over, organize it, and give it a look that fits.</p>
    <div className="fm-receipt-actions">
      <button type="button" className="fm-btn is-small is-primary" onClick={onSetUp}>Set Up for Me</button>
      <button type="button" className="fm-btn is-small" onClick={onDismiss}>No Thanks</button>
    </div>
  </section>;
}

/** The panel's message box, with the suggestions for what is selected. */
export function SuggestingComposer({ path, showSuggestions, automationsOn, ...composer }: Omit<ComponentProps<typeof FileManagerComposer>, "suggestions"> & {
  path: string;
  showSuggestions: boolean;
  automationsOn: boolean;
}) {
  const suggestions = showSuggestions ? fileManagerSuggestions({ selection: composer.chips, inSubfolder: Boolean(path), automationsOn }) : [];
  return <FileManagerComposer {...composer} suggestions={suggestions} />;
}
