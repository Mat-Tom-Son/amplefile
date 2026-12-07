import assert from "node:assert/strict";
import { chmod, mkdir, mkdtemp, readFile, readdir, rename, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test, { type TestContext } from "node:test";
import { SecureSettingsStore } from "../desktop/src/settings.js";
import { startLocalApi } from "../src/local/server.js";

const encryption = {
  async encryptStringAsync(value: string) { return Buffer.from("test:" + value); },
  async decryptStringAsync(bytes: Buffer) {
    const text = bytes.toString();
    if (!text.startsWith("test:")) throw new Error("Error while decrypting the ciphertext provided to safeStorage.decryptStringAsync.");
    return { result: text.slice(5), shouldReEncrypt: false };
  },
};

async function profile(t: TestContext) {
  const root = await mkdtemp(join(tmpdir(), "amplefile-secure-settings-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const directory = join(root, "secure-settings");
  return { root, directory, file: join(directory, "openai.bin"), store: new SecureSettingsStore(directory, () => encryption) };
}

test("an empty profile and a profile with saved image keys open and list settings without opening Keychain", async t => {
  const { root, directory, store } = await profile(t);
  const imageKeys = new SecureSettingsStore(directory, () => { throw new Error("Keychain was opened"); });
  const api = await startLocalApi({ port: 0, stateBase: root, connectedFolderBase: join(root, "content"), imageKeys, loadEnv: false });
  t.after(() => api.close());
  const read = async (route: string) => {
    const response = await fetch(api.origin + route);
    assert.equal(response.status, 200);
    return response.json();
  };
  for (const saved of [false, true]) {
    if (saved) await store.set("openai", "private-test-key");
    assert.deepEqual((await read("/api/bootstrap")).connectedFolders, []);
    const { providers } = await read("/api/agent/auth");
    assert.equal(providers.find((p: { id: string }) => p.id === "openai").configured, saved);
    assert.equal((await read("/api/agent/image-models")).models.length > 0, saved);
    assert.deepEqual(await imageKeys.status(), { credentialsNeedReentry: false });
    assert.equal(await imageKeys.get("google"), undefined);
  }
  await assert.rejects(imageKeys.get("openai"), /Keychain was opened/);
  await imageKeys.remove("openai");
  assert.deepEqual(await imageKeys.configured(), []);
});

test("both encrypted copies are owner-only, recover a damaged primary and disappear on removal", async t => {
  const { file, directory, store } = await profile(t);
  await store.set("openai", "first");
  await chmod(file, 0o644);
  await chmod(file + ".bak", 0o644);
  await store.set("openai", "second");
  for (const path of [file, file + ".bak"]) assert.equal((await stat(path)).mode & 0o777, 0o600);
  await writeFile(file, "damaged");
  const reopened = new SecureSettingsStore(directory, () => encryption);
  assert.equal(await reopened.get("openai"), "second");
  assert.equal((await reopened.status()).credentialsNeedReentry, false);
  await reopened.remove("openai");
  assert.equal(await reopened.get("openai"), undefined);
  assert.deepEqual(await readdir(directory), []);
});

test("unreadable copies are retained per provider until that provider's key is saved again", async t => {
  const { file, directory, store } = await profile(t);
  await store.set("google", "working");
  await store.set("openai", "lost");
  for (const path of [file, file + ".bak"]) await writeFile(path, "damaged");
  assert.deepEqual(await Promise.all([store.get("openai"), store.get("openai")]), [undefined, undefined]);
  assert.equal(await store.get("google"), "working");
  assert.deepEqual(await store.configured(), ["google"]);
  const reopened = new SecureSettingsStore(directory, () => encryption);
  await reopened.set("google", "still working");
  assert.equal((await reopened.status()).credentialsNeedReentry, true);
  const archived = (await readdir(directory)).filter(name => name.includes(".unreadable-"));
  assert.equal(archived.length, 2);
  await reopened.set("openai", "reentered");
  assert.equal((await reopened.status()).credentialsNeedReentry, false);
  for (const name of archived) assert.equal(await readFile(join(directory, name + ".superseded"), "utf8"), "damaged");
});

test("transient secure storage and filesystem failures leave both copies available for a later read", async t => {
  const { file, directory, store } = await profile(t);
  await store.set("openai", "kept");
  const unavailable = new SecureSettingsStore(directory, () => ({ ...encryption, async decryptStringAsync() {
    throw new Error("safeStorage.decryptStringAsync is temporarily unavailable. Please try again.");
  } }));
  await assert.rejects(unavailable.get("openai"), /temporarily unavailable/);
  await rename(file, file + ".held");
  await mkdir(file);
  await assert.rejects(store.get("openai"), /could not read secure settings/);
  await rm(file, { recursive: true });
  await rename(file + ".held", file);
  assert.equal(await store.get("openai"), "kept");
  assert.equal((await store.status()).credentialsNeedReentry, false);
});
