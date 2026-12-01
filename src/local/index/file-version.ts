import type { BigIntStats } from "node:fs";

/** Match Node's fractional milliseconds for display and keep exact file/change identity for freshness. */
export function indexFileVersion(info: BigIntStats) {
  const second = 1_000_000_000n;
  // A POSIX timespec has nonnegative nanoseconds even for dates before 1970.
  const seconds = (info.mtimeNs < 0n ? info.mtimeNs - second + 1n : info.mtimeNs) / second;
  const mtimeMs = Number(seconds) * 1000 + Number(info.mtimeNs - seconds * second) / 1e6;
  return { size: Number(info.size), mtimeMs, identity: [info.dev, info.ino, info.size, info.mtimeNs, info.ctimeNs].join(":") };
}
