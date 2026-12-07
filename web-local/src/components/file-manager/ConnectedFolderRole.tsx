import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";

import { api, errorText } from "../../lib/api";
import { subscribeControlEvents } from "../../lib/control-events";
import { showToast } from "../../ui/feedback";
import {
  connectedFolderRoleLimits,
  connectedFolderRoleListFields,
  normalizeConnectedFolderRoleList,
  normalizeConnectedFolderRolePurpose,
  type ConnectedFolderRoleInput,
  type ConnectedFolderRole,
  type ConnectedFolderRoleListField,
} from "../../../../src/shared/connected-folder-role";

/** What the Role's ⓘ note says, beside the Instructions note in the same dialog. */
export const roleTip = "What this folder is for. Other Workers and the AmpleFile Agent read it to decide what to send here. It’s saved in the folder, so it goes wherever the folder goes.";

/** The three lists, in the order Customize shows them, under their Title Case labels. */
const roleListLabels: Record<ConnectedFolderRoleListField, string> = {
  askFor: "Ask It For",
  produces: "Produces",
  accepts: "Accepts",
};

interface Draft {
  purpose: string;
  askFor: string[];
  produces: string[];
  accepts: string[];
}

function draftOf(role: ConnectedFolderRole | null): Draft {
  return { purpose: role?.purpose ?? "", askFor: [...(role?.askFor ?? [])], produces: [...(role?.produces ?? [])], accepts: [...(role?.accepts ?? [])] };
}

function rolePath(connectedFolderId: string): string {
  return `/api/connected-folders/${encodeURIComponent(connectedFolderId)}/role`;
}

/**
 * A Connected Folder's Role in Customize Connected Folder (docs/product-model.md,
 * "Roles"): what the folder is for, with its Ask It For, Produces, and Accepts
 * lists, editable in place. The host owns validation and refusals; a refused
 * Save shows the host's words and keeps the draft, and nothing says Saved
 * before the Save returns. The preview shows `fixtureRole` and saves nothing.
 * The card draws no heading: the section around it names it.
 */
interface RoleCardProps {
  connectedFolderId: string;
  fixtureMode: boolean;
  fixtureRole?: ConnectedFolderRole | null;
}

export function ConnectedFolderRoleCard(props: RoleCardProps) {
  return <RoleCard key={props.connectedFolderId} {...props} />;
}

type RoleRead = { role: ConnectedFolderRole | null; refusal?: string };

function RoleCard({ connectedFolderId, fixtureMode, fixtureRole = null }: RoleCardProps) {
  const [loaded, setLoaded] = useState<RoleRead | null>(fixtureMode ? { role: fixtureRole } : null);
  const [draft, setDraft] = useState<(Draft & { original: Draft }) | null>(null);
  const [saving, setSaving] = useState(false);
  const [readError, setReadError] = useState<string | null>(null);
  const [readAttempt, setReadAttempt] = useState(0);
  const [refusal, setRefusal] = useState<string | null>(null);
  const savingRef = useRef(false);
  const purposeRef = useRef<HTMLTextAreaElement>(null);
  const startRef = useRef<HTMLButtonElement>(null);
  const refocusStart = useRef(false);
  const fieldId = useId();
  const nextFocus = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (nextFocus.current) document.getElementById(nextFocus.current)?.focus();
    nextFocus.current = null;
  }, [draft]);
  const editing = draft !== null;

  useEffect(() => {
    if (editing) return;
    if (fixtureMode) { setLoaded({ role: fixtureRole }); return; }
    let pending: AbortController | undefined;
    const read = () => {
      pending?.abort();
      const controller = new AbortController();
      pending = controller;
      void api<RoleRead>(rolePath(connectedFolderId), { signal: controller.signal })
        .then(result => {
          if (controller.signal.aborted) return;
          setLoaded(result);
          setReadError(null);
        })
        .catch(caught => {
          if (controller.signal.aborted) return;
          setLoaded(null);
          setReadError(errorText(caught));
        });
    };
    read();
    const unsubscribe = subscribeControlEvents((hint) => { if (hint === "connected-folders" || hint === "reset") read(); });
    return () => { unsubscribe(); pending?.abort(); };
  }, [connectedFolderId, editing, fixtureMode, fixtureRole, readAttempt]);

  useEffect(() => {
    if (editing) purposeRef.current?.focus();
    else if (refocusStart.current) { refocusStart.current = false; startRef.current?.focus(); }
  }, [editing, loaded]);

  if (!loaded) return readError ? <div className="fm-role customize-card">
    <div className="customize-row">
      <span className="customize-row-text customize-row-error" role="alert">{readError}</span>
      <button type="button" className="fm-btn is-small" onClick={() => { refocusStart.current = true; setReadAttempt(current => current + 1); }}>Try Again</button>
    </div>
  </div> : <p className="fm-role-row" role="status">Loading Role…</p>;
  const role = loaded.role;

  function begin() {
    const original = draftOf(role);
    setRefusal(null);
    setDraft({ ...original, original });
  }
  function cancel() { if (savingRef.current) return; refocusStart.current = true; setRefusal(null); setDraft(null); }
  function setList(field: ConnectedFolderRoleListField, next: string[]) { setDraft((current) => current && { ...current, [field]: next }); }

  async function save() {
    if (!draft || savingRef.current) return;
    if (fixtureMode) { showToast({ text: "Roles are disabled in the preview", tone: "info" }); return; }
    savingRef.current = true;
    setSaving(true);
    setRefusal(null);
    try {
      const changes: ConnectedFolderRoleInput = {};
      const original: ConnectedFolderRoleInput = {};
      const purpose = normalizeConnectedFolderRolePurpose(draft.purpose);
      if (purpose !== draft.original.purpose) {
        changes.purpose = purpose;
        original.purpose = draft.original.purpose;
      }
      for (const field of connectedFolderRoleListFields) {
        const entries = normalizeConnectedFolderRoleList(field, draft[field]);
        if (JSON.stringify(entries) === JSON.stringify(draft.original[field])) continue;
        changes[field] = entries;
        original[field] = draft.original[field];
      }
      const saved = await api<RoleRead>(rolePath(connectedFolderId), { method: "PUT", body: { ...changes, original } });
      refocusStart.current = true;
      setLoaded(saved);
      setDraft(null);
    } catch (caught) {
      setRefusal(errorText(caught).replace(/^Error invoking remote method '[^']*': (?:Error: )?/, ""));
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  }

  const lists = connectedFolderRoleListFields.filter((field) => role?.[field]?.length);
  return <div className="fm-role customize-card">
    {editing && draft ? <form data-escape-cancels
      className="fm-role-form"
      aria-label="Role"
      onSubmit={(event) => { event.preventDefault(); void save(); }}
      onKeyDown={(event) => { if (event.key === "Escape" && !event.defaultPrevented) { event.preventDefault(); event.stopPropagation(); cancel(); } }}
    >
      <div className="fm-role-field">
        <label className="fm-role-label" htmlFor={`${fieldId}-purpose`}>Purpose</label>
        <textarea
          id={`${fieldId}-purpose`}
          ref={purposeRef}
          className="fm-role-text"
          rows={2}
          maxLength={connectedFolderRoleLimits.purpose}
          value={draft.purpose}
          placeholder="What is this folder for?"
          disabled={saving}
          aria-describedby={`${fieldId}-count`}
          onChange={(event) => setDraft({ ...draft, purpose: event.target.value })}
        />
        <span className="fm-role-count" id={`${fieldId}-count`}>{draft.purpose.length} of {connectedFolderRoleLimits.purpose}</span>
      </div>
      {connectedFolderRoleListFields.map((field) => {
        const entries = draft[field];
        const label = roleListLabels[field];
        return <fieldset className="fm-role-list" key={field} disabled={saving}>
          <legend className="fm-role-label">{label}</legend>
          {entries.map((entry, index) => <div className="fm-role-entry" key={index}>
            <input
              type="text"
              className="fm-role-input"
              id={`${fieldId}-${field}-${index}`}
              aria-label={`${label}, entry ${index + 1}`}
              maxLength={connectedFolderRoleLimits.entry}
              value={entry}
              onChange={(event) => setList(field, entries.map((item, at) => at === index ? event.target.value : item))}
            />
            <button type="button" className="fm-btn is-small" aria-label={`Remove ${label} entry ${index + 1}`} onClick={() => {
              nextFocus.current = `${fieldId}-${field}-${entries.length === 1 ? "add" : Math.min(index, entries.length - 2)}`;
              setList(field, entries.filter((_, at) => at !== index));
            }}>Remove</button>
          </div>)}
          <button
            type="button"
            className="fm-btn is-small fm-role-add"
            disabled={entries.length >= connectedFolderRoleLimits.listEntries}
            aria-label={`Add ${label} Entry`}
            id={`${fieldId}-${field}-add`}
            onClick={() => {
              nextFocus.current = `${fieldId}-${field}-${entries.length}`;
              setList(field, [...entries, ""]);
            }}
          >Add Entry</button>
        </fieldset>;
      })}
      {refusal ? <p className="fm-role-refusal" role="alert">{refusal}</p> : null}
      <div className="fm-role-actions">
        <button type="button" className="fm-btn" disabled={saving} onClick={cancel}>Cancel</button>
        <button type="submit" className="fm-btn is-primary" disabled={saving}>{saving ? "Saving…" : "Save"}</button>
      </div>
    </form> : loaded.refusal ? <p className="fm-role-row fm-role-refusal" role="alert">{loaded.refusal}</p> : role ? <div className="fm-role-view">
      <div className="fm-role-row">
        {role.purpose ? <p className="fm-role-purpose">{role.purpose}</p> : <p className="fm-role-purpose is-empty">No purpose yet</p>}
        <button type="button" className="fm-btn is-small" ref={startRef} onClick={begin}>Edit</button>
      </div>
      {lists.map((field) => <div className="fm-role-row fm-role-group" key={field}>
        <h4 className="fm-role-label">{roleListLabels[field]}</h4>
        <ul>{role[field]!.map((entry) => <li key={entry}>{entry}</li>)}</ul>
      </div>)}
    </div> : <div className="fm-role-row fm-role-empty">
      <p className="fm-role-purpose is-empty">No Role yet.</p>
      <button type="button" className="fm-btn is-small" ref={startRef} onClick={begin}>Add Role</button>
    </div>}
  </div>;
}
