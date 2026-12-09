const { app, safeStorage } = require("electron");
const assert = require("node:assert/strict");
const { mkdir, readFile, writeFile } = require("node:fs/promises");
const { join } = require("node:path");

const state = process.env.AMPLEFILE_DESKTOP_STATE_DIR;
assert.ok(state && process.env.AMPLEFILE_PRIVATE_KEYRING_TEST === "identity-fixture");
app.setName("AmpleFile");
app.setPath("userData", state);
app.whenReady().then(async () => {
  const directory = join(state, "secure-settings");
  const path = join(directory, "google.bin");
  const key = "synthetic-0.4.1-key";
  if (process.env.IDENTITY_KEY_STEP === "write") {
    await mkdir(directory, { recursive: true, mode: 0o700 });
    const cipher = await safeStorage.encryptStringAsync(key);
    assert.equal(safeStorage.getSelectedStorageBackend(), "gnome_libsecret");
    assert.equal(cipher.subarray(0, 3).toString(), "v11");
    await writeFile(path, cipher, { flag: "wx", mode: 0o600 });
    console.log("Electron 43.9.1 wrote an isolated v11 Secret Service record.");
  } else {
    const decoded = await safeStorage.decryptStringAsync(await readFile(path));
    assert.equal(decoded.result, key);
    console.log("Electron decrypted the same record after the Rust launch.");
  }
  app.exit(0);
}).catch(error => {
  console.error(error.message);
  app.exit(1);
});
