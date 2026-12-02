import assert from "node:assert/strict";
import { SearchPreferences } from "../../src/local/index/preferences.js";

/** These fixtures exercise an index the person has already opted into. */
export function optedInSearch(folderIds: Iterable<string>): SearchPreferences {
  const preferences = new SearchPreferences();
  for (const id of folderIds) preferences.set(id, { mode: "on" });
  return preferences;
}

export async function turnOnFolderSearch(origin: string, id: string): Promise<void> {
  const response = await fetch(`${origin}/api/connected-folders/${id}/index`, {
    method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ mode: "on" }),
  });
  assert.equal(response.status, 200);
  const { index } = await response.json() as { index: { mode: string } };
  assert.equal(index.mode, "on");
}
