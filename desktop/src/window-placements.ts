/**
 * Where each file manager window was on the screen, kept between launches in
 * `window-state.json`. Every window that was open when AmpleFile quit comes
 * back where it was; a window closed while others stayed open is forgotten;
 * the last window closed is kept, so the next one opens where it was. A new
 * window opens a step down and to the right of the window it came from, so
 * two windows never sit exactly on top of each other.
 */
import { randomUUID } from "node:crypto";
import { renameSync, rmSync, writeFileSync } from "node:fs";
import { fitWindowToWorkArea } from "./window-bounds.js";

export interface WindowBounds { x: number; y: number; width: number; height: number }

export interface WindowPlacement extends WindowBounds {
  /** The window's slot (desktop/src/file-manager-windows.ts). */
  slot: number;
  isMaximized: boolean;
}

/** How far a new window is moved from the one it came from, and from any window already there. */
export const windowCascadeStep = 28;
/** At most this many windows are kept and restored. */
export const maximumRestoredWindows = 12;

function placementFrom(value: unknown, fallbackSlot: number): WindowPlacement | null {
  if (typeof value !== "object" || value === null) return null;
  const record = value as Record<string, unknown>;
  const parts = [record.x, record.y, record.width, record.height];
  if (!parts.every((part) => typeof part === "number" && Number.isFinite(part))) return null;
  const slot = typeof record.slot === "number" && Number.isInteger(record.slot) && record.slot >= 1 ? record.slot : fallbackSlot;
  return {
    slot,
    x: Math.round(record.x as number),
    y: Math.round(record.y as number),
    width: Math.max(1, Math.round(record.width as number)),
    height: Math.max(1, Math.round(record.height as number)),
    isMaximized: record.isMaximized === true,
  };
}

/** The saved windows, by slot, from the file's parsed JSON. */
export function parseWindowPlacements(value: unknown): WindowPlacement[] {
  if (typeof value !== "object" || value === null) return [];
  const windows = (value as { windows?: unknown }).windows;
  if (!Array.isArray(windows)) return [];
  const bySlot = new Map<number, WindowPlacement>();
  windows.forEach((entry, index) => {
    const placement = placementFrom(entry, index + 1);
    if (placement && !bySlot.has(placement.slot)) bySlot.set(placement.slot, placement);
  });
  return [...bySlot.values()].sort((a, b) => a.slot - b.slot).slice(0, maximumRestoredWindows);
}

export function writeWindowPlacements(path: string, placements: readonly WindowPlacement[]): void {
  const temporary = `${path}.${randomUUID()}.tmp`;
  try {
    writeFileSync(temporary, serializeWindowPlacements(placements), { flag: "wx", flush: true, mode: 0o600 });
    renameSync(temporary, path);
  } finally { rmSync(temporary, { force: true }); }
}

export function serializeWindowPlacements(placements: readonly WindowPlacement[]): string {
  const windows = [...placements].sort((a, b) => a.slot - b.slot).map(({ slot, x, y, width, height, isMaximized }) => ({ slot, x, y, width, height, isMaximized }));
  return `${JSON.stringify({ windows }, null, 2)}\n`;
}

/** The list with this window's placement saved (replacing what its slot had). */
export function savePlacement(placements: readonly WindowPlacement[], placement: WindowPlacement): WindowPlacement[] {
  return [...placements.filter((entry) => entry.slot !== placement.slot), placement].sort((a, b) => a.slot - b.slot);
}

/**
 * The list once a window closed. A window closed while others stay open is
 * forgotten; the last one keeps its place, so the next window opens there.
 * During Quit nothing is forgotten, so every open window comes back.
 */
export function placementsAfterClose(placements: readonly WindowPlacement[], slot: number, rule: { quitting: boolean; othersOpen: number }): WindowPlacement[] {
  if (rule.quitting || rule.othersOpen <= 0) return [...placements];
  return placements.filter((entry) => entry.slot !== slot);
}

/**
 * Which saved windows to open at launch, or when a window comes back after
 * the last one closed: every saved window, or window 1 at its default place
 * when nothing was saved.
 */
export function placementsToRestore(placements: readonly WindowPlacement[]): WindowPlacement[] {
  return [...placements].sort((a, b) => a.slot - b.slot);
}

/**
 * Bounds for a new window: a step down and right of `from`, moved again while
 * another window already starts there, and kept on the work area (back to its
 * top left when a step would leave it).
 */
export function cascadeBounds(
  from: WindowBounds,
  taken: readonly WindowBounds[],
  workArea: WindowBounds,
  minimum: Pick<WindowBounds, "width" | "height">,
  step = windowCascadeStep,
): WindowBounds {
  const fitted = fitWindowToWorkArea(from, workArea, minimum);
  if (!Number.isFinite(step) || step <= 0) return fitted;
  const maxX = workArea.x + workArea.width - fitted.width;
  const maxY = workArea.y + workArea.height - fitted.height;
  const advance = (value: number, start: number, end: number) => value + step <= end ? value + step : Math.min(start + step, end);
  let { x, y } = fitted;
  // Step along each axis that has room. A full-height window can still move sideways.
  for (let attempt = 0; attempt <= taken.length; attempt += 1) {
    x = advance(x, workArea.x, maxX);
    y = advance(y, workArea.y, maxY);
    if (!taken.some(bounds => Math.abs(bounds.x - x) < step / 2 && Math.abs(bounds.y - y) < step / 2)) return { ...fitted, x, y };
  }
  // A diagonal can wrap back onto itself. Try the rest of the display, including a narrow strip at its edge.
  for (y = workArea.y; ; y = Math.min(y + step, maxY)) {
    for (x = workArea.x; ; x = Math.min(x + step, maxX)) {
      if (!taken.some(bounds => bounds.x === x && bounds.y === y)) return { ...fitted, x, y };
      if (x === maxX) break;
    }
    if (y === maxY) break;
  }
  return fitted;
}

/**
 * Saved windows that would open exactly on top of one opened before them
 * move a step, so every restored window can be seen.
 */
export function separateRestoredPlacements(
  placements: readonly WindowPlacement[],
  workAreaFor: (bounds: WindowBounds) => WindowBounds,
  minimum: Pick<WindowBounds, "width" | "height">,
): WindowPlacement[] {
  const placed: WindowPlacement[] = [];
  for (const placement of placementsToRestore(placements)) {
    const collides = placed.some((other) => other.x === placement.x && other.y === placement.y);
    if (!collides) {
      placed.push(placement);
      continue;
    }
    const bounds = cascadeBounds(placement, placed, workAreaFor(placement), minimum);
    placed.push({ ...placement, ...bounds });
  }
  return placed;
}
