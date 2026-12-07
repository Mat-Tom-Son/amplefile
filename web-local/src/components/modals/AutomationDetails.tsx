import type { ReactNode } from "react";
import { automationCatchUpSentence, automationFollowUpSentence, formatAutomationDateTime as formatDateTime, automationTriggerSummary as triggerSummary, type AutomationOutcome } from "../../../../src/shared/automation-presentation";
import type { AutomationConnectedFolderRef, AutomationDetailView, AutomationHistoryHopView, AutomationHistoryResponse, AutomationHistoryRunView, AutomationStepView, AutomationSummaryView } from "../../../../src/shared/automation-settings-view";
import { formatBytes } from "../../lib/format";
import { SettingsEmpty, SettingsError } from "../../ui/SettingsControls";
import { Disclosure } from "../../ui/Disclosure";

/** Display a declaration and its run history. The management pane owns reads and actions. */
export function AutomationDetails({ detail, history, editAction, actions }: {
  detail: AutomationDetailView;
  history: AutomationHistoryResponse;
  editAction: ReactNode;
  actions: ReactNode;
}) {
  return (
    <>
      <header className="automation-inspector-header">
        <div>
          <h4>{detail.title}</h4>
          <span>{triggerSummary(detail.trigger)}</span>
        </div>
        <div className="automation-inspector-actions">
          {editAction}
        </div>
      </header>

      {detail.health === "suspended" ? (
        <p className="automation-suspension">
          {detail.suspension?.reason ?? missingConnectedFoldersMessage(detail.suspension?.missingConnectedFolders)}
        </p>
      ) : null}

      {detail.trigger.kind === "files-changed" ? <section className="automation-detail-section">
        <h5>Watched Folder</h5>
        <p>{detail.trigger.watch.path || "Top level of the Connected Folder"}{detail.trigger.watch.recursive ? " and subfolders" : ""} · {detail.trigger.watch.extensions.join(", ")}</p>
        <p>{watchStateLabel(detail.fileWatch?.state)}{detail.fileWatch?.detail ? ` · ${detail.fileWatch.detail}` : ""}</p>
        {detail.fileWatch?.followingUp ? (
          <p className="automation-follow-up-pending">
            {automationFollowUpSentence(detail.fileWatch.followingUp.count, true)}.
          </p>
        ) : null}
        {detail.trigger.ifMissed === "run" ? <>
          <p className="automation-catch-up">
            Catches up after AmpleFile was closed: files added or changed while AmpleFile was closed, the computer was asleep, or this automation was off start one run when AmpleFile is back.
          </p>
          {detail.fileWatch?.catchingUp ? (
            <p className="automation-catch-up-pending">
              {automationCatchUpSentence(detail.fileWatch.catchingUp.count, detail.fileWatch.catchingUp.reason, true)}.
            </p>
          ) : null}
          <p className="automation-catch-up-last">
            Last catch-up: {detail.lastCatchUp
              ? `${formatDateTime(detail.lastCatchUp.at)} · ${automationCatchUpSentence(detail.lastCatchUp.count, detail.lastCatchUp.reason)}`
              : "none yet"}
          </p>
          {detail.fileWatch?.notice ? <p className="automation-catch-up-notice">{detail.fileWatch.notice}</p> : null}
          <p>New files that arrive during a run can start one follow-up run. Edits and renames during the run are skipped.</p>
        </> : <p>New files that arrive during a run can start one follow-up run. AmpleFile skips edits and renames during a run and changes during sleep or restart.</p>}
      </section> : null}
      {(detail.nextScheduledAt || detail.lastRun) && <dl className="automation-facts">
        {detail.nextScheduledAt && <div><dt>Next</dt><dd>{formatDateTime(detail.nextScheduledAt)}</dd></div>}
        {detail.lastRun && <div><dt>Last Run</dt><dd>{lastRunSummary(detail)}</dd></div>}
      </dl>}

      <section className="automation-detail-section" aria-labelledby="automation-steps-title">
        <h5 id="automation-steps-title">Steps</h5>
        <ol className="automation-step-list">
          {detail.steps.map((step) => <AutomationStep key={step.id} step={step} />)}
        </ol>
        <AutomationResiduals steps={detail.steps} />
      </section>

      {actions}

      <section className="automation-detail-section automation-history" aria-labelledby="automation-history-title">
        <div className="automation-section-heading">
          <h5 id="automation-history-title">Recent Runs</h5>
          {history.truncated ? <span>Newest shown</span> : null}
        </div>
        {history.damagedLineCount ? <SettingsError>Some older run records could not be read.</SettingsError> : null}
        {!history.runs.length ? <SettingsEmpty>No runs yet.</SettingsEmpty> : (
          <div className="automation-run-list">
            {history.runs.map((run) => <AutomationRun key={run.runId} run={run} />)}
          </div>
        )}
      </section>
    </>
  );
}

/**
 * What stays true for as long as this automation is on (docs/automations.md).
 * These are residuals rather than gates: a created-files handoff is a
 * standing, content-dependent channel from one Connected Folder into another, and a chat
 * step's turn runs with whatever Worker authority its Connected Folder holds at that
 * moment. `automations show` states the same two things in the terminal.
 */
function AutomationResiduals({ steps }: { steps: AutomationStepView[] }) {
  const handoffs = steps.flatMap((step) => step.kind === "files" && step.source.kind === "step-created-files"
    ? [{ id: step.id, from: step.source.step, toConnectedFolder: step.toConnectedFolder }]
    : []);
  const hasChat = steps.some((step) => step.kind === "chat");
  if (!handoffs.length && !hasChat) return null;
  return (
    <div className="automation-residuals">
      <h6>While This Automation Is On</h6>
      <ul>
        {handoffs.map((handoff) => (
          <li key={`residual-${handoff.id}`}>
            Standing channel: whatever step {handoff.from}&apos;s turn writes is copied into{" "}
            {connectedFolderLabel(handoff.toConnectedFolder)} on every run.
          </li>
        ))}
        {hasChat ? (
          <li key="residual-authority">
            Each Worker turn uses the permissions its Connected Folder has at that moment, not the
            permissions it had when this automation was turned on.
          </li>
        ) : null}
      </ul>
    </div>
  );
}

function AutomationStep({ step }: { step: AutomationStepView }) {
  if (step.kind === "chat") {
    return (
      <li>
        <div className="automation-step-heading"><strong>Worker</strong><span>{connectedFolderLabel(step.connectedFolder)}</span></div>
        <blockquote>{step.message}</blockquote>
        {step.model ? <p className="automation-step-model">Uses {step.model.id} ({step.model.provider}) for this step</p> : null}
      </li>
    );
  }
  if (step.kind === "files") {
    return (
      <li>
        <div className="automation-step-heading"><strong>Copy Files</strong><span>{connectedFolderLabel(step.fromConnectedFolder)} → {connectedFolderLabel(step.toConnectedFolder)}</span></div>
        <p>{filesSourceSummary(step.source)} into <code>{step.to || "/"}</code></p>
      </li>
    );
  }
  return (
    <li>
      <div className="automation-step-heading"><strong>Message AmpleFile Agent</strong><span>Starts a new chat</span></div>
      <blockquote>{step.message}</blockquote>
      {step.model ? <p className="automation-step-model">Uses {step.model.id} ({step.model.provider}) for this step</p> : null}
    </li>
  );
}

function AutomationRun({ run }: { run: AutomationHistoryRunView }) {
  return (
    <Disclosure className="automation-run" label={<>
      <span className={`automation-run-dot ${run.partial ? "partial" : run.outcome}`} aria-hidden="true" />
      <strong>{outcomeLabel(run.outcome, run.partial)}</strong>
      <span className="automation-run-time">{formatDateTime(run.startedAt)}</span>
    </>}>
      <div className="automation-run-detail">
        {run.cause ? <p>{run.cause}</p> : null}
        {run.detail ? <p>{run.detail}</p> : null}
        {run.hops.length ? (
          <ol>
            {run.hops.map((hop) => (
              <li key={hop.hopId}>
                <div><strong>{hopLabel(hop.kind)}</strong><span>{outcomeLabel(hop.outcome, hop.partial)}{hop.connectedFolderName ? ` · ${hop.connectedFolderName}` : ""}</span></div>
                {hop.detail ? <small>{hop.detail}</small> : null}
                {hop.evidence?.map((item) => <small key={`${hop.hopId}:${item.label}:${item.value}`}>{item.label}: <code>{item.value}</code></small>)}
              </li>
            ))}
          </ol>
        ) : null}
      </div>
    </Disclosure>
  );
}

function filesSourceSummary(source: Extract<AutomationStepView, { kind: "files" }>["source"]): string {
  if (source.kind === "paths") return source.paths.join(", ");
  if (source.kind === "tree") {
    const suffix = source.extensions.length ? ` (${source.extensions.join(", ")})` : "";
    return `${source.path || "/"}${source.recursive ? " and its folders" : ""}${suffix}`;
  }
  const suffix = source.extensions?.length ? ` matching ${source.extensions.join(", ")}` : "";
  return `Files created by ${source.step}${suffix} · up to ${source.maxFiles} files / ${formatBytes(source.maxTotalBytes)}`;
}

export function lastRunSummary(automation: AutomationSummaryView): string {
  if (!automation.lastRun) return automation.health === "completed" ? "Completed" : "Not Run Yet";
  return `${outcomeLabel(automation.lastRun.outcome, automation.lastRun.partial)} · ${formatDateTime(automation.lastRun.startedAt)}`;
}

function missingConnectedFoldersMessage(connectedFolders: AutomationConnectedFolderRef[] | undefined): string {
  if (!connectedFolders?.length) return "A referenced Connected Folder is no longer available. Review the automation before turning it on again.";
  return `${connectedFolders.map(connectedFolderLabel).join(", ")} ${connectedFolders.length === 1 ? "is" : "are"} no longer available. Review the automation before turning it on again.`;
}

export function connectedFolderLabel(connectedFolder: AutomationConnectedFolderRef): string {
  return connectedFolder.connectedFolderName ?? connectedFolder.connectedFolderId;
}

/** A succeeded run or step whose Worker reported finishing only partly reads "Partly done". */
function outcomeLabel(outcome: AutomationOutcome, partial?: true): string {
  if (partial && outcome === "succeeded") return "Partly Done";
  return ({
    accepted: "Started",
    succeeded: "Succeeded",
    failed: "Failed",
    stopped: "Stopped",
    interrupted: "Interrupted",
    skipped: "Skipped",
    lapsed: "Missed",
  })[outcome];
}

/** The folder watch in plain words. */
function watchStateLabel(state: "starting" | "watching" | "paused" | "error" | undefined): string {
  if (state === "watching") return "Watching for changes";
  if (state === "starting") return "Starting to watch";
  if (state === "paused") return "Paused while an Automation runs";
  if (state === "error") return "Can't watch this folder";
  return "Not watching";
}

function hopLabel(kind: AutomationHistoryHopView["kind"]): string {
  if (kind === "chat") return "Chat";
  if (kind === "files") return "Copy Files";
  return "Message AmpleFile Agent";
}
