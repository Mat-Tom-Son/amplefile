// Launch Services reads the macOS version. electron-updater compares os.release() (Darwin).
const minimumMacVersion = { macOS: "13.5", darwin: "22.6.0" };

function finalizeMacUpdateMetadata(manifest, dmgName, blockmap) {
  const dmg = manifest.files.find(file => file.url === dmgName);
  if (!dmg || !dmg.sha512 || typeof dmg.size !== "number") throw new Error(`latest-mac.yml metadata is incomplete for ${dmgName}.`);
  dmg.sha512 = blockmap.sha512;
  dmg.size = blockmap.size;
  manifest.minimumSystemVersion = minimumMacVersion.darwin;
}

module.exports = { minimumMacVersion, finalizeMacUpdateMetadata };
