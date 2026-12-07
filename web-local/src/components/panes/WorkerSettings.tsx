import { CustomizeTextField } from "../modals/CustomizeTextField";
import { SettingsError } from "../../ui/SettingsControls";
import { useEffect, useId, useMemo, useRef, useState } from "react";

import { api, errorText } from "../../lib/api";
import { subscribeControlEvents } from "../../lib/control-events";
import { saveModelChoice } from "../../lib/model-choice";
import { InfoTip } from "../../ui/info-tip";
import type { AgentModel, AgentStatus, ConnectedFolderSummary } from "../../types";
import { aiSettingsSaveDone, beginAiSettingsSave, useAiSettingsSaveBusy } from "../../lib/ai-settings-lock";
import { fixtureHarnesses } from "../../fixtures/settings-fixture";
import { ModelCatalogList, modelCatalogKey } from "./ModelCatalogList";

type Feedback = { text: string; error?: boolean };
/** What `GET /api/agent/models?scope=connected-folder` answers that this section reads. */
type WorkerModels = { models: AgentModel[]; status: AgentStatus };

/** What the browser preview shows: the ready AI agent apps' models, and a line of instructions. */
function fixtureWorkerModels(): WorkerModels {
  const models = fixtureHarnesses().filter((harness) => harness.ready).flatMap((harness) => harness.models.map((model) => ({
    provider: harness.id, providerName: harness.name, id: model.id, name: model.name, group: harness.name, authConfigured: true,
  })));
  return { models, status: { configured: true, ready: true, error: null, provider: models[1]!.provider, model: models[1]!.id } };
}

/** What the Instructions note says, beside the Role's note in the same dialog. */
const workerInstructionsTip = "These instructions stay on this computer and apply to every message the Worker receives.";

/**
 * Customize Connected Folder's Worker section: this Worker’s model and instructions.
 */
export function WorkerSettings({ connectedFolder, fixtureMode }: {
  connectedFolder: ConnectedFolderSummary;
  fixtureMode: boolean;
}) {
  const busy = useAiSettingsSaveBusy();
  const [loaded, setLoaded] = useState<WorkerModels | null>(null);
  const [instructionLoadError, setInstructionLoadError] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const [savedInstructions, setSavedInstructions] = useState<string | null>(null);
  const [modelFeedback, setModelFeedback] = useState<Feedback | null>(null);
  const [savingModel, setSavingModel] = useState(false);
  const live = useRef(true);
  const pendingRead = useRef<AbortController | null>(null);
  const ids = useId();
  const params = new URLSearchParams({ scope: "connected-folder", connectedFolderId: connectedFolder.id }).toString();

  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);

  useEffect(() => {
    const controller = new AbortController();
    const read = async () => {
      await aiSettingsSaveDone();
      if (controller.signal.aborted) return;
      pendingRead.current = controller;
      const options = { signal: controller.signal };
      const modelsRead = fixtureMode ? Promise.resolve(fixtureWorkerModels())
        : api<WorkerModels>(`/api/agent/models?${params}`, options);
      const instructionsRead = fixtureMode ? Promise.resolve({ instructions: "Keep answers concise and test changes in this Connected Folder." })
        : api<{ instructions: string }>(`/api/agent/instructions?${params}`, options);
      await Promise.allSettled([
        modelsRead.then((result) => {
          if (controller.signal.aborted) return;
          setLoaded(result);
          setLoadError(null);
        }, (caught) => { if (!controller.signal.aborted) setLoadError(errorText(caught)); }),
        instructionsRead.then(({ instructions: saved }) => {
          if (controller.signal.aborted) return;
          setInstructionLoadError(null);
          setSavedInstructions(saved);
        }, (caught) => { if (!controller.signal.aborted) setInstructionLoadError(errorText(caught)); }),
      ]);
    };
    void read().finally(() => { if (pendingRead.current === controller) pendingRead.current = null; });
    const unsubscribe = fixtureMode ? () => {} : subscribeControlEvents((hint) => {
      if (hint === "models" || hint === "reset") setRevision((current) => current + 1);
    });
    return () => { controller.abort(); unsubscribe(); };
  }, [params, fixtureMode, revision]);

  const models = loaded?.models;
  const connectedModels = useMemo(() => models?.filter(item => item.authConfigured) ?? [], [models]);
  const provider = loaded?.status.provider;
  const model = loaded?.status.model;
  const selected = models?.find((item) => item.provider === provider && item.id === model);
  const unavailable = model && !selected?.authConfigured ? selected?.name ?? model : null;

  // A refresh already reading the old settings must read again after the save settles.
  function restartPendingRead() {
    if (!pendingRead.current) return;
    pendingRead.current.abort();
    setRevision(current => current + 1);
  }

  async function chooseModel(key: string) {
    const chosen = connectedModels.find((item) => modelCatalogKey(item) === key);
    if (!chosen) return;
    const release = beginAiSettingsSave();
    if (!release) return;
    restartPendingRead();
    setSavingModel(true);
    setModelFeedback(null);
    try {
      if (!fixtureMode) await saveModelChoice(
        { kind: "connected-folder", connectedFolderId: connectedFolder.id },
        { provider: chosen.provider, model: chosen.id },
      );
      if (!live.current) return;
      setLoaded((current) => current && { ...current, status: { ...current.status, configured: true, provider: chosen.provider, model: chosen.id } });
      setModelFeedback({ text: "Saved" });
    } catch (caught) {
      if (live.current) setModelFeedback({ error: true, text: errorText(caught) });
    } finally {
      if (live.current) setSavingModel(false);
      release();
    }
  }

  async function saveInstructions(submitted: string) {
    let release = beginAiSettingsSave();
    while (!release) {
      await aiSettingsSaveDone();
      release = beginAiSettingsSave();
    }
    restartPendingRead();
    try {
      const result = fixtureMode ? { instructions: submitted }
        : await api<{ instructions: string }>("/api/agent/instructions", {
          method: "POST",
          body: { scope: "connected-folder", connectedFolderId: connectedFolder.id, instructions: submitted },
        });
      if (live.current) setSavedInstructions(result.instructions);
    } finally { release(); }
  }

  const retry = () => setRevision((current) => current + 1);

  return <>
    <div className="customize-card">
      <div className="customize-row customize-model-row">
        <span className="customize-row-text">
          <span id={`${ids}-model`}>Model</span>
          <small>Applies to the Worker’s next message</small>
        </span>
        {loadError ? <span className="customize-row-control">
          <SettingsError onRetry={retry}>{loadError}</SettingsError>
        </span> : !loaded ? <span className="customize-row-quiet" role="status">Loading Models…</span> : connectedModels.length ? <span className="customize-row-control">
          {unavailable && <span className="customize-row-quiet">{unavailable} · Unavailable</span>}
          <Feedback feedback={modelFeedback} pending={savingModel ? "Saving…" : undefined} />
          <ModelCatalogList id={`${ids}-model-list`} labelledBy={`${ids}-model`} models={connectedModels} value={selected ? modelCatalogKey(selected) : ""} disabled={busy} onChange={(key) => void chooseModel(key)} />
        </span> : <span className="customize-row-control">
          <span className="customize-row-quiet">{unavailable ? `${unavailable} · Unavailable` : "No AI Agent App Ready"}</span>
        </span>}
      </div>
      <div className="customize-block">
        {instructionLoadError && <SettingsError onRetry={retry}>{instructionLoadError}</SettingsError>}
        {savedInstructions !== null ? <CustomizeTextField label="Instructions" multiline value={savedInstructions}
          note={<InfoTip label="About Instructions">{workerInstructionsTip}</InfoTip>} onSave={saveInstructions} />
          : !instructionLoadError && <p role="status">Loading Instructions…</p>}
      </div>
    </div>
  </>;
}

function Feedback({ feedback, pending }: { feedback: Feedback | null; pending?: string }) {
  if (!feedback && !pending) return null;
  if (feedback?.error) return <SettingsError>{feedback.text}</SettingsError>;
  return <span className="customize-feedback" role="status">{feedback?.text ?? pending}</span>;
}
