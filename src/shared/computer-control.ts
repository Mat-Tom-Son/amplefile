import type { ComputerSessionSummary } from "./computer-session.js";

/** Computer Control: what the window and the host say to each other about it. */

export type ComputerControlReadiness = "ready" | "setup_required" | "unavailable" | "unknown";

export interface ComputerControlStatus {
  state: ComputerControlReadiness;
  detail: string;
  checkedAt: string;
  /** True when the check is old enough that macOS may have changed its answer since. */
  stale?: boolean;
  computerSession?: ComputerSessionSummary;
  facts?: Record<string, string | boolean>;
}

/** What setup can be asked to do. `check` only looks; the others ask macOS or restart the helper. */
export const computerControlSetupActions = ["check", "request-permissions", "accessibility", "screen-recording", "recheck"] as const;
export type ComputerControlSetupAction = typeof computerControlSetupActions[number];

/** The word the window shows for a status. Setup can always be opened: Allow finishes at once when macOS already allows it. */
export function computerControlReadiness(status: ComputerControlStatus | null | undefined): { label: string; tone: "" | "enabled" | "error" } {
  if (status?.stale && status.state === "ready") return { label: "Last Check Passed", tone: "" };
  switch (status?.state) {
    case "ready": return { label: "Ready", tone: "enabled" };
    case "setup_required": return { label: "Setup Needed", tone: "" };
    case "unavailable": return { label: "Unavailable", tone: "error" };
    default: return { label: "Not Checked", tone: "" };
  }
}
