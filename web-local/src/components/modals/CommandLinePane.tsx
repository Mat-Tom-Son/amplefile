import { useEffect, useState } from "react";
import { ArrowClockwise20Regular } from "@fluentui/react-icons";

import { productIdentity } from "../../../../src/shared/product-identity";
import { outsideAgentSkill } from "../../../../src/shared/outside-agent-skill";
import { errorText } from "../../lib/api";
import { copyToClipboard } from "../../lib/clipboard";
import { SettingsEmpty, SettingsError, SettingsHeading, SettingsRow, SettingsStatus } from "../../ui/SettingsControls";
import { showToast } from "../../ui/feedback";

type CommandLineStatus = Awaited<ReturnType<NonNullable<NonNullable<Window["ampleFileDesktop"]>["commandLine"]>["status"]>>;
type SkillTarget = "claude" | "codex";

const product = productIdentity.productName;
const command = productIdentity.cliCommand;
const agents: Array<{ target: SkillTarget; name: string }> = [
  { target: "claude", name: "Claude Code" },
  { target: "codex", name: "Codex" },
];

/** The browser preview: an installed app whose command and skill aren't added yet. */
function fixtureStatus(): CommandLineStatus {
  return {
    command,
    path: { supported: true, reason: null, state: "missing", binDirectory: `/Applications/${product}.app/Contents/bin`, entryFile: `/etc/paths.d/${command}` },
    skills: {
      claude: { available: true, installed: "none", path: `~/.claude/skills/${command}/SKILL.md` },
      codex: { available: true, installed: "none", path: `~/.codex/skills/${command}/SKILL.md` },
    },
  };
}

/**
 * Settings → Command Line, and the same rows in first run: let other AI
 * agents use this app. One row adds the command to
 * Terminal (macOS asks for the person's password once); the others put the
 * skill file into Claude Code and Codex, or copy it for any other agent.
 * Nothing changes until the person clicks.
 */
export function CommandLinePane({ fixtureMode = false, compact = false }: { fixtureMode?: boolean; compact?: boolean }) {
  const bridge = window.ampleFileDesktop?.commandLine;
  const [status, setStatus] = useState<CommandLineStatus | null>(() => fixtureMode ? fixtureStatus() : null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, retry] = useState(0);
  const [skillOpen, setSkillOpen] = useState(false);

  useEffect(() => {
    if (fixtureMode || !bridge) return;
    let cancelled = false;
    setError(null);
    void bridge.status().then((next) => { if (!cancelled) setStatus(next); }, (caught: unknown) => { if (!cancelled) setError(errorText(caught)); });
    return () => { cancelled = true; };
  }, [bridge, fixtureMode, attempt]);

  async function run(label: string, action: () => Promise<CommandLineStatus>, done: string) {
    if (fixtureMode) { showToast({ text: "Changing this is disabled in the preview", tone: "info" }); return; }
    setBusy(label);
    setError(null);
    try {
      setStatus(await action());
      showToast({ text: done, tone: "success" });
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  async function copySkill() {
    try {
      await copyToClipboard({ text: bridge && !fixtureMode ? await bridge.skill() : outsideAgentSkill() });
      showToast({ text: "Skill copied", tone: "success" });
    } catch (caught) {
      setError(errorText(caught));
    }
  }

  const desktop = Boolean(bridge) || fixtureMode;
  const path = status?.path;
  return (
    <div className={`command-line-pane${compact ? " is-compact" : ""}`}>
      {!desktop && <SettingsEmpty>Open Settings → Command Line in {product} on your Mac to add the command to Terminal.</SettingsEmpty>}
      {error && <SettingsError onRetry={desktop && !status ? () => retry(n => n + 1) : undefined}>{error}</SettingsError>}
      {desktop && !status && !error && <span role="status">Checking Command Line Setup…</span>}
      {path && <section className="settings-section" aria-labelledby="command-line-terminal">
        <SettingsHeading id="command-line-terminal">Terminal</SettingsHeading>
        <div className="settings-list">
          <SettingsRow label={<code>{command}</code>} detail={<small>{!path.supported ? path.reason : path.state === "installed" ? "Open a new Terminal window to use it." : "macOS asks for your password once."}</small>}>
            {path.state === "installed" && <SettingsStatus>Added</SettingsStatus>}
            {path.state === "elsewhere" && <SettingsStatus>Points to Another Copy</SettingsStatus>}
            {path.supported && path.state !== "installed" && <button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void run("path", () => bridge!.installPath(), `${command} is in Terminal. Open a new window to use it.`)}>
              {busy === "path" && <ArrowClockwise20Regular className="spin" />}{path.state === "elsewhere" ? "Use This Copy" : "Add to Terminal"}
            </button>}
            {(path.state === "installed" || path.state === "elsewhere") && <button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void run("path-remove", () => bridge!.removePath(), `${command} was removed from Terminal.`)}>Remove</button>}
          </SettingsRow>
        </div>
      </section>}
      <section className="settings-section" aria-labelledby="command-line-agents">
        <SettingsHeading id="command-line-agents">AI Agents</SettingsHeading>
        <div className="settings-list">
          {status && agents.map(({ target, name }) => {
            const skill = status.skills[target];
            return <SettingsRow key={target} label={name}>
              {skill.installed === "current" && <SettingsStatus>Skill Added</SettingsStatus>}
              {skill.installed === "none" && !skill.available && <SettingsStatus>Not Installed</SettingsStatus>}
              {skill.installed !== "current" && (skill.available || skill.installed === "outdated") && (
                <button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void run(target, () => bridge!.installSkill(target), `${name} can use ${product} now.`)}>
                  {busy === target && <ArrowClockwise20Regular className="spin" />}{skill.installed === "outdated" ? "Update Skill" : "Add Skill"}
                </button>
              )}
              {skill.installed !== "none" && <button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void run(`${target}-remove`, () => bridge!.removeSkill(target), `The ${command} skill was removed from ${name}.`)}>Remove</button>}
            </SettingsRow>;
          })}
          <SettingsRow label={desktop ? "Any Other Agent" : "AmpleFile Skill"} detail={<small>Copy the skill into the agent’s skills folder or instructions.</small>}>
            <button className="ui-control" type="button" aria-expanded={skillOpen} onClick={() => setSkillOpen(open => !open)}>{skillOpen ? "Hide Skill" : "Show Skill"}</button>
            <button className="ui-control" type="button" onClick={() => void copySkill()}>Copy Skill</button>
          </SettingsRow>
        </div>
      {skillOpen ? <pre className="command-line-skill" tabIndex={0} aria-label="The skill file">{outsideAgentSkill()}</pre> : null}
      </section>
    </div>
  );
}
