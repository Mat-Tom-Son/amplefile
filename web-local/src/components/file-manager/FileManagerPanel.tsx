import { useEffect, useMemo, useRef, useState, type CSSProperties, type DragEvent, type ReactNode } from "react";
import { Chat16Regular, ChevronLeft20Regular, ChevronRight16Regular, History16Regular, Options16Regular } from "@fluentui/react-icons";

import { api, errorText } from "../../lib/api";
import { formatBytes } from "../../lib/format";
import { queueHistoryRequest } from "../../lib/history-queue";
import { desktopPlatform } from "../../lib/platform";
import { rawFileObjectUrlAt } from "../../lib/raw-file";
import { readStoredJsonValue, writeStoredJsonValue } from "../../lib/storage";
import { showToast } from "../../ui/feedback";
import { subscribeControlEvents } from "../../lib/control-events";
import { notifyFolderAutomationsChanged } from "../../hooks/useFolderAutomations";
import { restorePointTitle } from "../panes/connectedFolderPanes";
import type { ConnectedFolderUiFixture } from "../../fixtures/connected-folder-fixture";
import type { ConnectedFolderIndexStatus } from "../../../../src/local/index/indexer";
import type { FolderAutomationView } from "../../../../src/shared/automation-presentation";
import { automationCardRows, type AutomationCardRow } from "./file-manager-automations";
import type { ConversationSummary, FileVersionEntry, TreeEntry, ConnectedFolderCheckpoint, ConnectedFolderSummary } from "../../types";
import { fileKindLabel, fileManagerIcon, formatFileManagerDate, historyTimeLabel } from "./file-manager-model";
import { isComputerPlace, placeApiBase, type FileManagerPlace } from "./file-manager-places";
import { linkKindLabel } from "./file-manager-layout";
import { TintedFolder } from "./file-manager-folder";
import { IndexStatusTile, RelatedFiles } from "./ConnectedFolderIndex";
import type { ConnectedFolderIconOption } from "../../connected-folder-icons";
import { filePreviewKey } from "./file-preview-model";
import { canThumbnail, thumbnailSize, useThumbnail } from "./file-manager-thumbnails";
import { folderSizeText, useFolderSize } from "./file-manager-folder-size";
import { trashDifferenceText, trashLocationText, trashSizeText, type TrashItem } from "./file-manager-trash";
import "./file-manager-places.css";

type PanelTab = "info" | "history";
const tabStorageKey = "amplefile.file-manager.panel-tab.v1";
const previewableImage = /\.(png|jpe?g|gif|webp|svg|bmp)$/i;

type HistoryAction =
  | { kind: "undo" | "restore"; checkpointId: string }
  | { kind: "version"; path: string; hashSha256: string }
  | { kind: "current" };

interface HistoryRow { id: string; kind: "chat" | "change"; conversationId?: string; title: string; at: string; detail?: string; action?: HistoryAction }

/**
 * The file manager's right panel (docs/product-model.md, "The file
 * manager window"), as the design draws it. In a Connected Folder, Info says what
 * the selection is and History lists its Chats and changes. A Standard Folder's
 * top, and any folder shown in the computer place, offers to connect it.
 */
export function FileManagerPanel({ indexEnabled, place, connectedFolder, placeName, folderPath, folderName, folderColor, folderSymbol, setUpOffer, workerReceipt, infoRequest = 0, arriving = false, itemCount, selection, automations, fixture, chat, composer, chatStatuses, searchItem, historyRefreshKey, onPutToWork, onOpenChat, onShowFile, onCustomize, onRestored, onError, trashSelection = null, aiConnected = true, onSetUpAi }: {
  indexEnabled: boolean;
  place: FileManagerPlace;
  connectedFolder: ConnectedFolderSummary | null;
  placeName: string;
  placeRoot: string;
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
  itemCount: number;
  selection: TreeEntry[];
  automations: FolderAutomationView[];
  fixture: ConnectedFolderUiFixture | null;
  /**
   * The Chat the panel holds. While `open`, it replaces Info and History, as
   * in the design; closed, it stays mounted so a running reply keeps streaming.
   */
  chat: { open: boolean; title: string; onBack: () => void; content: ReactNode } | null;
  /** The panel was just shown: it slides in. */
  arriving?: boolean;
  /** The message box at the panel's foot in a Connected Folder; its suggestions show on Info only. */
  composer: ((options: { showSuggestions: boolean }) => ReactNode) | null;
  /** Changes whenever the Connected Folder's files change, so History reloads. */
  historyRefreshKey: number;
  /** A search result chosen in the list, which may be in another Connected Folder. */
  searchItem: { place: FileManagerPlace; entry: TreeEntry; where: string } | null;
  /** Chat activity by chatActivityKey, for History's dots. */
  chatStatuses: Readonly<Record<string, "running" | "attention">>;
  onPutToWork: () => void;
  onOpenChat: (conversationId: string, title: string) => void;
  /** Opens Customize Connected Folder for the folder shown, at Smart Search when asked. */
  onCustomize?: (section?: "search") => void;
  /** Shows a file of the Connected Folder in the list, selected (Related). */
  onShowFile?: (path: string) => void;
  onRestored: () => void;
  onError: (message: string | null) => void;
  /** While the Trash is shown: the Trash items selected there (Info describes them), else null. */
  trashSelection?: readonly TrashItem[] | null;
  /** Whether an AI model is connected; outside a Connected Folder the panel's foot offers Set Up AI when not. */
  aiConnected?: boolean;
  onSetUpAi?: () => void;
}) {
  const [storedTab, setTabState] = useState<PanelTab>(() => readStoredJsonValue(tabStorageKey, (value) => value === "history" ? "history" : "info", "info"));
  const setTab = (next: PanelTab) => { setTabState(next); writeStoredJsonValue(tabStorageKey, next); };
  useEffect(() => { if (infoRequest) setTab("info"); }, [infoRequest]);
  // Only a Connected Folder has a Worker and History; elsewhere the panel is Info alone.
  const tabsShown = Boolean(connectedFolder) && !trashSelection;
  const tab = tabsShown ? storedTab : "info";
  const single = selection.length === 1 ? selection[0]! : null;
  const apiBase = placeApiBase(place);
  const fixtureMode = Boolean(fixture);
  // A folder shown in the computer place stands on its own, as a Standard Folder's top does: it offers Connect This Folder.
  const computerFolder = !connectedFolder && isComputerPlace(place);
  const where = (path: string) => [placeName, ...path.split("/").filter(Boolean).slice(0, -1)].join(" › ");

  let info;
  if (trashSelection) {
    info = <TrashInfo selection={trashSelection} />;
  } else if (searchItem) {
    info = <ItemInfo apiBase={placeApiBase(searchItem.place)} place={searchItem.place} entry={searchItem.entry} where={searchItem.where} fixtureMode={fixtureMode} />;
  } else if (single) {
    info = <>
      <ItemInfo apiBase={apiBase} place={place} entry={single} where={where(single.path)} fixtureMode={fixtureMode} />
      {/* The index relates files of a Connected Folder to each other; a link is not a file of its own. */}
      {indexEnabled && connectedFolder && place.kind === "connected-folder" && single.kind === "file" && !single.link && onShowFile
        ? <RelatedFiles connectedFolderId={connectedFolder.id} path={single.path} fixtureMode={fixtureMode} fixtureRelated={fixture?.recall?.related[connectedFolder.id]} onShow={onShowFile} />
        : null}
    </>;
  } else if (selection.length > 1) {
    info = <SelectionInfo selection={selection} sizeOf={(entry) => entry.kind === "folder" ? "--" : typeof entry.sizeBytes === "number" ? formatBytes(entry.sizeBytes) : ""} />;
  } else if (folderPath && !computerFolder) {
    info = <ItemInfo apiBase={apiBase} place={place} entry={{ name: folderName, path: folderPath, kind: "folder" }} where={where(folderPath)} fixtureMode={fixtureMode} itemCount={itemCount} />;
  } else if (connectedFolder) {
    info = <ConnectedFolderInfo onCustomize={onCustomize} indexEnabled={indexEnabled} connectedFolderId={connectedFolder.id} name={folderName} color={folderColor} symbol={folderSymbol ?? null} itemCount={itemCount} automations={automations} fixtureMode={fixtureMode} fixtureIndex={fixture?.recall?.index[connectedFolder.id] ?? null} onError={onError} />;
  } else {
    // A Standard Folder's top, or the disk itself; Connect This Folder is in the card under it.
    info = <FolderHeader name={folderName} color={null} itemCount={itemCount} />;
  }
  // Outside a Connected Folder there is no Worker to message: under Info, a card offers to connect the folder shown
  // (never the disk itself) and, with no AI connected, to set one up.
  const connectable = !trashSelection && !(computerFolder && !folderPath);
  const connectCard = !connectedFolder && !composer && (connectable || !aiConnected) ? <section className="fm-sec">
    <div className="fm-cta">
      <p className="fm-cta-s">{connectable ? "Connect this folder to add a Worker and History." : "Set up an AI agent app to message Workers."}</p>
      <div className="fm-cta-actions">
        {connectable ? <button type="button" className="fm-btn is-primary" title={`Connect “${folderName}”`} onClick={onPutToWork}>Connect This Folder</button> : null}
        {!aiConnected && onSetUpAi ? <button type="button" className="fm-btn" onClick={onSetUpAi}>Set Up AI…</button> : null}
      </div>
    </div>
  </section> : null;

  const chatShown = Boolean(chat?.open);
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
    {chatShown && chat ? <div className="fm-ph">
      <button type="button" className="fm-capbtn" onClick={chat.onBack} aria-label="Back to Info" title="Back"><ChevronLeft20Regular /></button>
      <div className="fm-ph-t" title={chat.title}>{chat.title}</div>
    </div> : null}
    {!chatShown && tabsShown ? <div className="fm-tabs">
      <div className="fm-seg has-thumb" role="tablist" aria-label="Panel" style={{ "--fm-seg-index": tab === "history" ? 1 : 0 } as CSSProperties}>
        <span className="fm-seg-thumb" aria-hidden="true" />
        <button type="button" role="tab" aria-selected={tab === "info"} className={`fm-seg-b${tab === "info" ? " is-on" : ""}`} onClick={() => setTab("info")}>Info</button>
        <button type="button" role="tab" aria-selected={tab === "history"} className={`fm-seg-b${tab === "history" ? " is-on" : ""}`} onClick={() => setTab("history")}>
          <span>History</span>
          {connectedFolder && Object.entries(chatStatuses).some(([key, status]) => status === "attention" && key.startsWith(`${connectedFolder.id}:`)) ? <span className="fm-dot is-done" aria-label="New reply" role="img" /> : null}
        </button>
      </div>
    </div> : null}
    {chatShown ? null : <div className={`fm-panel-scroll${tabsShown ? "" : " is-untabbed"}`} role={tabsShown ? "tabpanel" : undefined}>
      <div key={tab} className="fm-pane" data-from={paneFromRef.current}>
        {tab === "info" || !connectedFolder
          ? <>{setUpOffer}{info}{connectCard}</>
          : <>
            {workerReceipt}
            <HistoryList connectedFolder={connectedFolder} file={single?.kind === "file" && !single.link ? single : null} fixture={fixture} chatStatuses={chatStatuses} refreshKey={historyRefreshKey} onOpenChat={onOpenChat} onRestored={onRestored} onError={onError} />
          </>}
      </div>
    </div>}
    {chat ? <div className="fm-chat" hidden={!chatShown}>{chat.content}</div> : null}
    {chatShown || !composer ? null : composer({ showSuggestions: tab === "info" })}
  </aside>;
}

function FolderHeader({ name, color, symbol = null, itemCount }: { name: string; color: string | null; symbol?: ConnectedFolderIconOption["Icon"] | null; itemCount: number }) {
  return <div className="fm-hd">
    <div className="fm-pv">
      {color ? <TintedFolder color={color} symbol={symbol} /> : <span className="fm-ic fm-ic-folder" aria-hidden="true" />}
    </div>
    <div className="fm-pv-name" title={name}>{name}</div>
    <div className="fm-pv-meta">{itemCount === 1 ? "1 item" : `${itemCount} items`}</div>
  </div>;
}

/**
 * A Connected Folder's top level: two tiles side by side, Smart Search (its state as one
 * mark) and Customize, each opening Customize Connected Folder; then its Automations, each with
 * its on/off switch, then the ready-made ones it hasn't turned on, which Turn on creates. A new
 * section is one more <section className="fm-sec"> in the fragment.
 */
function ConnectedFolderInfo({ onCustomize, indexEnabled, connectedFolderId, name, color, symbol, itemCount, automations, fixtureMode, fixtureIndex, onError }: {
  connectedFolderId: string;
  name: string;
  color: string | null;
  symbol: ConnectedFolderIconOption["Icon"] | null;
  itemCount: number;
  automations: FolderAutomationView[];
  fixtureMode: boolean;
  /** Opens Customize Connected Folder for the folder shown, at Smart Search when asked. */
  onCustomize?: (section?: "search") => void;
  indexEnabled: boolean;
  fixtureIndex: ConnectedFolderIndexStatus | null;
  onError: (message: string | null) => void;
}) {
  const [busy, setBusy] = useState<string | null>(null);
  const rows = automationCardRows(connectedFolderId, automations);
  async function toggle(row: AutomationCardRow, on: boolean) {
    const bridge = window.ampleFileDesktop?.automations;
    if (fixtureMode) { showToast({ text: "Automations are disabled in the preview", tone: "info" }); return; }
    if (!bridge) { showToast({ text: "Automations are available in the Mac app", tone: "info" }); return; }
    setBusy(row.automationId);
    try {
      if (!on) await bridge.disable(row.automationId);
      else if (row.templateId && !row.existing) {
        if (!bridge.enableTemplate) throw new Error("Update AmpleFile to turn on ready-made Automations.");
        await bridge.enableTemplate(connectedFolderId, row.templateId);
      } else if (row.templateId && bridge.enableTemplate) await bridge.enableTemplate(connectedFolderId, row.templateId);
      else await bridge.enable(row.automationId);
      notifyFolderAutomationsChanged();
    } catch (caught) {
      onError(errorText(caught).replace(/^Error invoking remote method '[^']*': (?:Error: )?/, ""));
    } finally {
      setBusy(null);
    }
  }
  return <>
    <FolderHeader name={name} color={color} symbol={symbol} itemCount={itemCount} />
    {onCustomize ? <div className="fm-info-tiles">
      {indexEnabled && <IndexStatusTile key={connectedFolderId} connectedFolderId={connectedFolderId} fixtureMode={fixtureMode} fixtureStatus={fixtureIndex} onOpen={() => onCustomize("search")} />}
      <button type="button" className="fm-info-tile" onClick={() => onCustomize()}>
        <span className="fm-info-tile-icon" aria-hidden="true"><Options16Regular /></span>
        <span>Customize</span>
      </button>
    </div> : null}
    <section className="fm-sec">
      <h2 className="fm-sec-h">Automations</h2>
      <div className="fm-card">
        {rows.map((row) => <div className="fm-crow" key={row.automationId}>
          <span className="fm-crow-n" title={row.description ?? row.title}>{row.title}</span>
          <button
            type="button"
            className={`fm-sw${row.on ? " is-on" : ""}`}
            role="switch"
            aria-checked={row.on}
            aria-label={row.title}
            disabled={busy === row.automationId}
            onClick={() => void toggle(row, !row.on)}
          ><span className="fm-sw-knob" /></button>
        </div>)}
      </div>
    </section>
  </>;
}

/** One file or folder: the preview (a picture shows itself), then where it is, when it changed, and its size. */
interface ItemDetails { modifiedAt: string; createdAt?: string | null; permissions?: string; owner?: string; group?: string }

function ItemInfo({ apiBase, place = null, entry, where, fixtureMode, itemCount }: { apiBase: string | null; place?: FileManagerPlace | null; entry: TreeEntry; where: string; fixtureMode: boolean; itemCount?: number }) {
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
  const folderSize = useFolderSize(place, apiBase, entry.path, entry.kind === "folder" && !link && !fixtureMode && Boolean(place));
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
  const measured = folderSize.state.status === "done" ? folderSizeText(folderSize.state.size) : null;
  const modifiedAt = details?.modifiedAt ?? entry.updatedAt;
  const folderCount = itemCount ?? count;
  const meta = link ? linkKindLabel(link, entry.package) : entry.package ? fileKindLabel(entry) : entry.kind === "folder"
    ? folderCount === null ? "Folder" : folderCount === 1 ? "1 item" : `${folderCount} items`
    : `${fileKindLabel(entry)}${typeof entry.sizeBytes === "number" ? ` · ${formatBytes(entry.sizeBytes)}` : ""}`;
  return <>
    <div className="fm-hd">
      <div className="fm-pv">{shownImage ? <img className="fm-pv-image" src={shownImage} alt="" /> : <span className={icon.className} data-label={icon.label} aria-hidden="true" />}</div>
      <div className="fm-pv-name" title={entry.name}>{entry.name}</div>
      <div className="fm-pv-meta">{meta}</div>
    </div>
    <section className="fm-sec">
      <h2 className="fm-sec-h">Information</h2>
      <div className="fm-card">
        <div className="fm-crow"><span className="fm-crow-l">Where</span><span className="fm-crow-v" title={where}>{where}</span></div>
        {link ? <div className="fm-crow"><span className="fm-crow-l">{link.target === "missing" ? "Missing" : "Original"}</span><span className="fm-crow-v" title={link.targetPath}>{link.targetPath}</span></div> : null}
        {details?.createdAt ? <div className="fm-crow"><span className="fm-crow-l">Created</span><span className="fm-crow-v">{formatFileManagerDate(details.createdAt)}</span></div> : null}
        {modifiedAt ? <div className="fm-crow"><span className="fm-crow-l">Modified</span><span className="fm-crow-v">{formatFileManagerDate(modifiedAt)}</span></div> : null}
        {entry.kind === "file" && typeof entry.sizeBytes === "number" ? <div className="fm-crow"><span className="fm-crow-l">Size</span><span className="fm-crow-v">{formatBytes(entry.sizeBytes)}</span></div> : null}
        {folderSize.state.status === "calculating" ? <div className="fm-crow"><span className="fm-crow-l">Size</span><span className="fm-crow-v" aria-live="polite">Calculating…</span></div> : null}
        {measured ? <>
          <div className="fm-crow"><span className="fm-crow-l">Size</span><span className="fm-crow-v" title={measured.detail ?? measured.items}>{measured.size}</span><button type="button" className="fm-text-button" title="Measure again" onClick={folderSize.recalculate}>Recalculate</button></div>
          <div className="fm-crow"><span className="fm-crow-l">Contains</span><span className="fm-crow-v">{measured.items}</span></div>
        </> : null}
        {folderSize.state.status === "error" ? <div className="fm-crow"><span className="fm-crow-l">Size</span><span className="fm-crow-v" title={folderSize.state.message}>Couldn’t measure</span><button type="button" className="fm-text-button" onClick={folderSize.recalculate}>Try Again</button></div> : null}
        {details?.permissions ? <div className="fm-crow"><span className="fm-crow-l">Permissions</span><span className="fm-crow-v">{details.permissions}</span></div> : null}
        {details?.owner ? <div className="fm-crow"><span className="fm-crow-l">Owner</span><span className="fm-crow-v" title={details.owner}>{details.owner}</span></div> : null}
        {details?.group ? <div className="fm-crow"><span className="fm-crow-l">Group</span><span className="fm-crow-v" title={details.group}>{details.group}</span></div> : null}
      </div>
    </section>
  </>;
}

/** Info while the Trash is shown: what it is, or the item chosen there. */
function TrashInfo({ selection }: { selection: readonly TrashItem[] }) {
  if (selection.length !== 1) {
    return <>
      <div className="fm-hd">
        <div className="fm-pv"><span className="fm-ic fm-ic-folder" aria-hidden="true" /></div>
        <div className="fm-pv-name">{selection.length ? `${selection.length} items` : "Trash"}</div>
        <div className="fm-pv-meta">{selection.length ? "In the Trash" : "The computer’s Trash"}</div>
      </div>
      <section className="fm-sec"><p className="fm-size-note">{trashDifferenceText}</p></section>
    </>;
  }
  const item = selection[0]!;
  const icon = fileManagerIcon({ name: item.name, kind: item.kind === "folder" ? "folder" : "file" });
  return <>
    <div className="fm-hd">
      <div className="fm-pv"><span className={icon.className} data-label={icon.label} aria-hidden="true" /></div>
      <div className="fm-pv-name" title={item.name}>{item.name}</div>
      <div className="fm-pv-meta">In the Trash</div>
    </div>
    <section className="fm-sec">
      <h2 className="fm-sec-h">Information</h2>
      <div className="fm-card">
        <div className="fm-crow"><span className="fm-crow-l">Was in</span><span className="fm-crow-v" title={item.originalPath ?? undefined}>{trashLocationText(item)}</span></div>
        {item.deletedAt ? <div className="fm-crow"><span className="fm-crow-l">Deleted</span><span className="fm-crow-v">{formatFileManagerDate(item.deletedAt)}</span></div> : null}
        <div className="fm-crow"><span className="fm-crow-l">Size</span><span className="fm-crow-v">{trashSizeText(item)}</span></div>
      </div>
      {!item.canPutBack && item.putBackNote ? <p className="fm-size-note">{item.putBackNote}</p> : null}
    </section>
  </>;
}

function SelectionInfo({ selection, sizeOf }: { selection: TreeEntry[]; sizeOf: (entry: TreeEntry) => string }) {
  const sameKind = selection.every((entry) => fileKindLabel(entry) === fileKindLabel(selection[0]!));
  return <>
    <div className="fm-hd">
      <div className="fm-multi" aria-hidden="true">
        {selection.slice(0, 3).map((entry, index) => {
          const icon = fileManagerIcon(entry);
          return <span key={entry.path} className={`${icon.className} fm-multi-${index}`} data-label={icon.label} />;
        })}
      </div>
      <div className="fm-pv-name">{selection.length} items</div>
      <div className="fm-pv-meta">{sameKind ? `${selection.length} ${pluralKind(fileKindLabel(selection[0]!))}` : "Different kinds"}</div>
    </div>
    <section className="fm-sec">
      <h2 className="fm-sec-h">Selected</h2>
      <div className="fm-card">
        {selection.slice(0, 8).map((entry) => {
          const icon = fileManagerIcon(entry);
          return <div className="fm-crow" key={entry.path}>
            <span className="fm-crow-icon"><span className={icon.className} data-label={icon.label} aria-hidden="true" /></span>
            <span className="fm-crow-n" title={entry.name}>{entry.name}</span>
            <span className="fm-crow-s">{sizeOf(entry)}</span>
          </div>;
        })}
      </div>
    </section>
  </>;
}

/**
 * History as the design draws it: Chats open in the panel; a change says
 * Undo ("Before …") or Restore; one file's versions mark the Current one and
 * offer Restore on the others. Every restore leaves its own restore point,
 * and the toast's Undo goes back to it.
 */
function HistoryList({ connectedFolder, file, fixture, chatStatuses, refreshKey, onOpenChat, onRestored, onError }: {
  connectedFolder: ConnectedFolderSummary;
  file: TreeEntry | null;
  fixture: ConnectedFolderUiFixture | null;
  chatStatuses: Readonly<Record<string, "running" | "attention">>;
  refreshKey: number;
  onOpenChat: (conversationId: string, title: string) => void;
  onRestored: () => void;
  onError: (message: string | null) => void;
}) {
  const [rows, setRows] = useState<HistoryRow[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  // A Worker turn starting or ending adds a Chat or a restore point.
  useEffect(() => {
    if (fixture) return;
    let timer: number | null = null;
    const unsubscribe = subscribeControlEvents((hint) => {
      if (hint !== "activity") return;
      if (timer !== null) window.clearTimeout(timer);
      timer = window.setTimeout(() => { timer = null; setRevision((value) => value + 1); }, 300);
    });
    return () => { unsubscribe(); if (timer !== null) window.clearTimeout(timer); };
  }, [fixture]);
  const [loadedKey, setLoadedKey] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    // A reload keeps the rows on screen; only a different list starts from Loading.
    const key = `${connectedFolder.id}\0${file?.path ?? ""}`;
    if (key !== loadedKey) setRows(null);
    async function load(): Promise<HistoryRow[]> {
      if (fixture) {
        const chats = file ? [] : (fixture.conversations[connectedFolder.id] ?? []).map((chat) => chatRow(chat));
        const changes = file ? [] : (fixture.checkpoints[connectedFolder.id] ?? []).map(changeRow);
        return [...chats, ...changes];
      }
      if (file) {
        const [body, current] = await Promise.all([
          queueHistoryRequest(connectedFolder.id, () => api<{ versions: FileVersionEntry[] }>(`/api/connected-folders/${connectedFolder.id}/history/file-versions?path=${encodeURIComponent(file.path)}`)),
          api<{ hashSha256: string | null }>(`/api/connected-folders/${connectedFolder.id}/file-info?path=${encodeURIComponent(file.path)}`).catch(() => ({ hashSha256: null })),
        ]);
        let currentShown = false;
        return body.versions.map((version, index) => {
          const isCurrent = !currentShown && Boolean(current.hashSha256) && version.hashSha256 === current.hashSha256;
          if (isCurrent) currentShown = true;
          return {
            id: `version:${version.checkpointId}:${index}`,
            kind: "change" as const,
            title: version.checkpointLabel ? restorePointTitle({ label: version.checkpointLabel, reason: "" }) : "Saved version",
            at: version.capturedAt || version.modifiedAt,
            detail: formatBytes(version.sizeBytes),
            action: isCurrent ? { kind: "current" as const } : { kind: "version" as const, path: file.path, hashSha256: version.hashSha256 },
          };
        });
      }
      const [chats, checkpoints] = await Promise.all([
        api<{ conversations: ConversationSummary[] }>(`/api/connected-folders/${connectedFolder.id}/conversations`).then((body) => body.conversations).catch(() => [] as ConversationSummary[]),
        queueHistoryRequest(connectedFolder.id, () => api<{ checkpoints: ConnectedFolderCheckpoint[] }>(`/api/connected-folders/${connectedFolder.id}/history/checkpoints?view=panel`)).then((body) => body.checkpoints),
      ]);
      return [...chats.filter((chat) => !chat.archivedAt).map(chatRow), ...checkpoints.map(changeRow)];
    }
    load()
      .then((loaded) => { if (!cancelled) { setRows(loaded); setLoadedKey(key); } })
      .catch((caught) => { if (!cancelled) { setRows([]); onError(errorText(caught)); } });
    return () => { cancelled = true; };
  }, [file?.path, fixture, revision, refreshKey, connectedFolder.id]); // eslint-disable-line react-hooks/exhaustive-deps

  // Changes on top and Chats below, newest first in each, with no filter.
  const sections = useMemo(() => {
    const sorted = [...(rows ?? [])].sort((a, b) => Date.parse(b.at) - Date.parse(a.at));
    return { changes: sorted.filter((row) => row.kind === "change"), chats: sorted.filter((row) => row.kind === "chat") };
  }, [rows]);
  // Each section shows its newest few until the person asks for the rest.
  const [expanded, setExpanded] = useState<{ changes: boolean; chats: boolean }>({ changes: false, chats: false });
  useEffect(() => { setExpanded({ changes: false, chats: false }); }, [connectedFolder.id, file?.path]);

  async function restoreRestorePoint(checkpointId: string): Promise<{ safetyCheckpointId: string }> {
    return queueHistoryRequest(connectedFolder.id, () => api<{ safetyCheckpointId: string }>(`/api/connected-folders/${connectedFolder.id}/history/checkpoints/${encodeURIComponent(checkpointId)}/restore`, { method: "POST", body: {} }));
  }

  async function run(row: HistoryRow) {
    const action = row.action;
    if (!action || action.kind === "current") return;
    if (fixture) { showToast({ text: "Restoring is disabled in the preview", tone: "info" }); return; }
    setBusy(row.id);
    try {
      const result = action.kind === "version"
        ? (await queueHistoryRequest(connectedFolder.id, () => api<{ result: { safetyCheckpointId: string } }>(`/api/connected-folders/${connectedFolder.id}/history/file-versions`, { method: "POST", body: { path: action.path, hashSha256: action.hashSha256 } }))).result
        : await restoreRestorePoint(action.checkpointId);
      onRestored();
      setRevision((value) => value + 1);
      showToast({
        // "Before deleting budget.md" undone reads "Undid deleting budget.md".
        text: action.kind === "version" ? `Restored ${file?.name ?? "the file"}` : action.kind === "undo" ? `Undid ${row.title.replace(/^Before\s+/, "").replace(/^a /, "")}` : `Restored “${row.title}”`,
        tone: "success",
        actionLabel: "Undo",
        durationMs: 8000,
        onAction: () => {
          void restoreRestorePoint(result.safetyCheckpointId)
            .then(() => { onRestored(); setRevision((value) => value + 1); })
            .catch((caught) => onError(errorText(caught)));
        },
      });
    } catch (caught) {
      onError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  const changeView = (row: HistoryRow) => <div className="fm-crow" key={row.id}>
    <span className="fm-crow-glyph" aria-hidden="true"><History16Regular /></span>
    <span className="fm-crow-t"><span title={row.title}>{row.title}</span><span className="fm-crow-s">{historyTimeLabel(row.at)}{row.detail ? ` · ${row.detail}` : ""}</span></span>
    {row.action?.kind === "current" ? <span className="fm-crow-tag">Current</span> : null}
    {row.action && row.action.kind !== "current" ? <button type="button" className="fm-btn is-small fm-history-action" disabled={busy !== null} onClick={() => void run(row)}>{row.action.kind === "undo" ? "Undo" : "Restore"}</button> : null}
  </div>;
  const chatView = (row: HistoryRow) => {
    const status = chatStatuses[`${connectedFolder.id}:${row.conversationId}`];
    return <button type="button" className="fm-crow fm-crow-btn" key={row.id} onClick={() => onOpenChat(row.conversationId!, row.title)}>
      <span className="fm-crow-glyph" aria-hidden="true"><Chat16Regular /></span>
      <span className="fm-crow-t"><span title={row.title}>{row.title}</span><span className="fm-crow-s">{historyTimeLabel(row.at)}</span></span>
      {status ? <span className={`fm-dot ${status === "running" ? "is-run" : "is-done"}`} aria-label={status === "running" ? "Working" : "New reply"} role="img" /> : null}
      <ChevronRight16Regular className="fm-crow-chev" aria-hidden="true" />
    </button>;
  };
  const section = (key: "changes" | "chats", title: string, items: HistoryRow[], empty: string, view: (row: HistoryRow) => ReactNode) => {
    const open = expanded[key] || items.length <= historySectionRows + 1;
    const shown = open ? items : items.slice(0, historySectionRows);
    return <section className="fm-sec" key={key}>
      <h2 className="fm-sec-h">{title}</h2>
      {items.length ? <div className="fm-card">
        {shown.map(view)}
        {items.length > historySectionRows + 1 ? <button type="button" className="fm-crow fm-crow-btn fm-crow-more" aria-expanded={expanded[key]} onClick={() => setExpanded((current) => ({ ...current, [key]: !current[key] }))}>
          {expanded[key] ? "Show Less" : `Show ${items.length - historySectionRows} More`}
        </button> : null}
      </div> : <p className="fm-sec-empty">{empty}</p>}
    </section>;
  };

  if (rows === null) return <p className="fm-panel-empty">Loading…</p>;
  return file
    ? section("changes", "Versions", sections.changes, "No earlier versions yet.", changeView)
    : <>
      {section("changes", "Changes", sections.changes, "No changes yet.", changeView)}
      {section("chats", "Chats", sections.chats, "No Chats yet.", chatView)}
    </>;
}

/** How many rows a History section shows before "Show More". */
const historySectionRows = 5;

function chatRow(chat: Pick<ConversationSummary, "id" | "title" | "updatedAt">): HistoryRow {
  return { id: `chat:${chat.id}`, kind: "chat", conversationId: chat.id, title: chat.title || "New Chat", at: chat.updatedAt };
}

function changeRow(checkpoint: ConnectedFolderCheckpoint): HistoryRow {
  const title = restorePointTitle(checkpoint);
  return {
    id: `change:${checkpoint.checkpointId}`,
    kind: "change",
    title,
    at: checkpoint.createdAt,
    detail: checkpoint.fileCount === 1 ? "1 file" : `${checkpoint.fileCount} files`,
    // A "Before …" restore point undoes what came after it; any other goes back to it.
    action: { kind: /^Before\b/.test(title) ? "undo" : "restore", checkpointId: checkpoint.checkpointId },
  };
}

function pluralKind(kind: string): string {
  return kind.endsWith("s") ? kind : `${kind}s`;
}

/**
 * The message box at the foot of the panel (docs/product-model.md):
 * "Work in <folder>", or "Work on this file" with the selection
 * shown as a removable chip. The selection goes to the Worker as path
 * references it reads with its own tools.
 */
export function FileManagerComposer({ placeholder, chips, suggestions, modelRow, dropActive = false, onDragOverBox, onDragLeaveBox, onDropBox, onRemoveChip, onSend }: {
  placeholder: string;
  chips: readonly TreeEntry[];
  /** Push buttons above the field that send at once; hidden while the person is typing. */
  suggestions: readonly string[];
  /** The small row under the field: the Worker's model, or Set Up AI. */
  modelRow?: ReactNode;
  /** Files dragged onto the box join the message's references. */
  dropActive?: boolean;
  onDragOverBox?: (event: DragEvent<HTMLDivElement>) => void;
  onDragLeaveBox?: (event: DragEvent<HTMLDivElement>) => void;
  onDropBox?: (event: DragEvent<HTMLDivElement>) => void;
  onRemoveChip: (path: string) => void;
  onSend: (text: string) => Promise<boolean>;
}) {
  const [draft, setDraft] = useState("");
  const [preparing, setPreparing] = useState(false);
  const first = chips[0];
  const firstIcon = first ? fileManagerIcon(first) : null;
  const send = async (text: string) => {
    if (preparing || !text.trim()) return;
    setPreparing(true);
    setDraft(text);
    try {
      if (await onSend(text.trim())) setDraft("");
    } finally {
      setPreparing(false);
    }
  };
  return <div className={`fm-comp${dropActive ? " is-drop-target" : ""}`} onDragOver={onDragOverBox} onDragLeave={onDragLeaveBox} onDrop={onDropBox}>
    {suggestions.length && !draft.trim() ? <div className="fm-suggests">
      {suggestions.map((suggestion) => <button key={suggestion} type="button" className="fm-btn fm-suggest" title={suggestion} onClick={() => void send(suggestion)}>
        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M2.5 3.25h11v7.5H6.5l-3 2.5v-2.5h-1z" /></svg>
        <span>{suggestion}</span>
      </button>)}
    </div> : null}
    {first && firstIcon ? <div className="fm-ctx">
      <span className="fm-cchip is-removable" title={first.name}>
        <span className={firstIcon.className} data-label="" aria-hidden="true" />
        <span className="fm-cchip-n">{first.name}</span>
        <button type="button" className="fm-cx" aria-label={`Remove ${first.name}`} onClick={() => onRemoveChip(first.path)}>
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true"><path d="m4.5 4.5 7 7M11.5 4.5l-7 7" /></svg>
        </button>
      </span>
      {chips.length > 1 ? <span className="fm-cchip is-more">+{chips.length - 1}</span> : null}
    </div> : null}
    <form className="fm-field" onSubmit={(event) => { event.preventDefault(); void send(draft); }}>
      <input type="text" aria-label="Message the Worker" placeholder={placeholder} value={draft} readOnly={preparing} onChange={(event) => setDraft(event.target.value)} />
      <button type="submit" className={`fm-send${draft.trim() ? " is-ready" : ""}`} aria-label="Send" disabled={preparing || !draft.trim()}>
        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M8 12.5v-9M4.25 7.25 8 3.5l3.75 3.75" /></svg>
      </button>
    </form>
    {modelRow}
  </div>;
}
