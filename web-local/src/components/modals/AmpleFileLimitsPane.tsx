import { useEffect, useState, type ReactNode } from "react";
import { SettingsError } from "../../ui/SettingsControls";
import { Disclosure } from "../../ui/Disclosure";

import {
  ampleFileBackgroundJobLimits,
  ampleFileRequestContinuationsDefaultEnabled,
  ampleFileRequestLimits,
  ampleFileAutomationDeclarationBounds,
  ampleFileAutomationMaxConcurrentRuns,
  ampleFileRecentlyDeletedDefaultRetentionDays,
} from "../../../../src/shared/amplefile-limits";
import { api, errorText } from "../../lib/api";
import { showToast } from "../../ui/feedback";
import { ampleFileLimitsSettings } from "../../ui-contract";

/**
 * Settings → Automations → Limits (docs/act-ledger.md:
 * bounds are visible and named). Every request, job, and automation refusal
 * names this section, so this pane is where those phrases resolve.
 *
 * The bounds are frozen constants. The one adjustable number — how long
 * Recently Deleted keeps an item — is set in its own pane, which this one
 * links to, and the one switch — whether finished handed-out work is brought
 * back to its owner as a turn (docs/collaboration-contract.md) — lives
 * here. Every shown value is read from the frozen contract the host enforces
 * (`ampleFileRequestLimits`,
 * `ampleFileAutomationDeclarationBounds`, `ampleFileAutomationMaxConcurrentRuns`,
 * `ampleFileBackgroundJobLimits`),
 * so the shown number cannot drift from the enforced one.
 */

interface RequestSettingsResponse {
  continuationsEnabled: boolean;
}

/**
 * The continuations switch. It loads from the running app and saves through a journaled
 * Settings act; without the app it shows the shipped default, disabled, and
 * says why. Turning it off changes nothing about what is recorded.
 */
function ContinuationsSwitch({ fixtureMode = false }: { fixtureMode?: boolean }) {
  // The browser preview shows the shipped default as the saved value and changes nothing.
  const [enabled, setEnabled] = useState<boolean | null>(fixtureMode ? ampleFileRequestContinuationsDefaultEnabled : null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (fixtureMode) return;
    let cancelled = false;
    (async () => {
      try {
        const response = await api<RequestSettingsResponse>("/api/settings/requests");
        if (!cancelled) setEnabled(response.continuationsEnabled);
      } catch {
        if (!cancelled) setError(ampleFileLimitsSettings.continuationsUnavailable);
      }
    })().catch(() => undefined);
    return () => { cancelled = true; };
  }, [fixtureMode]);

  async function save(next: boolean): Promise<void> {
    if (fixtureMode) {
      showToast({ text: ampleFileLimitsSettings.previewDisabled, tone: "info" });
      return;
    }
    setBusy(true);
    setNotice(null);
    setError(null);
    try {
      const response = await api<RequestSettingsResponse>("/api/settings/requests/continuations", { method: "PUT", body: { enabled: next } });
      setEnabled(response.continuationsEnabled);
      setNotice(ampleFileLimitsSettings.continuationsSaved);
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setBusy(false);
    }
  }

  const checked = enabled ?? ampleFileRequestContinuationsDefaultEnabled;
  return (
    <LimitGroup id="amplefile-limits-continuations-title" heading={ampleFileLimitsSettings.continuationsHeading} after={<>
      {notice ? <span className="settings-save-status" role="status">{notice}</span> : null}
      {error ? <SettingsError>{error}</SettingsError> : null}
    </>}>
      <label className="limits-switch-row" htmlFor="amplefile-limits-continuations">
        <span>{ampleFileLimitsSettings.continuationsLabel}</span>
        <input
          id="amplefile-limits-continuations"
          type="checkbox"
          role="switch"
          checked={checked}
          disabled={enabled === null || busy}
          onChange={(event) => { void save(event.target.checked); }}
        />
      </label>
    </LimitGroup>
  );
}

function kib(bytes: number): string {
  const kibibytes = bytes / 1024;
  if (kibibytes >= 1024 * 1024) return `${formatNumber(kibibytes / (1024 * 1024))} GB`;
  if (kibibytes >= 1024) return `${formatNumber(kibibytes / 1024)} MB`;
  return `${formatNumber(kibibytes)} KB`;
}

function formatNumber(value: number): string {
  return Number.isInteger(value) ? String(value) : value.toFixed(1);
}

/** One group of Limits: its heading over a card of label and value rows. */
function LimitGroup({ id, heading, rows = [], children, after }: {
  id: string; heading: string; rows?: Array<[string, string]>; children?: ReactNode; after?: ReactNode;
}) {
  return (
    <div className="limits-group" role="group" aria-labelledby={id}>
      <h4 id={id}>{heading}</h4>
      <div className="limits-card">
        {rows.length ? <dl className="limits-rows">
          {rows.map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}
        </dl> : null}
        {children}
      </div>
      {after}
    </div>
  );
}

export function AmpleFileLimitsPane({ onOpenRecentlyDeleted, fixtureMode = false }: { onOpenRecentlyDeleted?: () => void; fixtureMode?: boolean }) {
  const automation = ampleFileAutomationDeclarationBounds;
  const requests = ampleFileRequestLimits;
  const jobs = ampleFileBackgroundJobLimits;

  return (
    <Disclosure className="settings-limits" heading="h3" label={ampleFileLimitsSettings.heading}>
      <div className="limits-groups">
        <LimitGroup id="amplefile-limits-requests-title" heading={ampleFileLimitsSettings.requestsHeading} rows={[
          ["Model spending for one request", requests.providerBudgetUsd === null ? "No limit" : `$${formatNumber(requests.providerBudgetUsd)}`],
          ["A question a Worker or the AmpleFile Agent asks", kib(requests.maxQuestionTextBytes)],
          ["An answer you give", kib(requests.maxAnswerTextBytes)],
          ["A result summary", kib(requests.maxResultSummaryBytes)],
          ["Result Details", kib(requests.maxResultDataBytes)],
          ["Kept for", `${requests.retentionDays} days`],
        ]} />
        <ContinuationsSwitch fixtureMode={fixtureMode} />
        <LimitGroup id="amplefile-limits-jobs-title" heading={ampleFileLimitsSettings.jobsHeading} rows={[
          ["How long a job runs", "No limit unless the job sets one"],
          ["Background jobs running on this computer", String(jobs.runningMachineWide)],
          ["A job's command", kib(jobs.maxCommandBytes)],
          ["Output kept for one job", `${kib(jobs.outputSegmentBytes * jobs.outputSegmentsKept)}, the newest part`],
          ["Output a Worker reads at once", `${jobs.readMaxLines.toLocaleString("en-US")} lines or ${kib(jobs.readMaxBytes)}`],
          ["Kept for", `${requests.retentionDays} days after a job ends`],
        ]} />
        <LimitGroup id="amplefile-limits-automations-title" heading={ampleFileLimitsSettings.automationsHeading} rows={[
          ["Automation runs at once", String(ampleFileAutomationMaxConcurrentRuns)],
          ["Message a step sends", kib(automation.maxChatMessageBytes)],
          ["Message after filled-in details", kib(automation.maxResolvedMessageBytes)],
          ["One filled-in detail", `${kib(automation.maxPlaceholderTextBytes)}, up to ${automation.maxPlaceholderListItems} items`],
        ]} />
        <LimitGroup id="amplefile-limits-deleted-title" heading={ampleFileLimitsSettings.deletedHeading}
          rows={[["Kept for", `${ampleFileRecentlyDeletedDefaultRetentionDays} days unless you change it`]]}
          after={onOpenRecentlyDeleted ? <div className="settings-actions">
            <button className="ui-control" type="button" onClick={onOpenRecentlyDeleted}>{ampleFileLimitsSettings.deletedLink}</button>
          </div> : null} />
      </div>
    </Disclosure>
  );
}
