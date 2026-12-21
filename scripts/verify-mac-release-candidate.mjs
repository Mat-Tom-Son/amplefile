import { macTarget } from "./mac-native/config.mjs";
import { verifyNativeApp } from "./mac-native/verify.mjs";
import { resolve } from "node:path";
const target = macTarget("candidate", readOption("--arch") || process.arch);
const app = resolve(readOption("--app") || target.app);
await verifyNativeApp(target, app);
console.log(`Verified signed and notarized native Apple-silicon candidate at ${app}.`);

function readOption(name) {
  const index = process.argv.indexOf(name);
  if (index >= 0) return process.argv[index + 1] || "";
  const prefix = `${name}=`;
  return process.argv.find((argument) => argument.startsWith(prefix))?.slice(prefix.length) || "";
}
