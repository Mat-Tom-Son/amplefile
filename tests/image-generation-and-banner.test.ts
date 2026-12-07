import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, renameSync, symlinkSync, writeFileSync } from "node:fs";
import { chmod, link, mkdir, mkdtemp, open, readdir, readFile, rm, stat, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import test from "node:test";
import { deflateSync } from "node:zlib";

import { checkReferencePictures, chooseImageModel, createImageGenerationTool, generateImageFile, listImageModels, type CodexPictureRequest } from "../src/local/agent/image-generation-tool.js";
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
  await assert.rejects(() => chooseImageModel(memoryImageKeys()), /No picture maker is set up/);
  assert.ok((await listImageModels(memoryImageKeys({ google: "k2" }))).every((model) => model.provider === "google"));
  assert.deepEqual(await listImageModels(memoryImageKeys()), [], "no key, nothing listed");
});

test("reference pictures are ordinary pictures inside the folder, few and bounded, and reach Codex as absolute paths", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-image-references-"));
  const outside = await mkdtemp(join(tmpdir(), "amplefile-image-outside-"));
  t.after(() => Promise.all([rm(root, { recursive: true, force: true }), rm(outside, { recursive: true, force: true })]));
  await mkdir(join(root, "Style"));
  await mkdir(join(root, ".amplefile"));
  await writeFile(join(root, "Style", "garden.png"), png(4, 4));
  await writeFile(join(root, "notes.txt"), "Not a picture.");
  await writeFile(join(root, ".amplefile", "hidden.png"), png(4, 4));
  await writeFile(join(outside, "away.png"), png(4, 4));
  await symlink(join(outside, "away.png"), join(root, "linked.png"));
  await writeFile(join(root, "huge.png"), Buffer.concat([png(4, 4), Buffer.alloc(20 * 1024 * 1024)]));
  const real = await checkReferencePictures(root, ["Style/garden.png", join(root, "Style", "garden.png")]);
  assert.equal(real.length, 1, "two spellings of one picture are one reference");
  assert.match(real[0]!, /Style\/garden\.png$/);
  for (const [path, refusal] of [
    [join(outside, "away.png"), /not inside this folder/], ["../away.png", /not inside this folder/], ["linked.png", /not an ordinary file/],
    [".amplefile/hidden.png", /not an ordinary file/], ["notes.txt", /not a PNG, JPEG, WebP, or GIF/], ["missing.png", /no picture/],
    ["huge.png", /larger than 20 MB/],
  ] as const) await assert.rejects(checkReferencePictures(root, [path]), refusal, path);
  await assert.rejects(checkReferencePictures(root, Array.from({ length: 5 }, () => "Style/garden.png")), /at most 4/);

  const asked: CodexPictureRequest[] = [];
  const codex = { ready: async () => true, make: async (request: CodexPictureRequest) => {
    asked.push(request);
    return { bytes: png(8, 4), mimeType: "image/png", model: { provider: "codex", id: "gpt-codex", name: "Codex" } };
  } };
  const tool = createImageGenerationTool({ root, keys: memoryImageKeys(), codex });
  assert.equal((tool.parameters as any).properties.references.maxItems, 4);
  const made = await tool.execute({ prompt: "A garden in this style", references: ["Style/garden.png"], path: "garden.png" }, { signal: new AbortController().signal, cwd: root, callId: "call-1" });
  assert.match(made.content[0]!.type === "text" ? made.content[0]!.text : "", /with Codex \(codex\)\. Saved it to garden\.png/);
  assert.deepEqual(asked.map(request => [request.prompt, request.references, request.callId, request.shape]), [["A garden in this style", real, "call-1", "square"]]);
  assert.deepEqual(await readFile(join(root, "garden.png")), png(8, 4));
  await assert.rejects(tool.execute({ prompt: "x", references: "Style/garden.png" }, { signal: new AbortController().signal, cwd: root }), /list of picture paths/);
});

test("invalid image paths are refused before requesting a picture", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-image-path-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const keys = memoryImageKeys();
  for (const path of ["/etc/banner.png", "../banner.png", "images/../../x.png", ".amplefile/banner.png", ".git/x.png"]) {
    await assert.rejects(generateImageFile({ root, keys, prompt: "A garden", path }), /relative path inside this folder|hidden|reserved/);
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

test("generation keeps its destination directory when another folder takes the same name", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-image-directory-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const directory = join(root, "Pictures");
  await mkdir(directory);
  const providers = stubImageProviders(() => {
    renameSync(directory, join(root, "Original"));
    mkdirSync(directory);
    return { body: { data: [{ b64_json: png(2, 2).toString("base64") }] } };
  });
  t.after(() => providers.restore());
  await assert.rejects(generateImageFile({ root, keys: memoryImageKeys({ openai: "test" }), prompt: "A garden", path: "Pictures/new/banner.png" }), /destination changed/);
  assert.deepEqual(await readdir(directory), []);
});

test("a generated image only replaces the unchanged file named before generation", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-image-destination-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const jpeg = Buffer.from([0xff, 0xd8, 0xff, 0xd9]);
  const target = join(root, "garden.jpg");
  const keys = memoryImageKeys({ openai: "test" });
  let writeDuringGeneration = true;
  const providers = stubImageProviders(() => {
    if (writeDuringGeneration) writeFileSync(target, "my picture");
    return { body: { data: [{ b64_json: jpeg.toString("base64") }] } };
  });
  t.after(() => providers.restore());
  for (const path of ["garden.png", "garden.jpg"]) {
    await assert.rejects(generateImageFile({ root, keys, prompt: "A garden", path }), /destination changed|already exists/i);
    assert.equal(await readFile(target, "utf8"), "my picture");
    await rm(target);
  }
  await writeFile(target, "my existing picture");
  await assert.rejects(generateImageFile({ root, keys, prompt: "A garden", path: "garden.jpg" }), /destination changed/);
  assert.equal(await readFile(target, "utf8"), "my picture");
  writeDuringGeneration = false;
  await assert.rejects(generateImageFile({ root, keys, prompt: "A garden", path: "garden" }), /already exists/i);
  const saved = await generateImageFile({ root, keys, prompt: "A garden", path: "garden.jpg" });
  assert.equal(saved.path, "garden.jpg");
  assert.deepEqual(await readFile(target), jpeg);
});

test("a provider's format label cannot replace a PNG with GIF bytes", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-image-format-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  await writeFile(join(root, "garden.png"), "original");
  const gif = Buffer.from("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==", "base64");
  const providers = stubImageProviders(() => ({ body: { output_image: { data: gif.toString("base64"), mime_type: "image/png" } } }));
  t.after(() => providers.restore());
  const saved = await generateImageFile({ root, keys: memoryImageKeys({ google: "test" }), prompt: "A garden", path: "garden.png" });
  assert.equal(saved.path, "garden.gif");
  assert.deepEqual(await readFile(saved.file), gif);
  assert.equal(await readFile(join(root, "garden.png"), "utf8"), "original");
});

test("replacing an image keeps its Finder tags, resource fork, extended attributes and explicit ACL", { skip: process.platform !== "darwin" }, async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-image-metadata-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const file = join(root, "garden.png");
  await writeFile(file, "original");
  const tags = "com.apple.metadata:_kMDItemUserTags";
  execFileSync("/usr/bin/xattr", ["-w", tags, '<plist version="1.0"><array><string>Garden</string></array></plist>', file]);
  execFileSync("/usr/bin/xattr", ["-w", "org.amplefile.test", "my attribute", file]);
  execFileSync("/bin/chmod", ["+a", "everyone allow readattr", file]);
  await writeFile(file + "/..namedfork/rsrc", "my fork");
  const metadata = () => [
    execFileSync("/usr/bin/xattr", ["-px", tags, file], { encoding: "utf8" }),
    execFileSync("/usr/bin/xattr", ["-p", "org.amplefile.test", file], { encoding: "utf8" }),
    execFileSync("/bin/ls", ["-le", file], { encoding: "utf8" }).split("\n").slice(1),
  ];
  const original = metadata();
  const picture = png(2, 2);
  const providers = stubImageProviders(() => ({ body: { data: [{ b64_json: picture.toString("base64") }] } }));
  t.after(() => providers.restore());
  await generateImageFile({ root, keys: memoryImageKeys({ openai: "test" }), prompt: "A garden", path: "garden.png" });
  assert.deepEqual(await readFile(file), picture);
  assert.equal(await readFile(file + "/..namedfork/rsrc", "utf8"), "my fork");
  assert.deepEqual(metadata(), original);
});

test("replacing a Linux image preserves the binary user attribute, POSIX ACL, owner, group and permission bits", { skip: process.platform !== "linux" }, async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-linux-image-metadata-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const file = join(root, "garden.png");
  await writeFile(file, "original");
  const setup = execFileSync("/usr/bin/python3", ["-I", "-S", "-c", `
import errno, os, struct, sys
file = sys.argv[1]
# Linux on-disk ACL version 2: owner, named user, group, mask, other.
acl = struct.pack("<I", 2) + b"".join(struct.pack("<HHI", tag, perm, uid) for tag, perm, uid in
    [(1, 6, 0xffffffff), (2, 4, 65534), (4, 0, 0xffffffff), (16, 4, 0xffffffff), (32, 0, 0xffffffff)])
try:
    os.setxattr(file, "user.amplefile.image-test", bytes(range(256)))
    os.setxattr(file, "system.posix_acl_access", acl)
except OSError as error:
    if error.errno != errno.EOPNOTSUPP:
        raise
    print("unsupported")
`, file], { encoding: "utf8" });
  if (setup.trim() === "unsupported") return t.skip("The temporary filesystem lacks POSIX ACLs or xattrs.");
  await chmod(file, 0o640);
  const metadata = async () => {
    const { uid, gid, mode } = await stat(file);
    const attributes = execFileSync("/usr/bin/python3", ["-I", "-S", "-c", `
import os, sys
for name in sorted(os.listxattr(sys.argv[1])):
    print(os.fsencode(name).hex(), os.getxattr(sys.argv[1], name).hex())
`, file], { encoding: "utf8" });
    return { uid, gid, mode, attributes };
  };
  const original = await metadata();
  const picture = png(2, 2);
  const providers = stubImageProviders(() => ({ body: { data: [{ b64_json: picture.toString("base64") }] } }));
  t.after(() => providers.restore());
  await generateImageFile({ root, keys: memoryImageKeys({ openai: "test" }), prompt: "A garden", path: "garden.png" });
  assert.deepEqual(await readFile(file), picture);
  assert.deepEqual(await metadata(), original);
});

test("generating a Linux image leaves an original with set-user-ID or set-group-ID permissions in place", { skip: process.platform !== "linux" }, async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-linux-image-setid-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const file = join(root, "garden.png");
  await writeFile(file, "original");
  const providers = stubImageProviders(() => ({ body: { data: [{ b64_json: png(2, 2).toString("base64") }] } }));
  t.after(() => providers.restore());
  for (const mode of [0o4750, 0o2750]) {
    await chmod(file, mode);
    await assert.rejects(generateImageFile({ root, keys: memoryImageKeys({ openai: "test" }), prompt: "A garden", path: "garden.png" }), /could not preserve.*Linux file information/i);
    assert.equal((await stat(file)).mode & 0o7777, mode);
    assert.equal(await readFile(file, "utf8"), "original");
    assert.deepEqual(await readdir(root), ["garden.png"]);
  }
});

test("a writable Linux image whose metadata cannot be read keeps its original bytes", { skip: process.platform !== "linux" || process.getuid?.() === 0 }, async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-linux-image-unreadable-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const file = join(root, "garden.png");
  await writeFile(file, "original", { mode: 0o200 });
  const providers = stubImageProviders(() => ({ body: { data: [{ b64_json: png(2, 2).toString("base64") }] } }));
  t.after(() => providers.restore());
  await assert.rejects(generateImageFile({ root, keys: memoryImageKeys({ openai: "test" }), prompt: "A garden", path: "garden.png" }), /could not preserve.*Linux file information/i);
  assert.equal((await stat(file)).mode & 0o777, 0o200);
  await chmod(file, 0o600);
  assert.equal(await readFile(file, "utf8"), "original");
  assert.deepEqual(await readdir(root), ["garden.png"]);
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
  await mkdir(join(root, "Café"));
  await symlink(dirname(root), join(sandbox, "alias"));
  await api.actFacade.registerConnectedFolder({ connectedFolderRoot: join(sandbox, "alias", basename(root), "Café") });
  const providers = stubImageProviders(() => ({ body: { data: [{ b64_json: png(1, 1).toString("base64") }] } }));
  t.after(() => providers.restore());
  for (const name of process.platform === "linux" ? ["Café"] : ["Café", "Café".normalize("NFD")]) {
    await assert.rejects(generateImageFile({ root, keys: memoryImageKeys({ openai: "test" }), prompt: "A garden", path: name + "/Pictures/new.png" }), /belongs to the .* Connected Folder/);
  }
  assert.equal(providers.calls.length, 0);
  await assert.rejects(readFile(join(root, "Café/Pictures/new.png")), { code: "ENOENT" });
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
