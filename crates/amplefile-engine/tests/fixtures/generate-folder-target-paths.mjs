// Run with Node 24 and the path to the read-only AmpleFile reference checkout.
// Redirect stdout to linux-0.4.1-folder-target-paths.json to regenerate it.
import { execFileSync } from "node:child_process";
import { stripTypeScriptTypes } from "node:module";

const release = process.argv[2];
if (!release) throw new Error("Pass the path to the AmpleFile reference checkout.");
const source = execFileSync(
  "git",
  ["-C", release, "show", "linux-0.4.1:src/shared/folder-target-path.ts"],
  { encoding: "utf8" },
);
const js = stripTypeScriptTypes(source);
const { normalizeFolderTargetPath } = await import(
  "data:text/javascript;base64," + Buffer.from(js).toString("base64")
);

const paths = [
  "drafts/Notes 1.md",
  "Folder\\notes.md",
  "..\\file",
  "C:\\file",
  "/root",
  "a//b",
  ".",
  "",
  "a/../b",
  "drafts/bad:name.md",
  "bad:folder/notes.md",
  "aux.txt",
  "Notes.",
  "notes /item",
  " x",
  "x ",
  "x\t/y",
  "x\u007f/y",
  "a/.ampleFILE/doc",
  ".PI/chat",
  ".work-fold/notes",
  "a/.amplefile.txt",
  'notes*?"<>|.md',
  "Folder*/Notes?.md",
  "a/ leading segment/file",
  "é".repeat(200),
  "a".repeat(241),
  "😀".repeat(256),
  "😀".repeat(257),
  "a".repeat(512),
  "a".repeat(513),
  "com0.md",
  "COM9.md",
  "lpt1/note",
  "LPT10/note",
  "PRN",
  "NUL.log",
  "Folder/\u0085file",
  "\ufeffnotes",
];

const cases = paths.map((input) => {
  try {
    return { input, normalized: normalizeFolderTargetPath(input) };
  } catch (error) {
    if (!(error instanceof Error)) throw error;
    return { input, normalized: null };
  }
});
process.stdout.write(JSON.stringify(cases, null, 2) + "\n");
