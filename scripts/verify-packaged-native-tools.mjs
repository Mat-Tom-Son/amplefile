import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";
import { extractFile } from "@electron/asar";

/** Verify the signed helper's actual materialization path without starting it or
 * requesting OS permissions. The implementation comes from the built archive. */
export async function verifyPackagedNativeHelpers(resourcesPath) {
  const temporary = await mkdtemp(join(tmpdir(), "amplefile-built-native-helpers-"));
  try {
    const modulePath = join(temporary, "desktop/src/computer-helper-installation.js");
    await writeFile(join(temporary, "package.json"), '{"type":"module"}');
    for (const file of ["desktop/src/computer-helper-installation.js", "src/local/computer-control/bundle-digest.js"]) {
      const destination = join(temporary, file);
      await mkdir(dirname(destination), { recursive: true });
      await writeFile(destination, extractFile(join(resourcesPath, "app.asar"), `dist/desktop/${file}`));
    }
    const { ComputerHelperInstallation } = await import(pathToFileURL(modulePath).href);
    const sourceAppPath = join(resourcesPath, "computer-helper", "AmpleFile Computer.app");
    const installation = await ComputerHelperInstallation.create({ sourceAppPath, stateRoot: join(temporary, "state") });
    await installation.prepare();
    if (!installation.helperAppPath.startsWith(join(temporary, "state", "native-helpers", "computer"))) throw new Error("Packaged Computer helper did not materialize outside the app bundle.");
    return "PASS signed native helper: exact standalone Computer copy; no Computer launch or permissions";
  } finally { await rm(temporary, { recursive: true, force: true }); }
}
