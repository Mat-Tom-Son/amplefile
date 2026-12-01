/**
 * Which systems llama.cpp's prebuilt binaries run on (docs/index-and-recall.md).
 *
 * `src/shared/index-runtime.json` records, per platform and architecture, the
 * prebuilt package and the oldest system version its binaries declare. The
 * build checks the record against the binaries it ships
 * (scripts/index-runtime-files.cjs), so it cannot drift. A system older than
 * that never tries to load them: the embedder is unavailable with the reason
 * `system-too-old`, and the index ranks by words.
 */

import { release } from "node:os";

import indexRuntime from "../../shared/index-runtime.json" with { type: "json" };

export interface IndexRuntimeRequirement {
  /** The system's name in words: `macOS`, `Linux`, `Windows`. */
  system: string;
  /** The oldest version the binaries run on, or null when none is recorded (not checked). */
  minimumVersion: string | null;
}

/** The prebuilt binaries' requirement on this platform; null when node-llama-cpp has no prebuilt package for it. */
export function indexRuntimeRequirement(platform: string = process.platform, arch: string = process.arch): IndexRuntimeRequirement | null {
  const entry = (indexRuntime.prebuilt as Record<string, { system: string; minimumSystemVersion: string | null } | undefined>)[`${platform}-${arch}`];
  return entry ? { system: entry.system, minimumVersion: entry.minimumSystemVersion } : null;
}

/** This system's version as its maker numbers it (macOS 14.5), or null when unknown. */
export function currentSystemVersion(platform: string = process.platform): string | null {
  if (platform !== "darwin") return null;
  // Electron knows the marketing version; plain Node has the kernel's, which maps to it.
  const electronVersion = (process as unknown as { getSystemVersion?: () => string }).getSystemVersion?.();
  if (electronVersion) return electronVersion;
  const [major = 0, minor = 0] = release().split(".").map(Number);
  // Darwin 20 is macOS 11; from there the major versions move together.
  return major >= 20 ? `${major - 9}.${minor}` : `10.${major - 4}`;
}

export function compareVersions(left: string, right: string): number {
  const a = left.split(".").map((part) => Number.parseInt(part, 10) || 0);
  const b = right.split(".").map((part) => Number.parseInt(part, 10) || 0);
  for (let index = 0; index < Math.max(a.length, b.length); index++) {
    const difference = (a[index] ?? 0) - (b[index] ?? 0);
    if (difference) return Math.sign(difference);
  }
  return 0;
}

/**
 * Whether this system is too old for the prebuilt binaries, and the
 * requirement in words ("macOS 14.0 or later"). Unknown versions and
 * unrecorded requirements are not refused: the worker then tries, and a
 * binary that will not load is reported as `no-runtime`.
 */
export function indexRuntimeSupport(platform: string = process.platform, arch: string = process.arch, version: string | null = currentSystemVersion(platform)): IndexRuntimeSupport {
  const requirement = indexRuntimeRequirement(platform, arch);
  // No prebuilt package at all for this platform: refused up front, never tried.
  if (!requirement) return { tooOld: false, unsupported: true, requirement: null };
  if (!requirement.minimumVersion) return { tooOld: false, requirement: null };
  const words = `${requirement.system} ${requirement.minimumVersion} or later`;
  return { tooOld: version !== null && compareVersions(version, requirement.minimumVersion) < 0, requirement: words };
}

/**
 * `unsupported`: node-llama-cpp ships no prebuilt binary for this platform and
 * architecture (it has no entry in src/shared/index-runtime.json), so nothing
 * is tried. `tooOld`: the system is older than the recorded minimum. A
 * platform with an entry but no recorded minimum is tried, and a binary that
 * will not load there is `no-runtime`.
 */
export interface IndexRuntimeSupport {
  tooOld: boolean;
  unsupported?: boolean;
  requirement: string | null;
}
