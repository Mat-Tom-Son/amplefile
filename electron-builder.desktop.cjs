const path = require("node:path");
const identity = require("./src/shared/product-identity.json");
const { macReleaseRepository } = require("./scripts/mac-release-feed.cjs");
const { minimumMacVersion } = require("./scripts/mac-update-metadata.cjs");

const root = __dirname;
const macReleaseBuild = process.env.AMPLEFILE_MAC_RELEASE_BUILD === "1";
const unsignedMacBuild = process.env.AMPLEFILE_ALLOW_UNSIGNED_MAC_BUILD === "1";
const macSignIdentity = process.env.AMPLEFILE_MAC_SIGN_IDENTITY?.trim();
const electronBuilderMacIdentity = macSignIdentity?.replace(/^Developer ID Application:\s*/i, "");
// The feed the packaged app checks. Electron Builder writes this entry into
// Contents/Resources/app-update.yml; the build never uploads (--publish
// never); scripts/publish-mac-release.mjs publishes to the same repository.
const macUpdateFeed = macReleaseRepository(identity);
const outputDirectory = process.env.AMPLEFILE_DESKTOP_OUTPUT_DIR?.trim() || "out/builder";
const indexEmbeddingModel = require("./src/shared/index-embedding-model.json");
const { nodeLlamaCppBuildKit, nodeLlamaCppUnusedPackages } = require("./scripts/index-runtime-files.cjs");

module.exports = {
  appId: unsignedMacBuild ? identity.macSmokeAppId : identity.productionAppId,
  productName: unsignedMacBuild ? identity.macSmokeProductName : identity.productName,
  extraMetadata: {
    ampleFileBuildChannel: unsignedMacBuild ? "mac-local-smoke" : "production",
  },
  copyright: "Copyright © 2026 Mat-Tom-Son",
  artifactName: `${identity.productName}-\${version}-\${os}-\${arch}.\${ext}`,
  forceCodeSigning: macReleaseBuild || process.env.AMPLEFILE_REQUIRE_CODE_SIGNING === "1",
  electronUpdaterCompatibility: ">=2.16",
  generateUpdatesFilesForAllChannels: false,
  publish: [
    {
      provider: "github",
      owner: macUpdateFeed.owner,
      repo: macUpdateFeed.repo,
      releaseType: "release",
    },
  ],
  electronFuses: {
    runAsNode: false,
    // The built-in browser keeps website sign-ins on disk. Electron 43 supplies
    // their key on cookie-store access, independently of network-service startup.
    enableCookieEncryption: true,
    enableNodeOptionsEnvironmentVariable: false,
    enableNodeCliInspectArguments: false,
    enableEmbeddedAsarIntegrityValidation: true,
    onlyLoadAppFromAsar: true,
    loadBrowserProcessSpecificV8Snapshot: false,
    grantFileProtocolExtraPrivileges: false,
  },
  directories: {
    output: outputDirectory,
    buildResources: "desktop/assets",
  },
  // The renderer build (the main window and the AmpleFile Agent popover) is
  // archived with the main process so ASAR integrity validation covers every
  // byte of code the windows run. Never list it under extraResources or
  // asarUnpack: both put it on disk as loose files the fuses do not check.
  files: [
    "package.json", "LICENSE", "THIRD_PARTY_NOTICES.md", "dist/desktop/**/*", "dist/web-local/**/*", "resources/guides/**/*",
    // node-llama-cpp's source build kit (llama.cpp's sources as a Git bundle,
    // CMake files, the addon's C++) and project templates: the app loads the
    // prebuilt binary only (`build: "never"`) and never compiles or clones.
    "!node_modules/@tesseract.js-data/eng/4.0.0/**/*",
    "!node_modules/cupertino-files/dist/**/*.js.map",
    // Picture labels use the single-threaded WASM backend and two local PaddleOCR models.
    "!node_modules/onnxruntime-web/{docs,lib}/**/*",
    "!node_modules/onnxruntime-web/dist/!(ort.node.min.mjs|ort.node.min.js|ort-wasm-simd-threaded.mjs|ort-wasm-simd-threaded.wasm)",
    "!node_modules/paddle-ocr-onnx-models/models/!(ch_PP-OCRv4_det_infer.onnx|en_PP-OCRv4_rec.onnx)",
    ...nodeLlamaCppBuildKit.map((entry) => `!node_modules/node-llama-cpp/${entry}{,/**/*}`),
    ...nodeLlamaCppUnusedPackages.map((name) => `!node_modules/${name}{,/**/*}`),
  ],
  extraFiles: [
    {
      from: "desktop/cli",
      to: "bin",
      filter: [identity.cliCommand, `${identity.cliCommand}-cli.jxa.js`],
    },
  ],
  extraResources: [
    {
      from: "desktop/assets",
      to: "assets",
      // The brand sources (desktop/assets/brand) build the icons; the app
      // itself never reads them.
      filter: ["**/*", "!brand/**"],
    },
    // The index's embedding model, fetched and verified by
    // `npm run desktop:index-model` (scripts/prepare-index-model.mjs), with
    // its licence and attribution. It is data, not code: outside the archive,
    // covered by the bundle's signature, and checked against its pinned
    // SHA-256 by the index worker before first use.
    { from: "out/index-model", to: "index-model", filter: [indexEmbeddingModel.file] },
    { from: "resources/index-model", to: "index-model", filter: ["LICENSE", "NOTICE.md", "licenses/*.txt"] },
  ],
  afterPack: require("./scripts/sign-computer-helper.cjs"),
  asar: true,
  // Native canvas bindings must be real files.
  // PDF.js, its fonts and other JS libraries remain in the verified archive.
  // Electron Builder also unpacks, whole, every package that contains a
  // binary or an executable (docs/macos-build.md names them); unpacked files
  // are outside ASAR integrity and covered by the code signature only.
  // llama.cpp's prebuilt binaries (the addon, its libraries, and the backends
  // ggml loads by path) are unpacked: native code cannot read the archive.
  // node-llama-cpp finds them beside the archive itself. The index worker's
  // entry stays inside the archive; Electron starts it as a utility process.
  asarUnpack: ["node_modules/@napi-rs/**/*.node", "node_modules/@node-llama-cpp/**/*"],
  compression: "normal",
  npmRebuild: false,
  mac: {
    extraResources: [
      { from: "out/computer-helper", to: "computer-helper" },
      // The AmpleFile Engine as `npm run engine:build` (scripts/build-engine.mjs)
      // leaves it: the built server, the official Node that runs it, and their
      // licenses. It is a separate program the app starts, so it sits outside
      // the archive, covered by the bundle's signature. The app's own program
      // cannot run it: the runAsNode fuse above is off.
      { from: "out/engine/package", to: "engine" },
      // Electron Builder filters node_modules at the root of each extraResources source.
      { from: "out/engine/package/node_modules", to: "engine/node_modules" },
    ],
    // The afterPack hook signs this Swift app without Electron JIT entitlements.
    signIgnore: ["/computer-helper/"],
    target: ["dmg", "zip"],
    icon: path.join(root, "desktop", "assets", "brand", "AmpleFile.icon"),
    category: "public.app-category.productivity",
    minimumSystemVersion: minimumMacVersion.macOS,
    darkModeSupport: true,
    executableName: unsignedMacBuild ? identity.macSmokeProductName : identity.productName,
    identity: macReleaseBuild ? electronBuilderMacIdentity : unsignedMacBuild ? "-" : undefined,
    hardenedRuntime: macReleaseBuild,
    notarize: macReleaseBuild,
    entitlements: path.join(root, "desktop", "entitlements.plist"),
    entitlementsInherit: path.join(root, "desktop", "entitlements.plist"),
    // What macOS shows when a site in the built-in browser asks for these
    // (docs/built-in-browser.md; the browser asks the person first), and when
    // the file manager first opens a standard folder.
    extendInfo: {
      NSCameraUsageDescription: "A website open in AmpleFile's browser wants to use your camera.",
      NSMicrophoneUsageDescription: "A website open in AmpleFile's browser wants to use your microphone.",
      NSLocationUsageDescription: "A website open in AmpleFile's browser wants to know your location.",
      NSLocationWhenInUseUsageDescription: "A website open in AmpleFile's browser wants to know your location.",
      // The File Manager's Standard Folders (docs/product-model.md).
      NSDesktopFolderUsageDescription: "AmpleFile shows your Desktop in its file manager.",
      NSDocumentsFolderUsageDescription: "AmpleFile shows your Documents folder in its file manager.",
      NSDownloadsFolderUsageDescription: "AmpleFile shows your Downloads folder in its file manager.",
      // Drives the window opens from its sidebar (docs/product-model.md, "Drives").
      NSRemovableVolumesUsageDescription: "AmpleFile shows the files on drives you open in its file manager.",
      NSNetworkVolumesUsageDescription: "AmpleFile shows the files on network drives you open in its file manager.",
      // "Open With" for folders, and a folder dropped on the Dock icon, open it
      // in the window (desktop/src/finder-open-paths.ts). Rank Alternate never
      // makes AmpleFile the default for folders: Finder stays the default.
      CFBundleDocumentTypes: [{
        CFBundleTypeName: "Folder",
        CFBundleTypeRole: "Viewer",
        LSHandlerRank: "Alternate",
        LSItemContentTypes: ["public.folder"],
      }],
    },
  },
  dmg: {
    artifactName: `${identity.productName}-\${version}-mac-\${arch}.\${ext}`,
    title: `${identity.productName} \${version}`,
    icon: path.join(root, "desktop", "assets", "icon.icns"),
    background: path.join(root, "out", "generated-assets", "dmg-background.png"),
    iconSize: 112,
    iconTextSize: 14,
    window: {
      width: 720,
      height: 440,
    },
    contents: [
      {
        x: 180,
        y: 260,
        type: "file",
      },
      {
        x: 540,
        y: 260,
        type: "link",
        path: "/Applications",
      },
    ],
  },
};
