/**
 * The desktop entry. Every `amplefile` CLI request launches this executable
 * once, and while AmpleFile runs that launch only hands its request id to the
 * running app. So the entry does the light, before-`ready` work in
 * early-launch.ts and takes the single-instance lock; a forwarding process
 * exits there, and only the primary loads the rest of the app.
 */
import { app, dialog } from "electron";

import { beginEarlyLaunch } from "./early-launch.js";

const launch = beginEarlyLaunch();
if (launch.ownsInstance) {
  try {
    await import("./main.js");
  } catch (error) {
    // This process holds the single-instance lock, so staying alive would leave
    // every later launch and CLI request handed to an app that never loaded.
    const message = error instanceof Error ? error.stack ?? error.message : String(error);
    console.error(`${launch.productName} could not load: ${message}`);
    if (launch.initialCliRequestId === null && launch.initialCliArgumentError === null) {
      dialog.showErrorBox(`${launch.productName} could not start`, error instanceof Error ? error.message : String(error));
    }
    app.exit(1);
  }
}
