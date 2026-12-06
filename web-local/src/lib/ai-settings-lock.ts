import { useSyncExternalStore } from "react";

type AiSettingsSave = { done: Promise<void>; release: () => void };
// An accepted save outlives the Settings window. A reopened form waits for it
// too; this holds no settings or credentials, only who is saving. Settings →
// AI Providers and Customize's Worker section share it, so a save in one never
// races a save in the other.
let saving: AiSettingsSave | null = null;
const listeners = new Set<() => void>();
function subscribe(listener: () => void) { listeners.add(listener); return () => { listeners.delete(listener); }; }

/** Whether an AI settings save is under way anywhere in this window. */
export function useAiSettingsSaveBusy(): boolean {
  return useSyncExternalStore(subscribe, () => saving !== null, () => false);
}

/** True while a save is under way, read outside React. */
export function aiSettingsSaveUnderWay(): boolean { return saving !== null; }

/** Waits for the save under way, if any. */
export function aiSettingsSaveDone(): Promise<void> { return saving?.done ?? Promise.resolve(); }

/** Claims the one save slot; null when another save holds it. The caller calls the result when its save ends. */
export function beginAiSettingsSave(): (() => void) | null {
  if (saving) return null;
  let resolve!: () => void;
  const operation = { done: new Promise<void>((done) => { resolve = done; }), release: () => {} };
  operation.release = () => {
    if (saving !== operation) return;
    saving = null;
    resolve();
    for (const listener of listeners) listener();
  };
  saving = operation;
  for (const listener of listeners) listener();
  return operation.release;
}
