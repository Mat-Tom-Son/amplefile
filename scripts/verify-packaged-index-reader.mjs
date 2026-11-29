// The index reader in the packaged app, end to end (docs/macos-build.md).
//
// A copy of the app a lane just built is started as it ships (its own binary,
// under its fuses, hardened runtime, and ASAR integrity) on a scratch profile,
// with nothing of the person's: no login-shell environment, a scratch Pi
// folder and state, and its command bound to the copy. A folder holding a page
// image and a scanned PDF larger than the size sent by message (so the PDF is
// read from the app's private copy) is connected through the copy's own
// `amplefile` command, and ranked search must find each fixture's word by its
// words (a lexical match, never by meaning alone), in its own file, read from
// an image, on the PDF's page 1. One deadline covers start-up, connecting, and
// every search. The app is then quit by its pid and must exit; the copy folder
// must have been used and must be left empty. No Node is run inside the app
// (RunAsNode stays off): it is driven as a person's tools drive it.
//
// Usage: node scripts/verify-packaged-index-reader.mjs --app <path to .app>
//          [--timeout-ms 300000] [--expect-png <word>] [--expect-pdf <word>]
// The --expect options are for showing that the check fails: a word that is
// not in the fixture is never found.
import { execFile, execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const appPath = resolve(option("--app") ?? "");
const timeoutMs = Number(option("--timeout-ms") ?? 300_000);
const fixtureWords = { png: "ZEBRAFISH", pdf: "PANGOLIN" };
const expected = { png: option("--expect-png") ?? fixtureWords.png, pdf: option("--expect-pdf") ?? fixtureWords.pdf };
// Above the size a PDF goes to the reader by message (extract.ts `maxPdfBytesByMessage`, 64 MiB): read from a copy.
const largePdfBytes = 64 * 1024 * 1024 + 4 * 1024 * 1024;
if (!appPath.endsWith(".app") || !existsSync(appPath)) fail("Pass --app <path to the built .app>.");

const deadline = Date.now() + timeoutMs;
const children = new Set();
let app = null;
let appExited = null;
let scratch = null;
let profile = null;
let cleaning = null;
let failure = null;

for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) {
  process.on(signal, () => {
    failure ??= `Interrupted by ${signal}.`;
    void cleanUp().finally(() => fail(failure));
  });
}

try {
  // Everything, setup included, is inside the clean-up scope.
  scratch = mkdtempSync(join(tmpdir(), "amplefile-packaged-reader-"));
  const appCopy = join(scratch, basename(appPath));
  // The lane's own build output is never run: a copy is (signatures intact).
  execFileSync("/usr/bin/ditto", [appPath, appCopy]);
  const executable = join(appCopy, "Contents", "MacOS", readdirSync(join(appCopy, "Contents", "MacOS"))[0]);
  const cli = join(appCopy, "Contents", "bin", "amplefile");
  profile = join(scratch, "profile");
  const home = join(scratch, "home");
  const folder = join(scratch, "folder");
  for (const path of [profile, home, folder, join(home, "pi"), join(home, "content"), join(home, "config"), join(home, "data")]) mkdirSync(path, { recursive: true });
  const started = performance.now();
  writeFixtures(folder);
  const fixtureMs = performance.now() - started;
  // Only what a login session has, never the lane's signing or notarization settings: no login-shell
  // import of the person's startup files, scratch state, Pi folder, and content, and the command bound
  // to this copy. HOME stays the person's for the system's own services (the Keychain); nothing of the
  // app's resolves under it.
  const env = {
    HOME: process.env.HOME, USER: process.env.USER, LOGNAME: process.env.LOGNAME, TMPDIR: process.env.TMPDIR, LANG: "en_US.UTF-8",
    PATH: "/usr/bin:/bin:/usr/sbin:/sbin",
    AMPLEFILE_DISABLE_LOGIN_SHELL_ENV: "1",
    AMPLEFILE_DESKTOP_STATE_DIR: profile,
    AMPLEFILE_CLI_STATE_DIR: profile,
    AMPLEFILE_STATE_DIR: profile,
    AMPLEFILE_CONTENT_DIR: join(home, "content"),
    AMPLEFILE_AGENT_DIR: join(home, "pi"),
    PI_CODING_AGENT_DIR: join(home, "pi"),
    XDG_CONFIG_HOME: join(home, "config"),
    XDG_DATA_HOME: join(home, "data"),
    AMPLEFILE_CLI_APP: executable,
  };
  for (const key of Object.keys(env)) if (env[key] === undefined) delete env[key];

  app = spawn(executable, [], { env, stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  app.stdout.on("data", (chunk) => { log = (log + chunk).slice(-200_000); });
  app.stderr.on("data", (chunk) => { log = (log + chunk).slice(-200_000); });
  appExited = new Promise((resolveExit) => {
    app.once("exit", (code, signal) => resolveExit({ code, signal }));
    app.once("error", (error) => resolveExit({ error }));
  });

  // Ready when the running app has written its per-launch act token into the scratch profile.
  const token = join(profile, "cli", "act-token.json");
  const ready = await Promise.race([
    (async () => { while (Date.now() < deadline) { if (actTokenWritten(token)) return true; await delay(250); } return false; })(),
    appExited.then((exit) => { throw new Error(`The packaged app exited while starting (${describeExit(exit)}).`); }),
  ]);
  if (!ready) throw new Error("The packaged app did not become ready before the deadline.");
  const readyMs = performance.now() - started;

  const registered = await amplefile(cli, env, ["connected-folders", "register", "--path", folder, "--json"]);
  const id = registered.data?.connectedFolder?.id ?? registered.data?.id;
  if (typeof id !== "string") throw new Error("Connecting the folder returned no Connected Folder id.");
  const wanted = [
    { word: expected.png, path: "letter.png", page: undefined },
    { word: expected.pdf, path: "minutes-scan.pdf", page: 1 },
  ];
  const found = new Map();
  let coverage = null;
  // A search is started only with time left for it to answer, so none is cut off by the deadline.
  const searchRoomMs = 20_000;
  while (found.size < wanted.length) {
    if (deadline - Date.now() < searchRoomMs) break;
    for (const item of wanted) {
      if (found.has(item.word)) continue;
      if (deadline - Date.now() < searchRoomMs) break;
      const answer = await amplefile(cli, env, ["search", "--connected-folder", id, "--query", item.word, "--ranked", "--json"]);
      // An answer that arrives after the deadline proves nothing.
      if (Date.now() >= deadline) break;
      coverage = answer.data?.ranked?.coverage ?? coverage;
      const hit = (answer.data?.ranked?.hits ?? []).find((candidate) => candidate.path === item.path
        && Array.isArray(candidate.reasons) && candidate.reasons.includes("lexical")
        && candidate.location?.recognized === true
        && (item.page === undefined || candidate.location?.page === item.page));
      if (hit) found.set(item.word, performance.now() - started);
    }
    if (found.size < wanted.length) await delay(Math.min(3_000, Math.max(0, deadline - Date.now())));
  }
  const missing = wanted.filter((item) => !found.has(item.word));
  if (missing.length) {
    const reader = (log.match(/AmpleFile's index reader: [^\n]*/g) ?? []).slice(-1)[0] ?? "no reader failure logged";
    throw new Error(`Not found by its words, read from an image, in its own file within ${Math.round(timeoutMs / 1000)} s: ${missing.map((item) => `${item.word} in ${item.path}${item.page ? ` page ${item.page}` : ""}`).join(", ")}. Recognition: ${JSON.stringify(coverage?.recognition ?? null)}. ${reader}`);
  }
  // The PDF was read from the app's private copy: its folder of copies was made.
  const copies = join(profile, "index-reader-copies");
  const copyFolders = existsSync(copies) ? readdirSync(copies) : [];
  if (!copyFolders.length) throw new Error("The large PDF was not read from a copy: the app made no folder of copies.");
  console.log(`Packaged index reader: ${wanted.map((item) => `${item.word} (${item.path}${item.page ? `, page ${item.page}` : ""}) at ${Math.round(found.get(item.word) / 1000)} s`).join("; ")}; fixtures ${Math.round(fixtureMs)} ms, app ready at ${Math.round(readyMs / 1000)} s; the ${Math.round(largePdfBytes / 1024 / 1024)} MiB PDF read from a copy.`);
} catch (error) {
  failure ??= error.message;
} finally {
  await cleanUp();
}
if (failure) fail(failure);

/** Ends what this run started, waits for each to be gone, checks the copies, then removes scratch. Once. */
function cleanUp() {
  cleaning ??= (async () => {
    for (const child of children) child.kill("SIGKILL");
    if (app && app.exitCode === null && app.signalCode === null) {
      app.kill("SIGTERM");
      let timer;
      const ended = await Promise.race([appExited.then(() => true), new Promise((resolveWait) => { timer = setTimeout(() => resolveWait(false), 30_000); })]);
      clearTimeout(timer);
      if (!ended) {
        failure ??= "The packaged app did not quit within 30 s of SIGTERM.";
        app.kill("SIGKILL");
        await appExited;
      }
    }
    // Any other process of the copy (an instance a command started to hand over its request) is this
    // run's own, known by its path inside scratch: asked to end, then ended, and awaited.
    if (scratch) {
      let strays = copyProcesses();
      for (const pid of strays) signalPid(pid, "SIGTERM");
      for (let wait = 0; wait < 40 && strays.length; wait++) { await delay(250); strays = copyProcesses(); }
      if (strays.length) {
        failure ??= `Another process of the copied app did not quit: ${strays.length}.`;
        for (const pid of strays) signalPid(pid, "SIGKILL");
        for (let wait = 0; wait < 40 && copyProcesses().length; wait++) await delay(250);
      }
    }
    if (profile) {
      const copies = join(profile, "index-reader-copies");
      const left = existsSync(copies) ? readdirSync(copies, { recursive: true }).filter((name) => String(name).endsWith(".pdf")) : [];
      if (left.length) failure ??= `A copy of a PDF was left in the profile after quitting: ${left.length}.`;
    }
    if (scratch) rmSync(scratch, { recursive: true, force: true });
  })();
  return cleaning;
}

/** Pids of processes whose executable is inside this run's scratch folder (its copy of the app). */
function copyProcesses() {
  const roots = [scratch, realpathOrSelf(scratch)].map((root) => `${root}/`);
  let listing = "";
  try { listing = execFileSync("/bin/ps", ["-A", "-o", "pid=,command="], { encoding: "utf8" }); } catch { return []; }
  return listing.split("\n").map((line) => /^\s*(\d+)\s+(.*)$/.exec(line)).filter((match) => match && roots.some((root) => match[2].startsWith(root)))
    .map((match) => Number(match[1])).filter((pid) => pid !== process.pid);
}

function realpathOrSelf(path) {
  try { return realpathSync(path); } catch { return path; }
}

function signalPid(pid, signal) {
  try { process.kill(pid, signal); } catch { /* Already gone. */ }
}

function actTokenWritten(path) {
  try { const record = JSON.parse(readFileSync(path, "utf8")); return record.version === 1 && typeof record.actToken === "string"; } catch { return false; }
}

function describeExit(exit) {
  if (exit.error) return `could not start: ${exit.error.code ?? exit.error.message}`;
  return exit.signal ? `signal ${exit.signal}` : `exit code ${exit.code}`;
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
  writeFileSync(join(target, "letter.png"), page(["Harbour Committee", `The ${fixtureWords.png} dredging permit for the north quay.`, "Mooring fees rise by four percent in April."]).toBuffer("image/png"));
  const scan = page(["Minutes of the works subcommittee", `Item one: the ${fixtureWords.pdf} survey was received`, "and referred to the harbour board."]).toBuffer("image/jpeg", 85);
  // Incompressible bytes in an object no page uses make the file large enough to be read from a copy.
  const padding = randomBytes(largePdfBytes);
  writeFileSync(join(target, "minutes-scan.pdf"), scannedPdf(scan, 1700, 2200, padding));
}

/** A one-page PDF whose page is a scanned picture, with an unused stream of `padding`. */
function scannedPdf(jpeg, width, height, padding) {
  const content = "q 612 0 0 792 0 0 cm /Im0 Do Q";
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>",
    { dict: `<< /Length ${content.length} >>`, data: Buffer.from(content, "latin1") },
    { dict: `<< /Type /XObject /Subtype /Image /Width ${width} /Height ${height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ${jpeg.length} >>`, data: jpeg },
    { dict: `<< /Length ${padding.length} >>`, data: padding },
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

/** Runs the copy's command; anything but a clean exit with an `ok` answer is a failure, whatever it printed. */
function amplefile(cli, env, args) {
  const left = deadline - Date.now();
  if (left <= 0) return Promise.reject(new Error(`The deadline passed before amplefile ${args[0]}.`));
  return new Promise((resolveCommand, reject) => {
    const child = execFile(cli, args, { env, timeout: Math.min(120_000, left), killSignal: "SIGKILL", maxBuffer: 16 * 1024 * 1024 }, (error, stdout) => {
      children.delete(child);
      let parsed = null;
      try { parsed = JSON.parse(String(stdout)); } catch { /* Not JSON. */ }
      if (error) reject(new Error(`amplefile ${args[0]} failed: ${error.killed ? "it ran past the deadline" : `exit ${error.code ?? error.signal}`}${parsed?.error?.message ? ` (${parsed.error.message})` : ""}.`));
      else if (parsed?.ok !== true) reject(new Error(`amplefile ${args[0]} did not succeed: ${parsed?.error?.message ?? "its answer was not JSON"}.`));
      else resolveCommand(parsed);
    });
    children.add(child);
  });
}

function delay(ms) {
  return new Promise((resolveDelay) => setTimeout(resolveDelay, ms));
}

function fail(message) {
  console.error(message);
  process.exit(1);
}

function option(name) {
  const index = process.argv.indexOf(name);
  return index >= 0 ? process.argv[index + 1] : undefined;
}
