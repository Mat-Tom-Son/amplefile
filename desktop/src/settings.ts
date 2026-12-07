import { secureStorageAvailable } from "./secure-storage.js";
import { randomUUID } from "node:crypto";
import { mkdir, readdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { join } from "node:path";
import { imageProviderList, type ImageProviderId, type ImageProviderKeys } from "../../src/local/agent/image-provider-keys.js";
import type { SecureSettingsStatus } from "../../src/shared/desktop-ipc.js";

const require = createRequire(import.meta.url);
type KeyEncryption = Pick<Electron.SafeStorage, "encryptStringAsync" | "decryptStringAsync">;

/** A provider's name is public. Only reading or saving its key opens secure storage. */
export class SecureSettingsStore implements ImageProviderKeys {
  private queue: Promise<unknown> = Promise.resolve();

  constructor(private readonly directory: string, private readonly encryption: () => KeyEncryption =
    () => {
      const store = (require("electron") as typeof import("electron")).safeStorage;
      if (process.platform === "linux" && !secureStorageAvailable(store)) throw new Error("Start and unlock your desktop keyring, then reopen AmpleFile to use secure storage.");
      return store;
    }) {}

  private async files(): Promise<string[]> {
    return readdir(this.directory).catch((error: NodeJS.ErrnoException) => {
      if (error.code === "ENOENT") return [];
      throw error;
    });
  }

  async configured(): Promise<ImageProviderId[]> {
    const files = await this.files();
    return imageProviderList.map(provider => provider.id)
      .filter(id => files.includes(`${id}.bin`) || files.includes(`${id}.bin.bak`));
  }

  async status(): Promise<SecureSettingsStatus> {
    return { credentialsNeedReentry: (await this.files()).some(name => name.includes(".unreadable-") && !name.endsWith(".superseded")) };
  }

  private serialize<T>(operation: () => Promise<T>): Promise<T> {
    const result = this.queue.then(operation);
    this.queue = result.catch(() => {});
    return result;
  }

  get(provider: ImageProviderId): Promise<string | undefined> {
    return this.serialize(async () => {
      const unreadable: string[] = [];
      for (const path of this.paths(provider)) {
        let bytes: Buffer;
        try {
          bytes = await readFile(path);
        } catch (error) {
          if ((error as NodeJS.ErrnoException).code === "ENOENT") continue;
          throw new Error(`AmpleFile could not read secure settings. Check access to ${path} and try again.`, { cause: error });
        }
        try {
          const { result } = await this.encryption().decryptStringAsync(bytes);
          if (result) return result;
        } catch (error) {
          // Electron distinguishes invalid ciphertext from a temporarily unavailable key.
          if (!(error instanceof Error && /Error while decrypting the ciphertext provided to safeStorage\.decryptStringAsync/.test(error.message))) throw error;
        }
        unreadable.push(path);
      }
      const stamp = randomUUID();
      for (const path of unreadable) await rename(path, `${path}.unreadable-${stamp}`);
      return undefined;
    });
  }

  async set(provider: ImageProviderId, apiKey: string): Promise<void> {
    const value = apiKey.trim();
    if (!value) throw new Error("API key cannot be empty.");
    await this.serialize(async () => {
      const bytes = await this.encryption().encryptStringAsync(value);
      await mkdir(this.directory, { recursive: true, mode: 0o700 });
      // Update recovery first so a successful save always has two copies of the same key.
      for (const path of this.paths(provider).reverse()) {
        const temporary = `${path}.${randomUUID()}.tmp`;
        try {
          await writeFile(temporary, bytes, { mode: 0o600, flag: "wx" });
          await rename(temporary, path);
        } finally {
          await rm(temporary, { force: true });
        }
      }
      for (const name of await this.files()) {
        if (name.startsWith(`${provider}.bin`) && name.includes(".unreadable-") && !name.endsWith(".superseded")) {
          const path = join(this.directory, name);
          await rename(path, `${path}.superseded`);
        }
      }
    });
  }

  remove(provider: ImageProviderId): Promise<void> {
    return this.serialize(async () => {
      for (const path of this.paths(provider).reverse()) await rm(path, { force: true });
    });
  }

  private paths(provider: ImageProviderId): string[] {
    const primary = join(this.directory, `${provider}.bin`);
    return [primary, `${primary}.bak`];
  }
}
