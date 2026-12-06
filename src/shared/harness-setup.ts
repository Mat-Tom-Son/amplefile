/** The setup catalog is shared by the engine projection, the fixture and the desktop host. */
export const harnessApps = {
  claudeAgent: { name: "Claude Code", setupUrl: "https://code.claude.com/docs/en/setup", installCommand: "curl -fsSL https://claude.ai/install.sh | bash", signInCommand: "claude" },
  codex: { name: "Codex", setupUrl: "https://developers.openai.com/codex/cli", installCommand: "", signInCommand: "" },
  antigravity: { name: "Antigravity", setupUrl: "https://antigravity.google", installCommand: "", signInCommand: "" },
  pi: { name: "Pi", setupUrl: "https://pi.dev", installCommand: "npm install -g --ignore-scripts @earendil-works/pi-coding-agent", signInCommand: "pi" },
};

export type ManagedApp = "codex" | "antigravity";
export type SetupAction = "install" | "signIn";
export function isManagedApp(id: unknown): id is ManagedApp { return id === "codex" || id === "antigravity"; }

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
