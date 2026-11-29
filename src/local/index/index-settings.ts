/**
 * A Connected Folder's index settings (docs/index-and-recall.md): whether
 * the index reads text in its pictures and scans. Machine-local, beside the
 * folder's index (never in the folder), and kept when the index database is
 * rebuilt; removed with the index when the folder is disconnected.
 */

import { mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { connectedFolderIndexDir } from "./store.js";

export interface ConnectedFolderIndexSettings {
  /** Read text in pictures and in PDF pages without a text layer (text recognition). On unless turned off. */
  readPicturesAndScans: boolean;
}

const defaults: ConnectedFolderIndexSettings = Object.freeze({ readPicturesAndScans: true });

function settingsFile(connectedFolderRoot: string): string {
  return join(connectedFolderIndexDir(connectedFolderRoot), "settings.json");
}

export function readConnectedFolderIndexSettings(connectedFolderRoot: string): ConnectedFolderIndexSettings {
  try {
    const raw = JSON.parse(readFileSync(settingsFile(connectedFolderRoot), "utf8")) as Partial<ConnectedFolderIndexSettings>;
    return { readPicturesAndScans: raw.readPicturesAndScans !== false };
  } catch {
    return { ...defaults };
  }
}

export function writeConnectedFolderIndexSettings(connectedFolderRoot: string, settings: ConnectedFolderIndexSettings): void {
  const file = settingsFile(connectedFolderRoot);
  mkdirSync(connectedFolderIndexDir(connectedFolderRoot), { recursive: true });
  writeFileSync(`${file}.tmp`, `${JSON.stringify({ readPicturesAndScans: settings.readPicturesAndScans === true })}\n`);
  renameSync(`${file}.tmp`, file);
}
