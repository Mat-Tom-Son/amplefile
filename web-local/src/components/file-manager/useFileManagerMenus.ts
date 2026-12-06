import { useState, type MouseEvent } from "react";

import { errorText } from "../../lib/api";
import { nativeConnectedFolderMenuItems } from "../../../../desktop/src/connected-folder-context-menu";
import { nativeTabMenuItems } from "../../../../desktop/src/tab-context-menu";
import { showToast } from "../../ui/feedback";
import { desktopPlatform } from "../../lib/platform";
import type { NativeConnectedFolderMenuRequest } from "../../../../src/shared/desktop-ipc";
import { fileMenuItems } from "../../../../src/shared/file-menu";
import type { ConnectedFolderSummary, TreeEntry } from "../../types";
import { parentPath } from "./file-manager-model";
import type { FileManagerLocation, FileManagerPlace, StandardFolderSummary } from "./file-manager-places";
import { itemMenuCapabilities, selectionMenuCapabilities, type QuickMenuState } from "./file-manager-menus";
import type { PlaceFileBridge } from "./file-manager-view-helpers";

/** What the menus' items do; each is the window's own action, run as if its button or key had been used. */
interface FileManagerMenuActions {
  openEntry: (entry: TreeEntry) => Promise<void>;
  /** Open in New Tab: a folder row, or a sidebar place's top. */
  openEntryInNewTab: (entry: TreeEntry) => void;
  openEntryInNewWindow: (entry: TreeEntry) => void;
  /** Show Package Contents: the window goes inside a Mac package. */
  showPackageContents: (entry: TreeEntry) => Promise<void>;
  openSidebarTab: (target: FileManagerLocation | "recents" | "trash") => void;
  /** Open in New Window, where the desktop can open another window (null elsewhere). */
  openInNewWindow: ((where: FileManagerLocation) => void) | null;
  openLocal: (path: string, action: "reveal" | "open" | "open-native" | "open-with") => Promise<void>;
  openTerminal: (where: FileManagerLocation) => Promise<void>;
  showOriginal: (entry: TreeEntry) => Promise<void>;
  copyPaths: (paths: readonly string[]) => Promise<void>;
  showVersionHistory: ((entry: TreeEntry) => void) | null;
  /** Get Info: the panel, opened at Info for this item (the folder shown, for the background menu). */
  showInfo: (entry: TreeEntry) => void;
  requestNewFolder: (parent: string) => void;
  refresh: () => Promise<unknown>;
  putToWork: (path: string, target?: FileManagerPlace) => Promise<void>;
  requestRename: (entry: TreeEntry | undefined) => void;
  deletePaths: (paths: readonly string[]) => Promise<void>;
  copySelection: (entries?: TreeEntry[]) => Promise<void>;
  cutSelection: (entries?: TreeEntry[]) => Promise<void>;
  pasteInto: (targetPath?: string, mode?: "copy" | "move") => Promise<void>;
  duplicateSelection: (entries?: TreeEntry[]) => Promise<void>;
  compressSelection: (entries?: TreeEntry[]) => Promise<void>;
  extractArchive: (entry: TreeEntry) => Promise<void>;
  groupSelection: (entries?: TreeEntry[]) => Promise<void>;
  canPaste: () => Promise<boolean>;
  // The Action menu and the sidebar's menus.
  customize: (target: ConnectedFolderSummary) => void;
  removeConnectedFolder: (target: ConnectedFolderSummary) => Promise<void>;
  organize: (target: ConnectedFolderSummary) => void;
  removeStandardFolder: (folder: StandardFolderSummary) => Promise<void>;
  createConnectedFolder: () => void;
  connectFolder: () => void;
}

interface FileManagerMenusContext {
  mac: boolean;
  fixtureMode: boolean;
  place: FileManagerPlace;
  location: FileManagerLocation;
  placeName: string;
  bridge: PlaceFileBridge | null;
  selection: readonly string[];
  selected: ReadonlySet<string>;
  byPath: ReadonlyMap<string, TreeEntry>;
  select: (paths: string[]) => void;
  actions: FileManagerMenuActions;
  onError: (message: string | null) => void;
  /** The tab shows a folder, not the Trash or Recents: only then does its background menu stand for that folder. */
  folderShown?: boolean;
}

/**
 * The window's menus: the item menu (src/shared/file-menu.ts), the Action
 * menu, and the sidebar's menus. On the Mac each is the native menu; elsewhere
 * the window draws its own with the same items (FileManagerMenus.tsx).
 */
export function useFileManagerMenus(context: FileManagerMenusContext) {
  const { mac, fixtureMode, place, location, placeName, bridge, selection, selected, byPath, select, actions, onError, folderShown = true } = context;
  const [quickMenu, setQuickMenu] = useState<QuickMenuState | null>(null);
  const desktop = window.ampleFileDesktop;
  const nativePopup = mac && desktop?.connectedFolder?.popupHeaderMenu;
  const terminal = fixtureMode ? mac : Boolean(desktop?.openTerminal);

  /** A small menu at the pointer: the native one on the Mac, the in-window one elsewhere. */
  async function popupMenu(event: MouseEvent<HTMLElement>, menuActions: Partial<NativeConnectedFolderMenuRequest["actions"]>, run: (command: string | null) => void) {
    event.preventDefault();
    event.stopPropagation();
    const anchor = event.currentTarget.getBoundingClientRect();
    const point = event.type === "contextmenu"
      ? { x: Math.round(event.clientX), y: Math.round(event.clientY) }
      : { x: Math.round(anchor.left), y: Math.round(anchor.bottom + 4) };
    const request = { actions: { newChat: false, customize: false, organize: false, reveal: false, manage: false, ...menuActions }, point };
    if (nativePopup) {
      try { run(await nativePopup(request)); }
      catch (caught) { onError(errorText(caught)); }
      return;
    }
    const items = nativeConnectedFolderMenuItems(request, desktopPlatform())
      .map(item => item.type === "separator" ? { command: "-", label: "" } : item);
    setQuickMenu({ ...point, trigger: event.currentTarget, items, run });
  }

  /** Folder tabs use the tab strip's commands from the same menu the desktop presents. */
  async function openTabMenu(event: MouseEvent<HTMLDivElement>, hasOthers: boolean, hasRight: boolean, run: (command: string | null) => void) {
    event.preventDefault();
    event.stopPropagation();
    const point = { x: event.clientX, y: event.clientY };
    const request = { tab: { hasOthers, hasRight, canReopen: false }, point };
    if (mac && desktop?.connectedFolder?.popupTabMenu) {
      try { run(await desktop.connectedFolder.popupTabMenu(request)); }
      catch (caught) { onError(errorText(caught)); }
      return;
    }
    const items = nativeTabMenuItems(request).flatMap(item => {
      if (item.type === "separator") return [{ label: "", command: "-", disabled: false }];
      if (item.type === "item") return [{ label: item.label, command: item.command, disabled: item.enabled === false }];
      return [];
    });
    setQuickMenu({ ...point, trigger: event.currentTarget.querySelector<HTMLButtonElement>('[role="tab"]') ?? event.currentTarget, items, run });
  }

  /** Sidebar places and path segments can open in another tab or window. */
  function openPlaceTabMenu(target: FileManagerLocation | "recents" | "trash", event: MouseEvent<HTMLElement>) {
    void popupMenu(event, { openInNewTab: true, openInNewWindow: typeof target !== "string" && Boolean(actions.openInNewWindow) }, command => {
      if (command === "open-in-new-tab") actions.openSidebarTab(target);
      else if (command === "open-in-new-window" && typeof target !== "string") actions.openInNewWindow?.(target);
    });
  }

  /** Right-clicking a Standard Folder: Show in Finder, Connect This Folder, and Remove from Sidebar for one added with +. */
  function openStandardFolderMenu(folder: StandardFolderSummary, event: MouseEvent<HTMLElement>) {
    const target: FileManagerPlace = { kind: "standard", id: folder.id };
    void popupMenu(event, { openInNewTab: true, openInNewWindow: Boolean(actions.openInNewWindow), ...(terminal ? { openTerminal: true } : {}), reveal: Boolean(desktop?.standardFolder?.openPath || fixtureMode && mac), putToWork: true, removeFromSidebar: Boolean(folder.added) }, (command) => {
      if (command === "open-in-new-tab") actions.openSidebarTab({ place: target, path: "" });
      else if (command === "open-in-new-window") actions.openInNewWindow?.({ place: target, path: "" });
      else if (command === "open-terminal") void actions.openTerminal({ place: target, path: "" });
      else if (command === "reveal") {
        if (fixtureMode) showToast({ text: "Show in Finder is unavailable in the preview", tone: "info" });
        else void desktop?.standardFolder?.openPath(folder.id, "", "reveal").catch(caught => onError(errorText(caught)));
      }
      else if (command === "put-to-work") void actions.putToWork("", target);
      else if (command === "remove-from-sidebar") void actions.removeStandardFolder(folder);
    });
  }

  /** The + beside Connected Folders: New Connected Folder or Connect Folder. */
  function openAddConnectedFolderMenu(event: MouseEvent<HTMLElement>) {
    void popupMenu(event, { createConnectedFolder: true, useExistingFolder: true }, (command) => {
      if (command === "create-connected-folder") actions.createConnectedFolder();
      else if (command === "use-existing-folder") actions.connectFolder();
    });
  }

  /**
   * Finder's Action menu (the toolbar's ⋯, and right-clicking a Connected Folder in
   * the sidebar): the Connected Folder's own commands. From the
   * sidebar it starts with Open in New Tab.
   */
  function openActionMenu(target: ConnectedFolderSummary, event: MouseEvent<HTMLElement>, options: { sidebar?: boolean } = {}) {
    const sidebar = Boolean(options.sidebar);
    const newWindow = sidebar && Boolean(actions.openInNewWindow);
    const removeDeletes = target.location.storage === "managed";
    void popupMenu(event, {
      ...(sidebar ? { openInNewTab: true, openInNewWindow: newWindow, ...(terminal ? { openTerminal: true } : {}) } : {}),
      customize: true, organize: !fixtureMode || !nativePopup, reveal: Boolean(desktop?.connectedFolder?.revealFolder || fixtureMode && mac), remove: true, removeDeletes,
    }, command => runActionCommand(command, target));
  }

  function runActionCommand(command: string | null, target: ConnectedFolderSummary) {
    if (command === "open-in-new-tab") actions.openSidebarTab({ place: { kind: "connected-folder", id: target.id }, path: "" });
    else if (command === "open-in-new-window") actions.openInNewWindow?.({ place: { kind: "connected-folder", id: target.id }, path: "" });
    else if (command === "open-terminal") void actions.openTerminal({ place: { kind: "connected-folder", id: target.id }, path: "" });
    else if (command === "customize") actions.customize(target);
    else if (command === "remove-connected-folder") void actions.removeConnectedFolder(target);
    else if (command === "organize") actions.organize(target);
    else if (command === "reveal") {
      if (fixtureMode) { showToast({ text: "Show in Finder is unavailable in the preview", tone: "info" }); return; }
      void desktop?.connectedFolder?.revealFolder(target.id).catch(caught => onError(errorText(caught)));
    }
  }

  /**
   * The item menu (src/shared/file-menu.ts): the native menu on the Mac, the
   * window's own menu elsewhere, with the same items. A link offers Open and
   * Show Original, which reach what it points to, and the ordinary actions,
   * which act on the link itself.
   */
  async function openContextMenu(entry: TreeEntry | null, event: MouseEvent<HTMLElement>) {
    event.preventDefault();
    event.stopPropagation();
    if (!folderShown) return;
    const trigger = event.currentTarget;
    let paths = [...selection];
    if (entry && !selected.has(entry.path)) { paths = [entry.path]; select(paths); }
    if (!entry) { paths = []; select([]); }
    const point = { x: Math.round(event.clientX), y: Math.round(event.clientY) };
    const target: TreeEntry = entry ?? { name: location.path.split("/").pop() || placeName, path: location.path, kind: "folder" };
    const several = entry && paths.length > 1 ? paths.map((path) => byPath.get(path)).filter((item): item is TreeEntry => Boolean(item)) : null;
    const owner = place.kind === "standard" ? { connectedFolderId: "", standardFolderId: place.id } : { connectedFolderId: place.id };
    const capabilities = several ? selectionMenuCapabilities(several) : { ...itemMenuCapabilities(target, Boolean(entry), { place, fixtureMode, canPaste: target.kind === "folder" && !target.link && await actions.canPaste(), newWindow: Boolean(actions.openInNewWindow) }), ...(terminal && folderShown ? { terminal: true } : {}) };
    const selectionCounts = several ? { files: several.filter((item) => item.kind === "file").length, folders: several.filter((item) => item.kind === "folder").length } : null;
    const run = (command: string | null) => several ? runSelectionCommand(command, several) : runMenuCommand(command, target);
    const popupFileMenu = window.ampleFileDesktop?.connectedFolder.popupFileMenu;
    if (mac && popupFileMenu) {
      try {
        const command = await popupFileMenu({ ...owner, path: target.path, kind: target.kind, capabilities, ...(selectionCounts ? { selection: selectionCounts } : {}), point });
        await run(command);
      } catch (caught) { onError(errorText(caught)); }
      return;
    }
    const items = fileMenuItems({
      ...(place.kind === "standard" ? { standardFolderId: place.id } : {}),
      path: target.path,
      kind: target.kind,
      capabilities,
      ...(selectionCounts ? { selection: selectionCounts } : {}),
    }, desktopPlatform() ?? "browser")
      // Open With needs the desktop's app chooser.
      .filter((item) => item.type === "separator" || item.command !== "open-with" || (!fixtureMode && Boolean(bridge?.openWith)))
      .map((item) => item.type === "separator" ? { label: "", command: "-" } : { label: item.label, command: item.command });
    setQuickMenu({
      ...point,
      trigger,
      items,
      run: (command) => { void run(command); },
    });
  }

  async function runSelectionCommand(command: string | null, several: readonly TreeEntry[]) {
    if (command === "copy-path") await actions.copyPaths(several.map((item) => item.path));
    else if (command === "delete") await actions.deletePaths(several.map((item) => item.path));
    else if (command === "copy") await actions.copySelection([...several]);
    else if (command === "cut") await actions.cutSelection([...several]);
    else if (command === "duplicate") await actions.duplicateSelection([...several]);
    else if (command === "compress") await actions.compressSelection([...several]);
    else if (command === "new-folder-with-selection") await actions.groupSelection([...several]);
  }

  async function runMenuCommand(command: string | null, target: TreeEntry) {
    if (command === "open") await actions.openEntry(target);
    else if (command === "open-in-new-tab") actions.openEntryInNewTab(target);
    else if (command === "open-in-new-window") actions.openEntryInNewWindow(target);
    else if (command === "open-with") await actions.openLocal(target.path, "open-with");
    else if (command === "open-terminal") await actions.openTerminal({ place, path: target.path });
    else if (command === "show-package-contents") await actions.showPackageContents(target);
    else if (command === "reveal") await actions.openLocal(target.path, "reveal");
    else if (command === "show-original") await actions.showOriginal(target);
    else if (command === "copy-path") await actions.copyPaths([target.path]);
    else if (command === "version-history" && actions.showVersionHistory) actions.showVersionHistory(target);
    else if (command === "get-info") actions.showInfo(target);
    else if (command === "new-folder") actions.requestNewFolder(target.kind === "folder" ? target.path : parentPath(target.path));
    else if (command === "refresh") await actions.refresh();
    else if (command === "give-worker") await actions.putToWork(target.path);
    else if (command === "rename") actions.requestRename(target);
    else if (command === "delete") await actions.deletePaths([target.path]);
    else if (command === "copy") await actions.copySelection([target]);
    else if (command === "cut") await actions.cutSelection([target]);
    else if (command === "paste") await actions.pasteInto(target.kind === "folder" && !target.link && !target.package ? target.path : parentPath(target.path));
    else if (command === "duplicate") await actions.duplicateSelection([target]);
    else if (command === "compress") await actions.compressSelection([target]);
    else if (command === "extract") await actions.extractArchive(target);
    else if (command === "new-folder-with-selection") await actions.groupSelection([target]);
  }

  return { quickMenu, showMenu: setQuickMenu, closeMenu: () => setQuickMenu(null), openStandardFolderMenu, openAddConnectedFolderMenu, openActionMenu, openContextMenu, openPlaceTabMenu, openTabMenu };
}
