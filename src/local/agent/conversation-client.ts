/**
 * What the rest of the app asks of whatever runs a Chat's turns: the native Pi
 * client, or a harness run by the AmpleFile Engine.
 */
import type { PiConversationClient } from "./pi-client.js";

export type ConversationClient = Pick<PiConversationClient,
  | "prompt" | "steer" | "abort" | "stop"
  | "compact" | "backgroundCompactionDue" | "abortCompaction"
  | "getState" | "setModel" | "setThinkingLevel" | "setSessionName"
  | "generateConversationTitle" | "infer"
  | "getTurnUsage" | "getTurnHelperRuns" | "getTurnWorkTrail" | "getTurnPresentation" | "getTurnLivePresentation"> & {
  /** `event` carries each Chat stream event; `file-tool-wrote` each file the turn's own file tools placed. */
  on(event: "event" | "file-tool-wrote", listener: (payload: any) => void): unknown;
};
