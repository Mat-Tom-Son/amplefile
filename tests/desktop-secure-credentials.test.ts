import assert from "node:assert/strict";
import { chmod, mkdir, mkdtemp, readdir, readFile, rename, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { SecureSettingsStore, type SafeStorageLike } from "../desktop/src/settings.js";

/** Reversible stand-in for Safe Storage; never touches the Keychain. */
class FakeSafeStorage implements SafeStorageLike {
  available = true;
  key = "key-1";
  /** Replaces decryption with this failure, as Electron reports it. */
  decryptFailure: string | null = null;
  /** Secure storage turns out to be unavailable once a decryption fails. */
  unavailableAfterFailure = false;
  isEncryptionAvailable(): boolean { return this.available; }
  encryptString(plainText: string): Buffer {
    return Buffer.from(`${this.key}:${Buffer.from(plainText, "utf8").toString("base64")}`, "utf8");
  }
  decryptString(encrypted: Buffer): string {
    if (this.decryptFailure) {
      if (this.unavailableAfterFailure) this.available = false;
      throw new Error(this.decryptFailure);
    }
    const [key, body] = encrypted.toString("utf8").split(":");
    if (key !== this.key || body === undefined) throw new Error("Error while decrypting the ciphertext provided to safeStorage.decryptString.");
    return Buffer.from(body, "base64").toString("utf8");
  }
}

async function tempRoot(t: { after(fn: () => Promise<void>): void }): Promise<string> {
  const root = await mkdtemp(join(tmpdir(), "amplefile-secure-settings-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  return root;
}

const fixedNow = () => new Date("2026-11-09T12:00:00.000Z");

test("secure settings round-trip through the injected safe storage", async (t) => {
  const root = await tempRoot(t);
  const safeStorage = new FakeSafeStorage();
  const file = join(root, "secure-settings.bin");
  await new SecureSettingsStore(file, { safeStorage }).set("openai", "sk-test-1");

  const reopened = new SecureSettingsStore(file, { safeStorage });
  assert.equal(await reopened.get("openai"), "sk-test-1");
  assert.deepEqual(await reopened.status(), { encryptionAvailable: true, configuredProviders: ["openai"], credentialsNeedReentry: false });
});

test("secure settings writes make both credentials copies owner-only", { skip: process.platform === "win32" }, async (t) => {
  const root = await tempRoot(t);
  const safeStorage = new FakeSafeStorage();
  const file = join(root, "secure-settings.bin");
  const backup = `${file}.bak`;
  const store = new SecureSettingsStore(file, { safeStorage });
  const mode = async (path: string) => (await stat(path)).mode & 0o777;
  await store.set("openai", "sk-first");
  assert.equal(await mode(file), 0o600);
  await chmod(file, 0o644);
  await store.set("openai", "sk-second");
  assert.equal(await mode(file), 0o600);
  assert.equal(await mode(backup), 0o600);

  await chmod(file, 0o644);
  await chmod(backup, 0o644);
  await store.set("openai", "sk-third");
  assert.equal(await mode(file), 0o600);
  assert.equal(await mode(backup), 0o600);
  assert.equal(JSON.parse(safeStorage.decryptString(await readFile(backup))).credentials.openai.key, "sk-third");

  await rm(file);
  await chmod(backup, 0o644);
  await new SecureSettingsStore(file, { safeStorage }).set("openai", "sk-fourth");
  assert.equal(await mode(file), 0o600);
  assert.equal(await mode(backup), 0o600);
});

test("undecryptable settings and backup are set aside, never deleted, and a new key can be saved", async (t) => {
  const root = await tempRoot(t);
  const safeStorage = new FakeSafeStorage();
  const file = join(root, "secure-settings.bin");
  const first = new SecureSettingsStore(file, { safeStorage });
  await first.set("openai", "sk-old-1");
  await first.set("google", "sk-old-2");
  const oldMain = await readFile(file);
  const oldBackup = await readFile(`${file}.bak`);

  // The Safe Storage key changed (for example after a reset): nothing decrypts.
  safeStorage.key = "key-2";
  const store = new SecureSettingsStore(file, { safeStorage, now: fixedNow });
  const status = await store.status();
  assert.deepEqual(status, { encryptionAvailable: true, configuredProviders: [], credentialsNeedReentry: true });

  const stamp = "2026-11-09T12-00-00-000Z";
  assert.deepEqual(await readFile(`${file}.unreadable-${stamp}`), oldMain);
  assert.deepEqual(await readFile(`${file}.bak.unreadable-${stamp}`), oldBackup);

  // The request to re-enter credentials survives a restart.
  const restarted = new SecureSettingsStore(file, { safeStorage });
  assert.deepEqual(await restarted.status(), { encryptionAvailable: true, configuredProviders: [], credentialsNeedReentry: true });
  safeStorage.available = false;
  assert.equal((await restarted.status()).credentialsNeedReentry, true);
  safeStorage.available = true;

  // Saving credentials again answers it; the old copies are kept, marked superseded.
  await restarted.set("openai", "sk-new");
  const reopened = new SecureSettingsStore(file, { safeStorage });
  assert.equal(await reopened.get("openai"), "sk-new");
  assert.deepEqual(await reopened.status(), { encryptionAvailable: true, configuredProviders: ["openai"], credentialsNeedReentry: false });
  assert.deepEqual(await readFile(`${file}.unreadable-${stamp}.superseded`), oldMain);
  assert.deepEqual(await readFile(`${file}.bak.unreadable-${stamp}.superseded`), oldBackup);
});

test("recovery keeps other providers without restoring a removed key", async t => {
  const root = await tempRoot(t);
  const safeStorage = new FakeSafeStorage();
  const file = join(root, "secure-settings.bin");
  const store = new SecureSettingsStore(file, { safeStorage });
  await store.set("google", "keep");
  await store.set("openai", "remove");
  await store.remove("openai");
  await rm(file);
  const recovered = new SecureSettingsStore(file, { safeStorage });
  assert.equal(await recovered.get("openai"), undefined);
  assert.equal(await recovered.get("google"), "keep");
});

test("a readable backup still wins over a corrupt main file", async (t) => {
  const root = await tempRoot(t);
  const safeStorage = new FakeSafeStorage();
  const file = join(root, "secure-settings.bin");
  const store = new SecureSettingsStore(file, { safeStorage });
  await store.set("openai", "sk-1");
  await store.set("openai", "sk-2");
  await writeFile(file, "garbage");

  const reopened = new SecureSettingsStore(file, { safeStorage });
  assert.equal(await reopened.get("openai"), "sk-2");
  assert.equal((await reopened.status()).credentialsNeedReentry, false);
  assert.deepEqual((await readdir(root)).filter((name) => name.includes("unreadable")), []);
});

test("unavailable secure storage is transient: nothing is set aside and a later read succeeds", async (t) => {
  const root = await tempRoot(t);
  const safeStorage = new FakeSafeStorage();
  const file = join(root, "secure-settings.bin");
  await new SecureSettingsStore(file, { safeStorage }).set("openai", "sk-1");

  safeStorage.available = false;
  const store = new SecureSettingsStore(file, { safeStorage });
  await assert.rejects(store.get("openai"), /secure storage is not available/i);
  assert.deepEqual((await readdir(root)).filter((name) => name.includes("unreadable")), []);

  safeStorage.available = true;
  assert.equal(await store.get("openai"), "sk-1");
});

async function unreadableNames(root: string): Promise<string[]> {
  return (await readdir(root)).filter((name) => name.includes("unreadable"));
}

test("an I/O error on the settings file never sets credentials aside and is retried", async (t) => {
  const root = await tempRoot(t);
  const safeStorage = new FakeSafeStorage();
  const file = join(root, "secure-settings.bin");
  const first = new SecureSettingsStore(file, { safeStorage });
  await first.set("openai", "sk-1");
  await first.set("openai", "sk-2");

  // The main file cannot be read as a file (EISDIR stands in for EIO/EMFILE/EACCES)
  // and the backup is corrupt: the store must refuse, not start empty.
  await rename(file, join(root, "held.bin"));
  await mkdir(file);
  await writeFile(`${file}.bak`, "garbage");
  const store = new SecureSettingsStore(file, { safeStorage });
  await assert.rejects(store.get("openai"), /could not read secure settings/);
  assert.deepEqual(await unreadableNames(root), []);

  await rm(file, { recursive: true });
  await rename(join(root, "held.bin"), file);
  assert.equal(await store.get("openai"), "sk-2");
});

test("Electron's \"Decryption is not available\" is temporary, not corruption", async (t) => {
  const root = await tempRoot(t);
  const safeStorage = new FakeSafeStorage();
  const file = join(root, "secure-settings.bin");
  await new SecureSettingsStore(file, { safeStorage }).set("openai", "sk-1");

  safeStorage.decryptFailure = "Error while decrypting the ciphertext provided to safeStorage.decryptString. Decryption is not available.";
  const store = new SecureSettingsStore(file, { safeStorage });
  await assert.rejects(store.get("openai"), /could not decrypt settings right now/);
  assert.deepEqual(await unreadableNames(root), []);

  safeStorage.decryptFailure = null;
  assert.equal(await store.get("openai"), "sk-1");
});

test("a decryption failure while secure storage goes away leaves the files alone", async (t) => {
  const root = await tempRoot(t);
  const safeStorage = new FakeSafeStorage();
  const file = join(root, "secure-settings.bin");
  await new SecureSettingsStore(file, { safeStorage }).set("openai", "sk-1");

  safeStorage.decryptFailure = "Error while decrypting the ciphertext provided to safeStorage.decryptString.";
  safeStorage.unavailableAfterFailure = true;
  await assert.rejects(new SecureSettingsStore(file, { safeStorage }).get("openai"));
  assert.deepEqual(await unreadableNames(root), []);
});

test("concurrent first reads share one read and set unreadable files aside once", async (t) => {
  const root = await tempRoot(t);
  const safeStorage = new FakeSafeStorage();
  const file = join(root, "secure-settings.bin");
  const first = new SecureSettingsStore(file, { safeStorage });
  await first.set("openai", "sk-1");
  await first.set("openai", "sk-2");

  safeStorage.key = "key-2";
  const store = new SecureSettingsStore(file, { safeStorage, now: fixedNow });
  const [status, key, again] = await Promise.all([store.status(), store.get("openai"), store.get("google")]);
  assert.equal(status.credentialsNeedReentry, true);
  assert.equal(key, undefined);
  assert.equal(again, undefined);
  assert.deepEqual((await unreadableNames(root)).sort(), [
    "secure-settings.bin.bak.unreadable-2026-11-09T12-00-00-000Z",
    "secure-settings.bin.unreadable-2026-11-09T12-00-00-000Z",
  ]);
});
