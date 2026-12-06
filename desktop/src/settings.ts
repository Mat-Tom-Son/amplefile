import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { chmod, mkdir, readdir, readFile, rename, unlink, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { basename, dirname, join } from "node:path";
import { imageProviderList, type ImageProviderId, type ImageProviderKeys } from "../../src/local/agent/image-provider-keys.js";
import type { SecureSettingsStatus } from "../../src/shared/desktop-ipc.js";

const require = createRequire(import.meta.url);

/** The slice of Electron's `safeStorage` this store uses; injectable for tests. */
export interface SafeStorageLike {
  isEncryptionAvailable(): boolean;
  encryptString(plainText: string): Buffer;
  decryptString(encrypted: Buffer): string;
}

export interface SecureSettingsStoreOptions {
  safeStorage?: SafeStorageLike;
  now?: () => Date;
}

type Credentials = Partial<Record<ImageProviderId, { type: "api_key"; key: string }>>;

interface SecureSettingsFile {
  schemaVersion: 2;
  credentials: Credentials;
}

const emptySettings = (): SecureSettingsFile => ({
  schemaVersion: 2,
  credentials: {},
});

/**
 * Image-provider API keys, encrypted with the operating system's secure
 * storage in AmpleFile's own app data. Never stored inside a Connected Folder.
 */
export class SecureSettingsStore implements ImageProviderKeys {
  private queue: Promise<void> = Promise.resolve();
  private cache: SecureSettingsFile | undefined;
  private pendingRead: Promise<SecureSettingsFile> | null = null;
  private readonly safeStorage: SafeStorageLike;
  private readonly now: () => Date;

  constructor(private readonly filePath: string, options: SecureSettingsStoreOptions = {}) {
    this.safeStorage = options.safeStorage ?? (require("electron") as typeof import("electron")).safeStorage;
    this.now = options.now ?? (() => new Date());
  }

  async status(): Promise<SecureSettingsStatus> {
    if (!this.safeStorage.isEncryptionAvailable()) {
      return { encryptionAvailable: false, configuredProviders: [], credentialsNeedReentry: (await this.setAsideFiles()).length > 0 };
    }
    const data = await this.read();
    return {
      encryptionAvailable: true,
      configuredProviders: Object.keys(data.credentials).sort(),
      credentialsNeedReentry: (await this.setAsideFiles()).length > 0,
    };
  }

  async get(provider: ImageProviderId): Promise<string | undefined> {
    return (await this.read()).credentials[provider]?.key;
  }

  async set(provider: ImageProviderId, apiKey: string): Promise<void> {
    const value = apiKey.trim();
    if (!value) throw new Error("API key cannot be empty.");
    await this.update((data) => {
      data.credentials[provider] = { type: "api_key", key: value };
    });
  }

  async remove(provider: ImageProviderId): Promise<void> {
    await this.update((data) => {
      delete data.credentials[provider];
    });
  }

  private async update(mutator: (data: SecureSettingsFile) => void): Promise<void> {
    const operation = this.queue.catch(() => undefined).then(async () => {
      const data = await this.read();
      mutator(data);
      await this.write(data);
    });
    this.queue = operation;
    await operation;
  }

  /**
   * status() and key reads run outside the save queue; at startup a
   * key read and the Settings status read can arrive together.
   * They share one uncached read, so only one of them can set files aside.
   */
  private async read(): Promise<SecureSettingsFile> {
    if (this.cache) return structuredClone(this.cache);
    this.pendingRead ??= this.readUncached().finally(() => { this.pendingRead = null; });
    return structuredClone(await this.pendingRead);
  }

  private async readUncached(): Promise<SecureSettingsFile> {
    if (this.cache) return structuredClone(this.cache);
    if (!existsSync(this.filePath) && !existsSync(this.backupPath())) {
      this.cache = emptySettings();
      return structuredClone(this.cache);
    }
    // Unavailable secure storage (for example a denied Keychain prompt) is
    // transient: throw without caching so a later read can try again.
    this.assertEncryptionAvailable();
    let undecryptable: unknown;
    let anyRead = false;
    for (const candidate of [this.filePath, this.backupPath()]) {
      let bytes: Buffer;
      try {
        bytes = await readFile(candidate);
      } catch (error) {
        if (errorCode(error) === "ENOENT") continue;
        // An I/O failure (EMFILE, EIO, EACCES, …) says nothing about the
        // bytes: never set credentials aside for it, and never cache it.
        throw new Error(`AmpleFile could not read secure settings: ${errorMessage(error)}`);
      }
      anyRead = true;
      let decrypted: string;
      try {
        decrypted = this.safeStorage.decryptString(bytes);
      } catch (error) {
        if (isTransientDecryptionError(error) || !this.safeStorage.isEncryptionAvailable()) {
          throw new Error(`Operating-system secure storage could not decrypt settings right now: ${errorMessage(error)}`);
        }
        undecryptable ??= error;
        continue;
      }
      try {
        this.cache = normalizeSettings(JSON.parse(decrypted));
        return structuredClone(this.cache);
      } catch (error) {
        undecryptable ??= error;
      }
    }
    if (!anyRead) {
      // Both files vanished between the check and the read: nothing is saved.
      this.cache = emptySettings();
      return structuredClone(this.cache);
    }
    // Every copy that exists was read in full, secure storage works, and
    // none decrypts to settings: these bytes will never be readable with this
    // key, and every save would fail on them. Set them aside (never delete)
    // and start empty so the person can re-enter keys.
    await this.setAsideUnreadableFiles(undecryptable);
    this.cache = emptySettings();
    return structuredClone(this.cache);
  }

  private async setAsideUnreadableFiles(cause: unknown): Promise<void> {
    const stamp = this.now().toISOString().replace(/[:.]/g, "-");
    for (const candidate of [this.filePath, this.backupPath()]) {
      if (!existsSync(candidate)) continue;
      let target = `${candidate}.unreadable-${stamp}`;
      for (let suffix = 1; existsSync(target); suffix += 1) target = `${candidate}.unreadable-${stamp}-${suffix}`;
      try {
        await rename(candidate, target);
      } catch (error) {
        // Already moved (or removed) by someone else: nothing left to set aside.
        if (errorCode(error) === "ENOENT") continue;
        throw new Error(`AmpleFile could not read secure settings (${errorMessage(cause)}) or set them aside: ${errorMessage(error)}`);
      }
    }
    console.warn(`AmpleFile could not decrypt saved provider credentials and set them aside; re-enter them in Settings → AI Providers. (${errorMessage(cause)})`);
  }

  private async write(data: SecureSettingsFile): Promise<void> {
    this.assertEncryptionAvailable();
    await mkdir(dirname(this.filePath), { recursive: true });
    const temporaryPath = `${this.filePath}.${randomUUID()}.tmp`;
    const temporaryBackup = `${temporaryPath}.bak`;
    const privateFile = { mode: 0o600, flag: "wx" };
    const backupPath = this.backupPath();
    try {
      const previous = await readFile(this.filePath).catch((error: unknown) => {
        if (errorCode(error) === "ENOENT") return null;
        throw error;
      });
      await writeFile(temporaryPath, this.safeStorage.encryptString(JSON.stringify(data)), privateFile);
      if (previous) {
        await writeFile(temporaryBackup, previous, privateFile);
        await rename(temporaryBackup, backupPath);
      } else {
        // A backup may be the only usable copy when the primary is missing.
        await chmod(backupPath, 0o600).catch((error: unknown) => {
          if (errorCode(error) !== "ENOENT") throw error;
        });
      }
      await rename(temporaryPath, this.filePath);
      this.cache = structuredClone(data);
    } finally {
      await Promise.all([temporaryPath, temporaryBackup].map((path) => unlink(path).catch(() => undefined)));
    }
    await this.supersedeSetAsideFiles();
  }

  /** Copies set aside as unreadable that still ask the person to re-enter credentials. */
  private async setAsideFiles(): Promise<string[]> {
    const directory = dirname(this.filePath);
    const pattern = new RegExp(`^${escapeRegExp(basename(this.filePath))}(?:\\.bak)?\\.unreadable-[0-9A-Za-z-]+$`);
    try {
      return (await readdir(directory)).filter((name) => pattern.test(name)).map((name) => join(directory, name));
    } catch (error) {
      if (errorCode(error) === "ENOENT") return [];
      throw error;
    }
  }

  /**
   * Credentials were saved again, so the re-entry request is answered. The
   * set-aside copies stay on disk, renamed `*.superseded`, for anyone who can
   * still decrypt them; nothing is deleted.
   */
  private async supersedeSetAsideFiles(): Promise<void> {
    try {
      for (const path of await this.setAsideFiles()) {
        await rename(path, `${path}.superseded`).catch((error: unknown) => {
          if (errorCode(error) !== "ENOENT") throw error;
        });
      }
    } catch (error) {
      console.warn(`AmpleFile saved credentials but could not mark the set-aside copies as superseded: ${errorMessage(error)}`);
    }
  }

  private backupPath(): string {
    return `${this.filePath}.bak`;
  }

  private assertEncryptionAvailable(): void {
    if (!this.safeStorage.isEncryptionAvailable()) {
      throw new Error("Operating-system secure storage is not available for this session.");
    }
  }
}

function normalizeSettings(value: unknown): SecureSettingsFile {
  if (!value || typeof value !== "object") return emptySettings();
  const record = value as Partial<SecureSettingsFile>;
  return {
    schemaVersion: 2,
    credentials: credentialRecord(record.credentials),
  };
}

/** The image providers' API keys; anything else an older AmpleFile saved here is dropped on the next save. */
function credentialRecord(value: unknown): Credentials {
  const credentials: Credentials = {};
  if (!value || typeof value !== "object") return credentials;
  for (const { id } of imageProviderList) {
    const record = (value as Record<string, { type?: unknown; key?: unknown } | undefined>)[id];
    if (record?.type === "api_key" && typeof record.key === "string" && record.key.trim()) credentials[id] = { type: "api_key", key: record.key };
  }
  return credentials;
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function errorCode(error: unknown): string | undefined {
  return error && typeof error === "object" && "code" in error && typeof error.code === "string" ? error.code : undefined;
}

/**
 * Electron reports a missing Safe Storage key as "Decryption is not
 * available", which says the key could not be fetched now, not that the bytes
 * are corrupt.
 */
function isTransientDecryptionError(error: unknown): boolean {
  return /decryption is not available|encryption is not available|keychain/i.test(errorMessage(error));
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error ?? "unknown error");
}
