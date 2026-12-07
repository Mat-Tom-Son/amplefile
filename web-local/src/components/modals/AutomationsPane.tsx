import { useCallback, useEffect, useEffectEvent, useMemo, useRef, useState } from "react";

import { errorText } from "../../lib/api";
import { AutomationDetails, connectedFolderLabel, lastRunSummary } from "./AutomationDetails";
import { desktopPlatform } from "../../lib/platform";
import { notifyFolderAutomationsChanged } from "../../hooks/useFolderAutomations";
import { createFixtureAutomationReads } from "../../fixtures/settings-fixture";
import { SettingsEmpty, SettingsError, SettingsStatus } from "../../ui/SettingsControls";
import { nextMenuItemIndex } from "../../lib/menu-navigation";
import { requestConfirm, showToast } from "../../ui/feedback";
import { folderAutomations } from "../../ui-contract";
import {
  formatAutomationDateTime as formatDateTime,
  automationTriggerSummary as triggerSummary,
} from "../../../../src/shared/automation-presentation";
import type {
  AutomationConnectedFolderRef,
  AutomationDetailView,
  AutomationHealthState,
  AutomationHistoryResponse,
  AutomationProposalView,
  AutomationsResponse,
} from "../../../../src/shared/automation-settings-view";

/**
 * The empty list points at the AmpleFile Agent, which sets Automations up: in
 * the menu bar on the Mac, and in the View menu on Linux, where a desktop may
 * not show tray icons.
 */
function automationsEmptyText(): string {
  if (desktopPlatform() === "linux") return "No automations yet. To set one up, open View → AmpleFile Agent and ask it. Say what should happen, when, and in which Connected Folders.";
  return "No automations yet. To set one up, ask the AmpleFile Agent in the menu bar. Say what should happen, when, and in which Connected Folders.";
}

const emptyHistory: AutomationHistoryResponse = { runs: [], truncated: false, damagedLineCount: 0 };

/**
 * Settings-only projection over the host automation service. The renderer never
 * parses declarations or receipt JSONL itself: the host resolves Connected Folder names,
 * safe details, run groups, and evidence identifiers before they arrive here.
 * The browser preview (`?fixture=connected-folder`) reads sample automations
 * instead and changes nothing.
 */
export function AutomationsPane({ fixtureMode = false }: { fixtureMode?: boolean } = {}) {
  if (!fixtureMode && !window.ampleFileDesktop?.automations) return <SettingsEmpty>Open Settings → Automations in AmpleFile on your Mac to manage runs. To create an Automation, ask the AmpleFile Agent in the menu bar.</SettingsEmpty>;
  return <AutomationManagement fixtureMode={fixtureMode} />;
}

function AutomationManagement({ fixtureMode }: { fixtureMode: boolean }) {
  const [data, setData] = useState<AutomationsResponse | null>(null);
  const [preferredId, selectAutomation] = useState<string | null>(null);
  const [inspector, setInspector] = useState<{ id: string; detail: AutomationDetailView | null; history: AutomationHistoryResponse; error: string | null } | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [drafting, setDrafting] = useState(false);
  const [pending, setPending] = useState<string[]>([]);
  const [runWatches, setRunWatches] = useState<Record<string, { startedAt: number; runId?: string }>>({});
  const [proposals, setProposals] = useState<AutomationProposalView[]>([]);
  const [folderFilter, setFolderFilter] = useState<string | null>(null);
  const selectedIdRef = useRef<string | null>(null);
  const listRead = useRef(0);
  const detailRead = useRef(0);
  const fixtureReads = useMemo(() => fixtureMode ? createFixtureAutomationReads() : null, [fixtureMode]);
  const reads = useCallback(() => fixtureReads ?? automationBridge(), [fixtureReads]);

  // Pending proposal files are a desktop-only read; without the bridge the
  // section is simply absent and the load error line explains why.
  const loadProposals = useCallback(async () => {
    const scan = fixtureReads?.proposals ?? window.ampleFileDesktop?.automations?.proposals;
    if (!scan) return;
    const next = await scan();
    setProposals((current) => sameProposals(current, next.proposals) ? current : next.proposals);
  }, [fixtureReads]);

  useEffect(() => {
    let cancelled = false;
    const refresh = () => {
      const scan = fixtureReads?.proposals ?? window.ampleFileDesktop?.automations?.proposals;
      if (!scan) return;
      void scan()
        .then((next) => {
          if (!cancelled) setProposals((current) => sameProposals(current, next.proposals) ? current : next.proposals);
        })
        .catch(() => undefined);
    };
    refresh();
    const timer = window.setInterval(refresh, 4_000);
    window.addEventListener("focus", refresh);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
      window.removeEventListener("focus", refresh);
    };
  }, [fixtureReads]);

  const loadSelected = useCallback(async (automationId: string) => {
    const read = ++detailRead.current;
    try {
      const [nextDetail, nextHistory] = await Promise.all([reads().show(automationId), reads().history(automationId)]);
      if (read !== detailRead.current || selectedIdRef.current !== automationId) return;
      setInspector({ id: automationId, detail: nextDetail.automation, history: nextHistory, error: null });
    } catch (caught) {
      if (read !== detailRead.current || selectedIdRef.current !== automationId) return;
      setInspector({ id: automationId, detail: null, history: emptyHistory, error: errorText(caught) });
    }
  }, [reads]);

  const loadList = useCallback(async () => {
    const read = ++listRead.current;
    const next = await reads().list();
    if (read !== listRead.current) return null;
    setData(next);
    setLoadError(null);
    const selected = selectedIdRef.current;
    if (selected && next.automations.some((automation) => automation.automationId === selected)) await loadSelected(selected);
    return next;
  }, [reads, loadSelected]);

  useEffect(() => { void loadList().catch((caught) => setLoadError(errorText(caught))); }, [loadList]);

  const refreshRuns = useEffectEvent(async () => {
    const next = await loadList();
    if (!next) return;
    const settled: string[] = [];
    for (const [automationId, watch] of Object.entries(runWatches)) {
      const automation = next.automations.find((candidate) => candidate.automationId === automationId);
      if (!automation || automation.health !== "enabled" || next.status.journalDamaged || Date.now() - watch.startedAt > 10 * 60_000) {
        settled.push(automationId);
        continue;
      }
      if (automation.activeRun) continue;
      const recent = await reads().history(automationId).catch(() => null);
      if (recent?.runs.some((run) => run.outcome !== "accepted" && (
        watch.runId ? run.runId === watch.runId : Date.parse(run.startedAt) >= watch.startedAt - 1_000
      ))) settled.push(automationId);
    }
    if (settled.length) {
      setRunWatches((current) => Object.fromEntries(
        Object.entries(current).filter(([id, watch]) => !settled.includes(id) || watch !== runWatches[id]),
      ));
    }
  });

  useEffect(() => {
    if (fixtureMode) return;
    let reading = false;
    const refresh = () => {
      if (reading || document.visibilityState === "hidden") return;
      reading = true;
      void refreshRuns().catch(() => undefined).finally(() => { reading = false; });
    };
    const timer = window.setInterval(refresh, 1_500);
    document.addEventListener("visibilitychange", refresh);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [fixtureMode]);

  async function runAction(key: string, operation: () => Promise<string | null>) {
    if (pending.includes(key)) return;
    if (fixtureMode) {
      showToast({ text: folderAutomations.previewDisabled, tone: "info" });
      return;
    }
    const watchedAutomationId = key.startsWith("run:") ? key.slice("run:".length) : null;
    if (watchedAutomationId) {
      setRunWatches((current) => ({ ...current, [watchedAutomationId]: { startedAt: Date.now() } }));
    }
    setPending((current) => [...current, key]);
    setActionError(null);
    setNotice(null);
    try {
      const nextNotice = await operation();
      notifyFolderAutomationsChanged();
      await loadProposals().catch(() => undefined);
      await loadList();
      if (nextNotice) setNotice(nextNotice);
    } catch (caught) {
      if (watchedAutomationId) {
        setRunWatches((current) => Object.fromEntries(
          Object.entries(current).filter(([automationId]) => automationId !== watchedAutomationId),
        ));
      }
      setActionError(errorText(caught));
    } finally {
      setPending((current) => current.filter((item) => item !== key));
    }
  }

  async function openAutomationDraft(existing: AutomationDetailView): Promise<void> {
    if (drafting) return;
    setDrafting(true);
    setActionError(null);
    try {
      const draft = `Review the automation “${existing.title}” (id: ${existing.automationId}). Its current trigger is: ${triggerSummary(existing.trigger)}. Preserve it until I give a clear instruction to change it.`;
      const openDraft = window.ampleFileDesktop?.agent?.openAmpleFileAgentDraft;
      if (!openDraft) throw new Error("Open the AmpleFile Agent to continue.");
      await openDraft(draft);
    } catch (caught) {
      setActionError(errorText(caught));
    } finally {
      setDrafting(false);
    }
  }

  const status = data?.status;
  const allAutomations = useMemo(() => data?.automations ?? [], [data?.automations]);
  const storeUnavailable = Boolean(status?.storeDamaged);
  const wideningUnavailable = storeUnavailable || Boolean(status?.journalDamaged);

  // Automations sit above Connected Folders and are managed here, so the Connected Folder filter
  // is a client-side view over one list. A Connected Folder's Info panel is a
  // read-mostly window onto the same automations (docs/automations.md).
  const folderChips = useMemo(() => {
    const byId = new Map<string, AutomationConnectedFolderRef>();
    for (const automation of allAutomations) {
      for (const connectedFolder of automation.connectedFolders ?? []) {
        if (!byId.has(connectedFolder.connectedFolderId) || (!byId.get(connectedFolder.connectedFolderId)!.connectedFolderName && connectedFolder.connectedFolderName)) byId.set(connectedFolder.connectedFolderId, connectedFolder);
      }
    }
    return [...byId.values()].sort((left, right) => connectedFolderLabel(left).localeCompare(connectedFolderLabel(right)));
  }, [allAutomations]);
  const showFolderFilter = allAutomations.length > 1 && folderChips.length > 1;
  const activeFolder = showFolderFilter && folderFilter && folderChips.some((connectedFolder) => connectedFolder.connectedFolderId === folderFilter)
    ? folderFilter
    : null;
  const automations = activeFolder
    ? allAutomations.filter((automation) => automation.connectedFolders?.some((connectedFolder) => connectedFolder.connectedFolderId === activeFolder))
    : allAutomations;
  const selectedSummary = automations.find((automation) => automation.automationId === preferredId) ?? automations[0] ?? null;
  const selectedId = selectedSummary?.automationId ?? null;
  if (preferredId !== selectedId) selectAutomation(selectedId);
  selectedIdRef.current = selectedId;
  const selectedInspector = inspector?.id === selectedId ? inspector : null;
  const detail = selectedInspector?.detail?.automationId === selectedId ? selectedInspector.detail : null;
  const history = selectedInspector?.history ?? emptyHistory;
  const detailError = selectedInspector?.error;

  useEffect(() => { if (selectedId) void loadSelected(selectedId); }, [loadSelected, selectedId]);

  return (
    <section className="settings-section automations-pane" aria-label="Automations">
      {loadError && <SettingsError onRetry={() => void loadList().catch(caught => setLoadError(errorText(caught)))}>{loadError}</SettingsError>}
      {!data && !loadError && <span role="status">Loading Automations…</span>}
      {status?.storeDamaged ? (
        <SettingsError>
          {status.storeDamageReason ?? "The automation records could not be read."} Nothing will run until they are recovered.
        </SettingsError>
      ) : null}
      {status?.journalDamaged ? (
        <SettingsError>
          {status.journalDamageReason ?? "Run history could not be verified."} New runs are unavailable.
        </SettingsError>
      ) : null}
      {notice ? <span className="settings-save-status" role="status">{notice}</span> : null}
      {actionError ? <SettingsError>{actionError}</SettingsError> : null}
      {proposals.length ? (
        <section className="automation-proposals" aria-labelledby="automation-proposals-title">
          <h5 id="automation-proposals-title">{proposals.some((proposal) => proposal.valid) ? "Ready to Turn On" : "Automation Files"}</h5>
          <ul>
            {proposals.map((proposal) => proposal.valid ? (
              <li className="automation-proposal" key={proposal.path}>
                <div>
                  <strong>{proposal.title}</strong>
                  <small>{triggerSummary(proposal.trigger)}</small>
                </div>
                <button
                  className="ui-control ui-control--primary"
                  type="button"
                  disabled={wideningUnavailable || pending.includes(`enable-proposal:${proposal.path}`)}
                  onClick={() => void runAction(`enable-proposal:${proposal.path}`, async () => {
                    const result = await automationBridge().enableProposal(proposal.path);
                    selectAutomation(result.automationId);
                    setFolderFilter(null);
                    return result.alreadyEnabled ? "Automation is already on" : "Automation turned on";
                  })}
                >
                  {pending.includes(`enable-proposal:${proposal.path}`) ? "Turning On…" : "Turn On"}
                </button>
              </li>
            ) : (
              <li className="automation-proposal invalid" key={proposal.path}>
                <div>
                  <strong>{proposal.fileName}</strong>
                  <small>{proposal.problem || "Can’t Be Turned On"}</small>
                </div>
              </li>
            ))}
          </ul>
        </section>
      ) : null}
      {data && !allAutomations.length ? (
        <SettingsEmpty>{automationsEmptyText()}</SettingsEmpty>
      ) : null}
      {showFolderFilter ? (
        <div className="capabilities-type-chips automation-folder-filter" role="group" aria-label="Connected Folder">
          <button type="button" className={activeFolder === null ? "active" : ""} aria-pressed={activeFolder === null} onClick={() => setFolderFilter(null)}>All</button>
          {folderChips.map((connectedFolder) => (
            <button
              key={connectedFolder.connectedFolderId}
              type="button"
              className={activeFolder === connectedFolder.connectedFolderId ? "active" : ""}
              aria-pressed={activeFolder === connectedFolder.connectedFolderId}
              onClick={() => setFolderFilter(connectedFolder.connectedFolderId)}
            >
              {connectedFolderLabel(connectedFolder)}
            </button>
          ))}
        </div>
      ) : null}
      {automations.length ? (
        <div className="automations-workbench">
          <div className="automation-list" role="listbox" aria-label="Automations" onKeyDown={event => {
            if (event.key !== "ArrowDown" && event.key !== "ArrowUp" && event.key !== "Home" && event.key !== "End") return;
            const options = [...event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="option"]')];
            const next = nextMenuItemIndex(options.indexOf(document.activeElement as HTMLButtonElement), options.length, event.key);
            if (next === null) return;
            event.preventDefault();
            options[next]?.focus();
            options[next]?.click();
          }}>
            {automations.map((automation) => (
              <button
                className={automation.automationId === selectedId ? "automation-list-row selected" : "automation-list-row"}
                title={automation.title}
                type="button"
                role="option"
                aria-selected={automation.automationId === selectedId}
                tabIndex={automation.automationId === selectedId ? 0 : -1}
                key={automation.automationId}
                onClick={() => {
                  selectAutomation(automation.automationId);
                  setActionError(null);
                  setNotice(null);
                }}
              >
                <span className="automation-list-heading">
                  <strong>{automation.title}</strong>
                  {automation.modelProblem ? <SettingsStatus>Choose a Model</SettingsStatus> : <AutomationHealth
                    health={automation.health}
                    running={Boolean(automation.activeRun)}
                    starting={Boolean(runWatches[automation.automationId]) && !automation.activeRun}
                  />}
                </span>
                <small>{triggerSummary(automation.trigger)}</small>
                <small>{automation.activeRun
                  ? "Running now"
                  : runWatches[automation.automationId]
                    ? "Starting…"
                    : automation.nextScheduledAt
                      ? `Next ${formatDateTime(automation.nextScheduledAt)}`
                      : lastRunSummary(automation)}</small>
              </button>
            ))}
          </div>
          <div className="automation-inspector" aria-live="polite">
            {detailError ? <SettingsError onRetry={() => selectedId && void loadSelected(selectedId)}>{detailError}</SettingsError> : null}
            {!detail && !detailError && <span role="status">Loading Automation…</span>}
            {detail && selectedSummary ? (
              <AutomationDetails detail={detail} history={history}
                editAction={<button className="ui-control" type="button" onClick={() => void openAutomationDraft(detail)} disabled={drafting}>Edit with AmpleFile Agent</button>}
                actions={
                  <AutomationActions
                    automation={detail}
                    fixtureMode={fixtureMode}
                    pending={pending}
                    storeUnavailable={storeUnavailable}
                    wideningUnavailable={wideningUnavailable}
                    runQueued={Boolean(runWatches[detail.automationId]) && !detail.activeRun}
                    onRun={(key, operation) => void runAction(key, operation)}
                    onRunAdmitted={(automationId, runId) => {
                      setRunWatches((current) => ({
                        ...current,
                        [automationId]: { startedAt: current[automationId]?.startedAt ?? Date.now(), runId },
                      }));
                    }}
                    onDeleted={() => selectAutomation(null)}
                  />
                }
              />
            ) : null}
          </div>
        </div>
      ) : null}
    </section>
  );
}

function AutomationActions({ automation, fixtureMode, pending, storeUnavailable, wideningUnavailable, runQueued, onRun, onRunAdmitted, onDeleted }: {
  automation: AutomationDetailView;
  fixtureMode: boolean;
  pending: string[];
  storeUnavailable: boolean;
  wideningUnavailable: boolean;
  runQueued: boolean;
  onRun: (key: string, operation: () => Promise<string | null>) => void;
  onRunAdmitted: (automationId: string, runId: string) => void;
  onDeleted: () => void;
}) {
  const anyPending = pending.some((key) => key.endsWith(`:${automation.automationId}`));
  const isRunning = Boolean(automation.activeRun);
  const canDelete = !isRunning
    && (automation.health === "disabled" || automation.health === "suspended" || automation.health === "completed");

  return (
    <section className="automation-actions" aria-label="Automation actions">
      {automation.modelProblem && <p>{automation.modelProblem}</p>}
      <div className="settings-actions">
        {automation.health === "enabled" ? (
          <button
            className="ui-control ui-control--primary"
            type="button"
            disabled={wideningUnavailable || anyPending || isRunning || runQueued || Boolean(automation.modelProblem)}
            onClick={() => onRun(`run:${automation.automationId}`, async () => {
              const requested = await automationBridge().run(automation.automationId);
              onRunAdmitted(automation.automationId, requested.runId);
              return "Run Requested";
            })}
          >
            {pending.includes(`run:${automation.automationId}`) || runQueued ? "Starting…" : "Run a Copy Now"}
          </button>
        ) : null}
        {isRunning ? (
          <button
            className="ui-control danger"
            type="button"
            disabled={pending.includes(`stop:${automation.automationId}`)}
            onClick={() => onRun(`stop:${automation.automationId}`, async () => {
              await automationBridge().stop(automation.automationId);
              return "Stopping run";
            })}
          >
            {pending.includes(`stop:${automation.automationId}`) ? "Stopping…" : "Stop"}
          </button>
        ) : null}
        {automation.health === "enabled" ? (
          <button
            className="ui-control"
            type="button"
            disabled={storeUnavailable || anyPending}
            onClick={() => onRun(`disable:${automation.automationId}`, async () => {
              await automationBridge().disable(automation.automationId);
              return "Automation turned off";
            })}
          >
            {pending.includes(`disable:${automation.automationId}`) ? "Turning Off…" : "Turn Off"}
          </button>
        ) : null}
        {automation.health === "disabled" || automation.health === "suspended" ? (
          <button
            className="ui-control ui-control--primary"
            type="button"
            disabled={wideningUnavailable || anyPending}
            onClick={() => onRun(`enable:${automation.automationId}`, async () => {
              const result = await automationBridge().enable(automation.automationId);
              return result.alreadyEnabled ? "Automation is already on" : "Automation turned on";
            })}
          >
            {pending.includes(`enable:${automation.automationId}`) ? "Turning On…" : "Turn On"}
          </button>
        ) : null}
        {canDelete ? (
          <button
            className="ui-control danger"
            type="button"
            disabled={storeUnavailable || anyPending}
            onClick={async () => {
              if (!fixtureMode && !await requestConfirm({ title: `Delete “${automation.title}”?`, body: "This cannot be undone. Its run history will remain.", confirmLabel: "Delete Automation", tone: "danger" })) return;
              onRun(`delete:${automation.automationId}`, async () => {
                await automationBridge().delete(automation.automationId);
                onDeleted();
                return "Automation deleted";
              });
            }}
          >
            {pending.includes(`delete:${automation.automationId}`) ? "Deleting…" : "Delete"}
          </button>
        ) : null}
      </div>
    </section>
  );
}

function AutomationHealth({ health, running, starting = false }: { health: AutomationHealthState; running: boolean; starting?: boolean }) {
  const label = running
    ? "Running"
    : starting
      ? "Starting"
    : health === "enabled"
      ? "On"
      : health === "disabled"
        ? "Off"
        : health === "completed"
          ? "Done"
          : "Suspended";
  return <SettingsStatus>{label}</SettingsStatus>;
}

function sameProposals(left: AutomationProposalView[], right: AutomationProposalView[]): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

function automationBridge() {
  const bridge = window.ampleFileDesktop?.automations;
  if (!bridge) throw new Error("Automation settings are available in the desktop app.");
  return bridge;
}
