import { useEffect, useRef, useState } from "react";
import type * as React from "react";
import {
  ArrowClockwise20Regular,
  ArrowLeft20Regular,
  Checkmark16Regular,
  Dismiss20Regular,
  Delete20Regular,
  Desktop20Regular,
  Flash20Regular,
  Info20Regular,
  Keyboard20Regular,
  PaintBrush20Regular,
  Power20Regular,
  Search20Regular,
  PlugConnected20Regular,
  Sparkle20Regular,
  Subtract20Regular,
  WindowConsole20Regular,
} from "@fluentui/react-icons";
import { IndexStatusRow, pauseOrResumeSampleIndexes } from "../file-manager/ConnectedFolderIndex";
import type { ConnectedFolderUiFixture } from "../../fixtures/connected-folder-fixture";
import { useIndexSetting, saveIndexSetting } from "../../hooks/useIndexSetting";
import { useModalDialog } from "../../hooks/useModalDialog";
import { api, errorText } from "../../lib/api";
import { nextMenuItemIndex, type MenuNavigationKey } from "../../lib/menu-navigation";
import type { DesktopUpdateStatus } from "../../../../src/shared/desktop-ipc";
import type { AgentStatus, ConnectedFolderSummary } from "../../types";
import { buildFixtureUpdateStatus, fixtureAppVersion } from "../../fixtures/settings-fixture";
import { updateActionLabel, updateIsBusy } from "../../lib/update-status";
import { showToast } from "../../ui/feedback";
import { AmpleFileLockup } from "../brand/AmpleFileBrand";
import { AiModelsPane, type AiModelsDraft, type ModelScope } from "../panes/AiModelsPane";
import { ModelDefaultsPane } from "../panes/ModelDefaultsPane";
import type { ApplicationAppearanceController } from "../../hooks/useApplicationAppearance";
import { AppearanceSettingsPane } from "./AppearanceSettingsPane";
import { AmpleFileLimitsPane } from "./AmpleFileLimitsPane";
import { KeyboardShortcutsPane } from "./KeyboardShortcutsPane";
import { IconCredits } from "./IconCredits";
import { AutomationsPane } from "./AutomationsPane";
import { RecentlyDeletedPane } from "./RecentlyDeletedPane";
import { CommandLinePane } from "./CommandLinePane";
import { ComputerControlSetup } from "../panes/ComputerControlSetup";

export type SettingsPage = "appearance" | "search" | "ai-providers" | "ai-models" | "computer-control" | "automations" | "command-line" | "recently-deleted" | "general" | "desktop" | "shortcuts" | "about";
export type SettingsSection = "automations" | "deleted" | "limits";
type SettingsTabId = "appearance" | "search" | "ai-providers" | "ai-models" | "computer-control" | "automations" | "command-line" | "recently-deleted" | "shortcuts" | "about";
// AI Models edits nobody saved yet: closing Settings and opening it again finds them as left.
const unsavedAiModelsEdits = new Map<string, AiModelsDraft>();

/**
 * The tab a Settings page id opens. "general" and "desktop" stay as page ids
 * for existing callers: with the "deleted" section they open Recently Deleted,
 * and otherwise Automations, which holds Limits.
 */
export function settingsTabForPage(page: SettingsPage, section?: SettingsSection): SettingsTabId {
  if (page === "general" || page === "desktop") return section === "deleted" ? "recently-deleted" : "automations";
  return page;
}

export function DesktopSettingsModal({ appearance, onCustomizeConnectedFolder, connectedFolders = [], fixture, connectedFolder, agentStatus, fixtureMode = false, initialPage = "appearance", initialSection, initialModelScope, focusAiModel = false, focusWorkerInstructions = false, onAgentConfigured, onModelChanged, onClose, onBackToCustomization, updateStatus, onUpdateAction }: {
  appearance: ApplicationAppearanceController;
  connectedFolders?: ConnectedFolderSummary[];
  fixture?: ConnectedFolderUiFixture | null;
  onCustomizeConnectedFolder?: (connectedFolderId: string) => void;
  connectedFolder: ConnectedFolderSummary | null;
  agentStatus: AgentStatus;
  fixtureMode?: boolean;
  initialPage?: SettingsPage;
  /** With the "general" or "desktop" page id: "deleted" opens Recently Deleted, anything else Automations. */
  initialSection?: SettingsSection;
  initialModelScope?: ModelScope;
  focusAiModel?: boolean;
  focusWorkerInstructions?: boolean;
  onAgentConfigured: (status: AgentStatus) => void;
  onModelChanged?: (scope: ModelScope, status: AgentStatus) => void;
  onClose: () => void;
  onBackToCustomization?: () => void;
  updateStatus: DesktopUpdateStatus | null;
  onUpdateAction?: () => void;
}) {
  const [narrowNavigation, setNarrowNavigation] = useState(() => window.matchMedia("(max-width: 700px)").matches);
  const [page, setPage] = useState<SettingsTabId>(() => settingsTabForPage(initialPage, initialSection));
  // AI Providers keeps a half-typed key while another page is shown, so it stays mounted once visited.
  const [aiProvidersVisited, setAiProvidersVisited] = useState(initialPage === "ai-providers");
  // AI Models stays mounted too: a save in flight keeps its owner, and coming back does not take the keyboard again.
  const [aiModelsVisited, setAiModelsVisited] = useState(initialPage === "ai-models");
  const contentRef = useRef<HTMLDivElement>(null);
  const [closeToTray, setCloseToTray] = useState<{ supported: boolean; enabled: boolean } | null>(null);
  const [closeToTrayBusy, setCloseToTrayBusy] = useState(false);
  const [closeToTrayError, setCloseToTrayError] = useState<string | null>(null);
  const [closeToTrayNotice, setCloseToTrayNotice] = useState<string | null>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  const dialogRef = useModalDialog({ onClose, onBack: onBackToCustomization, initialFocusRef: closeRef });
  // The browser preview stands in for the shipped app: its version, and a check that found nothing newer.
  const [fixtureUpdateStatus] = useState(() => fixtureMode ? buildFixtureUpdateStatus() : null);
  const shownUpdateStatus = updateStatus ?? fixtureUpdateStatus;
  // The app's shared update action asks before a restart, in the preview too.
  const updateAction = onUpdateAction ?? (fixtureMode ? () => showToast({ text: "Checking for updates is disabled in the preview", tone: "info" }) : undefined);

  useEffect(() => { setPage(settingsTabForPage(initialPage, initialSection)); }, [initialPage, initialSection]);
  useEffect(() => {
    if (page === "ai-providers") setAiProvidersVisited(true);
    if (page === "ai-models") setAiModelsVisited(true);
    if (contentRef.current) contentRef.current.scrollTop = 0;
  }, [page]);
  useEffect(() => {
    const media = window.matchMedia("(max-width: 700px)");
    const update = () => setNarrowNavigation(media.matches);
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  useEffect(() => {
    let cancelled = false;
    const desktopWindow = window.ampleFileDesktop?.window;
    if (!desktopWindow?.getCloseToTray) return;
    void desktopWindow.getCloseToTray()
      .then((result) => { if (!cancelled) setCloseToTray(result); })
      .catch(() => { if (!cancelled) setCloseToTray(null); });
    return () => { cancelled = true; };
  }, []);
  async function updateCloseToTray(enabled: boolean) {
    const desktopWindow = window.ampleFileDesktop?.window;
    if (!desktopWindow?.setCloseToTray || !closeToTray || closeToTrayBusy || closeToTray.enabled === enabled) return;
    const previous = closeToTray;
    setCloseToTrayBusy(true);
    setCloseToTrayError(null);
    setCloseToTrayNotice(null);
    setCloseToTray({ ...closeToTray, enabled });
    try {
      setCloseToTray(await desktopWindow.setCloseToTray(enabled));
      setCloseToTrayNotice("Saved");
    } catch (caught) {
      setCloseToTray(previous);
      setCloseToTrayError(errorText(caught));
    } finally {
      setCloseToTrayBusy(false);
    }
  }

  const tabs: Array<{ id: SettingsTabId; label: string; icon: React.ReactNode }> = [
    { id: "appearance", label: "Appearance", icon: <PaintBrush20Regular /> },
    { id: "ai-providers", label: "AI Providers", icon: <PlugConnected20Regular /> },
    { id: "ai-models", label: "AI Models", icon: <Sparkle20Regular /> },
    { id: "computer-control", label: "Computer Control", icon: <Desktop20Regular /> },
    { id: "search", label: "Search", icon: <Search20Regular /> },
    { id: "automations", label: "Automations", icon: <Flash20Regular /> },
    { id: "command-line", label: "Command Line", icon: <WindowConsole20Regular /> },
    { id: "recently-deleted", label: "Recently Deleted", icon: <Delete20Regular /> },
    { id: "shortcuts", label: "Shortcut Keys", icon: <Keyboard20Regular /> },
    { id: "about", label: "About", icon: <Info20Regular /> },
  ];
  const closeWindowControl = closeToTray?.supported ? (
    <>
      <div className="appearance-settings-row settings-close-window-row">
        <span>
          <span className="appearance-settings-label" id="window-close-settings-title">Closing the Window</span>
          {closeToTrayBusy ? <small><ArrowClockwise20Regular className="spin" /> Updating</small> : closeToTrayNotice ? <small className="settings-save-status" role="status"><Checkmark16Regular />{closeToTrayNotice}</small> : null}
        </span>
        <div className="theme-segmented-control two-options" role="radiogroup" aria-labelledby="window-close-settings-title">
          <button className={closeToTray.enabled ? "active" : ""} type="button" role="radio" aria-checked={closeToTray.enabled} tabIndex={closeToTray.enabled ? 0 : -1} disabled={closeToTrayBusy} onClick={() => void updateCloseToTray(true)}>
            <Subtract20Regular /><span className="theme-choice-copy"><span>Keep AmpleFile Running</span></span>
          </button>
          <button className={!closeToTray.enabled ? "active" : ""} type="button" role="radio" aria-checked={!closeToTray.enabled} tabIndex={!closeToTray.enabled ? 0 : -1} disabled={closeToTrayBusy} onClick={() => void updateCloseToTray(false)}>
            <Power20Regular /><span className="theme-choice-copy"><span>Quit AmpleFile</span></span>
          </button>
        </div>
      </div>
      {closeToTrayError ? <p className="appearance-settings-error" role="alert">{closeToTrayError}</p> : null}
    </>
  ) : null;
  return (
    <div className="modal-backdrop settings-backdrop" role="presentation" onMouseDown={onClose}>
      <section ref={dialogRef} tabIndex={-1} className={`settings-modal settings-window${onBackToCustomization ? " has-parent" : ""}`} role="dialog" aria-modal="true" aria-labelledby="settings-title" onMouseDown={(event) => event.stopPropagation()}>
        <div className="modal-title settings-title">
          <div className="settings-title-copy">
            {onBackToCustomization ? <button className="ui-control settings-customization-back" type="button" onClick={onBackToCustomization} aria-label="Back to Customize Connected Folder" title="Back to Customize Connected Folder"><ArrowLeft20Regular /> Back</button> : null}
            <div><h2 id="settings-title">Settings</h2></div>
          </div>
          <button ref={closeRef} className="ui-control ui-control--icon settings-close-button" type="button" onClick={onClose} aria-label="Close Settings"><Dismiss20Regular /></button>
        </div>
        <div className="settings-form" onKeyDown={settingsRovingKeyDown}>
          <div className="settings-tabs" role="tablist" aria-label="Settings sections" aria-orientation={narrowNavigation ? "horizontal" : "vertical"}>
            {tabs.map((tab) => (
              <button
                className={page === tab.id ? "settings-tab active" : "settings-tab"}
                id={`settings-tab-${tab.id}`}
                type="button"
                role="tab"
                aria-selected={page === tab.id}
                aria-controls={`settings-panel-${tab.id}`}
                tabIndex={page === tab.id ? 0 : -1}
                key={tab.id}
                onFocus={(event) => event.currentTarget.scrollIntoView({ block: "nearest", inline: "nearest" })}
                onClick={() => setPage(tab.id)}
              >
                <span className="settings-nav-icon" aria-hidden="true">{tab.icon}</span><span>{tab.label}</span>
              </button>
            ))}
          </div>
          <div className="settings-content" ref={contentRef}>
            {/* Every Settings page opens with its name, so the page in view is never in doubt. */}
            <h2 className="settings-page-title" aria-hidden="true">{tabs.find((tab) => tab.id === page)?.label}</h2>
            {page === "search" && <div className="settings-tab-panel" id="settings-panel-search" role="tabpanel" aria-labelledby="settings-tab-search"><SearchSettings fixtureMode={fixtureMode} folders={connectedFolders} fixture={fixture} /></div>}
            {page === "appearance" ? (
              <div className="settings-tab-panel" id="settings-panel-appearance" role="tabpanel" aria-labelledby="settings-tab-appearance">
                <AppearanceSettingsPane appearance={appearance} connectedFolder={connectedFolder} onCustomizeConnectedFolder={onCustomizeConnectedFolder} interfaceExtra={closeWindowControl} />
              </div>
            ) : null}
            {page === "ai-providers" || aiProvidersVisited ? (
              <div hidden={page !== "ai-providers"} className="settings-tab-panel" id="settings-panel-ai-providers" role="tabpanel" aria-labelledby="settings-tab-ai-providers">
                <AiModelsPane part="providers" active={page === "ai-providers"} connectedFolder={connectedFolder} status={agentStatus} fixtureMode={fixtureMode} embedded drafts={unsavedAiModelsEdits} onConfigured={onAgentConfigured} onModelChanged={onModelChanged} />
              </div>
            ) : null}
            {page === "ai-models" || aiModelsVisited ? (
              <div hidden={page !== "ai-models"} className="settings-tab-panel" id="settings-panel-ai-models" role="tabpanel" aria-labelledby="settings-tab-ai-models">
                <ModelDefaultsPane
                  fixtureMode={fixtureMode}
                  connectedFolders={connectedFolders}
                  focus={focusAiModel ? initialModelScope === "connected-folder" ? connectedFolder?.id : "agent" : undefined}
                  onOpenProviders={() => setPage("ai-providers")}
                  onChanged={() => onModelChanged?.("agent", agentStatus)}
                  unavailable={<AiModelsPane part="models" active={page === "ai-models"} connectedFolder={connectedFolder} status={agentStatus} fixtureMode={fixtureMode} embedded drafts={unsavedAiModelsEdits} initialScope={initialModelScope} focusModelOnOpen={focusAiModel} focusInstructionsOnOpen={focusWorkerInstructions} onConfigured={onAgentConfigured} onModelChanged={onModelChanged} />}
                />
              </div>
            ) : null}
            {page === "computer-control" ? (
              <div className="settings-tab-panel" id="settings-panel-computer-control" role="tabpanel" aria-labelledby="settings-tab-computer-control">
                <section className="settings-section">{fixtureMode ? <p>Computer Control is set up in the desktop app.</p> : <ComputerControlSetup />}</section>
              </div>
            ) : null}
            {page === "automations" ? (
              <div className="settings-tab-panel" id="settings-panel-automations" role="tabpanel" aria-labelledby="settings-tab-automations">
                <AutomationsPane fixtureMode={fixtureMode} />
                <AmpleFileLimitsPane onOpenRecentlyDeleted={() => setPage("recently-deleted")} fixtureMode={fixtureMode} />
              </div>
            ) : null}
            {page === "command-line" ? (
              <div className="settings-tab-panel" id="settings-panel-command-line" role="tabpanel" aria-labelledby="settings-tab-command-line">
                <CommandLinePane fixtureMode={fixtureMode} />
              </div>
            ) : null}
            {page === "recently-deleted" ? (
              <div className="settings-tab-panel" id="settings-panel-recently-deleted" role="tabpanel" aria-labelledby="settings-tab-recently-deleted">
                <RecentlyDeletedPane fixtureMode={fixtureMode} />
              </div>
            ) : null}
            {page === "shortcuts" ? (
              <div className="settings-tab-panel" id="settings-panel-shortcuts" role="tabpanel" aria-labelledby="settings-tab-shortcuts">
                <KeyboardShortcutsPane />
              </div>
            ) : null}
            {page === "about" ? (
              <div className="settings-tab-panel" id="settings-panel-about" role="tabpanel" aria-labelledby="settings-tab-about">
                <section className="settings-section">
                  <AmpleFileLockup className="about-amplefile-brand" />
                  <dl className="context-meta-grid"><div><dt>Version</dt><dd>{window.ampleFileDesktop?.app.version ?? (fixtureMode ? fixtureAppVersion : "Development")}</dd></div><div><dt>Storage</dt><dd>Local</dd></div><div><dt>License</dt><dd>MIT</dd></div></dl>
                  <IconCredits />
                </section>
                <section className="settings-section update-settings-section" aria-labelledby="desktop-update-settings-title">
                  <div><div className="settings-section-heading"><h3 id="desktop-update-settings-title">Updates</h3></div><p>{shownUpdateStatus?.message ?? "Updates require the desktop app."}</p>{shownUpdateStatus?.error ? <span className="settings-inline-error" role="alert">{shownUpdateStatus.error}</span> : null}{shownUpdateStatus?.phase === "downloading" && shownUpdateStatus.progressPercent !== null ? <progress max={100} value={shownUpdateStatus.progressPercent}>{Math.round(shownUpdateStatus.progressPercent)}%</progress> : null}</div>
                  {updateAction && shownUpdateStatus?.supported ? <button className="ui-control" type="button" disabled={updateIsBusy(shownUpdateStatus.phase)} onClick={updateAction}><ArrowClockwise20Regular className={shownUpdateStatus.phase === "checking" || shownUpdateStatus.phase === "downloading" ? "spin" : undefined} />{updateActionLabel(shownUpdateStatus)}</button> : null}
                </section>
              </div>
            ) : null}
          </div>
        </div>
      </section>
    </div>
  );
}

function settingsRovingKeyDown(event: React.KeyboardEvent<HTMLElement>) {
  const key: MenuNavigationKey | null = event.key === "ArrowRight" || event.key === "ArrowDown" ? "ArrowDown"
    : event.key === "ArrowLeft" || event.key === "ArrowUp" ? "ArrowUp"
      : event.key === "Home" || event.key === "End" ? event.key : null;
  if (!key) return;
  const focused = document.activeElement;
  if (!(focused instanceof HTMLElement)) return;
  const group = focused.closest<HTMLElement>('[role="tablist"], [role="radiogroup"]');
  if (!group || !event.currentTarget.contains(group)) return;
  const items = Array.from(group.querySelectorAll<HTMLElement>('[role="tab"], [role="radio"]')).filter((item) => !item.hasAttribute("disabled") && item.closest('[role="tablist"], [role="radiogroup"]') === group);
  const next = nextMenuItemIndex(items.indexOf(focused), items.length, key);
  if (next === null) return;
  event.preventDefault();
  items[next]?.focus();
  items[next]?.click();
}

function SearchSettings({ fixtureMode, folders, fixture }: { fixtureMode: boolean; folders: ConnectedFolderSummary[]; fixture?: ConnectedFolderUiFixture | null }) {
  const enabled = useIndexSetting(fixtureMode);
  const [revision, setRevision] = useState(0);
  async function changeAll(action: "pause" | "resume") {
    setBusy(true);
    setError("");
    try {
      if (fixtureMode) pauseOrResumeSampleIndexes(fixture?.recall?.index ?? {}, action);
      else await api("/api/settings/search/folders", { method: "PUT", body: { action } });
      setRevision(value => value + 1);
    } catch (caught) { setError(errorText(caught)); }
    finally { setBusy(false); }
  }
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function change(value: boolean) {
    setBusy(true);
    setError("");
    try { await saveIndexSetting(value, fixtureMode); }
    catch (caught) { setError(errorText(caught)); }
    finally { setBusy(false); }
  }
  return <section className="settings-section">
    <label className="settings-section-heading">
      <strong>Smart Search</strong>
      <input type="checkbox" role="switch" checked={enabled === true} disabled={enabled === undefined || busy} onChange={(event) => void change(event.target.checked)} />
    </label>
    <p>Choose Smart Search in a Connected Folder’s Info tab to find related files and earlier Chat messages. Turning this off deletes this computer’s search indexes. You can still search by name and file text.</p>
    {enabled !== undefined && folders.length > 0 && <>
      {enabled && <div className="smart-search-actions"><button disabled={busy} onClick={() => void changeAll("pause")}>Pause All</button>
        <button disabled={busy} onClick={() => void changeAll("resume")}>Resume All</button></div>}
      {folders.map(folder => {
        const sample = fixture?.recall?.index[folder.id];
        return <section className="smart-search-setting-folder" key={folder.id}><h3>{folder.name}</h3>
          {enabled ? <IndexStatusRow key={revision} connectedFolderId={folder.id} fixtureMode={fixtureMode} fixtureStatus={sample ?? null} /> : <p>Smart Search Is Off on This Computer</p>}</section>;
      })}
    </>}
    {error && <p role="alert">{error}</p>}
  </section>;
}
