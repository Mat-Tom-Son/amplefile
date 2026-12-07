import { join } from "node:path";
import { harnessApps } from "../../shared/harness-setup.js";

export const copilotInstance = {
  driver: "acpRegistry", enabled: true, displayName: harnessApps.copilot.name,
  config: { agentId: "github-copilot-cli", distribution: "auto",
    registryIconUrl: "https://cdn.agentclientprotocol.com/registry/v1/latest/github-copilot-cli.svg" },
};

/** Registry npm packages live in a private versioned prefix, outside the person's PATH. */
export function copilotExecutable(engineHome: string, version: string) {
  if (!/^[A-Za-z0-9][A-Za-z0-9._+-]{0,127}$/.test(version)) throw new Error("Invalid Copilot package version.");
  return join(engineHome, "tools", copilotInstance.config.agentId, encodeURIComponent(version), "npm", "bin", "copilot");
}
