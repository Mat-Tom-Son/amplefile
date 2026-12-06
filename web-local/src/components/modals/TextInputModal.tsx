import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { Loader2, X } from "../chrome/icons";

import { ModalShell } from "../../ui/ModalShell";
import { errorText } from "../../lib/api";
import { SettingsError } from "../../ui/SettingsControls";

export function TextInputModal({
  title,
  description,
  label,
  initialValue = "",
  placeholder,
  confirmLabel,
  maxLength = 255,
  onSubmit,
  onClose,
}: {
  title: string;
  description?: string;
  label: string;
  initialValue?: string;
  placeholder?: string;
  confirmLabel: string;
  maxLength?: number;
  onSubmit: (value: string) => void | Promise<void>;
  onClose: () => void;
}) {
  const [value, setValue] = useState(initialValue);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const titleId = useId();
  const inputId = useId();

  useEffect(() => {
    inputRef.current?.select();
  }, []);

  useEffect(() => { if (error) inputRef.current?.focus(); }, [error]);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (saving) return;
    const nextValue = value.trim();
    if (!nextValue) {
      setError(`Enter ${label.toLocaleLowerCase()}.`);
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await onSubmit(nextValue);
      onClose();
    } catch (caught) {
      setError(errorText(caught));
      setSaving(false);
    }
  }

  return (
    <ModalShell labelledBy={titleId} className="text-input-modal" backdropClassName="text-input-modal-backdrop" onClose={onClose} blocked={saving} initialFocusRef={inputRef}>
        <form className="text-input-modal-form" onSubmit={(event) => void submit(event)}>
          <div className="modal-title">
            <div><h2 id={titleId}>{title}</h2>{description ? <p>{description}</p> : null}</div>
            <button className="ui-control ui-control--icon" type="button" onClick={onClose} disabled={saving} aria-label={`Close ${title}`}><X size={16} /></button>
          </div>
          <div className="text-input-modal-content">
            <label className="settings-field" htmlFor={inputId}>{label}
              <input
                ref={inputRef}
                id={inputId}
                value={value}
                aria-invalid={error ? true : undefined}
                maxLength={maxLength}
                autoComplete="off"
                placeholder={placeholder}
                disabled={saving}
                onChange={(event) => {
                  setValue(event.currentTarget.value);
                  if (error) setError(null);
                }}
              />
            </label>
            {error && <SettingsError>{error}</SettingsError>}
          </div>
          <div className="text-input-modal-footer">
            <button className="ui-control" type="button" onClick={onClose} disabled={saving}>Cancel</button>
            <button className="ui-control ui-control--primary" type="submit" disabled={saving || !value.trim()} aria-busy={saving ? "true" : undefined}>
              {saving && <Loader2 className="spin" size={16} aria-hidden="true" />}{confirmLabel}
            </button>
          </div>
        </form>
    </ModalShell>
  );
}
