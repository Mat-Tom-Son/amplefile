import { mkdtemp, readdir, readFile, rm } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { delimiter, join, relative, resolve } from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";
import { createRequire } from "node:module";
import { parseTestArguments, selectRequestedTestFiles, selectTestFiles } from "./test-selection.mjs";

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const testsDir = join(rootDir, "tests");
const tsxCli = join(rootDir, "node_modules", "tsx", "dist", "cli.mjs");
const realPiGuard = pathToFileURL(join(rootDir, "scripts", "test-real-pi-guard.mjs")).href;
const fluentIcons = pathToFileURL(join(rootDir, "scripts", "test-fluent-icons.mjs")).href;
const temporaryFolders = pathToFileURL(join(rootDir, "scripts", "test-temp-folders.mjs")).href;

let selection;
try {
  selection = parseTestArguments(process.argv.slice(2));
} catch (error) {
  console.error(error.message);
  process.exit(1);
}
const { shard } = selection;

if (!isSupportedTestNode(process.versions.node)) {
  console.error(
    `Test host Node ${process.versions.node} is below the supported floor. Use Node 22.19.0+ (matching the package engines field): ` +
      "the Pi SDK's vendored undici requires it, and older Node fails every SDK-importing suite at module load with " +
      "\"webidl.util.markAsUncloneable is not a function\".",
  );
  process.exit(1);
}

function isSupportedTestNode(version) {
  const [major = 0, minor = 0] = version.split(".").map((part) => Number(part));
  return major > 22 || (major === 22 && minor >= 19);
}

const entries = await readdir(testsDir, { withFileTypes: true });
const allFiles = entries
  .filter((entry) => entry.isFile() && entry.name.endsWith(".test.ts"))
  .map((entry) => join(testsDir, entry.name));

if (!allFiles.length) {
  throw new Error(`No test files found in ${testsDir}`);
}
let files;
try {
  files = selection.files ? selectRequestedTestFiles(allFiles, selection.files) : selectTestFiles(allFiles, shard);
} catch (error) {
  console.error(error.message);
  process.exit(1);
}
if (shard) {
  console.log(`Application test shard ${shard.index}/${shard.count}: ${files.length} of ${allFiles.length} files.`);
}

// Electron downloads its binary on first require. Resolve it once before the
// parallel macOS ASAR suites start, so a clean npm ci cannot make their first
// launches race a concurrent extraction of the same binary.
if (process.platform === "darwin") {
  createRequire(import.meta.url)("electron");
}

// Tests never touch the developer's real Pi folder, where their own sessions,
// settings, and provider credentials live. Every test process and its
// children resolve Pi's agent directory to a fresh temporary folder instead,
// and the guard records anything that still reaches the real one.
const realPiDirs = [...new Set([
  join(homedir(), ".pi"),
  process.env.PI_CODING_AGENT_DIR?.trim(),
  process.env.AMPLEFILE_AGENT_DIR?.trim(),
].filter(Boolean).map((path) => resolve(path.replace(/^~(?=$|[\\/])/, homedir()))))];
const testPiRoot = await mkdtemp(join(tmpdir(), "amplefile-test-pi-"));
const realPiWriteLog = join(testPiRoot, "real-pi-writes.jsonl");
// Likewise, AmpleFile's own app data (Connected Folder registrations,
// Recently deleted, app state) defaults to a temporary folder, so a test that
// forgets to choose one cannot write into the developer's real profile.
const env = {
  ...process.env,
  PI_CODING_AGENT_DIR: join(testPiRoot, "agent"),
  AMPLEFILE_STATE_DIR: join(testPiRoot, "amplefile-state"),
  AMPLEFILE_DESKTOP_STATE_DIR: join(testPiRoot, "amplefile-desktop-state"),
  AMPLEFILE_TEST_REAL_PI_DIRS: realPiDirs.join(delimiter),
  AMPLEFILE_TEST_REAL_PI_WRITE_LOG: realPiWriteLog,
  // A test server's index ranks by words only unless the test supplies an
  // embedder, so no suite starts the index worker process by accident.
  AMPLEFILE_INDEX_EMBEDDER: "none",
  // Likewise text recognition: pictures are a kind the index does not read
  // unless a test gives its index a reader that recognizes.
  AMPLEFILE_INDEX_RECOGNITION: "off",
};
delete env.AMPLEFILE_AGENT_DIR;
delete env.AMPLEFILE_CONTENT_DIR;
delete env.PI_CODING_AGENT_SESSION_DIR;

// How many test files run at once: Node's default (one per core but one), or
// AMPLEFILE_TEST_CONCURRENCY on a machine with less memory than cores call for
// (each window test process holds about half a gigabyte).
const concurrency = Number.parseInt(process.env.AMPLEFILE_TEST_CONCURRENCY ?? "", 10);
const concurrencyArgs = Number.isInteger(concurrency) && concurrency > 0 ? [`--test-concurrency=${concurrency}`] : [];

// A test that hangs or grows without end fails by name instead of taking the
// computer with it. Each test gets a time limit (AMPLEFILE_TEST_TIMEOUT_MS,
// three minutes unless set; 0 for none), and every test process gets a heap
// ceiling (AMPLEFILE_TEST_HEAP_MB, 2 GB unless set; 0 for none): past it the
// process ends with Node's "heap out of memory" and its file fails. The
// ceiling travels in NODE_OPTIONS because the runner starts one process per
// test file; a ceiling the developer already set there is kept.
const timeoutMs = limitFromEnvironment("AMPLEFILE_TEST_TIMEOUT_MS", 180_000);
const timeoutArgs = timeoutMs > 0 ? [`--test-timeout=${timeoutMs}`] : [];
const heapMb = limitFromEnvironment("AMPLEFILE_TEST_HEAP_MB", 2048);
if (heapMb > 0 && !/--max-old-space-size/.test(env.NODE_OPTIONS ?? "")) {
  env.NODE_OPTIONS = [env.NODE_OPTIONS, `--max-old-space-size=${heapMb}`].filter(Boolean).join(" ");
}

function limitFromEnvironment(name, fallback) {
  const value = process.env[name]?.trim();
  if (!value) return fallback;
  const parsed = Number(value);
  if (!Number.isInteger(parsed) || parsed < 0) {
    console.error(`${name} must be a whole number, or 0 for no limit.`);
    process.exit(1);
  }
  return parsed;
}

const child = spawn(process.execPath, [tsxCli, "--import", realPiGuard, "--import", fluentIcons, "--import", temporaryFolders, "--test", ...concurrencyArgs, ...timeoutArgs, ...files], {
  cwd: rootDir,
  env,
  stdio: "inherit",
});

child.on("exit", async (code, signal) => {
  const realPiWrites = await readRealPiWrites();
  await rm(testPiRoot, { recursive: true, force: true }).catch(() => undefined);
  if (signal) {
    process.kill(process.pid, signal);
    return;
  }
  if (realPiWrites.length) {
    console.error(`\nThe tests changed the real Pi folder (${realPiDirs.join(", ")}).`);
    console.error("Tests must use the temporary Pi folder this runner provides in PI_CODING_AGENT_DIR:");
    for (const write of realPiWrites) {
      console.error(`  ${relative(rootDir, write.testFile)}: ${write.operation} ${write.path}`);
    }
    process.exit(1);
  }
  process.exit(code ?? 1);
});

child.on("error", (error) => {
  console.error(error);
  process.exit(1);
});

async function readRealPiWrites() {
  const text = await readFile(realPiWriteLog, "utf8").catch(() => "");
  return text.split("\n").filter(Boolean).map((line) => JSON.parse(line));
}
