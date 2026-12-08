// Regenerate the frozen contract from the release tag without building or
// changing the release checkout. Run with Node 24.
import { execFileSync } from "node:child_process";
import { stripTypeScriptTypes } from "node:module";
import { writeFileSync } from "node:fs";
import { runInNewContext } from "node:vm";

const release = process.argv[2];
if (!release) throw new Error("Pass the path to the read-only AmpleFile reference checkout");
const read = (path) => execFileSync("git", ["-C", release, "show", `linux-0.4.1:${path}`], { encoding: "utf8" });
const view = "web-local/src/components/file-manager/";
const openContext = read(view + "useFileManagerMenus.ts");
const fileWindow = read(view + "FileManagerView.tsx");
const trash = read(view + "TrashView.tsx");
if (!openContext.includes("if (!folderShown) return;") ||
    !fileWindow.includes('folderShown: activeTab.view === "folder" && !searchMode') ||
    !fileWindow.includes('showingRecents ? <FileResultList kind="recent"') ||
    /onContextMenu|openContextMenu/.test(trash)) {
  throw new Error("Check the Recents and Trash context-menu entry points in the reference");
}

function functionSource(source, name) {
  const match = source.match(new RegExp(`^function ${name}\\([^]*?^}`, "m"));
  if (!match) throw new Error(`Missing function ${name}`);
  return match[0];
}

const sources = [
  read("src/shared/file-selection.ts"),
  read("src/shared/file-menu.ts"),
  read(view + "file-manager-menus.ts"),
  functionSource(read("web-local/src/lib/file-actions.ts"), "canOpenDirectly"),
  read("web-local/src/lib/tree.ts").match(/^export function fileExtension\([^]*?^}/m)[0],
];
const ts = sources.join("\n").replace(/^import .*;\n/gm, "").replace(/^export /gm, "");
const { fileMenuItems, itemMenuCapabilities, selectionMenuCapabilities } = runInNewContext(
  stripTypeScriptTypes(ts) + "\n({ fileMenuItems, itemMenuCapabilities, selectionMenuCapabilities })",
);

const requests = [
  ["ordinary text file", { kind: "file", name: "Notes.txt" }],
  ["Word file with History", { kind: "file", name: "Brief.DOCX", connected: true }],
  ["Excel file", { kind: "file", name: "Sheet.csv" }],
  ["PowerPoint file", { kind: "file", name: "Slides.pptx" }],
  ["archive", { kind: "file", name: "Archive.tar.gz", connected: true }],
  ["file without direct open", { kind: "file", name: "Data.bin" }],
  ["plain folder with no file clipboard", { kind: "folder", name: "New Project", connect: true }],
  ["subfolder with files on the clipboard", { kind: "folder", name: "Archive", connected: true, paste: true, connect: true }],
  ["nested Connected Folder", { kind: "folder", name: "External Project", locked: true, connected: true, paste: true }],
  ["file link", { kind: "file-link", name: "Link to Notes" }],
  ["folder link", { kind: "folder-link", name: "Link to Project", connected: true }],
  ["broken link", { kind: "broken-link", name: "Unavailable", connected: true }],
  ["three selected files", { kind: "file", name: "Notes.txt", selection: { files: 3, folders: 0 }, connected: true }],
  ["two files in an ordinary folder", { kind: "file", name: "Notes.txt", selection: { files: 2, folders: 0 } }],
  ["folder and broken link in an ordinary folder", { kind: "folder", name: "Archive", selection: { files: 1, folders: 1 } }],
  ["two selected folders including a folder link", { kind: "folder-link", name: "Link to Project", selection: { files: 0, folders: 2 }, connected: true }],
  ["mixed selection", { kind: "folder", name: "New Project", selection: { files: 1, folders: 2 }, connected: true }],
  ["folders only in a Connected Folder", { kind: "folder", name: "Projects", selection: { files: 0, folders: 3 }, connected: true }],
  ["folders only in an ordinary folder", { kind: "folder", name: "Projects", selection: { files: 0, folders: 2 } }],
  ["folder without a file clipboard in a Connected Folder", { kind: "folder", name: "Subfolder", connected: true, connect: true }],
  ["ordinary tar archive", { kind: "file", name: "Archive.tar" }],
  ["selection containing a nested Connected Folder", { kind: "folder", name: "External Project", selection: { files: 2, folders: 1 }, locked: true, connected: true }],
  ["ordinary folder background", { context: "background", kind: "folder", name: "", paste: true, connect: true }],
  ["Connected Folder root background", { context: "background", kind: "folder", name: "", connected: true }],
  ["background of a folder inside a Connected Folder", { context: "background", kind: "folder", name: "Subfolder", connected: true, connect: true }],
  ["Recents", { context: "recents", kind: "file", name: "Notes.txt" }],
  ["Trash", { context: "trash", kind: "file", name: "Notes.txt" }],
];

const table = requests.map(([name, supplied]) => {
  const request = { context: "item", ...supplied };
  if (["recents", "trash"].includes(request.context)) return { name, request, expected: [] };

  const kind = ["folder", "folder-link"].includes(request.kind) ? "folder" : "file";
  const link = {
    "file-link": "file",
    "folder-link": "folder",
    "broken-link": "missing",
  }[request.kind];
  const entry = {
    kind, name: request.name, path: request.name, nestedFolder: request.locked,
    ...(link ? { link: { target: link } } : {}),
  };
  const capabilities = request.selection
    ? selectionMenuCapabilities([entry])
    : {
        ...itemMenuCapabilities(entry, request.context === "item", {
          place: { kind: request.connected ? "connected-folder" : "standard" },
          fixtureMode: false,
          canPaste: Boolean(request.paste),
          newWindow: true,
        }),
        terminal: true,
      };
  const expected = fileMenuItems({
    path: entry.path, kind, capabilities, selection: request.selection,
    ...(request.connected ? {} : { standardFolderId: "computer" }),
  }, "linux").map(({ icon, ...entry }) => entry);
  return { name, request, expected };
});
writeFileSync(new URL("menu-contract.json", import.meta.url), JSON.stringify(table, null, 2) + "\n");

// The tagged Electron roles supply these captions and default accelerators on
// Linux. Check the order and overrides against the tagged application menu.
const editRoles = {
  undo: ["Undo", "Ctrl+Z"],
  redo: ["Redo", "Ctrl+Shift+Z"],
  cut: ["Cut", "Ctrl+X"],
  copy: ["Copy", "Ctrl+C"],
  paste: ["Paste", "Ctrl+V"],
  pasteAndMatchStyle: ["Paste and Match Style", ""],
  delete: ["Delete", ""],
  selectAll: ["Select All", "Ctrl+A"],
};
const buildMenu = functionSource(read("desktop/src/main.ts"), "buildApplicationSubmenuTemplate");
const edit = runInNewContext(
  stripTypeScriptTypes(buildMenu) + '\nbuildApplicationSubmenuTemplate("edit", {})',
  { process: { platform: "linux" }, macEditMenuAdditions: () => [] },
).map(item => {
  if (item.type === "separator") return null;
  const [label, shortcut] = editRoles[item.role];
  return [label, item.accelerator === "Shift+Control+V" ? "Ctrl+Shift+V" : shortcut];
});
writeFileSync(new URL("edit-menu-contract.json", import.meta.url), JSON.stringify(edit, null, 2) + "\n");

// The folder tab entry point always disables Reopen Closed Tab. The Browser
// has its own recently closed tabs and does not use this request.
if (!openContext.includes("hasOthers, hasRight, canReopen: false")) {
  throw new Error("Check the release folder tab menu flags");
}
const tabItems = read("desktop/src/tab-context-menu.ts")
  .match(/^export function nativeTabMenuItems\([^]*?^}/m)[0];
const tabMenu = runInNewContext(stripTypeScriptTypes(tabItems.replace(/^export /, "")) + "\nnativeTabMenuItems");
const tabs = [[false, false], [true, false], [true, true]].map(([hasOthers, hasRight]) => ({
  hasOthers, hasRight, expected: tabMenu({ tab: { hasOthers, hasRight, canReopen: false } }),
}));
writeFileSync(new URL("tab-menu-contract.json", import.meta.url), JSON.stringify(tabs, null, 2) + "\n");

// A mounted drive uses the same released place-navigation menu as a folder
// segment. Check that the drive row still routes its context menu there.
if (!fileWindow.includes("onPlaceTabMenu={menus.openPlaceTabMenu}") ||
    !read(view + "FileManagerSidebar.tsx").includes("openProps={(row) => newTabProps(row.location,") ||
    !openContext.includes('openInNewTab: true, openInNewWindow: typeof target !== "string"')) {
  throw new Error("Check the release drive navigation menu entry point");
}
const placeItems = functionSource(
  read("desktop/src/connected-folder-context-menu.ts").replace(/^export /gm, ""),
  "nativeConnectedFolderMenuItems",
);
const placeMenu = runInNewContext(stripTypeScriptTypes(placeItems) + "\nnativeConnectedFolderMenuItems");
const drive = placeMenu({ actions: { manage: false, openInNewTab: true, openInNewWindow: true } }, "linux");
writeFileSync(new URL("drive-menu-contract.json", import.meta.url), JSON.stringify(drive.map(item => item.label), null, 2) + "\n");
