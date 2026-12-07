/** The setup catalog is shared by the engine projection, the fixture and the desktop host. */
export const harnessApps = {
  claudeAgent: { name: "Claude Code", setupUrl: "https://code.claude.com/docs/en/setup", installCommand: "curl -fsSL https://claude.ai/install.sh | bash", signInCommand: "claude" },
  codex: { name: "Codex", setupUrl: "https://developers.openai.com/codex/cli", installCommand: "", signInCommand: "" },
  antigravity: { name: "Antigravity", setupUrl: "https://antigravity.google", installCommand: "", signInCommand: "" },
  copilot: { name: "GitHub Copilot", setupUrl: "https://github.com/features/copilot/cli/", installCommand: "", signInCommand: "copilot login" },
  pi: { name: "Pi", setupUrl: "https://pi.dev", installCommand: "", signInCommand: "pi" },
};

export type HarnessApp = keyof typeof harnessApps;
export function isHarnessApp(id: unknown): id is HarnessApp { return typeof id === "string" && Object.hasOwn(harnessApps, id); }
export type ManagedApp = Exclude<HarnessApp, "claudeAgent">;
export type SetupAction = "install" | "signIn";
export function isManagedApp(id: unknown): id is ManagedApp { return id === "codex" || id === "antigravity" || id === "copilot" || id === "pi"; }

export function usesHarnessTerminal(id: unknown, action: SetupAction): id is "claudeAgent" | "copilot" | "pi" {
  return id === "claudeAgent" || ((id === "copilot" || id === "pi") && action === "signIn");
}

export type SetupRequest =
  | { action: SetupAction }
  | { action: "cancel"; id: string }
  | { action: "submitCode"; id: string; code: string };

export interface AppSetupState {
  id: string;
  action: SetupAction;
  phase: "working" | "code" | "failed";
  percent?: number;
}

export interface AppUpdate {
  phase: "available" | "waiting" | "working" | "failed";
  version?: string;
  progress?: string;
  /** T3 offers cancellation for its managed vendor downloads. */
  cancelId?: string;
}
