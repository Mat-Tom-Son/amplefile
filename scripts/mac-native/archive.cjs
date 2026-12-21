// The archiver receives a sealed GPUI bundle. Select only the existing
// artifact names, DMG layout and update metadata policy from the reference
// config. No Electron app assembly, entitlements or signing hooks run here.
const base = require("../../electron-builder.desktop.cjs");
const { nativeMinimumMacVersion } = require("../mac-update-metadata.cjs");

module.exports = {
  appId: base.appId,
  productName: base.productName,
  artifactName: base.artifactName,
  copyright: base.copyright,
  directories: base.directories,
  publish: base.publish,
  electronUpdaterCompatibility: base.electronUpdaterCompatibility,
  generateUpdatesFilesForAllChannels: false,
  mac: {
    target: ["dmg", "zip"],
    category: base.mac.category,
    executableName: base.productName,
    icon: base.mac.icon,
    minimumSystemVersion: nativeMinimumMacVersion.macOS,
    identity: null,
    notarize: false,
  },
  dmg: { ...base.dmg, sign: false },
  beforePack() {
    throw new Error("Use --prepackaged with the verified native Mac app.");
  },
};
