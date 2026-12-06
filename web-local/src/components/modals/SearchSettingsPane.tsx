import { useEffect, useState } from "react";
import type { ConnectedFolderIndexStatus } from "../../../../src/local/index/indexer";
import type { ConnectedFolderUiFixture } from "../../fixtures/connected-folder-fixture";
import { saveIndexSetting, useIndexSetting } from "../../hooks/useIndexSetting";
import { api, errorText } from "../../lib/api";
import { subscribeControlEvents } from "../../lib/control-events";
import { SettingsError } from "../../ui/SettingsControls";
import { currentSampleIndex, indexStatusChanged, IndexStatusRow, pauseOrResumeSampleIndexes } from "../file-manager/ConnectedFolderIndex";
import type { ConnectedFolderSummary } from "../../types";

type SearchFolder = { id: string; name: string; index: ConnectedFolderIndexStatus };
const foldersPath = "/api/settings/search/folders";

export function SearchSettingsPane({ fixtureMode, folders, fixture }: {
  fixtureMode: boolean; folders: ConnectedFolderSummary[]; fixture?: ConnectedFolderUiFixture | null;
}) {
  const { enabled, error: readError, retry } = useIndexSetting(fixtureMode);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function change(value: boolean) {
    setBusy(true);
    setError("");
    try { await saveIndexSetting(value, fixtureMode); }
    catch (caught) { setError(errorText(caught)); }
    finally { setBusy(false); }
  }
  return <>
    <div className="search-setting">
      <label><strong>Smart Search</strong>
        <input type="checkbox" role="switch" checked={enabled === true} disabled={enabled === undefined || busy}
          onChange={(event) => void change(event.target.checked)} />
      </label>
      {readError ? <SettingsError onRetry={retry}>Couldn’t read Search settings. {readError}</SettingsError> : enabled === undefined ? <p role="status">Reading Search Settings…</p> : <p>{enabled
        ? "Turning this off deletes this computer’s search indexes."
        : "Name and text search are available."}</p>}
      {error && <SettingsError>{error}</SettingsError>}
    </div>
    {enabled && <SearchFolders fixtureMode={fixtureMode} folders={folders} fixture={fixture} />}
  </>;
}

function SearchFolders({ fixtureMode, folders, fixture }: {
  fixtureMode: boolean; folders: ConnectedFolderSummary[]; fixture?: ConnectedFolderUiFixture | null;
}) {
  const [items, setItems] = useState<SearchFolder[] | null>(null);
  const [readError, setReadError] = useState("");
  const [actionError, setActionError] = useState("");
  const [revision, refresh] = useState(0);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (fixtureMode) {
      const samples = fixture?.recall?.index ?? {};
      setItems(folders.flatMap(folder => samples[folder.id] ? [{ ...folder, index: currentSampleIndex(samples[folder.id]!) }] : []));
      const changed = (event: Event) => {
        const index = (event as CustomEvent<ConnectedFolderIndexStatus>).detail;
        setItems(previous => previous?.map(item => item.id === index.connectedFolderId ? { ...item, index } : item) ?? null);
      };
      window.addEventListener(indexStatusChanged, changed);
      return () => window.removeEventListener(indexStatusChanged, changed);
    }
    let request: AbortController;
    let timer: number | undefined;
    const read = () => {
      request?.abort();
      window.clearTimeout(timer);
      const controller = request = new AbortController();
      void api<{ folders: SearchFolder[] }>(foldersPath, { signal: controller.signal }).then(result => {
        if (controller.signal.aborted) return;
        setItems(result.folders);
        setReadError("");
        if (result.folders.some(({ index }) => index.running || index.scheduled)) timer = window.setTimeout(read, 5000);
      }).catch(caught => { if (!controller.signal.aborted) setReadError(errorText(caught)); });
    };
    read();
    const unsubscribe = subscribeControlEvents(hint => {
      if (["index-setting", "index-started", "connected-folders", "reset"].includes(hint)) read();
    });
    return () => { unsubscribe(); request.abort(); window.clearTimeout(timer); };
  }, [fixtureMode, fixture, folders, revision]);

  async function changeAll(action: "pause" | "resume") {
    setBusy(true);
    setActionError("");
    try {
      if (fixtureMode) pauseOrResumeSampleIndexes(fixture?.recall?.index ?? {}, action);
      else {
        await api(foldersPath, { method: "PUT", body: { action } });
        refresh(value => value + 1);
      }
    } catch (caught) { setActionError(errorText(caught)); }
    finally { setBusy(false); }
  }

  const indexed = items?.filter(({ index }) => index.mode !== "off" && !index.disabledReason) ?? [];
  const canPause = indexed.some(({ index }) => !index.pausedFor && index.mode !== "paused" && (index.running || index.scheduled || index.queued));
  const canResume = indexed.some(({ index }) => index.mode === "paused");
  return <div className="search-indexes">
    {readError && <SettingsError onRetry={() => refresh(n => n + 1)}>{readError}</SettingsError>}
    {actionError && <SettingsError>{actionError}</SettingsError>}
    {!items && !readError && <span role="status">Reading Folder Indexes…</span>}
    {items && !indexed.length && <p>Turn on Smart Search in a Connected Folder’s Info tab.</p>}
    {(canPause || canResume) && <div className="smart-search-actions">
      {canPause && <button type="button" className="ui-control" disabled={busy} onClick={() => void changeAll("pause")}>Pause All</button>}
      {canResume && <button type="button" className="ui-control" disabled={busy} onClick={() => void changeAll("resume")}>Resume All</button>}
    </div>}
    {indexed.map(folder => <div className="smart-search-setting-folder" key={folder.id}>
      <h3>{folder.name}</h3>
      <IndexStatusRow key={revision} connectedFolderId={folder.id} fixtureMode={fixtureMode} fixtureStatus={fixture?.recall?.index[folder.id]} />
    </div>)}
  </div>;
}
