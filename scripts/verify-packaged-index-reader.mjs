// The index reader in the packaged app, end to end (docs/macos-build.md):
// the app a lane just built is started as it ships (its own binary, under its
// fuses, hardened runtime, and ASAR integrity) on a scratch profile, a folder
// holding a page image and a one-page scanned PDF is connected through the
// app's own `amplefile` command, and ranked search must find a word read from
// each. Fails when nothing is read in time. The app is then quit by its pid,
// and no copy of a PDF may be left in the profile. No Node is run inside the
// app (RunAsNode stays off): it is driven as a person's tools drive it.
//
// Usage: node scripts/verify-packaged-index-reader.mjs --app <path to .app> [--timeout-ms 300000]
import { execFile, execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const appPath = resolve(option("--app") ?? "");
const timeoutMs = Number(option("--timeout-ms") ?? 300_000);
if (!appPath.endsWith(".app") || !existsSync(appPath)) throw new Error("Pass --app <path to the built .app>.");

// The lane's own build output is never run: a copy is (signatures intact).
const scratch = mkdtempSync(join(tmpdir(), "amplefile-packaged-reader-"));
const appCopy = join(scratch, basename(appPath));
execFileSync("/usr/bin/ditto", [appPath, appCopy]);
const executable = join(appCopy, "Contents", "MacOS", readdirSync(join(appCopy, "Contents", "MacOS"))[0]);
const cli = join(appCopy, "Contents", "bin", "amplefile");
const profile = join(scratch, "profile");
const folder = join(scratch, "folder");
mkdirSync(profile);
mkdirSync(folder);
writeFixtures(folder);
// Only what a login session has, never the lane's signing or notarization settings.
const env = Object.fromEntries(["HOME", "USER", "LOGNAME", "PATH", "TMPDIR", "LANG", "SHELL"].filter((name) => process.env[name]).map((name) => [name, process.env[name]]));
Object.assign(env, { AMPLEFILE_DESKTOP_STATE_DIR: profile, AMPLEFILE_CLI_STATE_DIR: profile });

const started = Date.now();
const app = spawn(executable, [], { env, stdio: ["ignore", "pipe", "pipe"] });
let log = "";
app.stdout.on("data", (chunk) => { log += chunk; });
app.stderr.on("data", (chunk) => { log += chunk; });
const exited = new Promise((resolveExit) => app.once("exit", resolveExit));
let failure = null;
try {
  // The app's command hands requests to the running app; it must be up first
  // (a command sent earlier starts a second copy of the app on the profile).
  await delay(25_000);
  let registered = null;
  for (let attempt = 0; !registered; attempt += 1) {
    try { registered = await amplefile(["connected-folders", "register", "--path", folder, "--json"]); } catch (error) {
      if (attempt >= 5) throw error;
      await delay(10_000);
    }
  }
  const id = registered.data.connectedFolder?.id ?? registered.data.id;
  const words = { ZEBRAFISH: false, WOMBAT07: false };
  let coverage = null;
  while (Date.now() - started < timeoutMs && !Object.values(words).every(Boolean)) {
    for (const word of Object.keys(words)) {
      if (words[word]) continue;
      const answer = await amplefile(["search", "--connected-folder", id, "--query", word, "--ranked", "--json"]);
      coverage = answer.data.ranked?.coverage ?? coverage;
      words[word] = (answer.data.ranked?.hits ?? []).some((hit) => hit.location?.recognized === true);
    }
    if (!Object.values(words).every(Boolean)) await delay(5_000);
  }
  const missing = Object.keys(words).filter((word) => !words[word]);
  if (missing.length) failure = `Nothing read from images in the packaged app within ${Math.round(timeoutMs / 1000)} s: ${missing.join(", ")} not found. Recognition: ${JSON.stringify(coverage?.recognition ?? null)}. Reader: ${(log.match(/AmpleFile's index reader: [^\n]*/g) ?? []).slice(-1)[0] ?? "no failure logged"}.`;
  else console.log(`Packaged index reader: a page image and a scanned PDF page read and found in ${Math.round((Date.now() - started) / 1000)} s.`);
} catch (error) {
  failure = `The packaged app could not be driven: ${error.message}`;
} finally {
  app.kill("SIGTERM");
  const ended = await Promise.race([exited.then(() => true), delay(30_000).then(() => false)]);
  if (!ended) { app.kill("SIGKILL"); failure ??= "The packaged app did not quit within 30 s of SIGTERM."; }
  const copies = join(profile, "index-reader-copies");
  if (existsSync(copies) && readdirSync(copies).length) failure ??= "A copy of a PDF was left in the profile after quitting.";
  rmSync(scratch, { recursive: true, force: true });
}
if (failure) {
  console.error(failure);
  process.exit(1);
}

function writeFixtures(target) {
  const { createCanvas } = createRequire(join(rootDir, "package.json"))("@napi-rs/canvas");
  const page = (lines) => {
    const canvas = createCanvas(1700, 2200);
    const context = canvas.getContext("2d");
    context.fillStyle = "#ffffff";
    context.fillRect(0, 0, 1700, 2200);
    context.fillStyle = "#111111";
    context.font = "48px Helvetica";
    lines.forEach((line, index) => context.fillText(line, 150, 250 + index * 80));
    return canvas;
  };
  writeFileSync(join(target, "letter.png"), page(["Harbour Committee", "The ZEBRAFISH dredging permit for the north quay.", "Mooring fees rise by four percent in April."]).toBuffer("image/png"));
  const scan = page(["Minutes, page 7", "Item 7: the WOMBAT07 survey was received", "and referred to the works subcommittee."]).toBuffer("image/jpeg", 85);
  writeFileSync(join(target, "minutes-scan.pdf"), onePagePdf(scan, 1700, 2200));
}

function onePagePdf(jpeg, width, height) {
  const content = "q 612 0 0 792 0 0 cm /Im0 Do Q";
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>",
    { dict: `<< /Length ${content.length} >>`, data: Buffer.from(content, "latin1") },
    { dict: `<< /Type /XObject /Subtype /Image /Width ${width} /Height ${height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ${jpeg.length} >>`, data: jpeg },
  ];
  const parts = [Buffer.from("%PDF-1.4\n", "latin1")];
  let length = parts[0].length;
  const offsets = [];
  objects.forEach((object, index) => {
    offsets.push(length);
    const bytes = typeof object === "string" ? Buffer.from(`${index + 1} 0 obj\n${object}\nendobj\n`, "latin1")
      : Buffer.concat([Buffer.from(`${index + 1} 0 obj\n${object.dict}\nstream\n`, "latin1"), object.data, Buffer.from("\nendstream\nendobj\n", "latin1")]);
    parts.push(bytes);
    length += bytes.length;
  });
  parts.push(Buffer.from(`xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((offset) => `${String(offset).padStart(10, "0")} 00000 n \n`).join("")}trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${length}\n%%EOF\n`, "latin1"));
  return Buffer.concat(parts);
}

function amplefile(args) {
  return new Promise((resolveCommand, reject) => {
    execFile(cli, args, { env, timeout: 120_000, maxBuffer: 16 * 1024 * 1024 }, (error, stdout) => {
      let parsed = null;
      try { parsed = JSON.parse(String(stdout)); } catch { /* Not JSON. */ }
      if (parsed?.ok) resolveCommand(parsed);
      else reject(new Error(`amplefile ${args[0]} failed: ${parsed?.error?.message ?? error?.message ?? String(stdout).slice(0, 300)}`));
    });
  });
}

function delay(ms) {
  return new Promise((resolveDelay) => setTimeout(resolveDelay, ms));
}

function option(name) {
  const index = process.argv.indexOf(name);
  return index >= 0 ? process.argv[index + 1] : undefined;
}
