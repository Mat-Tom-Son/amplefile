// The npm command uses tsx to resolve the TS entry point's emitted-JS import.
// Use the same checked-in validator in offline journeys without installing npm packages.
import { registerHooks } from "node:module";

registerHooks({
  resolve(specifier, context, next) {
    if (specifier === "../src/shared/connected-folder-appearance.js") {
      return next("../src/shared/connected-folder-appearance.ts", context);
    }
    return next(specifier, context);
  },
});
