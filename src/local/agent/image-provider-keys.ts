/**
 * The image providers AmpleFile calls itself, and where their API keys are
 * kept: machine-local app state, never a Connected Folder
 * (docs/image-generation.md). The desktop keeps them encrypted with the
 * operating system's secure storage; the development lane uses a private
 * file under its state root. A key is never sent to the window or written to
 * a log.
 */
import { chmod, mkdir, readFile, rename, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";

export type ImageProviderId = "openai" | "google";

/** In the order Settings lists them. */
export const imageProviderList: ReadonlyArray<{ id: ImageProviderId; name: string }> = [
  { id: "google", name: "Google" },
  { id: "openai", name: "OpenAI" },
];

export function isImageProviderId(value: unknown): value is ImageProviderId {
  return value === "openai" || value === "google";
}

export function imageProviderName(id: ImageProviderId): string {
  return imageProviderList.find((item) => item.id === id)!.name;
}

export interface ImageProviderKeys {
  configured(): Promise<ImageProviderId[]>;
  get(provider: ImageProviderId): Promise<string | undefined>;
  set(provider: ImageProviderId, key: string): Promise<void>;
  remove(provider: ImageProviderId): Promise<void>;
}

export function imageProviderKeysPath(stateRoot: string): string {
  return join(stateRoot, "image-provider-keys.json");
}

interface KeyFile {
  version: 1;
  keys: Partial<Record<ImageProviderId, string>>;
}

/** The development lane's store: one JSON file only its owner can read. */
export class ImageProviderKeyFile implements ImageProviderKeys {
  readonly #filePath: string;
  #writes = Promise.resolve();

  constructor(filePath: string) {
    this.#filePath = filePath;
  }

  async configured(): Promise<ImageProviderId[]> {
    const { keys } = await this.#read();
    return imageProviderList.map(provider => provider.id).filter(id => keys[id]);
  }

  async get(provider: ImageProviderId): Promise<string | undefined> {
    return (await this.#read()).keys[provider]?.trim();
  }

  set(provider: ImageProviderId, key: string): Promise<void> {
    const value = key.trim();
    if (!value) return Promise.reject(new Error("API key cannot be empty."));
    return this.#update((file) => { file.keys[provider] = value; });
  }

  remove(provider: ImageProviderId): Promise<void> {
    return this.#update((file) => { delete file.keys[provider]; });
  }

  async #read(): Promise<KeyFile> {
    try {
      const parsed = JSON.parse(await readFile(this.#filePath, "utf8")) as Partial<KeyFile>;
      if (parsed?.version !== 1 || !parsed.keys || typeof parsed.keys !== "object" || Array.isArray(parsed.keys)
        || !Object.entries(parsed.keys).every(([id, key]) => isImageProviderId(id) && typeof key === "string" && key.trim())) {
        throw new Error("Invalid image provider keys file.");
      }
      return { version: 1, keys: parsed.keys };
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return { version: 1, keys: {} };
      throw new Error(`AmpleFile could not read the image provider keys. Check or restore ${this.#filePath}, then try again.`);
    }
  }

  #update(change: (file: KeyFile) => void): Promise<void> {
    const write = this.#writes.catch(() => undefined).then(async () => {
      const file = await this.#read();
      change(file);
      await mkdir(dirname(this.#filePath), { recursive: true });
      const temporary = `${this.#filePath}.${process.pid}.tmp`;
      await writeFile(temporary, `${JSON.stringify(file, null, 2)}\n`, { encoding: "utf8", mode: 0o600 });
      await chmod(temporary, 0o600);
      await rename(temporary, this.#filePath);
    });
    this.#writes = write;
    return write;
  }
}
