/**
 * The names the AmpleFile Engine build takes out of its upstream source.
 *
 * The engine is built from T3 Code's MIT-licensed server. That license lets
 * AmpleFile use and change the code; the upstream trademark policy does not
 * let a build keep the product names. Every rule here is a plain text
 * replacement applied to everything the server is built from, so one name never
 * ends up spelled two ways.
 */

// A short name counts only where it stands alone: `pingdotgg/t3code` (the
// upstream repository), `oxlint-plugin-t3code` and `@scope/t3code` keep theirs.
const ALONE = "(?<![a-zA-Z0-9/@.-])";

const RULES = [
  [/T3 Code/g, "AmpleFile Engine"],
  [/T3 Connect/g, "AmpleFile Engine Connect"],
  // The company keeps its name where it is credited: "T3 Tools Inc." in a copyright line.
  [/T3 Tools(?! Inc)/g, "AmpleFile"],
  // Upstream's own servers. A renamed build has no business with them, and `.invalid` never resolves.
  [/(?:[a-z0-9-]+\.)*t3\.codes/g, "amplefile-engine.invalid"],
  // What the engine writes outside its own folder: managed-settings names, git config keys,
  // commit messages, a project's own settings file and folder.
  [/com\.t3tools\.t3code/g, "com.amplefile.engine"],
  [/\/etc\/t3code/g, "/etc/amplefile-engine"],
  [/t3-merge-base/g, "amplefile-engine-merge-base"],
  [/t3 checkpoint/g, "amplefile-engine checkpoint"],
  // The npm manifest's optional property access uses its schema key, even at a line break.
  [/\?\.t3code\b/g, "?.amplefile_engine"],
  [/(?<![a-zA-Z0-9])\.t3code(?![a-zA-Z0-9])/g, ".amplefile-engine"],
  [/(?<![a-zA-Z0-9])t3\.json/g, "amplefile-engine.json"],
  [/~\/\.t3(?![a-zA-Z0-9])/g, "~/.amplefile-engine"],
  // The name inside a longer one: `__T3_SETUP_DONE__`, `pi-t3-mcp-extension.ts`, `~/.codex-t3`.
  [/_T3_/g, "_AMPLEFILE_ENGINE_"],
  [/(?<=[a-z])-t3(?![a-zA-Z0-9])/g, "-amplefile-engine"],
  // The command, where prose or an example names it: `t3`, "t3 update". `const t3 = …` is code.
  [/(?<![a-zA-Z0-9/@._$-])t3(?=`| (?![!=]))/g, "amplefile-engine"],
  [/T3CODE_/g, "AMPLEFILE_ENGINE_"],
  [/T3Code/g, "AmpleFileEngine"],
  [new RegExp(`${ALONE}t3-code`, "g"), "amplefile-engine"],
  // Keys and tags a model can see, such as Codex context entries and prompt sections.
  [/(?<![a-zA-Z0-9])t3_code/g, "amplefile_engine"],
  // Names a harness process can read from its own environment, and the engine's constants.
  [/\bT3_/g, "AMPLEFILE_ENGINE_"],
  [/(?<=\.)t3_(?=[a-z])/g, "amplefile_engine_"],
  [new RegExp(`${ALONE}t3([_-])`, "g"), "amplefile_engine$1"],
  // The bare product word in prose: "T3 tools", "T3 wakes you". `hasT3Mcp` is not prose.
  [/\bT3\b(?! Tools Inc)/g, "AmpleFile"],
  [new RegExp(`${ALONE}t3code`, "g"), "amplefile_engine"],
  // The git refs the engine keeps its checkpoints under in a folder that is a repository.
  [/refs\/t3(code)?\//g, "refs/amplefile-engine/"],
  // The default home folder; the app always passes its own, so this only keeps a stray run out of ~/.t3.
  [/(["'`/])\.t3(?=["'`/])/g, "$1.amplefile-engine"],
];

/** Upstream text with the engine's names in place of the upstream product's. */
export function renameEngineSource(text) {
  let renamed = text;
  for (const [pattern, replacement] of RULES) renamed = renamed.replace(pattern, replacement);
  return renamed;
}

/**
 * Names a finished build must not contain. Upstream is still named where it is credited or where
 * a package is published under its name: `pingdotgg/t3code`, `@t3tools/…`, "T3 Tools Inc.".
 */
export const forbiddenEngineNames = [
  /T3 Code/, /T3 Connect/, /T3 Tools(?! Inc)/, /T3CODE_/, /refs\/t3/, /t3\.codes/, /com\.t3tools/, /\/etc\/t3code/,
  /t3-merge-base/, /t3 checkpoint/, /(?<![a-zA-Z0-9])\.t3code(?![a-zA-Z0-9])/, /(?<![a-zA-Z0-9])t3\.json/, /~\/\.t3(?![a-zA-Z0-9])/,
  /_T3_/, /(?<=[a-z])-t3(?![a-zA-Z0-9])/, /`t3[ `]/,
];

/** The forbidden names a built file still carries, each as the text around it. */
export function forbiddenNamesIn(text) {
  const found = [];
  for (const name of forbiddenEngineNames) {
    const match = name.exec(text);
    if (match) found.push(text.slice(Math.max(0, match.index - 30), match.index + match[0].length + 30).replace(/\s+/g, " "));
  }
  return found;
}
