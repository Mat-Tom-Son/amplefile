import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { promisify } from "node:util";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join, relative, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const piDir = join(rootDir, "node_modules", "@earendil-works", "pi-coding-agent");

test("Pi resolves the reviewed dependency graph", async () => {
  const piRequire = createRequire(join(piDir, "package.json"));
  const lock = JSON.parse(await readFile(join(rootDir, "package-lock.json"), "utf8")) as {
    packages?: Record<string, { version?: string }>;
  };
  for (const [name, expectedVersion] of [
    ["brace-expansion", "5.0.12"],
    ["cross-spawn", "7.1.0"],
    ["minimatch", "11.0.10"],
    ["protobufjs", "7.6.5"],
    ["undici", "8.12.4"],
  ]) {
    const resolvedPackagePath = piRequire.resolve(`${name}/package.json`);
    const resolvedPackage = JSON.parse(await readFile(resolvedPackagePath, "utf8")) as { version?: string };

    assert.equal(resolvedPackage.version, expectedVersion);
    assert.equal(
      lock.packages?.[relative(rootDir, dirname(resolvedPackagePath))]?.version,
      expectedVersion,
      "the reproducible install graph must not advertise the vulnerable shrinkwrapped copy",
    );
  }
});

test("the native build tools download, check, and extract a header archive with the reviewed tar", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-build-headers-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const require = createRequire(import.meta.url);
  const version = "22.19.0";
  const base = `node-v${version}`;
  const filename = `${base}-headers.tar.gz`;
  const header = "#define AMPLEFILE_HEADER_TEST 1\n";
  await mkdir(join(root, base));
  await writeFile(join(root, base, "node.h"), header);
  await writeFile(join(root, base, "readme.txt"), "ignored");
  const tar = require("tar");
  await tar.create({ file: join(root, filename), cwd: root, gzip: true }, [base]);
  const archive = await readFile(join(root, filename));
  const digest = createHash("sha256").update(archive).digest("hex");
  const lib = Buffer.from("sample Windows import library");
  const libPath = `win-${process.arch}/node.lib`;
  const checksums = `${digest}  ${filename}\n${createHash("sha256").update(lib).digest("hex")}  ${libPath}\n`;
  const server = createServer((request, response) => {
    if (request.url?.endsWith(`/${filename}`)) response.end(archive);
    else if (request.url?.endsWith("/SHASUMS256.txt")) response.end(checksums);
    else if (request.url?.endsWith(`/${libPath}`)) response.end(lib);
    else response.writeHead(404).end();
  });
  await new Promise<void>(resolve => server.listen(0, "127.0.0.1", resolve));
  t.after(() => { server.closeAllConnections(); server.close(); });
  const address = server.address();
  assert.ok(address && typeof address === "object");
  const url = `http://127.0.0.1:${address.port}`;

  await t.test("cmake-js returns the archive checksum after the selected header is on disk", async () => {
    const Downloader = require("cmake-js/lib/downloader");
    const downloader = new Downloader({});
    const cwd = join(root, "cmake");
    await mkdir(cwd);
    const sum = await downloader.downloadTgz(`${url}/${filename}`, {
      cwd, strip: 1, filter: (path: string) => path.endsWith(".h"), hash: "sha256", sum: digest,
    });
    assert.equal(sum, digest);
    assert.deepEqual(await readdir(cwd), ["node.h"]);
    assert.equal(await readFile(join(cwd, "node.h"), "utf8"), header);
  });

  await t.test("node-gyp installs the streamed headers through its normal CLI", async () => {
    const cwd = join(root, "gyp");
    await promisify(execFile)(process.execPath, [
      require.resolve("node-gyp/bin/node-gyp.js"), "install", version, `--devdir=${cwd}`, `--dist-url=${url}`,
      "--noproxy=127.0.0.1",
    ], { cwd: root, timeout: 30_000 });
    assert.equal(await readFile(join(cwd, version, "node.h"), "utf8"), header);
    assert.ok(!(await readdir(join(cwd, version))).includes("readme.txt"));
  });
});
