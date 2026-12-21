import { createHash } from "node:crypto";
import yaml from "js-yaml";
import { existsSync, readFileSync, realpathSync } from "node:fs";
import { join, resolve } from "node:path";
import { loadEnvFile } from "node:process";
import { fileURLToPath } from "node:url";
import feedModule from "./mac-release-feed.cjs";
import metadataModule from "./mac-update-metadata.cjs";

const { macReleaseRepository } = feedModule;

/**
 * Read a public feed the way an installed copy does: anonymously, through
 * github.com rather than the API, in the order electron-updater's GitHub
 * provider uses when prereleases are not allowed.
 *
 * 1. `releases.atom` must list at least one entry. It lists tags as well as
 *    releases, so this only fails for a repository with neither.
 * 2. `releases/latest`, asked for JSON, names the release GitHub marks
 *    latest. A repository whose releases are all prereleases or drafts has
 *    none, and the updater reports that no version is published.
 * 3. `latest-mac.yml` is downloaded from that release. A latest release
 *    without it (one that is not a Mac release) is an update-check error.
 */
export async function readPublicUpdateFeed({ feed, fetch = globalThis.fetch }) {
  const base = `https://github.com/${feed.owner}/${feed.repo}/releases`;
  const atom = await request(fetch, `${base}.atom`, "application/xml, application/atom+xml, text/xml, */*");
  if (!/<entry[\s>]/.test(atom)) throw new Error(`${feed.slug} has no releases or tags: an installed copy reports that no version is published.`);

  let tag;
  try {
    tag = JSON.parse(await request(fetch, `${base}/latest`, "application/json")).tag_name;
  } catch {
    tag = undefined;
  }
  if (typeof tag !== "string" || !tag) {
    throw new Error(
      `${feed.slug} has no latest release (prereleases and drafts do not count): an installed copy reports that no version is published.`,
    );
  }

  let contents;
  try {
    contents = await request(fetch, `${base}/download/${tag}/latest-mac.yml`, "*/*", true);
  } catch (error) {
    throw new Error(`${feed.slug} serves ${tag} as its latest release, and it has no latest-mac.yml: an installed copy fails its update check. ${error.message}`);
  }
  const update = yaml.load(contents.toString("utf8"), { schema: yaml.JSON_SCHEMA });
  const { version, path } = update ?? {};
  if (typeof version !== "string" || !version || typeof path !== "string" || !path) {
    throw new Error(`latest-mac.yml in ${feed.slug} ${tag} names no version or update archive.`);
  }
  return {
    feed: feed.slug, tag, version, path, downloadUrl: `${base}/download/${tag}/${path.replace(/ /g, "-")}`,
    metadata: { update, bytes: contents.length, sha256: createHash("sha256").update(contents).digest("hex") },
  };
}

// The native manifest pins the published YAML and both archive sizes.
// Match what was actually served, then validate the Electron download choices.
function verifyPublishedMetadata(manifest, metadata, zip) {
  const artifact = (name) => {
    const entries = manifest.artifacts.filter(item => item.name === name);
    if (entries.length !== 1 || !Number.isSafeInteger(entries[0].bytes) || entries[0].bytes <= 0) {
      throw new Error(`The release manifest needs one complete ${name} entry.`);
    }
    return entries[0];
  };
  const yamlEntry = artifact("latest-mac.yml");
  if (metadata?.sha256 !== yamlEntry.sha256 || metadata?.bytes !== yamlEntry.bytes) {
    throw new Error("The served latest-mac.yml does not match the release manifest.");
  }
  const archive = ({ name, bytes }) => {
    const sha512 = metadata.update.files?.find?.(item => item?.url === name)?.sha512;
    if (typeof sha512 !== "string" || !/^[A-Za-z0-9+/]{86}==$/.test(sha512)) {
      throw new Error(`latest-mac.yml has no valid SHA-512 for ${name}.`);
    }
    return { url: name, size: bytes, sha512 };
  };
  metadataModule.verifyMacUpdateMetadata(metadata.update, {
    version: manifest.version, zip: archive(zip), dmg: archive(artifact(zip.name.replace(/\.zip$/, ".dmg"))),
    releaseBuild: true, minimum: metadataModule.nativeMinimumMacVersion,
  });
}

// Check the unversioned endpoint used by the Rust app separately. GitHub's
// latest pointer and Electron's tag-specific metadata must describe one ZIP.
export async function readNativeUpdateFeed({ feed, served, productName, requireNative = false, fetch = globalThis.fetch }) {
  const base = `https://github.com/${feed.owner}/${feed.repo}/releases`;
  const manifest = JSON.parse(await request(fetch, `${base}/latest/download/${productName}-mac-release-manifest.json`, "*/*"));
  const { version, runtime, minimumSystemVersion } = manifest;
  const name = `${productName}-${version}-mac-arm64.zip`;
  const zips = manifest.artifacts?.filter?.(artifact => artifact.name?.endsWith(".zip"));
  if (manifest.productName !== productName || manifest.unsignedSmokeBuild !== false
    || manifest.platform !== "darwin" || manifest.arch !== "arm64"
    || manifest.feed?.owner !== feed.owner || manifest.feed?.repo !== feed.repo
    || !/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version)
    || version !== served.version || served.tag !== `v${version}` || served.path !== name
    || zips?.length !== 1 || zips[0].name !== name || !Number.isSafeInteger(zips[0].bytes)
    || zips[0].bytes <= 0 || !/^[a-f0-9]{64}$/.test(zips[0].sha256)) {
    throw new Error("The native release manifest and installed Mac update feed disagree.");
  }
  if (!requireNative && runtime === undefined && minimumSystemVersion === undefined) return { runtime: "electron", archive: zips[0] };
  if (runtime !== "rust" || minimumSystemVersion !== metadataModule.nativeMinimumMacVersion.macOS) {
    throw new Error("The Mac release has the wrong runtime or minimum OS.");
  }
  verifyPublishedMetadata(manifest, served.metadata, zips[0]);
  return { runtime, minimumSystemVersion, archive: zips[0] };
}

async function request(fetch, url, accept, binary = false) {
  const response = await fetch(url, { headers: { Accept: accept }, redirect: "follow", signal: AbortSignal.timeout(30_000) });
  if (!response.ok) throw new Error(`${url} answered ${response.status}.`);
  return binary ? Buffer.from(await response.arrayBuffer()) : response.text();
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
  for (const filename of [".env", ".env.macos.local"]) {
    const path = join(rootDir, filename);
    if (existsSync(path)) loadEnvFile(path);
  }
  const identity = JSON.parse(readFileSync(join(rootDir, "src", "shared", "product-identity.json"), "utf8"));
  const feed = macReleaseRepository(identity);
  const expectedVersion = argument("--version");
  try {
    if (process.argv.includes("--version") && !expectedVersion) throw new Error("Supply a version after --version.");
    const served = await readPublicUpdateFeed({ feed });
    if (expectedVersion && served.version !== expectedVersion) {
      throw new Error(`${served.feed} offers ${served.version} (${served.tag}); expected ${expectedVersion}.`);
    }
    const checkout = JSON.parse(readFileSync(join(rootDir, "package.json"), "utf8"));
    // A prior installed Electron release remains inspectable. A release of
    // this checkout must explicitly identify the Rust runtime and OS floor.
    const release = await readNativeUpdateFeed({
      feed, served, productName: identity.productName, requireNative: served.version === checkout.version,
    });
    console.log(`${served.feed} offers ${identity.productName} ${served.version} from ${served.tag}.`);
    console.log(`Update archive: ${served.downloadUrl}`);
    console.log(`The ${release.runtime} release manifest names the same ZIP (${release.archive.bytes} bytes, SHA-256 ${release.archive.sha256}).`);
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  }
}

function argument(name) {
  const index = process.argv.indexOf(name);
  return index < 0 ? "" : String(process.argv[index + 1] ?? "").trim();
}
