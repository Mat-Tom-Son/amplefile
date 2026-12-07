import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type DragEvent, type ReactNode } from "react";
import { ChevronLeft20Regular, ChevronRight16Regular, Options16Regular } from "@fluentui/react-icons";

import { api, errorText } from "../../lib/api";
import { formatBytes } from "../../lib/format";
import { desktopPlatform } from "../../lib/platform";
import { rawFileObjectUrlAt } from "../../lib/raw-file";
import { readStoredJsonValue, writeStoredJsonValue } from "../../lib/storage";
import { showToast } from "../../ui/feedback";
import type { ConnectedFolderUiFixture } from "../../fixtures/connected-folder-fixture";
import type { ConnectedFolderIndexStatus } from "../../../../src/local/index/indexer";
import type { FolderAutomationView } from "../../../../src/shared/automation-presentation";
import type { FolderSuggestions } from "../../../../src/shared/folder-suggestions";
import { useFolderSuggestions } from "./useFolderSuggestions";
import { automationCardRows, type AutomationCardRow } from "./file-manager-automations";
import type { TreeEntry, ConnectedFolderSummary } from "../../types";
import { fileKindLabel, fileManagerIcon, fileManagerSuggestions, formatFileManagerDate } from "./file-manager-model";
import { isComputerPlace, placeApiBase, type FileManagerPlace } from "./file-manager-places";
import { linkKindLabel } from "./file-manager-layout";
import { TintedFolder } from "./file-manager-folder";
import { IndexStatusTile, RelatedFiles } from "./ConnectedFolderIndex";
import type { ConnectedFolderIconOption } from "../../connected-folder-icons";
import { filePreviewKey } from "./file-preview-model";
import { canThumbnail, thumbnailSize, useThumbnail } from "./file-manager-thumbnails";
import { canMeasureFolder, folderSizeText, useFolderSize, useRememberedFolderSizes } from "./file-manager-folder-size";
import { trashLocationText, trashSizeText, type TrashItem } from "./file-manager-trash";
import { RecentsGlyph, TrashGlyph } from "./file-manager-glyphs";
import { FolderHistoryList } from "./FolderHistoryList";
import { navigateTabList } from "./navigate-tab-list";
import "./file-manager-places.css";

type PanelTab = "info" | "history";
const tabStorageKey = "amplefile.file-manager.panel-tab.v1";
const previewableImage = /\.(png|jpe?g|gif|webp|svg|bmp)$/i;

/**
 * The file manager's right panel (docs/product-model.md, "The file
 * manager window"), as the design draws it. In a Connected Folder, Info says what
 * the selection is and History lists changes. A Standard Folder's
 * top, and any folder shown in the computer place, offers to connect it.
 */
export function FileManagerPanel({ indexEnabled, place, connectedFolder, placeName, folderPath, folderName, folderColor, folderSymbol, setUpOffer, workerReceipt, infoRequest = 0, arriving = false, itemCount, selection, suggestionsEnabled = true, modelRevision = 0, automations, automationError, onReloadAutomations, fixture, chat, composer, searchItem, historyRefreshKey, onPutToWork, onShowFile, onCustomize, onRestored, onError, trashSelection = null, showRecents = false, aiConnected = true, onSetUpAi }: {
  indexEnabled: boolean;
  place: FileManagerPlace;
  connectedFolder: ConnectedFolderSummary | null;
  placeName: string;
  folderPath: string;
  folderName: string;
  /** The Connected Folder's color when the panel describes its top level. */
  folderColor: string | null;
  /** The icon chosen in Customize Connected Folder, stamped on the folder. */
  folderSymbol?: ConnectedFolderIconOption["Icon"] | null;
  setUpOffer?: ReactNode;
  workerReceipt?: ReactNode;
  /** Bumped to bring Info forward: a folder was just connected and its set-up card is there. */
  infoRequest?: number;
  itemCount: number | null;
  selection: TreeEntry[];
  suggestionsEnabled?: boolean;
  modelRevision?: number;
  automations: FolderAutomationView[] | undefined;
  automationError: string | undefined;
  onReloadAutomations: () => Promise<void>;
  fixture: ConnectedFolderUiFixture | null;
  /**
   * The Chat the panel holds. While `open`, it replaces Info and History, as
   * in the design; closed, it stays mounted so a running reply keeps streaming.
   */
  chat: { open: boolean; backToParent?: boolean; titleMenu: ReactNode; headerRef?: (node: HTMLDivElement | null) => void; onBack: () => void; content: ReactNode } | null;
  /** The panel was just shown: it slides in. */
  arriving?: boolean;
  /** The message box at the panel's foot in a Connected Folder; its suggestions show on Info only. */
  composer: ((options: { showSuggestions: boolean; written?: string[] }) => ReactNode) | null;
  /** Changes whenever the Connected Folder's files change, so History reloads. */
  historyRefreshKey: number;
  /** A search result chosen in the list, which may be in another Connected Folder. */
  searchItem: { place: FileManagerPlace; entry: TreeEntry; where: string } | null;
  onPutToWork: () => void;
  /** Opens Customize Connected Folder for the folder shown, at Smart Search when asked. */
  onCustomize?: (section?: "search") => void;
  /** Shows a file of the Connected Folder in the list, selected (Related). */
  onShowFile?: (path: string) => void;
  onRestored: () => void;
  onError: (message: string | null) => void;
  /** While the Trash is shown: the Trash items selected there (Info describes them), else null. */
  showRecents?: boolean;
  trashSelection?: readonly TrashItem[] | null;
  /** Whether an AI model is connected; outside a Connected Folder the panel's foot offers Set Up AI when not. */
  aiConnected?: boolean;
  onSetUpAi?: () => void;
}) {
  const [storedTab, setTabState] = useState<PanelTab>(() => readStoredJsonValue(tabStorageKey, (value) => value === "history" ? "history" : "info", "info"));
  const setTab = (next: PanelTab) => { setTabState(next); writeStoredJsonValue(tabStorageKey, next); };
  useEffect(() => { if (infoRequest) setTab("info"); }, [infoRequest]);
  // Only a Connected Folder has a Worker and History; elsewhere the panel is Info alone.
  const panelId = useId();
  const tabsShown = Boolean(connectedFolder) && !trashSelection && !showRecents;
  const tab = tabsShown ? storedTab : "info";
  const single = selection.length === 1 ? selection[0]! : null;
  const historySelection = searchItem ? (searchItem.place.kind === "connected-folder" && searchItem.place.id === connectedFolder?.id ? searchItem.entry : null) : single;
  const historyFile = historySelection?.kind === "file" && !historySelection.link ? historySelection : null;
  const apiBase = placeApiBase(place);
  const fixtureMode = Boolean(fixture);
  // A folder shown in the computer place stands on its own, as a Standard Folder's top does: it offers Connect This Folder.
  const computerFolder = !connectedFolder && isComputerPlace(place);
  const where = (path: string) => [placeName, ...path.split("/").filter(Boolean).slice(0, -1)].join(" › ");

  const folderSuggestionsShown = Boolean(suggestionsEnabled && composer && tabsShown && tab === "info" && !chat?.open && !selection.length && !searchItem);
  const liveSuggestions = useFolderSuggestions(connectedFolder?.id ?? null, folderPath, modelRevision, folderSuggestionsShown && !fixture);
  const suggestions = fixture
    ? (connectedFolder && aiConnected ? fixture.suggestions?.[connectedFolder.id]?.[folderPath] : undefined)
    : liveSuggestions;

  let info;
  if (trashSelection) {
    info = <TrashInfo selection={trashSelection} />;
  } else if (searchItem) {
    info = <ItemInfo apiBase={placeApiBase(searchItem.place)} place={searchItem.place} entry={searchItem.entry} where={searchItem.where} fixtureMode={fixtureMode} />;
  } else if (showRecents) {
    info = <InfoHeader name="Recents" detail="Files changed in the last 30 days" icon={<RecentsGlyph />} />;
  } else if (single) {
    info = <>
      <ItemInfo apiBase={apiBase} place={place} entry={single} where={where(single.path)} fixtureMode={fixtureMode} />
      {/* The index relates files of a Connected Folder to each other; a link is not a file of its own. */}
      {indexEnabled && connectedFolder && place.kind === "connected-folder" && single.kind === "file" && !single.link && onShowFile
        ? <RelatedFiles connectedFolderId={connectedFolder.id} path={single.path} fixtureMode={fixtureMode} fixtureRelated={fixture?.recall?.related[connectedFolder.id]} onShow={onShowFile} />
        : null}
    </>;
  } else if (selection.length > 1) {
    info = <SelectionInfo selection={selection} />;
  } else if (folderPath && !computerFolder) {
    info = <ItemInfo apiBase={apiBase} place={place} entry={{ name: folderName, path: folderPath, kind: "folder" }} where={where(folderPath)} fixtureMode={fixtureMode} itemCount={itemCount} />;
  } else {
    info = <>
      <FolderHeader key={JSON.stringify([place.kind, place.id, folderPath])} place={place} path={folderPath} live={!fixtureMode}
        name={folderName} color={folderColor} symbol={folderSymbol ?? null} itemCount={itemCount} />
      {connectedFolder ? <ConnectedFolderActions templateIds={suggestions?.templateIds} key={connectedFolder.id} automationError={automationError} onReloadAutomations={onReloadAutomations} onCustomize={onCustomize} indexEnabled={indexEnabled} connectedFolderId={connectedFolder.id} automations={automations} fixtureMode={fixtureMode} fixtureIndex={fixture?.recall?.index[connectedFolder.id] ?? null} onError={onError} /> : null}
    </>;
  }
  // Outside a Connected Folder there is no Worker to message: under Info, a card offers to connect the folder shown
  // (never the disk itself) and, with no AI connected, to set one up.
  const connectable = !showRecents && !trashSelection && !(computerFolder && !folderPath);
  const connectCard = !showRecents && !trashSelection && !connectedFolder && !composer && (connectable || !aiConnected) ? <section className="fm-sec">
    <div className="fm-cta">
      <p className="fm-cta-s">{connectable ? "Connect this folder to add a Worker and History." : "Set up an AI agent app to message Workers."}</p>
      <div className="fm-cta-actions">
        {connectable ? <button type="button" className="fm-btn is-primary" data-tour-target="connect-folder" title={`Connect “${folderName}”`} onClick={onPutToWork}>Connect This Folder</button> : null}
        {!aiConnected && onSetUpAi ? <button type="button" className="fm-btn" onClick={onSetUpAi}>Set Up AI…</button> : null}
      </div>
    </div>
  </section> : null;

  const chatShown = Boolean(chat?.open);
  const backLabel = chat?.backToParent ? "Back to Parent Chat" : tab === "history" ? "Back to History" : "Back to Info";
  const backRequested = useRef(false);
  useLayoutEffect(() => {
    if (chatShown || !backRequested.current) return;
    backRequested.current = false;
    document.getElementById(`${panelId}-${tab}`)?.focus({ preventScroll: true });
  }, [chatShown, panelId, tab]);
  // Motion: Info and History slide in from the side of the tab
  // you chose, and coming back from a Chat slides the panel in from the left,
  // as a Mac app's navigation does. Decided while rendering, so the first
  // frame of the new pane already has it.
  const shownRef = useRef<{ tab: PanelTab; chat: boolean } | null>(null);
  const previous = shownRef.current;
  const paneFrom = !previous ? "none" : previous.chat && !chatShown ? "left" : previous.tab !== tab ? (tab === "history" ? "right" : "left") : null;
  const paneFromRef = useRef<"left" | "right" | "none">("none");
  if (paneFrom) paneFromRef.current = paneFrom;
  useEffect(() => { shownRef.current = { tab, chat: chatShown }; });
  return <aside className={`fm-panel${chatShown ? " is-chat" : ""}${arriving ? " is-arriving" : ""}`} aria-label={chatShown ? "Chat" : tabsShown ? "Info and History" : "Info"}>
    {chatShown && chat ? <div className="fm-ph" ref={chat.headerRef}>
      <button type="button" className="fm-capbtn" onClick={() => { backRequested.current = !chat.backToParent; chat.onBack(); }} aria-label={backLabel} title={backLabel}><ChevronLeft20Regular /></button>
      {chat.titleMenu}
    </div> : null}
    {!chatShown && tabsShown ? <div className="fm-tabs">
      <div className="fm-seg has-thumb" role="tablist" aria-label="Panel" onKeyDown={navigateTabList} style={{ "--fm-seg-index": tab === "history" ? 1 : 0 } as CSSProperties}>
        <span className="fm-seg-thumb" aria-hidden="true" />
        <button type="button" role="tab" id={`${panelId}-info`} aria-controls={panelId} tabIndex={tab === "info" ? 0 : -1} aria-selected={tab === "info"} className={`fm-seg-b${tab === "info" ? " is-on" : ""}`} onClick={() => setTab("info")}>Info</button>
        <button type="button" role="tab" data-tour-target="history" id={`${panelId}-history`} aria-controls={panelId} tabIndex={tab === "history" ? 0 : -1} aria-selected={tab === "history"} className={`fm-seg-b${tab === "history" ? " is-on" : ""}`} onClick={() => setTab("history")}>History</button>
      </div>
    </div> : null}
    {chatShown ? null : <div className={`fm-panel-scroll${tabsShown ? "" : " is-untabbed"}`} id={panelId} aria-labelledby={tabsShown ? `${panelId}-${tab}` : undefined} role={tabsShown ? "tabpanel" : undefined}>
      <div key={tab} className="fm-pane" data-from={paneFromRef.current}>
        {tab === "info" || !connectedFolder
          ? <>{setUpOffer}{info}{connectCard}</>
          : <>
            {workerReceipt}
            <FolderHistoryList key={JSON.stringify([connectedFolder.id, historyFile?.path])} connectedFolder={connectedFolder} file={historyFile} fixture={fixture} refreshKey={historyRefreshKey} onRestored={onRestored} onError={onError} />
          </>}
      </div>
    </div>}
    {chat ? <div className="fm-chat" hidden={!chatShown}>{chat.content}</div> : null}
    {chatShown || !composer ? null : composer({ showSuggestions: tab === "info", written: !selection.length && !searchItem ? suggestions?.suggestions : undefined })}
  </aside>;
}

function InfoHeader({ name, detail, icon, preview }: { name: string; detail: ReactNode; icon: ReactNode; preview?: string | null }) {
  return <header className={preview ? "fm-hd" : "fm-info-header"}>
    {preview ? <div className="fm-pv"><img className="fm-pv-image" src={preview} alt="" /></div> : icon}
    <div className="fm-info-heading">
      <h2 className="fm-pv-name" title={name}>{name}</h2>
      <div className="fm-pv-meta">{detail}</div>
    </div>
  </header>;
}

/** The folder, centered, with a quiet line of what it holds; a size measured once this session stays. */
function FolderHeader({ name, color, symbol, itemCount, place, path, live }: {
  name: string; color: string | null; symbol: ConnectedFolderIconOption["Icon"] | null; itemCount: number | null;
  place: FileManagerPlace; path: string; live: boolean;
}) {
  const remembered = useRememberedFolderSizes(place)?.get(path);
  const [requested, setRequested] = useState(false);
  const measurable = live && canMeasureFolder(place, path);
  // A size measured this session shows as it is; only Calculate Size or Try Again measures.
  const { state, recalculate } = useFolderSize(place, placeApiBase(place), path, measurable && requested && !remembered);
  const items = itemCount === null ? null : `${itemCount.toLocaleString()} ${itemCount === 1 ? "item" : "items"}`;
  const measured = remembered ? folderSizeText(remembered) : state.status === "done" ? folderSizeText(state.size) : null;
  const size = measured ? <span title={measured.detail ?? measured.items}>{measured.size}</span>
    : state.status === "calculating" ? <span role="status">Calculating…</span>
    : state.status === "error" ? <><span title={state.message}>Couldn’t measure</span><button type="button" className="fm-text-button fm-size-link" onClick={recalculate}>Try Again</button></>
    : measurable ? <button type="button" className="fm-text-button fm-size-link" onClick={() => setRequested(true)}>Calculate Size</button> : null;
  return <div className="fm-hd">
    <div className="fm-pv">{color ? <TintedFolder color={color} symbol={symbol} /> : <span className="fm-ic fm-ic-folder" aria-hidden="true" />}</div>
    <h2 className="fm-pv-name" title={name}>{name}</h2>
    <div className="fm-pv-meta fm-folder-meta">{items}{items && size ? <span aria-hidden="true">·</span> : null}{size}</div>
  </div>;
}

/** Automations start open; closing them is remembered on this computer for every folder. */
const automationsClosedKey = "amplefile.file-manager.automations-closed.v1";

function ConnectedFolderActions({ templateIds, onCustomize, indexEnabled, connectedFolderId, automations, automationError, onReloadAutomations, fixtureMode, fixtureIndex, onError }: {
  connectedFolderId: string;
  templateIds?: FolderSuggestions["templateIds"];
  automations: FolderAutomationView[] | undefined;
  automationError: string | undefined;
  onReloadAutomations: () => Promise<void>;
  fixtureMode: boolean;
  /** Opens Customize Connected Folder for the folder shown, at Smart Search when asked. */
  onCustomize?: (section?: "search") => void;
  indexEnabled: boolean;
  fixtureIndex: ConnectedFolderIndexStatus | null;
  onError: (message: string | null) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState(() => !readStoredJsonValue(automationsClosedKey, value => value === true, false));
  const rows = automationCardRows(connectedFolderId, automations ?? [], templateIds);
  function setShown(next: boolean) {
    setOpen(next);
    writeStoredJsonValue(automationsClosedKey, !next);
  }
  async function toggle(row: AutomationCardRow, on: boolean) {
    const bridge = window.ampleFileDesktop?.automations;
    if (fixtureMode) { showToast({ text: "Automations are disabled in the preview", tone: "info" }); return; }
    if (!bridge) { showToast({ text: "Automations are available in the Mac app", tone: "info" }); return; }
    setBusy(true);
    try {
      if (!on) await bridge.disable(row.automationId);
      else if (row.templateId && !row.existing) {
        if (!bridge.enableTemplate) throw new Error("Update AmpleFile to turn on ready-made Automations.");
        await bridge.enableTemplate(connectedFolderId, row.templateId);
      } else if (row.templateId && bridge.enableTemplate) await bridge.enableTemplate(connectedFolderId, row.templateId);
      else await bridge.enable(row.automationId);
      await onReloadAutomations();
    } catch (caught) {
      onError(errorText(caught).replace(/^Error invoking remote method '[^']*': (?:Error: )?/, ""));
    } finally {
      setBusy(false);
    }
  }
  return <>
    {onCustomize ? <div className="fm-info-tiles">
      {indexEnabled && <IndexStatusTile key={connectedFolderId} connectedFolderId={connectedFolderId} fixtureMode={fixtureMode} fixtureStatus={fixtureIndex} onOpen={() => onCustomize("search")} />}
      <button type="button" className="fm-info-tile" onClick={() => onCustomize()}>
        <span className="fm-info-tile-icon" aria-hidden="true"><Options16Regular /></span>
        <span>Customize</span>
      </button>
    </div> : null}
    {(!automations || automationError || rows.length > 0) && <section className="fm-automations" data-open={open}>
      <h2 className="fm-automations-h"><button type="button" aria-expanded={open} aria-controls={`${connectedFolderId}-automations`} onClick={() => setShown(!open)}>
        <span>Automations</span>
        <ChevronRight16Regular aria-hidden="true" />
      </button></h2>
      <div className="fm-automations-body" id={`${connectedFolderId}-automations`} inert={!open}><div>
      {automationError ? <div className="fm-read-error" role="alert">
        <span>Couldn’t load Automations. {automationError}</span>
        <button type="button" className="fm-text-button" onClick={() => void onReloadAutomations()}>Try Again</button>
      </div> : !automations ? <p className="fm-read-error" role="status">Loading Automations…</p> :
        <div className="fm-card">{rows.map(row => <button key={row.automationId} type="button" role="switch"
          className="fm-crow fm-crow-btn" aria-checked={row.on} disabled={busy} title={row.description}
          onClick={() => void toggle(row, !row.on)}>
          <span className="fm-automation-name">{row.title}</span>
          <span className={`fm-sw${row.on ? " is-on" : ""}`} aria-hidden="true"><span className="fm-sw-knob" /></span>
        </button>)}</div>}
      </div></div>
    </section>}
  </>;
}

/** One file or folder: the preview (a picture shows itself), then where it is, when it changed, and its size. */
interface ItemDetails { modifiedAt: string; createdAt?: string | null; permissions?: string; owner?: string; group?: string }

function ItemInfo({ apiBase, place, entry, where, fixtureMode, itemCount }: { apiBase: string | null; place: FileManagerPlace; entry: TreeEntry; where: string; fixtureMode: boolean; itemCount?: number | null }) {
  const [itemDetails, setItemDetails] = useState<{ url: string; details: ItemDetails } | null>(null);
  const [count, setCount] = useState<number | null>(null);
  const [rawImage, setRawImage] = useState<{ key: string; url: string } | null>(null);
  const link = entry.link ?? null;
  const linux = desktopPlatform() === "linux";
  const detailUrl = !fixtureMode && apiBase && (linux || !link)
    ? `${apiBase}/${linux ? "entry-details" : "file-info"}?path=${encodeURIComponent(entry.path)}${linux ? "" : "&hash=0"}` : null;
  const details = itemDetails && itemDetails.url === detailUrl ? itemDetails.details : null;
  useEffect(() => {
    setItemDetails(null);
    if (!detailUrl) return;
    const controller = new AbortController();
    void api<ItemDetails>(detailUrl, { signal: controller.signal })
      .then((result) => { if (!controller.signal.aborted) setItemDetails({ url: detailUrl, details: result }); })
      .catch(() => undefined);
    return () => controller.abort();
  }, [detailUrl, entry.updatedAt]);
  // A selected folder says how many items it holds, as the design does.
  useEffect(() => {
    setCount(null);
    if (entry.kind !== "folder" || itemCount !== undefined || fixtureMode || !apiBase || link) return;
    let cancelled = false;
    void api<{ tree: TreeEntry[] }>(`${apiBase}/tree?maxDepth=0&path=${encodeURIComponent(entry.path)}`)
      .then((result) => { if (!cancelled) setCount(result.tree.length); })
      .catch(() => undefined);
    return () => { cancelled = true; };
  }, [apiBase, entry.kind, entry.path, fixtureMode, itemCount, link]);
  // A picture or PDF shows the host's larger thumbnail; a picture it cannot draw (SVG, say) shows itself as before.
  const thumbnail = useThumbnail(apiBase ?? "", entry, thumbnailSize("info"), Boolean(apiBase) && !fixtureMode && !link);
  const rawKey = apiBase && !fixtureMode && !link && entry.kind === "file" && previewableImage.test(entry.name) && !canThumbnail(entry)
    ? filePreviewKey(apiBase, entry) : null;
  useEffect(() => {
    setRawImage(null);
    if (!apiBase || !rawKey) return;
    const controller = new AbortController();
    let url: string | null = null;
    void rawFileObjectUrlAt(apiBase, entry.path, controller.signal)
      .then((created) => { url = created; if (!controller.signal.aborted) setRawImage({ key: rawKey, url: created }); else URL.revokeObjectURL(created); })
      .catch(() => undefined);
    return () => { controller.abort(); if (url) URL.revokeObjectURL(url); };
  }, [apiBase, entry.path, rawKey]);
  const icon = fileManagerIcon(entry);
  const shownImage = thumbnail ?? (rawImage?.key === rawKey ? rawImage.url : null);
  const modifiedAt = details?.modifiedAt ?? entry.updatedAt;
  const folderCount = itemCount ?? count;
  const meta = link ? linkKindLabel(link, entry.package) : entry.package ? fileKindLabel(entry) : entry.kind === "folder"
    ? folderCount === null ? "Folder" : folderCount === 1 ? "1 item" : `${folderCount} items`
    : fileKindLabel(entry);
  return <>
    <InfoHeader name={entry.name} detail={meta} preview={shownImage} icon={<span className={icon.className} data-label={icon.label} aria-hidden="true" />} />
    <section className="fm-sec" aria-label="Item Details">
      <div className="fm-card">
        <div className="fm-crow"><span className="fm-crow-l">Where</span><span className="fm-crow-v" title={where}>{where}</span></div>
        {link ? <div className="fm-crow"><span className="fm-crow-l">{link.target === "missing" ? "Missing" : "Original"}</span><span className="fm-crow-v" title={link.targetPath}>{link.targetPath}</span></div> : null}
        {details?.createdAt ? <div className="fm-crow"><span className="fm-crow-l">Created</span><span className="fm-crow-v">{formatFileManagerDate(details.createdAt)}</span></div> : null}
        {modifiedAt ? <div className="fm-crow"><span className="fm-crow-l">Modified</span><span className="fm-crow-v">{formatFileManagerDate(modifiedAt)}</span></div> : null}
        {entry.kind === "file" && typeof entry.sizeBytes === "number" ? <div className="fm-crow"><span className="fm-crow-l">Size</span><span className="fm-crow-v">{formatBytes(entry.sizeBytes)}</span></div> : null}
        {entry.kind === "folder" && !link && !fixtureMode ? <FolderSizeRows key={detailUrl ?? entry.path} place={place} path={entry.path} /> : null}
        {details?.permissions ? <div className="fm-crow"><span className="fm-crow-l">Permissions</span><span className="fm-crow-v">{details.permissions}</span></div> : null}
        {details?.owner ? <div className="fm-crow"><span className="fm-crow-l">Owner</span><span className="fm-crow-v" title={details.owner}>{details.owner}</span></div> : null}
        {details?.group ? <div className="fm-crow"><span className="fm-crow-l">Group</span><span className="fm-crow-v" title={details.group}>{details.group}</span></div> : null}
      </div>
    </section>
  </>;
}

function FolderSizeRows({ place, path }: { place: FileManagerPlace; path: string }) {
  const { state, recalculate } = useFolderSize(place, placeApiBase(place), path, true);
  if (state.status === "idle") return null;
  if (state.status === "calculating") return <div className="fm-crow" role="status"><span className="fm-crow-l">Size</span><span className="fm-crow-v">Calculating…</span></div>;
  if (state.status === "error") return <div className="fm-crow"><span className="fm-crow-l">Size</span><span className="fm-crow-v" title={state.message}>Couldn’t measure</span><button type="button" className="fm-text-button" onClick={recalculate}>Try Again</button></div>;
  const measured = folderSizeText(state.size);
  return <>
    <div className="fm-crow"><span className="fm-crow-l">Size</span><span className="fm-crow-v" title={measured.detail ?? measured.items}>{measured.size}</span></div>
    <div className="fm-crow"><span className="fm-crow-l">Contains</span><span className="fm-crow-v">{measured.items}</span></div>
  </>;
}

/** Info while the Trash is shown: what it is, or the item chosen there. */
function TrashInfo({ selection }: { selection: readonly TrashItem[] }) {
  if (selection.length !== 1) {
    return <InfoHeader name={selection.length ? `${selection.length} items` : "Trash"} detail={selection.length ? "In the Trash" : "The computer’s Trash"} icon={<TrashGlyph />} />;
  }
  const item = selection[0]!;
  const icon = fileManagerIcon({ name: item.name, kind: item.kind === "folder" ? "folder" : "file" });
  return <>
    <InfoHeader name={item.name} detail="In the Trash" icon={<span className={icon.className} data-label={icon.label} aria-hidden="true" />} />
    <section className="fm-sec" aria-label="Item Details">
      <div className="fm-card">
        <div className="fm-crow"><span className="fm-crow-l">Was in</span><span className="fm-crow-v" title={item.originalPath ?? undefined}>{trashLocationText(item)}</span></div>
        {item.deletedAt ? <div className="fm-crow"><span className="fm-crow-l">Deleted</span><span className="fm-crow-v">{formatFileManagerDate(item.deletedAt)}</span></div> : null}
        <div className="fm-crow"><span className="fm-crow-l">Size</span><span className="fm-crow-v">{trashSizeText(item)}</span></div>
      </div>
      {!item.canPutBack && item.putBackNote ? <p className="fm-size-note">{item.putBackNote}</p> : null}
    </section>
  </>;
}

function SelectionInfo({ selection }: { selection: TreeEntry[] }) {
  return <>
    <section className="fm-sec">
      <h2 className="fm-sec-h">{selection.length.toLocaleString()} Items Selected</h2>
      <div className="fm-card">
        {selection.slice(0, 8).map((entry) => {
          const icon = fileManagerIcon(entry);
          return <div className="fm-crow" key={entry.path}>
            <span className="fm-crow-icon"><span className={icon.className} data-label={icon.label} aria-hidden="true" /></span>
            <span className="fm-crow-n" title={entry.name}>{entry.name}</span>
            <span className="fm-crow-s">{typeof entry.sizeBytes === "number" && entry.kind === "file" ? formatBytes(entry.sizeBytes) : ""}</span>
          </div>;
        })}
        {selection.length > 8 ? <div className="fm-crow fm-crow-s">{selection.length - 8} more</div> : null}
      </div>
    </section>
  </>;
}

/**
 * The message box at the foot of the panel (docs/product-model.md):
 * "Work in <folder>", or "Work on this file" with the selection
 * shown as a removable chip. The selection goes to the Worker as path
 * references it reads with its own tools.
 */
export function FileManagerComposer({ placeholder, draft, preparing, chips, showSuggestions, written, modelRow, dropActive = false, onDragOverBox, onDragLeaveBox, onDropBox, onDraftChange, onRemoveChip, onSend }: {
  placeholder: string;
  draft: string;
  preparing: boolean;
  chips: readonly TreeEntry[];
  /** Push buttons above the field that send at once; hidden while the person is typing. */
  showSuggestions: boolean;
  written?: string[];
  /** The small row under the field: the Worker's model, or Set Up AI. */
  modelRow?: ReactNode;
  /** Files dragged onto the box join the message's references. */
  dropActive?: boolean;
  onDragOverBox?: (event: DragEvent<HTMLDivElement>) => void;
  onDragLeaveBox?: (event: DragEvent<HTMLDivElement>) => void;
  onDropBox?: (event: DragEvent<HTMLDivElement>) => void;
  onDraftChange: (text: string) => void;
  onRemoveChip: (path: string) => void;
  onSend: (text: string) => void;
}) {
  const first = chips[0];
  const suggestions = !first && written?.length ? written : fileManagerSuggestions(chips);
  const firstIcon = first ? fileManagerIcon(first) : null;
  return <div className={`fm-comp${dropActive ? " is-drop-target" : ""}`} onDragOver={onDragOverBox} onDragLeave={onDragLeaveBox} onDrop={onDropBox}>
    {showSuggestions && !draft.trim() ? <div className="fm-suggests" data-folder={!first}>
      {suggestions.map((suggestion) => <button key={suggestion} type="button" className="fm-btn fm-suggest" title={suggestion} disabled={preparing} onClick={() => onSend(suggestion)}>
        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round" aria-hidden="true"><path d="M2.5 3.25h11v7.5H6.5l-3 2.5v-2.5h-1z" /></svg>
        <span>{suggestion}</span>
      </button>)}
    </div> : null}
    {first && firstIcon ? <div className="fm-ctx">
      <span className="fm-cchip is-removable" title={first.name}>
        <span className={firstIcon.className} data-label="" aria-hidden="true" />
        <span className="fm-cchip-n">{first.name}</span>
        <button type="button" className="fm-cx" aria-label={`Remove ${first.name}`} disabled={preparing} onClick={() => onRemoveChip(first.path)}>
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true"><path d="m4.5 4.5 7 7M11.5 4.5l-7 7" /></svg>
        </button>
      </span>
      {chips.length > 1 ? <span className="fm-cchip is-more">+{chips.length - 1}</span> : null}
    </div> : null}
    <form className="fm-field" onSubmit={(event) => { event.preventDefault(); onSend(draft); }}>
      <input type="text" aria-label="Message the Worker" placeholder={placeholder} value={draft} readOnly={preparing} onChange={(event) => onDraftChange(event.target.value)} />
      <button type="submit" className={`fm-send${draft.trim() ? " is-ready" : ""}`} aria-label="Send" disabled={preparing || !draft.trim()}>
        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M8 12.5v-9M4.25 7.25 8 3.5l3.75 3.75" /></svg>
      </button>
    </form>
    {modelRow}
  </div>;
}
