/**
 * The desktop entry. Every `amplefile` CLI request launches this executable
 * once, and while AmpleFile runs that launch only hands its request id to the
 * running app. So the entry does the light, before-`ready` work in
 * early-launch.ts and takes the single-instance lock; a forwarding process
 * exits there, and only the primary loads the rest of the app.
 */
import { beginEarlyLaunch } from "./early-launch.js";

if (beginEarlyLaunch().ownsInstance) await import("./main.js");
