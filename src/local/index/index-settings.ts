/**
 * The index's settings (docs/index-and-recall.md): whether it reads text in
 * pictures and scans, on this computer as a whole (Settings → Search) and for
 * each Connected Folder (its Info Details). Machine-local, in one file under
 * the state root, never in a folder; a folder's setting is keyed by its
 * portable Connected Folder id, so it follows the folder when it moves, as
 * its model choice does. The whole-computer setting overrides the folder's.
 */

import { mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

import { ampleFileStateRoot } from "../state-paths.js";

export interface IndexSettings {
  /** Read text in pictures and scanned pages anywhere on this computer. On unless turned off. */
  readPicturesAndScans: boolean;
}

export interface ConnectedFolderIndexSettings {
  /** This folder's own choice. On unless turned off. */
  readPicturesAndScans: boolean;
}

interface SettingsFile {
  readPicturesAndScans?: unknown;
  connectedFolders?: Record<string, { readPicturesAndScans?: unknown }>;
}

function settingsFile(): string {
  return join(ampleFileStateRoot(), "index-settings.json");
}

function readFileSettings(): SettingsFile {
  try {
    const raw = JSON.parse(readFileSync(settingsFile(), "utf8")) as unknown;
    return raw && typeof raw === "object" && !Array.isArray(raw) ? raw as SettingsFile : {};
  } catch {
    return {};
  }
}

function writeFileSettings(settings: SettingsFile): void {
  const file = settingsFile();
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(`${file}.tmp`, `${JSON.stringify(settings, null, 2)}\n`);
  renameSync(`${file}.tmp`, file);
}

/** The whole computer's setting. */
export function readIndexSettings(): IndexSettings {
  return { readPicturesAndScans: readFileSettings().readPicturesAndScans !== false };
}

export function writeIndexSettings(settings: IndexSettings): void {
  writeFileSettings({ ...readFileSettings(), readPicturesAndScans: settings.readPicturesAndScans === true });
}

/** A Connected Folder's own setting, by its portable id. */
export function readConnectedFolderIndexSettings(connectedFolderId: string): ConnectedFolderIndexSettings {
  const entry = readFileSettings().connectedFolders?.[connectedFolderId];
  return { readPicturesAndScans: entry?.readPicturesAndScans !== false };
}

export function writeConnectedFolderIndexSettings(connectedFolderId: string, settings: ConnectedFolderIndexSettings): void {
  const current = readFileSettings();
  const connectedFolders = { ...(current.connectedFolders && typeof current.connectedFolders === "object" ? current.connectedFolders : {}) };
  connectedFolders[connectedFolderId] = { readPicturesAndScans: settings.readPicturesAndScans === true };
  writeFileSettings({ ...current, connectedFolders });
}

/** Forgets a Connected Folder's own setting: it is disconnected or deleted. */
export function removeConnectedFolderIndexSettings(connectedFolderId: string): void {
  const current = readFileSettings();
  if (!current.connectedFolders || !(connectedFolderId in current.connectedFolders)) return;
  const connectedFolders = { ...current.connectedFolders };
  delete connectedFolders[connectedFolderId];
  writeFileSettings({ ...current, connectedFolders });
}

/** Whether a Connected Folder's pictures and scans are read: on for this computer and for the folder. */
export function readsPicturesAndScans(connectedFolderId: string): boolean {
  return readIndexSettings().readPicturesAndScans && readConnectedFolderIndexSettings(connectedFolderId).readPicturesAndScans;
}
