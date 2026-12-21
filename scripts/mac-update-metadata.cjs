// Launch Services reads the macOS version. electron-updater compares os.release() (Darwin).
const minimumMacVersion = { macOS: "13.5", darwin: "22.6.0" };
const nativeMinimumMacVersion = { macOS: "14.0", darwin: "23.0.0" };

function finalizeMacUpdateMetadata(manifest, dmgName, blockmap, minimum = minimumMacVersion) {
  const dmg = manifest.files.find(file => file.url === dmgName);
  if (!dmg || !dmg.sha512 || typeof dmg.size !== "number") throw new Error(`latest-mac.yml metadata is incomplete for ${dmgName}.`);
  dmg.sha512 = blockmap.sha512;
  dmg.size = blockmap.size;
  manifest.minimumSystemVersion = minimum.darwin;
}

/** Every download the updater can select must describe that archive's bytes. */
function verifyMacUpdateMetadata(manifest, { version, zip, dmg, releaseBuild, minimum = minimumMacVersion }) {
  if (manifest?.version !== version) throw new Error("latest-mac.yml has the wrong version.");
  if (releaseBuild && manifest.minimumSystemVersion !== minimum.darwin) {
    throw new Error("latest-mac.yml has the wrong minimum system version for automatic updates.");
  }
  if (!Array.isArray(manifest.files) || manifest.files.length !== 2) throw new Error("latest-mac.yml must list the ZIP and DMG.");
  for (const archive of [zip, dmg]) {
    const file = manifest.files.find(entry => entry?.url === archive.url);
    if (!file || file.sha512 !== archive.sha512 || file.size !== archive.size) {
      throw new Error(`latest-mac.yml must list the size and SHA-512 of ${archive.url} together.`);
    }
  }
  if (manifest.path !== zip.url || manifest.sha512 !== zip.sha512) {
    throw new Error(`The update path and SHA-512 in latest-mac.yml must match ${zip.url}.`);
  }
}

module.exports = { minimumMacVersion, nativeMinimumMacVersion, finalizeMacUpdateMetadata, verifyMacUpdateMetadata };
