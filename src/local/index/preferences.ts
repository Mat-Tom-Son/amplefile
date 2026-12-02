import { randomUUID } from "node:crypto";
import { readFileSync, renameSync, writeFileSync } from "node:fs";

import { ampleFileAgentScopeId } from "../state-paths.js";

export type FolderSearchMode = "on" | "paused" | "off";
export interface FolderSearchPreference { mode: FolderSearchMode; pictures: boolean; dirty: boolean }
const folderDefault: FolderSearchPreference = { mode: "off", pictures: true, dirty: false };
const agentDefault: FolderSearchPreference = { mode: "on", pictures: true, dirty: false };

function defaultPreference(id: string): FolderSearchPreference {
  return id === ampleFileAgentScopeId ? agentDefault : folderDefault;
}

/** One writer in the local API. Preferences follow the portable ID on this computer. */
export class SearchPreferences {
  #folders = new Map<string, FolderSearchPreference>();
  constructor(private readonly file?: string) {
    if (!file) return;
    try {
      const saved = JSON.parse(readFileSync(file, "utf8"));
      const legacy = saved?.version !== 2;
      for (const [id, value] of Object.entries<Partial<FolderSearchPreference>>((legacy ? saved : saved.folders) ?? {})) {
        if (!value || (value.mode !== "on" && value.mode !== "off" && value.mode !== "paused")) continue;
        // In the old format even a background watcher could write an "on" row
        // just to mark it dirty. Only a person could pause or change picture reading.
        if (legacy && id !== ampleFileAgentScopeId && value.mode === "on" && value.pictures !== false && value.dirty === true) continue;
        this.#folders.set(id, { mode: value.mode, pictures: value.pictures !== false, dirty: value.dirty === true });
      }
    } catch (error) { if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error; }
  }
  get(id: string): FolderSearchPreference { return this.#folders.get(id) ?? defaultPreference(id); }
  set(id: string, update: Partial<FolderSearchPreference>) {
    const before = this.get(id);
    const next = { ...before, ...update };
    if (next.mode === before.mode && next.pictures === before.pictures && next.dirty === before.dirty) return;
    const folders = new Map(this.#folders);
    if (next.mode === defaultPreference(id).mode && next.pictures && !next.dirty) folders.delete(id);
    else folders.set(id, next);
    if (this.file) {
      const temporary = this.file + "." + randomUUID() + ".tmp";
      writeFileSync(temporary, JSON.stringify({ version: 2, folders: Object.fromEntries(folders) }), { mode: 0o600 });
      renameSync(temporary, this.file);
    }
    this.#folders = folders;
  }
}
