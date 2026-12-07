import { createContext, useContext, useId, useLayoutEffect, useRef, useState, type ChangeEvent, type KeyboardEvent, type ReactNode } from "react";
import { errorText } from "../../lib/api";
import { SettingsError } from "../../ui/SettingsControls";

type Commit = () => Promise<boolean>;
/** Closing the sheet also commits the active field, including a click outside before blur. */
export const CustomizeFields = createContext<Set<Commit> | null>(null);

export function CustomizeTextField({ label, value, onSave, multiline, maxLength, note, accessibleName }: {
  label: string;
  value: string;
  onSave: (value: string) => Promise<void>;
  multiline?: boolean;
  maxLength?: number;
  note?: ReactNode;
  accessibleName?: string;
}) {
  const id = useId();
  const fields = useContext(CustomizeFields);
  const [draft, setDraft] = useState<string | null>(null);
  const [status, setStatus] = useState("");
  const [error, setError] = useState("");
  const pending = useRef<Promise<boolean> | null>(null);
  const field = useRef<HTMLInputElement | HTMLTextAreaElement | null>(null);
  const dirty = draft !== null && draft !== value;

  function commit(retry = false): Promise<boolean> {
    if (pending.current) return pending.current;
    if (!dirty) return Promise.resolve(true);
    if (error && !retry) return Promise.resolve(false);
    const submitted = draft.trim();
    setError("");
    setStatus("Saving…");
    pending.current = onSave(submitted).then(() => {
      setDraft(null);
      setStatus("Saved");
      return true;
    }, caught => {
      setStatus("");
      setError(errorText(caught));
      return false;
    }).finally(() => { pending.current = null; });
    return pending.current;
  }

  const latest = useRef(commit);
  latest.current = commit;
  useLayoutEffect(() => {
    const finish = async () => {
      const ok = await latest.current();
      if (!ok) field.current?.focus();
      return ok;
    };
    fields?.add(finish);
    return () => { fields?.delete(finish); };
  }, [fields]);

  function keyDown(event: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Enter" && (!multiline || event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      void commit(true);
    } else if (event.key === "Escape" && dirty && !pending.current) {
      event.preventDefault();
      setDraft(null);
      setError("");
      setStatus("");
    }
  }

  const attrs = {
    id, value: draft ?? value, maxLength, "aria-label": accessibleName,
    "aria-invalid": error ? true : undefined, "aria-describedby": error ? id + "-error" : undefined,
    "data-escape-cancels": dirty ? "" : undefined, readOnly: status === "Saving…",
    className: "customize-field", onKeyDown: keyDown, onBlur: () => { void commit(); },
    onChange: (event: ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      setDraft(event.currentTarget.value);
      setStatus("");
      setError("");
    },
    ref: (node: HTMLInputElement | HTMLTextAreaElement | null) => { field.current = node; },
  };
  return <>
    <div className="customize-block-head">
      <span className="customize-label"><label htmlFor={id}>{label}</label>{note}</span>
      <span className="customize-feedback" role="status">{status}</span>
    </div>
    {multiline ? <textarea {...attrs} rows={3} /> : <input {...attrs} autoComplete="off" />}
    {error && <div id={id + "-error"}><SettingsError onRetry={() => void commit(true)}>{error}</SettingsError></div>}
  </>;
}
