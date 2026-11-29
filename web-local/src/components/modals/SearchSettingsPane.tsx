import { useEffect, useState } from "react";

import { api, errorText } from "../../lib/api";
import { showToast } from "../../ui/feedback";

interface IndexSettingsResponse {
  settings: { readPicturesAndScans: boolean };
}

/**
 * Settings → Search: what search reads on this computer. One setting, on by
 * default: reading the text in pictures and scanned PDF pages (text
 * recognition, on this computer). Off, it is off for every Connected Folder,
 * whatever each folder's own setting in its Info Details says.
 */
export function SearchSettingsPane({ fixtureMode = false }: { fixtureMode?: boolean }) {
  const [on, setOn] = useState<boolean | null>(fixtureMode ? true : null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (fixtureMode) return;
    let cancelled = false;
    void api<IndexSettingsResponse>("/api/index/settings")
      .then((response) => { if (!cancelled) setOn(response.settings.readPicturesAndScans); })
      .catch((cause: unknown) => { if (!cancelled) setError(errorText(cause)); });
    return () => { cancelled = true; };
  }, [fixtureMode]);

  async function save(next: boolean) {
    if (fixtureMode) { showToast({ text: "Changing this is disabled in the preview", tone: "info" }); return; }
    setBusy(true);
    setNotice(null);
    setError(null);
    try {
      const response = await api<IndexSettingsResponse>("/api/index/settings", { method: "PUT", body: { readPicturesAndScans: next } });
      setOn(response.settings.readPicturesAndScans);
      setNotice("Saved");
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="settings-section" aria-labelledby="search-pictures-title">
      <div className="settings-section-heading"><h3 id="search-pictures-title">Pictures and Scans</h3></div>
      <p>Search can read the text in pictures and in scanned PDF pages, here on this computer. Each Connected Folder can turn it off in its Info Details; off here, it is off for every folder.</p>
      <div className="settings-actions">
        <label htmlFor="search-read-pictures">
          <input id="search-read-pictures" type="checkbox" checked={on ?? true} disabled={on === null || busy} onChange={(event) => { void save(event.target.checked); }} />
          {" "}Read Text in Pictures and Scans
        </label>
        {notice ? <span className="settings-save-status" role="status">{notice}</span> : null}
        {error ? <span className="settings-inline-error" role="alert">{error}</span> : null}
      </div>
    </section>
  );
}
