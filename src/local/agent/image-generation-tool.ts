/**
 * generate_image: a Worker or AmpleFile Agent tool that makes a picture by
 * calling an image provider's own API with the key saved in Settings → AI
 * Providers, and keeps it for the Chat to show or saves it as an ordinary file
 * in the folder the session works in, where History captures it like any
 * other change (docs/image-generation.md).
 */
import { randomUUID } from "node:crypto";
import { constants, lstatSync, type Stats } from "node:fs";
import { access, mkdir, open, rename, unlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, extname, isAbsolute, join } from "node:path";

import { ordinaryDirectoryRoot, withOrdinaryDirectory } from "../ordinary-directory.js";
import { assertOutsideNestedFolders, resolveConnectedFolderPath, withConnectedFolderHistoryOperation } from "../connected-folder.js";
import { imageDimensions } from "../image-resize.js";
import type { HostTool } from "../engine/host-tools.js";
import { directImageModels, generateDirectImage, type DirectImageModel, type ImageShape } from "./direct-image-models.js";
import { imageProviderName, type ImageProviderKeys } from "./image-provider-keys.js";

/** Tried in order when neither the caller nor Settings names a model: quick, inexpensive, and good at clean artwork. */
const preferredImageModelIds = [
  "gemini-3.1-flash-image",
  "gpt-image-2",
  "gemini-2.5-flash-image",
  "gpt-image-1-mini",
];

const imageTypes: Record<string, string> = { ".png": "image/png", ".jpg": "image/jpeg", ".jpeg": "image/jpeg", ".webp": "image/webp" };
const typeExtensions: Record<string, string> = { "image/png": ".png", "image/jpeg": ".jpg", "image/webp": ".webp" };
const maxPromptCharacters = 32_000;

/** The image models of every provider with a saved key. */
export async function listImageModels(keys: ImageProviderKeys): Promise<DirectImageModel[]> {
  const withKey = new Set<string>();
  for (const provider of ["openai", "google"] as const) if (await keys.get(provider)) withKey.add(provider);
  return directImageModels.filter((model) => withKey.has(model.provider));
}

/** Where pictures are kept for the Chat to show (GeneratedImageStore in the app). */
export interface GeneratedImageSink {
  save(bytes: Buffer, mimeType: string, name: string): Promise<{ id: string; name: string; file: string }>;
}

export interface GeneratedImage {
  /** Connected Folder–relative path, present only when the picture was saved in the folder. */
  path?: string;
  /** An absolute path to a copy on disk, for appearance apply --banner-image. */
  file: string;
  /** The file name used when the picture is added to the folder. */
  name: string;
  /** Present when the picture was kept for the Chat to show. */
  imageId?: string;
  mimeType: string;
  width: number;
  height: number;
  model: { provider: string; id: string; name: string };
}

/** The image model to use: the one named, else the Settings choice while its key is saved, else the first preferred one. */
export async function chooseImageModel(
  keys: ImageProviderKeys,
  requested?: { provider: string; id: string },
  /** The person's Settings choice; used while its provider has a key, otherwise Automatic. */
  preferred?: { provider: string; id: string },
): Promise<DirectImageModel> {
  const available = await listImageModels(keys);
  if (!requested && preferred) {
    const saved = available.find((model) => model.provider === preferred.provider && model.id === preferred.id);
    if (saved) return saved;
  }
  if (requested) {
    const named = available.find((model) => model.provider === requested.provider && model.id === requested.id);
    if (!named) {
      throw new Error(`${requested.id} (${requested.provider}) is not an available image model. Leave the model out to use one that is, or add its provider's API key in Settings → AI Providers.`);
    }
    return named;
  }
  for (const id of preferredImageModelIds) {
    const match = available.find((model) => model.id === id);
    if (match) return match;
  }
  const first = available[0];
  if (!first) {
    throw new Error("No image provider has an API key. If you have a picture tool of your own, make the picture with that. Otherwise tell the person that pictures need an OpenAI or Google API key, added in Settings → AI Providers.");
  }
  return first;
}

/** A save path inside `root`, with an image extension that matches what the model returned. */
export function resolveImagePath(root: string, requested: string, mimeType: string): string {
  const trimmed = requested.trim().replace(/\\/g, "/");
  if (!trimmed || isAbsolute(trimmed) || trimmed.split("/").some((segment) => !segment || segment === "." || segment === "..")) {
    throw new Error("Save the image to a relative path inside this folder, for example images/banner.png.");
  }
  if (trimmed.split("/").some((part) => part.toLowerCase() === ".git")) throw new Error("Choose an image path outside hidden Git folders.");
  resolveConnectedFolderPath(root, trimmed);
  const relativePath = imageFileName(trimmed, mimeType);
  const file = resolveConnectedFolderPath(root, relativePath);
  checkImageFile(lstatSync(file, { throwIfNoEntry: false }));
  return relativePath;
}

function checkImageFile(info?: Stats): void {
  if (info && (!info.isFile() || info.nlink !== 1)) throw new Error("Choose an ordinary image file with a single link.");
}

function imageFileName(name: string, mimeType: string): string {
  const extension = extname(name).toLowerCase();
  const actual = typeExtensions[mimeType] ?? ".png";
  // The model decides the format; the file name follows it rather than lying about it.
  return imageTypes[extension] === mimeType
    ? name
    : `${extension && imageTypes[extension] ? name.slice(0, -extension.length) : name}${actual}`;
}

/** Publish only a complete image into the directory that was checked. */
async function replaceImage(
  root: string, relativePath: string, bytes: Buffer, before: Stats | undefined, signal?: AbortSignal,
): Promise<void> {
  const parts = relativePath.split("/");
  const fileName = parts.pop()!;
  await withOrdinaryDirectory(root, parts, async (directory, checkLocation) => {
    const target = join(directory, fileName);
    checkImageFile(before);
    if (before) await access(target, constants.W_OK);
    const temporary = join(directory, `.amplefile-image-${randomUUID()}.tmp`);
    const handle = await open(temporary, "wx", before ? 0o600 : 0o666);
    try {
      try {
        await handle.writeFile(bytes, { signal });
        if (before) await handle.chmod(before.mode & 0o777);
        await handle.sync();
      } finally { await handle.close(); }
      await checkLocation();
      const now = lstatSync(target, { throwIfNoEntry: false });
      checkImageFile(now);
      if (before?.dev !== now?.dev || before?.ino !== now?.ino || before?.ctimeMs !== now?.ctimeMs) {
        throw new Error("The image destination changed. Choose the file again and retry.");
      }
      signal?.throwIfAborted();
      await rename(temporary, target);
    } finally {
      await unlink(temporary).catch((error: NodeJS.ErrnoException) => { if (error.code !== "ENOENT") throw error; });
    }
  });
}

export async function generateImageFile(input: {
  root: string;
  keys: ImageProviderKeys;
  prompt: string;
  /** Where to save it in the folder; leave it out to keep it out of the folder. */
  path?: string;
  /** Keep the image out of the folder, using the supplied path only for its file name. */
  temporary?: boolean;
  shape?: ImageShape;
  model?: { provider: string; id: string };
  /** The person's Settings choice (Settings → AI Models → Image model). */
  preferred?: { provider: string; id: string };
  /** Keeps the picture for the Chat to show; without one, an unsaved picture goes to temporary space. */
  store?: GeneratedImageSink;
  signal?: AbortSignal;
}): Promise<GeneratedImage> {
  const prompt = input.prompt.trim();
  if (!prompt) throw new Error("Describe the image to make.");
  if (prompt.length > maxPromptCharacters) throw new Error(`Keep the description under ${maxPromptCharacters.toLocaleString("en-US")} characters.`);
  const requestedPath = input.path?.trim() ?? "";
  const root = requestedPath && !input.temporary ? await ordinaryDirectoryRoot(input.root) : undefined;
  const expectedPath = root ? resolveImagePath(root, requestedPath, "image/png") : undefined;
  if (root && expectedPath) await assertOutsideNestedFolders(input.root, expectedPath);
  const existing = root && expectedPath ? lstatSync(join(root, expectedPath), { throwIfNoEntry: false }) : undefined;
  const shape = input.shape ?? "square";
  const model = await chooseImageModel(input.keys, input.model, input.preferred);
  const apiKey = await input.keys.get(model.provider);
  if (!apiKey) throw new Error(`${model.name} needs an API key for ${imageProviderName(model.provider)}. Add one in Settings → AI Providers.`);
  const image = await generateDirectImage({ model, prompt, shape, apiKey, signal: input.signal });
  input.signal?.throwIfAborted();
  const bytes = Buffer.from(image.data, "base64");
  const relativePath = root ? resolveImagePath(root, requestedPath, image.mimeType) : undefined;
  const fileName = relativePath ? basename(relativePath) : imageFileName(basename(requestedPath.replace(/\\/g, "/")) || nameFromPrompt(prompt), image.mimeType);
  let file: string | undefined;
  if (root && relativePath) {
    file = await withConnectedFolderHistoryOperation(input.root, async () => {
      await assertOutsideNestedFolders(input.root, relativePath);
      const destination = resolveConnectedFolderPath(root, relativePath);
      const before = relativePath === expectedPath ? existing : lstatSync(destination, { throwIfNoEntry: false });
      await replaceImage(root, relativePath, bytes, before, input.signal);
      return destination;
    });
  }
  const stored = input.store ? await input.store.save(bytes, image.mimeType, fileName).catch(() => null) : null;
  if (!file && stored) file = stored.file;
  if (!file) {
    const temporaryRoot = join(tmpdir(), "amplefile-images", randomUUID());
    file = join(temporaryRoot, fileName);
    await mkdir(temporaryRoot, { recursive: true });
    await writeFile(file, bytes);
  }
  const size = await imageDimensions(bytes);
  return {
    ...(relativePath ? { path: relativePath } : {}),
    file,
    name: fileName,
    ...(stored ? { imageId: stored.id } : {}),
    mimeType: image.mimeType,
    width: size?.width ?? 0,
    height: size?.height ?? 0,
    model: { provider: model.provider, id: model.id, name: model.name },
  };
}

/** A file name from the first words of the description: "A calm teal banner, no text" → "A calm teal banner". */
function nameFromPrompt(prompt: string): string {
  const lead = prompt.split(/[,.;:!?\n]/).find((part) => part.trim()) ?? prompt;
  const words = lead.replace(/[^\p{L}\p{N}\s'-]+/gu, " ").split(/\s+/).filter(Boolean).slice(0, 6).join(" ");
  return words.slice(0, 80).trim() || "Image";
}

export function createImageGenerationTool(input: {
  root: string;
  /** The saved image-provider keys, read when a picture is asked for. */
  keys: ImageProviderKeys;
  /** Reads the person's image model choice at call time, so a change applies to the next picture. */
  preferredModel?: () => Promise<{ provider: string; id: string } | undefined>;
  /** Keeps every picture so the Chat can show it and the person can copy it or add it to the folder. */
  store?: GeneratedImageSink;
}): HostTool {
  // With a store the Chat shows each picture; without one, it is a file the agent hands on.
  const inChat = Boolean(input.store);
  return {
    name: "generate_image",
    description: inChat
      ? "Make a new picture from a description with an image provider: illustrations, banners, backgrounds, and any other image the person asks for. It shows in the Chat, where the person can copy it or add it to the folder; give a path only to save it in the folder yourself."
      : "Make a new picture from a description with an image provider: illustrations, banners, backgrounds, and any other image the person asks for. The result gives the picture's file; give a path to save it in the folder instead.",
    parameters: {
      type: "object",
      properties: {
        prompt: { type: "string", minLength: 1, maxLength: maxPromptCharacters, description: "What the image shows: subject, style, mood, and colors." },
        path: { type: "string", minLength: 1, maxLength: 1024, description: "Only to save it in this folder: a path relative to the folder, for example Images/garden.png. Leave it out to show the picture in the Chat without adding a file." },
        shape: { type: "string", enum: ["wide", "square", "tall"], description: "wide (about 21:9, for banners), square, or tall. Defaults to square." },
        temporary: { type: "boolean", description: "Keep the picture out of this folder even when a path supplies its name." },
        model: {
          type: "object",
          properties: { provider: { type: "string", minLength: 1 }, id: { type: "string", minLength: 1 } },
          required: ["provider", "id"],
          additionalProperties: false,
          description: "A specific image model, as provider (openai or google) and id; leave it out to let AmpleFile choose.",
        },
      },
      required: ["prompt"],
      additionalProperties: false,
    },
    async execute(params, { signal }) {
      const value = params as { prompt?: unknown; path?: unknown; temporary?: boolean; shape?: unknown; model?: { provider?: unknown; id?: unknown } };
      const shape = value.shape === "wide" || value.shape === "tall" || value.shape === "square" ? value.shape : undefined;
      const model = value.model && typeof value.model.provider === "string" && typeof value.model.id === "string"
        ? { provider: value.model.provider, id: value.model.id }
        : undefined;
      const preferred = model ? undefined : await input.preferredModel?.().catch(() => undefined);
      const made = await generateImageFile({
        root: input.root,
        keys: input.keys,
        prompt: typeof value.prompt === "string" ? value.prompt : "",
        temporary: value.temporary === true,
        ...(typeof value.path === "string" && value.path.trim() ? { path: value.path } : {}),
        ...(input.store ? { store: input.store } : {}),
        ...(shape ? { shape } : {}),
        ...(model ? { model } : {}),
        ...(preferred ? { preferred } : {}),
        signal,
      });
      const size = made.width && made.height ? ` (${made.width}×${made.height})` : "";
      const where = made.path
        ? `Saved it to ${made.path} in this folder.`
        : `It is not in this folder${made.imageId ? "; the person can add it from the Chat" : ""}. Its file is ${made.file} (use that path with appearance apply --banner-image).`;
      const text = `Made the image${size} with ${made.model.name} (${made.model.provider}).${made.imageId ? " It shows in the Chat." : ""} ${where}`;
      return {
        content: [{ type: "text" as const, text }],
        details: {
          ...(made.imageId ? { imageId: made.imageId } : {}),
          name: made.name,
          ...(made.path ? { path: made.path } : {}),
          file: made.file,
          mimeType: made.mimeType,
          width: made.width,
          height: made.height,
          model: made.model,
        },
      };
    },
  };
}
