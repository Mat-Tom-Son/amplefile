import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { AmpleFileLoadingState } from "./components/brand/AmpleFileBrand";
import { DesktopTitleBar } from "./components/chrome/DesktopTitleBar";
import { CreateConnectedFolderModal } from "./components/modals/CreateConnectedFolderModal";
import { ConnectAiDialog } from "./components/modals/ConnectAiDialog";
import { DesktopSettingsModal, type SettingsPage, type SettingsDestination } from "./components/modals/DesktopSettingsModal";
import { subscribeControlEvents } from "./lib/control-events";
import { onConnectAiRequested } from "./lib/connect-ai";
import { requestedFixture } from "./lib/fixture";
import { FileManagerView } from "./components/file-manager/FileManagerView";
import type { FileManagerOpenRequest } from "./components/file-manager/file-manager-places";
import type { ConnectedFolderUiFixture } from "./fixtures/connected-folder-fixture";
import { useApplicationAppearance } from "./hooks/useApplicationAppearance";
import { ConnectedFolderAppearanceProvider } from "./lib/connected-folder-appearance-context";
import { useModelConfigurationRevision } from "./hooks/useModelConfigurationRevision";
import { useBootstrapRefresh } from "./hooks/useBootstrapRefresh";
import { api, errorText } from "./lib/api";
import { readConnectedFolderSetUpOffers, writeConnectedFolderSetUpOffers } from "./lib/connected-folder-setup";
import { desktopPlatform, isMacOS } from "./lib/platform";
import type { DesktopUpdateStatus } from "../../src/shared/desktop-ipc";
import type { BootstrapResponse, ConnectedFolderSummary, TreeEntry } from "./types";
import { ConfirmDialogHost, requestConfirm, showToast, ToastHost } from "./ui/feedback";
import { buildFixtureUpdateStatus, fixtureUpdatePhaseFromQuery } from "./fixtures/settings-fixture";
import { readRunningWork, runDesktopUpdateAction, type DesktopUpdateCalls } from "./lib/update-restart";
import { windowStorageKey } from "./lib/window-storage";
import { useProductTour } from "./components/file-manager/product-tour";

const fixtureRequested = requestedFixture() === "connected-folder";
/** The Connected Folder this window shows, kept for this window (web-local/src/lib/window-storage.ts). */
const activeConnectedFolderStorageKey = windowStorageKey("amplefile.connected-folder.active");

type DesktopActionCommand = "toggle-hidden-files" | "new-chat" | "refresh" | "close-tab" | "customize-connected-folder" | "new-tab" | "next-tab" | "previous-tab" | "toggle-tab-bar" | "open-terminal" | "get-info";
/** A cross-cutting request handled by the open Connected Folder view. */
type DesktopAction = { id: number; command: DesktopActionCommand; connectedFolderId?: string; onBack?: () => void };

export function App() {
  const appearance = useApplicationAppearance({ fixtureMode: fixtureRequested });
  const theme = appearance.theme;
  const [fixture, setFixture] = useState<ConnectedFolderUiFixture | null>(null);
  const [boot, setBoot] = useState<BootstrapResponse | null>(null);
  const [activeConnectedFolderId, setActiveConnectedFolderId] = useState(() => localStorage.getItem(activeConnectedFolderStorageKey) ?? "");
  const [error, setError] = useState<string | null>(null);
  const [createConnectedFolderOpen, setCreateConnectedFolderOpen] = useState(false);
  // Connect your AI: one dialog for every surface that finds no model connected.
  const [connectAiOpen, setConnectAiOpen] = useState(false);
  const completeConnectAi = useRef<((connected: boolean) => void) | undefined>(undefined);
  const finishConnectAi = (connected: boolean) => {
    const complete = completeConnectAi.current;
    completeConnectAi.current = undefined;
    complete?.(connected);
  };
  useEffect(() => {
    const unsubscribe = onConnectAiRequested((complete) => {
      finishConnectAi(false);
      completeConnectAi.current = complete;
      setConnectAiOpen(true);
    });
    return () => { unsubscribe(); finishConnectAi(false); };
  }, []);
  // Connected Folders just added that still show the Set Up for Me card. It is offered only for an identity the
  // connect made new (the answer's `newIdentity`): a folder that already carried one, such as a folder moved and
  // linked again, had its offer when it was first connected.
  const [setUpOffers, setSetUpOffers] = useState<string[]>(() => readConnectedFolderSetUpOffers());
  useEffect(() => {
    if (!boot) return;
    const registered = new Set(boot.connectedFolders.map((item) => item.id));
    changeSetUpOffers((current) => current.filter((id) => registered.has(id)));
  }, [boot?.connectedFolders]);
  const changeSetUpOffers = useCallback((change: (current: string[]) => string[]) => {
    setSetUpOffers((current) => {
      const next = change(current);
      if (next.length !== current.length || next.some((id, index) => id !== current[index])) writeConnectedFolderSetUpOffers(next);
      return next;
    });
  }, []);
  // Offers made since AmpleFile was opened, so the window brings their card into view; not kept between launches.
  const [newSetUpOffers, setNewSetUpOffers] = useState<string[]>([]);
  const offerSetUp = useCallback((connectedFolderId: string) => {
    changeSetUpOffers((current) => [...current.filter((id) => id !== connectedFolderId), connectedFolderId]);
    setNewSetUpOffers((current) => current.includes(connectedFolderId) ? current : [...current, connectedFolderId]);
  }, [changeSetUpOffers]);
  const closeSetUpOffer = useCallback((connectedFolderId: string) => changeSetUpOffers((current) => current.filter((id) => id !== connectedFolderId)), [changeSetUpOffers]);
  // `&setUp=offer` previews the card on the sample Connected Folder shown first.
  const [fixtureSetUpOffer, setFixtureSetUpOffer] = useState(() => fixtureRequested && new URLSearchParams(window.location.search).get("setUp") === "offer");
  const [settingsDestination, setSettingsDestination] = useState<SettingsDestination | null>(null);
  const settingsReturnFocusRef = useRef<HTMLElement | null>(null);
  const [modelConfigurationRevision, modelConfigurationChanged] = useModelConfigurationRevision(!fixtureRequested);
  // A folder or file the system asked AmpleFile to open, held until the window shows it.
  const [openLocationRequest, setOpenLocationRequest] = useState<FileManagerOpenRequest | null>(null);
  // A window handed a place as it opens (New Window, Open in New Window, a folder given to AmpleFile) shows it from its
  // first frame: the file manager waits until the window has taken what it was handed. Never another Connected Folder
  // first, whose Worker a message sent in that moment would reach.
  const [openLocationTaken, setOpenLocationTaken] = useState(() => !window.ampleFileDesktop?.connectedFolder?.onOpenLocation);
  const { step: tourStep, setStep: setTourStep, finish: finishTour } = useProductTour(fixtureRequested);
  const [desktopAction, setDesktopAction] = useState<DesktopAction | null>(null);
  const [updateReadError, setUpdateReadError] = useState("");
  const [updateReadAttempt, retryUpdateRead] = useState(0);
  const [updateStatus, setUpdateStatus] = useState<DesktopUpdateStatus | null>(null);
  // The Linux preview (`&platform=linux`) draws the Linux title bar too, buttons included.
  const showDesktopTitleBar = ["win32", "linux"].includes(desktopPlatform() ?? "");

  const openSettings = useCallback((page: SettingsPage = "appearance", modelRow?: string) => {
    const focused = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (!focused?.closest(".settings-window")) {
      settingsReturnFocusRef.current = focused && focused !== document.body && !focused.closest(".modal-backdrop")
        ? focused : document.querySelector<HTMLButtonElement>(".fm-sidebar-foot > button:last-child");
    }
    setSettingsDestination({ page, modelRow });
  }, []);
  const openKeyboardShortcuts = useCallback(() => openSettings("shortcuts"), [openSettings]);
  const closeSettings = useCallback(() => {
    setSettingsDestination(null);
    const target = settingsReturnFocusRef.current;
    window.requestAnimationFrame(() => { if (target?.isConnected && !target.inert) target.focus(); });
  }, []);

  useScrollbarActivity();

  const refreshBootstrap = useBootstrapRefresh(!fixtureRequested, (result) => {
    setBoot(result);
    setActiveConnectedFolderId((current) => result.connectedFolders.some((item) => item.id === current) ? current : result.connectedFolders[0]?.id ?? "");
  }, setError);

  useEffect(() => {
    if (fixtureRequested) return;
    return subscribeControlEvents((hint) => {
      if (hint === "connected-folders" || hint === "models" || hint === "reset") void refreshBootstrap();
    });
  }, [refreshBootstrap]);

  useEffect(() => {
    if (fixtureRequested) {
      void import("./fixtures/connected-folder-fixture").then(({ buildConnectedFolderFixture }) => {
        const next = buildConnectedFolderFixture(); setFixture(next);
        const empty = new URLSearchParams(window.location.search).get("folders") === "none";
        setBoot({ connectedFolders: empty ? [] : next.connectedFolders, agent: next.agent });
        setActiveConnectedFolderId(empty ? "" : next.activeConnectedFolderId);
      }).catch((caught) => setError(errorText(caught)));
      return;
    }
    void refreshBootstrap();
  }, [refreshBootstrap]);

  useEffect(() => {
    if (fixtureRequested) return;
    function refreshOnReturn() {
      if (document.visibilityState !== "visible") return;
      void refreshBootstrap();
    }
    window.addEventListener("focus", refreshOnReturn);
    document.addEventListener("visibilitychange", refreshOnReturn);
    return () => {
      window.removeEventListener("focus", refreshOnReturn);
      document.removeEventListener("visibilitychange", refreshOnReturn);
    };
  }, [refreshBootstrap]);

  const activeConnectedFolder = useMemo(() => boot?.connectedFolders.find((item) => item.id === activeConnectedFolderId) ?? boot?.connectedFolders[0] ?? null, [activeConnectedFolderId, boot]);
  // The window keeps and names its Connected Folder only once it shows one: never a fallback while it waits for its place.
  useEffect(() => {
    if (!fixtureRequested && boot && openLocationTaken) {
      if (activeConnectedFolder) localStorage.setItem(activeConnectedFolderStorageKey, activeConnectedFolder.id);
      else localStorage.removeItem(activeConnectedFolderStorageKey);
    }
    if (activeConnectedFolder) setActiveConnectedFolderId(activeConnectedFolder.id);
  }, [activeConnectedFolder?.id, Boolean(boot), openLocationTaken]);
  useEffect(() => {
    if (fixtureRequested || !openLocationTaken) return;
    let cancelled = false;
    void window.ampleFileDesktop?.connectedFolder.setActiveConnectedFolder?.(activeConnectedFolder?.id ?? null).catch(async (caught) => {
      if (cancelled) return;
      const current = await refreshBootstrap();
      if (!cancelled && (!activeConnectedFolder || !current || current.connectedFolders.some((item) => item.id === activeConnectedFolder.id))) setError(errorText(caught));
    });
    return () => { cancelled = true; };
  }, [activeConnectedFolder?.id, activeConnectedFolder?.name, activeConnectedFolder?.connectedFolderRoot, openLocationTaken]);
  // Taken as the window starts, alongside its first read of the Connected Folders.
  useEffect(() => {
    const desktopConnectedFolder = window.ampleFileDesktop?.connectedFolder;
    if (!desktopConnectedFolder?.onOpenLocation) return;
    let taken = false;
    return desktopConnectedFolder.onOpenLocation(({ place, path, select }) => {
      setOpenLocationRequest({ id: Date.now(), location: { place, path }, select });
      // Handed as the window starts: the Connected Folder it opens in is the window's from the start.
      if (!taken && place.kind === "connected-folder") setActiveConnectedFolderId(place.id);
    }, () => { taken = true; setOpenLocationTaken(true); });
  }, []);
  // The window goes to a Connected Folder it knows; one registered since it last looked is read first.
  useEffect(() => {
    const place = openLocationRequest?.location.place;
    if (!boot || place?.kind !== "connected-folder" || boot.connectedFolders.some((connectedFolder) => connectedFolder.id === place.id)) return;
    void refreshBootstrap();
  }, [openLocationRequest?.id, Boolean(boot)]); // eslint-disable-line react-hooks/exhaustive-deps
  const openLocationReady = openLocationRequest && (openLocationRequest.location.place.kind !== "connected-folder"
    || Boolean(boot?.connectedFolders.some((connectedFolder) => connectedFolder.id === openLocationRequest.location.place.id))) ? openLocationRequest : null;
  useEffect(() => {
    // `&update=<phase>` previews an update phase in Settings → About and the sidebar.
    if (fixtureRequested) {
      const phase = fixtureUpdatePhaseFromQuery(window.location.search);
      if (phase) setUpdateStatus(buildFixtureUpdateStatus(phase));
      return;
    }
    const updates = window.ampleFileDesktop?.updates;
    if (!updates) return;
    let ignoreRead = false;
    setUpdateReadError("");
    const unsubscribe = updates.onStatusChanged(status => {
      ignoreRead = true;
      setUpdateStatus(status);
      setUpdateReadError("");
    });
    void updates.getStatus().then(status => {
      if (!ignoreRead) setUpdateStatus(status);
    }).catch(caught => { if (!ignoreRead) setUpdateReadError(errorText(caught)); });
    return () => { ignoreRead = true; unsubscribe(); };
  }, [updateReadAttempt]);
  useEffect(() => {
    const menu = window.ampleFileDesktop?.menu;
    if (!menu) return;
    menu.setState({ connectedFolderOpen: Boolean(activeConnectedFolder) });
    return menu.onCommand((command) => {
      if (command === "new-connected-folder") setCreateConnectedFolderOpen(true);
      else if (command === "open-local-folder") void openFolder();
      else if (command === "check-for-updates") void checkForUpdates();
      else if (command === "open-settings") openSettings();
      else if (command === "open-about") openSettings("about");
      else if (command === "open-keyboard-shortcuts") openKeyboardShortcuts();
      else if (command === "new-chat" || command === "refresh" || command === "close-tab" || command === "toggle-hidden-files"
        || command === "new-tab" || command === "next-tab" || command === "previous-tab" || command === "toggle-tab-bar" || command === "open-terminal" || command === "get-info") {
        setDesktopAction({ id: Date.now(), command });
      }
    });
  }, [activeConnectedFolder?.id, openKeyboardShortcuts, openSettings, refreshBootstrap]);
  useEffect(() => {
    function keydown(event: KeyboardEvent) {
      if ((event.ctrlKey || event.metaKey) && !event.altKey && (event.key === "/" || event.code === "Slash")) {
        if (document.querySelector('[role="dialog"]')) return;
        event.preventDefault();
        openKeyboardShortcuts();
      }
    }
    window.addEventListener("keydown", keydown); return () => window.removeEventListener("keydown", keydown);
  }, [openKeyboardShortcuts]);
  useEffect(() => {
    const unsubscribe = window.ampleFileDesktop?.runtime.onRendererRecovered?.(() => {
      showToast({ text: "AmpleFile recovered from a problem and reloaded.", tone: "info" });
    });
    return unsubscribe;
  }, []);
  useEffect(() => window.ampleFileDesktop?.agent.onOpenSettings((scope) => scope === "connect" ? setConnectAiOpen(true) : openSettings("ai-models", scope)), [openSettings]);

  async function createConnectedFolder(name: string) {
    if (fixture && !boot?.connectedFolders.length && tourStep) {
      connectSampleFolder(name, `/Users/you/Library/Application Support/AmpleFile/spaces/${name}`, [], "managed");
      setCreateConnectedFolderOpen(false);
      setTourStep("storage");
      return;
    }
    if (fixtureRequested) { setCreateConnectedFolderOpen(false); showToast({ text: "Connected Folder creation is disabled in the preview", tone: "info" }); return; }
    const result = await api<{ connectedFolder: ConnectedFolderSummary; newIdentity?: boolean }>("/api/connected-folders", { method: "POST", body: { name } });
    await refreshBootstrap(); setActiveConnectedFolderId(result.connectedFolder.id); setCreateConnectedFolderOpen(false);
    if (result.newIdentity) offerSetUp(result.connectedFolder.id);
    if (tourStep === "makeFolder" || tourStep === "openFolder" || tourStep === "connectFolder") setTourStep("storage");
  }

  async function openFolder() {
    const picker = window.ampleFileDesktop?.connectedFolder;
    if (!picker) return setError("Folder selection is available in the desktop app.");
    try {
      const selected = await picker.chooseFolder(); if (!selected) return;
      const result = await api<{ connectedFolder: ConnectedFolderSummary; newIdentity?: boolean }>("/api/connected-folders/local-folder", { method: "POST", body: { connectedFolderRoot: selected.path, folderGrantId: selected.folderGrantId } });
      await refreshBootstrap(); setActiveConnectedFolderId(result.connectedFolder.id);
      if (result.newIdentity) offerSetUp(result.connectedFolder.id);
    } catch (caught) { setError(errorText(caught)); }
  }

  async function checkForUpdates() {
    try { const status = await window.ampleFileDesktop?.updates.check(); if (status) setUpdateStatus(status); } catch (caught) { setError(errorText(caught)); }
  }

  function connectSampleFolder(name: string, root: string, entries: TreeEntry[], storage: "linked" | "managed" = "linked") {
    if (!fixture) return;
    const folder = { ...fixture.connectedFolders[0]!, id: "fixture-tour-folder", connectedFolderRoot: root, name, location: { kind: "local" as const, storage } };
    const sample = fixture.connectedFolders.find(item => item.connectedFolderRoot === root);
    setFixture({ ...fixture, activeConnectedFolderId: folder.id, trees: { ...fixture.trees, [folder.id]: (sample && fixture.trees[sample.id]) ?? entries } });
    setBoot(current => current && { ...current, connectedFolders: [folder] });
    setActiveConnectedFolderId(folder.id);
    setFixtureSetUpOffer(true);
  }

  function aiConnected() {
    setBoot((current) => current ? { ...current, agent: { configured: true } } : current);
    modelConfigurationChanged();
  }

  /**
   * Settings → About's update button and the sidebar's update indicator both
   * click through here. A download or install ends in a restart, so it asks
   * first and names the work the restart would stop. The preview asks the same
   * question, with `&agentState=running` standing in for a working Chat, and
   * then only says updating is disabled.
   */
  async function runUpdateAction() {
    const desktopUpdates = window.ampleFileDesktop?.updates;
    if (!fixtureRequested && !desktopUpdates) return;
    const previewOnly = async () => { showToast({ text: "Updating is disabled in the preview", tone: "info" }); return null; };
    const updates: DesktopUpdateCalls = desktopUpdates ?? { check: previewOnly, updateNow: previewOnly, install: previewOnly };
    const readWork = fixtureRequested
      ? async () => ({ chats: new URLSearchParams(window.location.search).get("agentState") === "running" && activeConnectedFolder ? [{ connectedFolderId: activeConnectedFolder.id, conversationId: "preview" }] : [], ampleFileAgentWorking: false })
      : () => readRunningWork(api);
    try {
      const next = await runDesktopUpdateAction({ status: updateStatus, updates, confirm: requestConfirm, readWork, connectedFolders: boot?.connectedFolders ?? [] });
      if (next) setUpdateStatus(next);
    } catch (caught) { setError(errorText(caught)); }
  }

  useEffect(() => {
    if (!boot || !error) return;
    showToast({ text: error, tone: "error" });
    setError(null);
  }, [error, boot]);
  if (!boot || (fixtureRequested && !fixture) || !openLocationTaken) return <div className={`app-shell${showDesktopTitleBar ? " desktop-chrome-shell" : ""}`} data-theme={theme}>{showDesktopTitleBar ? <DesktopTitleBar /> : null}<AmpleFileLoadingState message={error ?? "Loading your Connected Folders and Workers."} action={error ? <button className="ui-control" type="button" onClick={() => { setError(null); void refreshBootstrap(); }}>Try Again</button> : undefined} /></div>;

  return <div className={`app-shell${showDesktopTitleBar ? " desktop-chrome-shell" : ""} layout-file-manager`} data-theme={theme}>
    {showDesktopTitleBar ? <DesktopTitleBar /> : null}
    <ConnectedFolderAppearanceProvider palette={appearance.preferences.palette}><FileManagerView
      tour={tourStep && !settingsDestination && !createConnectedFolderOpen && !connectAiOpen ? { step: tourStep, advance: setTourStep, finish: finishTour, aiConnected } : undefined}
      onConnectSampleFolder={connectSampleFolder}
      connectedFolder={activeConnectedFolder} connectedFolders={boot.connectedFolders} appearance={boot.appearance} agent={boot.agent} desktopAction={desktopAction} fixture={fixture} modelConfigurationRevision={modelConfigurationRevision} onSwitchConnectedFolder={(connectedFolder) => setActiveConnectedFolderId(connectedFolder.id)} openLocationRequest={openLocationReady} onOpenedLocation={(id) => setOpenLocationRequest((current) => current?.id === id ? null : current)} onOpenSettings={openSettings} updateStatus={updateStatus} onUpdateAction={() => void runUpdateAction()} onRefreshBootstrap={refreshBootstrap} onCreateConnectedFolder={() => setCreateConnectedFolderOpen(true)} onOpenFolder={() => void openFolder()} setUpOffers={fixture ? (fixtureSetUpOffer ? [fixture.activeConnectedFolderId] : []) : setUpOffers} newSetUpOffers={newSetUpOffers} onOfferSetUp={offerSetUp} onCloseSetUpOffer={fixture ? () => setFixtureSetUpOffer(false) : closeSetUpOffer} onError={setError} /></ConnectedFolderAppearanceProvider>
    {createConnectedFolderOpen ? <CreateConnectedFolderModal onClose={() => setCreateConnectedFolderOpen(false)} onCreate={createConnectedFolder} /> : null}
    {connectAiOpen ? <ConnectAiDialog fixtureMode={Boolean(fixture)} onClose={() => { finishConnectAi(false); setConnectAiOpen(false); }} onConnected={() => { aiConnected(); finishConnectAi(true); }} /> : null}
    {settingsDestination ? <ConnectedFolderAppearanceProvider palette={appearance.preferences.palette}><DesktopSettingsModal onTakeTour={() => { setSettingsDestination(null); setTourStep("opening"); }} connectedFolders={boot.connectedFolders} folderAppearance={boot.appearance} fixture={fixture} appearance={appearance} onCustomizeConnectedFolder={(connectedFolderId) => { setSettingsDestination(null); setDesktopAction({ id: Date.now(), command: "customize-connected-folder", connectedFolderId, onBack: () => openSettings("appearance") }); }} connectedFolder={activeConnectedFolder} fixtureMode={Boolean(fixture)} destination={settingsDestination} updateStatus={updateStatus} updateReadFailure={updateReadError ? { message: updateReadError, retry: () => retryUpdateRead(n => n + 1) } : undefined} onUpdateAction={() => void runUpdateAction()} onClose={closeSettings} /></ConnectedFolderAppearanceProvider> : null}
    <ConfirmDialogHost /><ToastHost />
  </div>;
}

function useScrollbarActivity() {
  useEffect(() => {
    if (isMacOS()) return;
    const activeClass = "scrollbars-active";
    const nearClass = "scrollbar-near";
    let timer: number | null = null;
    let nearElement: HTMLElement | null = null;
    const clearTimer = () => { if (timer !== null) window.clearTimeout(timer); timer = null; };
    const active = () => {
      document.body.classList.add(activeClass);
      clearTimer();
      timer = window.setTimeout(() => { document.body.classList.remove(activeClass); timer = null; }, 900);
    };
    const scrollableAncestorFrom = (target: EventTarget | null) => {
      let node = target instanceof Element ? target : null;
      while (node && node !== document.body) {
        if (node instanceof HTMLElement) {
          const style = window.getComputedStyle(node);
          const scrollsY = node.scrollHeight > node.clientHeight && /(auto|scroll|overlay)/.test(style.overflowY);
          const scrollsX = node.scrollWidth > node.clientWidth && /(auto|scroll|overlay)/.test(style.overflowX);
          if (scrollsY || scrollsX) return node;
        }
        node = node.parentElement;
      }
      return null;
    };
    const setNearElement = (next: HTMLElement | null) => {
      if (nearElement === next) return;
      nearElement?.classList.remove(nearClass);
      nearElement = next;
      nearElement?.classList.add(nearClass);
    };
    const pointerMove = (event: PointerEvent) => {
      const scrollable = scrollableAncestorFrom(event.target);
      if (!scrollable) return setNearElement(null);
      const rect = scrollable.getBoundingClientRect();
      const threshold = 24;
      const nearVertical = scrollable.scrollHeight > scrollable.clientHeight && event.clientX >= rect.right - threshold && event.clientX <= rect.right + 2;
      const nearHorizontal = scrollable.scrollWidth > scrollable.clientWidth && event.clientY >= rect.bottom - threshold && event.clientY <= rect.bottom + 2;
      setNearElement(nearVertical || nearHorizontal ? scrollable : null);
    };
    const pointerLeave = () => setNearElement(null);
    document.addEventListener("scroll", active, true);
    document.addEventListener("wheel", active, { passive: true, capture: true });
    document.addEventListener("pointermove", pointerMove, { passive: true, capture: true });
    document.addEventListener("pointerleave", pointerLeave, true);
    return () => {
      clearTimer();
      document.body.classList.remove(activeClass);
      setNearElement(null);
      document.removeEventListener("scroll", active, true);
      document.removeEventListener("wheel", active, true);
      document.removeEventListener("pointermove", pointerMove, true);
      document.removeEventListener("pointerleave", pointerLeave, true);
    };
  }, []);
}
