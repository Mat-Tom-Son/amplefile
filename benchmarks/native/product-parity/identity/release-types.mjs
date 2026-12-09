import { existsSync } from "node:fs";
import { registerHooks } from "node:module";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

export function releaseModules(source) {
  const prefix = pathToFileURL(source).href + "/";
  registerHooks({
    resolve(specifier, context, next) {
      if (context.parentURL?.startsWith(prefix) &&
          specifier.startsWith(".") && specifier.endsWith(".js")) {
        const ts = new URL(specifier.replace(/\.js$/, ".ts"), context.parentURL);
        if (existsSync(fileURLToPath(ts))) return next(ts.href, context);
      }
      return next(specifier, context);
    },
  });
  return name => import(pathToFileURL(join(source, name)));
}
