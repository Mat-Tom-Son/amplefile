import { cp, mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { build } from "vite";

if (process.platform === "linux") {
  const from = fileURLToPath(new URL("../desktop/linux/file-picker/", import.meta.url));
  const to = fileURLToPath(new URL("../out/linux-file-picker/", import.meta.url));
  await build({ configFile: fileURLToPath(new URL("../vite.picker.config.ts", import.meta.url)) });
  await mkdir(to, { recursive: true });
  for (const file of ["configure.py", "model.py", "portal.py"]) await cp(from + file, to + file);
}
