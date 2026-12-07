/**
 * generate_image: a Worker or AmpleFile Agent tool that makes a picture, either
 * by calling an image provider's own API with the key saved in Settings → AI
 * Providers, or by asking Codex's own picture tool under the person's Codex
 * sign-in through a child Chat. It keeps the picture for the Chat to show or
 * saves it as an ordinary file in the folder the session works in, where
 * History captures it like any other change (docs/image-generation.md).
 */
import { randomUUID } from "node:crypto";
import { lstat, mkdir, open, realpath, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, dirname, isAbsolute, join, relative, sep } from "node:path";

import { imageFileName, prepareImagePublication } from "./image-publication.js";
import { imageDimensions } from "../image-resize.js";
import { sniffImageMimeType } from "../conversation-context.js";
import { resolveConnectedFolderPath } from "../connected-folder.js";
import { ordinaryDirectoryRoot } from "../ordinary-directory.js";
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

const maxPromptCharacters = 32_000;
/** Reference pictures: how many, and how large each may be. */
export const maxReferencePictures = 4;
export const maxReferenceBytes = 20 * 1024 * 1024;

/** The Codex choice in Settings → AI Models → Image Model: Codex's own picture tool under the person's ChatGPT sign-in. */
export const codexImageModel = { provider: "codex", id: "codex", name: "Codex · ChatGPT sign-in" } as const;

const isCodex = (choice?: { provider: string }) => choice?.provider === codexImageModel.provider;

/** The image models of every provider with a saved key. */
export async function listImageModels(keys: ImageProviderKeys): Promise<DirectImageModel[]> {
  const withKey = new Set(await keys.configured());
  return directImageModels.filter((model) => withKey.has(model.provider));
}

/** Where pictures are kept for the Chat to show (GeneratedImageStore in the app). */
export interface GeneratedImageSink {
  save(bytes: Buffer, mimeType: string, name: string): Promise<{ id: string; name: string; file: string }>;
}

/** One picture asked of Codex. */
export interface CodexPictureRequest {
  prompt: string;
  shape: ImageShape;
  /** Absolute paths of checked reference pictures inside the folder. */
  references: string[];
  /** The harness's own identity for this tool call, so a retried call asks Codex once. */
  callId?: string;
  signal?: AbortSignal;
}

/** Codex's own picture tool, reached through a child Chat in the same Connected Folder. */
export interface CodexPictureMaker {
  /** Codex is installed, signed in, and Ready. */
  ready(): Promise<boolean>;
  make(request: CodexPictureRequest): Promise<{ bytes: Buffer; mimeType: string; model: { provider: string; id: string; name: string } }>;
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
  /** Reference pictures were given but the model that made the picture takes none. */
  referencesUnused?: boolean;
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
  if (!first) throw noPictureMaker();
  return first;
}

function noPictureMaker(): Error {
  return new Error("No picture maker is set up. If you have a picture tool of your own, make the picture with that. Otherwise tell the person that pictures need Codex signed in (Settings → AI Providers → AI Agent Apps) or an OpenAI or Google API key (Settings → AI Providers → Image Providers).");
}

/** Who makes a picture: an image provider's model with its key, or Codex under its own sign-in. */
export type ImageRoute = { kind: "provider"; model: DirectImageModel } | { kind: "codex" };

/**
 * The model named for one picture wins. Otherwise the Settings choice while it is
 * available, then Automatic: an API-key model when a key is saved, else Codex while
 * it is Ready, else the "pictures need…" refusal.
 */
export async function chooseImageRoute(
  keys: ImageProviderKeys,
  codexReady: () => Promise<boolean>,
  requested?: { provider: string; id: string },
  preferred?: { provider: string; id: string },
): Promise<ImageRoute> {
  if (isCodex(requested)) {
    if (await codexReady()) return { kind: "codex" };
    throw new Error("Codex is not ready to make pictures. Leave the model out to use another, or ask the person to sign in to Codex in Settings → AI Providers.");
  }
  if (requested) return { kind: "provider", model: await chooseImageModel(keys, requested) };
  if (isCodex(preferred) && await codexReady()) return { kind: "codex" };
  if ((await listImageModels(keys)).length) return { kind: "provider", model: await chooseImageModel(keys, undefined, isCodex(preferred) ? undefined : preferred) };
  if (await codexReady()) return { kind: "codex" };
  throw noPictureMaker();
}

/**
 * Reference pictures, as Connected Folder–relative or absolute paths: each an
 * ordinary PNG, JPEG, WebP, or GIF file inside the folder, reached through no
 * link, outside `.amplefile` and `.pi`, and at most 20 MB. Returns absolute paths.
 */
export async function checkReferencePictures(folder: string, paths: readonly string[]): Promise<string[]> {
  if (paths.length > maxReferencePictures) throw new Error(`Pass at most ${maxReferencePictures} reference pictures.`);
  const root = await ordinaryDirectoryRoot(folder);
  const checked: string[] = [];
  for (const given of paths) {
    const trimmed = given.trim();
    // An absolute path may name the folder through another spelling of its parents (/var and /private/var).
    const absolute = isAbsolute(trimmed) ? join(await realpath(dirname(trimmed)).catch(() => dirname(trimmed)), basename(trimmed)) : undefined;
    const inside = absolute ? relative(root, absolute) : trimmed;
    if (!inside || inside === ".." || inside.startsWith(`..${sep}`) || isAbsolute(inside)) {
      throw new Error(`The reference picture ${given} is not inside this folder. Use pictures in the folder.`);
    }
    let file: string;
    try {
      file = resolveConnectedFolderPath(root, inside.split(sep).join("/"));
    } catch {
      throw new Error(`The reference picture ${given} is not an ordinary file inside this folder.`);
    }
    const info = await lstat(file).catch(() => undefined);
    if (!info?.isFile()) throw new Error(`There is no picture at ${given}.`);
    if (info.size > maxReferenceBytes) throw new Error(`The reference picture ${given} is larger than 20 MB.`);
    const handle = await open(file, "r");
    const head = Buffer.alloc(16);
    try { await handle.read(head, 0, head.length, 0); } finally { await handle.close(); }
    if (!sniffImageMimeType(head)) throw new Error(`${given} is not a PNG, JPEG, WebP, or GIF picture.`);
    if (!checked.includes(file)) checked.push(file);
  }
  return checked;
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
  /** The person's Settings choice (Settings → AI Models → Image Model). */
  preferred?: { provider: string; id: string };
  /** Pictures to use as style or content examples. */
  references?: readonly string[];
  /** Codex's own picture tool; without one, only API-key models make pictures. */
  codex?: CodexPictureMaker;
  callId?: string;
  /** Keeps the picture for the Chat to show; without one, an unsaved picture goes to temporary space. */
  store?: GeneratedImageSink;
  signal?: AbortSignal;
}): Promise<GeneratedImage> {
  const prompt = input.prompt.trim();
  if (!prompt) throw new Error("Describe the image to make.");
  if (prompt.length > maxPromptCharacters) throw new Error(`Keep the description under ${maxPromptCharacters.toLocaleString("en-US")} characters.`);
  const references = input.references?.length ? await checkReferencePictures(input.root, input.references) : [];
  const requestedPath = input.path?.trim() ?? "";
  const publish = requestedPath && !input.temporary ? await prepareImagePublication(input.root, requestedPath) : undefined;
  const shape = input.shape ?? "square";
  const codex = input.codex;
  const route = await chooseImageRoute(input.keys, async () => Boolean(await codex?.ready().catch(() => false)), input.model, input.preferred);
  let image: { bytes: Buffer; mimeType: string };
  let model: { provider: string; id: string; name: string };
  if (route.kind === "codex") {
    const made = await codex!.make({ prompt, shape, references, ...(input.callId ? { callId: input.callId } : {}), ...(input.signal ? { signal: input.signal } : {}) });
    image = made;
    model = made.model;
  } else {
    const apiKey = await input.keys.get(route.model.provider);
    if (!apiKey) throw new Error(`${route.model.name} needs an API key for ${imageProviderName(route.model.provider)}. Add one in Settings → AI Providers.`);
    image = await generateDirectImage({ model: route.model, prompt, shape, apiKey, signal: input.signal });
    model = { provider: route.model.provider, id: route.model.id, name: route.model.name };
  }
  input.signal?.throwIfAborted();
  const { bytes } = image;
  const saved = await publish?.(image.mimeType, bytes, input.signal);
  const fileName = saved ? basename(saved.path) : imageFileName(basename(requestedPath.replace(/\\/g, "/")) || nameFromPrompt(prompt), image.mimeType);
  let file = saved?.file;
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
    ...(saved ? { path: saved.path } : {}),
    file,
    name: fileName,
    ...(stored ? { imageId: stored.id } : {}),
    mimeType: image.mimeType,
    width: size?.width ?? 0,
    height: size?.height ?? 0,
    model,
    ...(references.length && route.kind === "provider" ? { referencesUnused: true } : {}),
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
  /** Codex's own picture tool, for pictures without an API key. */
  codex?: CodexPictureMaker;
  /** Keeps every picture so the Chat can show it and the person can copy it or add it to the folder. */
  store?: GeneratedImageSink;
}): HostTool {
  // With a store the Chat shows each picture; without one, it is a file the agent hands on.
  const inChat = Boolean(input.store);
  return {
    name: "generate_image",
    description: inChat
      ? "Make a new picture from a description: illustrations, banners, backgrounds, and any other image the person asks for. It shows in the Chat, where the person can copy it or add it to the folder; give a path only to save it in the folder yourself."
      : "Make a new picture from a description: illustrations, banners, backgrounds, and any other image the person asks for. The result gives the picture's file; give a path to save it in the folder instead.",
    parameters: {
      type: "object",
      properties: {
        prompt: { type: "string", minLength: 1, maxLength: maxPromptCharacters, description: "A full description of the picture: subject, composition, style, mood, colors, and any text it must show." },
        path: { type: "string", minLength: 1, maxLength: 1024, description: "Only to save it in this folder: a path relative to the folder, for example Images/garden.png. Leave it out to show the picture in the Chat without adding a file." },
        shape: { type: "string", enum: ["wide", "square", "tall"], description: "wide (about 21:9, for banners), square, or tall. Defaults to square." },
        temporary: { type: "boolean", description: "Keep the picture out of this folder even when a path supplies its name." },
        references: {
          type: "array",
          maxItems: maxReferencePictures,
          items: { type: "string", minLength: 1, maxLength: 1024 },
          description: `Up to ${maxReferencePictures} existing pictures in this folder (PNG, JPEG, WebP, or GIF; relative or absolute paths) to use as examples of style or content. Pass them when the person points at pictures to match, or asks for a new version of one. Leave it out otherwise.`,
        },
        model: {
          type: "object",
          properties: { provider: { type: "string", minLength: 1 }, id: { type: "string", minLength: 1 } },
          required: ["provider", "id"],
          additionalProperties: false,
          description: "A specific image model, as provider (openai, google, or codex) and id; leave it out to use the one chosen in Settings.",
        },
      },
      required: ["prompt"],
      additionalProperties: false,
    },
    async execute(params, { signal, callId }) {
      const value = params as { prompt?: unknown; path?: unknown; temporary?: boolean; shape?: unknown; references?: unknown; model?: { provider?: unknown; id?: unknown } };
      const shape = value.shape === "wide" || value.shape === "tall" || value.shape === "square" ? value.shape : undefined;
      const model = value.model && typeof value.model.provider === "string" && typeof value.model.id === "string"
        ? { provider: value.model.provider, id: value.model.id }
        : undefined;
      if (value.references !== undefined && (!Array.isArray(value.references) || !value.references.every((item) => typeof item === "string" && item.trim()))) {
        throw new Error("Give references as a list of picture paths in this folder.");
      }
      const references = (value.references as string[] | undefined) ?? [];
      const preferred = model ? undefined : await input.preferredModel?.().catch(() => undefined);
      const made = await generateImageFile({
        root: input.root,
        keys: input.keys,
        prompt: typeof value.prompt === "string" ? value.prompt : "",
        temporary: value.temporary === true,
        ...(typeof value.path === "string" && value.path.trim() ? { path: value.path } : {}),
        ...(input.store ? { store: input.store } : {}),
        ...(input.codex ? { codex: input.codex } : {}),
        ...(references.length ? { references } : {}),
        ...(callId ? { callId } : {}),
        ...(shape ? { shape } : {}),
        ...(model ? { model } : {}),
        ...(preferred ? { preferred } : {}),
        signal,
      });
      const size = made.width && made.height ? ` (${made.width}×${made.height})` : "";
      const where = made.path
        ? `Saved it to ${made.path} in this folder.`
        : `It is not in this folder${made.imageId ? "; the person can add it from the Chat" : ""}. Its file is ${made.file} (use that path with appearance apply --banner-image).`;
      const unused = made.referencesUnused ? ` ${made.model.name} takes no reference pictures, so it worked from the description alone.` : "";
      const text = `Made the image${size} with ${made.model.name} (${made.model.provider}).${made.imageId ? " It shows in the Chat." : ""} ${where}${unused}`;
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
