import assert from "node:assert/strict";
import { symlinkSync } from "node:fs";
import { link, mkdir, mkdtemp, open, readdir, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { deflateSync } from "node:zlib";

import { chooseImageModel, createImageGenerationTool, generateImageFile, listImageModels, resolveImagePath } from "../src/local/agent/image-generation-tool.js";
import { parseAmpleFileCliActArgv } from "../src/local/cli/act-commands.js";
import { AmpleFileCliError } from "../src/local/cli/protocol.js";
import { startLocalApi } from "../src/local/server.js";
import { memoryImageKeys, stubImageProviders } from "./support/image-providers.js";

/** A tiny, real PNG (solid color) that the canvas can decode. */
function png(width: number, height: number, rgb: [number, number, number] = [47, 125, 109]): Buffer {
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (bytes: Buffer) => {
    let c = 0xffffffff;
    for (const byte of bytes) c = crcTable[(c ^ byte) & 0xff]! ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
    const length = Buffer.alloc(4); length.writeUInt32BE(data.length);
    const sum = Buffer.alloc(4); sum.writeUInt32BE(crc(body));
    return Buffer.concat([length, body, sum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0); header.writeUInt32BE(height, 4);
  header[8] = 8; header[9] = 2; // 8-bit RGB
  const rows = Buffer.concat(Array.from({ length: height }, () => Buffer.concat([Buffer.from([0]), Buffer.from(Array.from({ length: width }, () => rgb).flat())])));
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", header), chunk("IDAT", deflateSync(rows)), chunk("IEND", Buffer.alloc(0))]);
}

test("AmpleFile picks a preferred model among the providers with a key, and says what is missing", async () => {
  const both = memoryImageKeys({ openai: "k1", google: "k2" });
  assert.equal((await chooseImageModel(both)).id, "gemini-3.1-flash-image");
  assert.equal((await chooseImageModel(memoryImageKeys({ openai: "k1" }))).id, "gpt-image-2", "the same preference finds the next provider's model");
  assert.equal((await chooseImageModel(both, { provider: "openai", id: "gpt-image-1" })).id, "gpt-image-1");
  await assert.rejects(() => chooseImageModel(both, { provider: "openai", id: "dall-e-9" }), /not an available image model/);
  await assert.rejects(() => chooseImageModel(memoryImageKeys({ google: "k2" }), { provider: "openai", id: "gpt-image-2" }), /add its provider's API key in Settings → AI Providers/);
  await assert.rejects(() => chooseImageModel(memoryImageKeys()), /No image provider has an API key/);
  assert.ok((await listImageModels(memoryImageKeys({ google: "k2" }))).every((model) => model.provider === "google"));
  assert.deepEqual(await listImageModels(memoryImageKeys()), [], "no key, nothing listed");
});

test("image paths stay inside the folder, avoid hidden folders, and follow the format the model returned", () => {
  const root = "/tmp/connected-folder";
  assert.equal(resolveImagePath(root, "images/banner.png", "image/png"), "images/banner.png");
  assert.equal(resolveImagePath(root, "images/banner.png", "image/jpeg"), "images/banner.jpg");
  assert.equal(resolveImagePath(root, "images/banner", "image/webp"), "images/banner.webp");
  assert.equal(resolveImagePath(root, "notes.v2", "image/png"), "notes.v2.png");
  for (const bad of ["/etc/banner.png", "../banner.png", "images/../../x.png", ".amplefile/banner.png", ".git/x.png", ""]) {
    assert.throws(() => resolveImagePath(root, bad, "image/png"), /relative path inside this folder|hidden|reserved/, bad);
  }
});

test("a linked image destination is refused before requesting a picture", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-image-path-"));
  t.after(() => rm(sandbox, { recursive: true, force: true }));
  const root = join(sandbox, "folder");
  const outside = join(sandbox, "other");
  await mkdir(root);
  await mkdir(outside);
  await symlink(outside, join(root, "Images"));
  const providers = stubImageProviders(() => ({ status: 400, body: {} }));
  t.after(() => providers.restore());
  await assert.rejects(
    generateImageFile({ root, keys: memoryImageKeys({ openai: "test" }), prompt: "A garden", path: "Images/banner.png" }),
    /symbolic link/i,
  );
  assert.equal(providers.calls.length, 0);
  await writeFile(join(outside, "kept.png"), "original");
  await link(join(outside, "kept.png"), join(root, "kept.png"));
  await assert.rejects(
    generateImageFile({ root, keys: memoryImageKeys({ openai: "test" }), prompt: "A garden", path: "kept.png" }),
    /single link/,
  );
  assert.equal(providers.calls.length, 0);
  assert.equal(await readFile(join(outside, "kept.png"), "utf8"), "original");
});

test("an image path changed while the provider worked is checked again before saving", async t => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-image-change-"));
  t.after(() => rm(sandbox, { recursive: true, force: true }));
  const root = join(sandbox, "folder");
  const other = join(sandbox, "other");
  await mkdir(root);
  await mkdir(other);
  await writeFile(join(other, "banner.png"), "original");
  const providers = stubImageProviders(() => {
    symlinkSync(other, join(root, "Images"));
    return { body: { data: [{ b64_json: png(2, 2).toString("base64") }] } };
  });
  t.after(() => providers.restore());
  await assert.rejects(
    generateImageFile({ root, keys: memoryImageKeys({ openai: "test" }), prompt: "A garden", path: "Images/banner.png" }),
    /symbolic link/i,
  );
  assert.equal(await readFile(join(other, "banner.png"), "utf8"), "original");
});

test("a partial image write preserves the existing picture and removes the unfinished file", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-image-full-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const file = join(root, "garden.png");
  await writeFile(file, "original");
  const reader = await open(file, "r");
  const prototype = Object.getPrototypeOf(reader);
  await reader.close();
  t.mock.method(prototype, "writeFile", async function (this: typeof reader) {
    await this.write("partial");
    throw Object.assign(new Error("Disk full"), { code: "ENOSPC" });
  });
  const providers = stubImageProviders(() => ({ body: { data: [{ b64_json: png(2, 2).toString("base64") }] } }));
  t.after(() => providers.restore());
  await assert.rejects(generateImageFile({ root, keys: memoryImageKeys({ openai: "test" }), prompt: "A garden", path: "garden.png" }), { code: "ENOSPC" });
  assert.equal(await readFile(file, "utf8"), "original");
  assert.deepEqual(await readdir(root), ["garden.png"]);
});

test("a parent Worker cannot save a picture inside a separately registered Connected Folder", async t => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-image-ownership-"));
  const api = await startLocalApi({ port: 0, stateBase: join(sandbox, "state"), connectedFolderBase: join(sandbox, "content"), loadEnv: false });
  t.after(async () => { await api.close(); await rm(sandbox, { recursive: true, force: true }); });
  const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Pictures" });
  const root = connectedFolder.connectedFolderRoot;
  await mkdir(join(root, "Child"));
  await api.actFacade.registerConnectedFolder({ connectedFolderRoot: join(root, "Child") });
  const providers = stubImageProviders(() => ({ body: { data: [{ b64_json: png(1, 1).toString("base64") }] } }));
  t.after(() => providers.restore());
  await assert.rejects(generateImageFile({ root, keys: memoryImageKeys({ openai: "test" }), prompt: "A garden", path: "Child/Pictures/new.png" }), /belongs to the Child Connected Folder/);
  assert.equal(providers.calls.length, 0);
  await assert.rejects(readFile(join(root, "Child/Pictures/new.png")), { code: "ENOENT" });
});

test("an image transport error exposes only local recovery instructions", async t => {
  t.mock.method(globalThis, "fetch", async () => { throw new Error("Network failure for synthetic-key"); });
  await assert.rejects(
    generateImageFile({ root: tmpdir(), keys: memoryImageKeys({ google: "synthetic-key" }), prompt: "A garden" }),
    { message: "Could not reach Google. Check the connection and try again." },
  );
});

test("generate_image calls the provider with the stored key and the chosen model, saves the picture, and reports plainly", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-image-tool-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const picture = png(42, 18);
  let answer: { status?: number; body: unknown } | null = null;
  const providers = stubImageProviders((call) => answer ?? (call.url.includes("openai")
    ? { body: { data: [{ b64_json: picture.toString("base64") }] } }
    : { body: { steps: [{ type: "model_output", content: [{ type: "text", text: "Here is your banner." }, { type: "image", data: picture.toString("base64") }] }] } }));
  t.after(() => providers.restore());
  const keys = memoryImageKeys({ openai: "test-openai-key", google: "test-google-key" });

  await mkdir(join(root, "images"));
  const banner = join(root, "images", "banner.png");
  await writeFile(banner, "original");
  const original = await open(banner, "r");
  t.after(() => original.close());
  const made = await generateImageFile({ root, keys, prompt: "Soft teal paper waves, no text", path: "images/banner.png", shape: "wide" });
  assert.equal(await original.readFile("utf8"), "original", "a reader of the existing picture keeps the complete original");
  assert.equal(made.path, "images/banner.png");
  assert.deepEqual(await readFile(join(root, "images", "banner.png")), picture);
  assert.equal(made.width, 42);
  assert.equal(made.height, 18);
  assert.deepEqual(made.model, { provider: "google", id: "gemini-3.1-flash-image", name: "Nano Banana 2 (Gemini 3.1 Flash Image)" });
  assert.equal(providers.calls[0]!.url, "https://generativelanguage.googleapis.com/v1beta/interactions");
  assert.equal(providers.calls[0]!.auth, "test-google-key");
  assert.deepEqual(providers.calls[0]!.body.response_format, { type: "image", mime_type: "image/png", aspect_ratio: "16:9" });

  // The Settings choice is used when the caller names none.
  const tool = createImageGenerationTool({ root, keys, preferredModel: async () => ({ provider: "openai", id: "gpt-image-2" }) });
  const result = await tool.execute({ prompt: "A square receipt icon, no text", path: "icon.png", shape: "square" }, { signal: new AbortController().signal, cwd: root });
  assert.equal(providers.calls[1]!.url, "https://api.openai.com/v1/images/generations");
  assert.equal(providers.calls[1]!.auth, "Bearer test-openai-key");
  assert.equal(providers.calls[1]!.body.model, "gpt-image-2");
  assert.equal(providers.calls[1]!.body.size, "1024x1024");
  assert.match((result.content[0] as { text: string }).text, /^Made the image \(42×18\) with GPT Image 2 \(openai\)\. Saved it to icon\.png in this folder\.$/);
  assert.doesNotMatch((result.content[0] as { text: string }).text, /shows in the Chat/, "without a store, nothing claims the Chat shows it");
  assert.equal(result.content.length, 1);

  // A temporary picture (a banner about to be applied) never lands in the folder.
  const temporary = await generateImageFile({ root, keys, prompt: "A banner", path: "nested/banner.png", temporary: true, shape: "wide" });
  assert.equal(temporary.path, undefined);
  assert.ok(temporary.file.startsWith(join(tmpdir(), "amplefile-images")), temporary.file);
  assert.ok(temporary.file.endsWith("/banner.png"));
  assert.deepEqual(await readFile(temporary.file), picture);
  await assert.rejects(() => readFile(join(root, "nested", "banner.png")), /ENOENT/);
  await rm(dirname(temporary.file), { recursive: true, force: true });

  // Failures say what happened instead of writing anything.
  answer = { body: { steps: [{ type: "model_output", content: [{ type: "text", text: "I can't draw that." }] }] } };
  await assert.rejects(() => generateImageFile({ root, keys, prompt: "x", path: "nope.png" }), /returned no image/);
  answer = { status: 403, body: { error: { message: "Access denied for test-openai-key" } } };
  await assert.rejects(
    () => generateImageFile({ root, keys, prompt: "x", path: "x.png", model: { provider: "openai", id: "gpt-image-2" } }),
    (error: Error) => error.message.includes("HTTP 403") && !error.message.includes("test-openai-key"),
  );
  await assert.rejects(() => readFile(join(root, "nope.png")), /ENOENT/);
});

test("appearance apply changes just the named banner image, icon, or color, and undo steps back", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-appearance-parts-"));
  t.after(() => rm(sandbox, { recursive: true, force: true }));
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,

  });
  try {
    const facade = api.actFacade;
    const { connectedFolder } = await facade.createConnectedFolder({ name: "Receipts" });
    await mkdir(join(connectedFolder.connectedFolderRoot, "images"), { recursive: true });
    await writeFile(join(connectedFolder.connectedFolderRoot, "images", "banner.png"), png(2400, 1000));
    const current = async () => {
      const body = await (await fetch(`${api.origin}/api/appearance`)).json() as { appearance: { customizations: Record<string, any> } };
      return body.appearance.customizations[connectedFolder.id] ?? null;
    };

    const applied = await facade.connectedFoldersAppearanceApply({
      connectedFolder: connectedFolder.id,
      parts: { bannerImagePath: "images/banner.png", icon: "Receipt", color: "#2F7D6D" },
      cwd: connectedFolder.connectedFolderRoot,
    });
    assert.equal(applied.proposalName, "banner image, icon, and color");
    let look = await current();
    assert.match(look?.bannerImage ?? "", /^data:image\/(png|jpeg);base64,/);
    assert.ok((look?.bannerImage ?? "").length <= 700_000, "within the stored bound");
    assert.equal(look?.iconName, "receipt");
    assert.equal(look?.primary?.referenceHex, "#2f7d6d");

    // Only the color changes; the banner and icon stay.
    const banner = look?.bannerImage;
    await facade.connectedFoldersAppearanceApply({ connectedFolder: connectedFolder.id, parts: { color: "#7a4cc2" }, cwd: connectedFolder.connectedFolderRoot });
    look = await current();
    assert.equal(look?.bannerImage, banner);
    assert.equal(look?.iconName, "receipt");
    assert.equal(look?.primary?.referenceHex, "#7a4cc2");
    const undone = await facade.connectedFoldersAppearanceUndo({ connectedFolder: connectedFolder.id });
    assert.ok(undone.restoredAppearanceRef);
    assert.equal((await current())?.primary?.referenceHex, "#2f7d6d", "undo is one step back");

    for (const [parts, code, pattern] of [
      [{ bannerImagePath: "images/missing.png" }, "notFound", /was not found/],
      [{ bannerImagePath: "notes.txt" }, "usage", /PNG, JPEG, WebP, or GIF/],
      [{ color: "teal" }, "usage", /hex color/],
      [{ icon: "../etc" }, "usage", /icon name/],
      [{}, "usage", /banner image, icon, or color/],
    ] as const) {
      await assert.rejects(
        () => facade.connectedFoldersAppearanceApply({ connectedFolder: connectedFolder.id, parts, cwd: connectedFolder.connectedFolderRoot }),
        (error: unknown) => error instanceof AmpleFileCliError && error.code === code && pattern.test(error.message),
        JSON.stringify(parts),
      );
    }
    assert.equal((await current())?.primary?.referenceHex, "#2f7d6d", "a refusal changes nothing");
  } finally {
    await api.close();
  }
});

test("the CLI takes a proposal or named parts, never both", () => {
  const parsed = parseAmpleFileCliActArgv(["connected-folders", "appearance", "apply", "--connected-folder", "Receipts", "--banner-image", "images/banner.png", "--icon", "receipt"]);
  assert.deepEqual(parsed.appearanceParts, { bannerImagePath: "images/banner.png", icon: "receipt" });
  assert.equal(parsed.proposalPath, undefined);
  assert.equal(parseAmpleFileCliActArgv(["connected-folders", "appearance", "apply", "--connected-folder", "Receipts", "--proposal", "look.json"]).proposalPath, "look.json");
  assert.throws(() => parseAmpleFileCliActArgv(["connected-folders", "appearance", "apply", "--connected-folder", "Receipts", "--proposal", "look.json", "--color", "#112233"]), /not both/);
  assert.throws(() => parseAmpleFileCliActArgv(["connected-folders", "appearance", "apply", "--connected-folder", "Receipts"]), /--proposal <path>, or at least one of/);
});
