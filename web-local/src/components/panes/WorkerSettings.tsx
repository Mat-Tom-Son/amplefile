import { useEffect, useId, useMemo, useRef, useState, type FormEvent } from "react";

import { api, errorText } from "../../lib/api";
import { subscribeControlEvents } from "../../lib/control-events";
import { resolveModelSelection } from "../../lib/model-selection";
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
export function WorkerSettings({ connectedFolder, fixtureMode, onOpenAiModels }: {
  connectedFolder: ConnectedFolderSummary;
  fixtureMode: boolean;
  onOpenAiModels?: () => void;
}) {
  const busy = useAiSettingsSaveBusy();
  const [loaded, setLoaded] = useState<WorkerModels | null>(null);
  const [instructionLoadError, setInstructionLoadError] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const [selection, setSelection] = useState("");
  const [savedInstructions, setSavedInstructions] = useState<string | null>(null);
  const [instructions, setInstructions] = useState("");
  const [modelFeedback, setModelFeedback] = useState<Feedback | null>(null);
  const [instructionsFeedback, setInstructionsFeedback] = useState<Feedback | null>(null);
  const [savingModel, setSavingModel] = useState(false);
  const [savingInstructions, setSavingInstructions] = useState(false);
  const live = useRef(true);
  const pendingRead = useRef<AbortController | null>(null);
  const draftRef = useRef({ instructions, saved: savedInstructions });
  draftRef.current = { instructions, saved: savedInstructions };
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
          setSelection(selectionOf(result));
        }, (caught) => { if (!controller.signal.aborted) setLoadError(errorText(caught)); }),
        instructionsRead.then(({ instructions: saved }) => {
          if (controller.signal.aborted) return;
          setInstructionLoadError(null);
          const draft = draftRef.current;
          setSavedInstructions(saved);
          if (draft.saved === null || draft.instructions.trim() === draft.saved) setInstructions(saved);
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
  const instructionsChanged = savedInstructions !== null && instructions.trim() !== savedInstructions;

  // A refresh already reading the old settings must read again after the save settles.
  function restartPendingRead() {
    if (!pendingRead.current) return;
    pendingRead.current.abort();
    setRevision(current => current + 1);
  }

  async function chooseModel(key: string) {
    const chosen = connectedModels.find((item) => modelCatalogKey(item) === key);
    if (!chosen || !loaded || (chosen.provider === loaded.status.provider && chosen.id === loaded.status.model)) return;
    const release = beginAiSettingsSave();
    if (!release) return;
    restartPendingRead();
    const previous = selection;
    setSelection(key);
    setSavingModel(true);
    setModelFeedback(null);
    try {
      const result = fixtureMode
        ? { status: { ...loaded.status, configured: true, provider: chosen.provider, model: chosen.id } }
        : await api<{ status: AgentStatus }>("/api/agent/configure", {
          method: "POST",
          body: { scope: "connected-folder", connectedFolderId: connectedFolder.id, provider: chosen.provider, model: chosen.id },
        });
      if (!live.current) return;
      setLoaded((current) => current && { ...current, status: result.status });
      setModelFeedback({ text: "Saved" });
    } catch (caught) {
      if (live.current) { setSelection(previous); setModelFeedback({ error: true, text: errorText(caught) }); }
    } finally {
      if (live.current) setSavingModel(false);
      release();
    }
  }

  async function saveInstructions(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!instructionsChanged) return;
    const release = beginAiSettingsSave();
    if (!release) return;
    restartPendingRead();
    const submitted = instructions;
    setSavingInstructions(true);
    setInstructionsFeedback(null);
    try {
      const result = fixtureMode ? { instructions: submitted.trim() }
        : await api<{ instructions: string }>("/api/agent/instructions", {
          method: "POST",
          body: { scope: "connected-folder", connectedFolderId: connectedFolder.id, instructions: submitted },
        });
      if (!live.current) return;
      setSavedInstructions(result.instructions);
      setInstructions((current) => current === submitted ? result.instructions : current);
      setInstructionsFeedback({ text: "Saved" });
    } catch (caught) {
      if (live.current) setInstructionsFeedback({ error: true, text: errorText(caught) });
    } finally {
      if (live.current) setSavingInstructions(false);
      release();
    }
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
          <span className="customize-row-error" role="alert">{loadError}</span>
          <button type="button" className="fm-btn is-small" onClick={retry}>Try Again</button>
        </span> : !loaded ? <span className="customize-row-quiet" role="status">Loading Models…</span> : connectedModels.length ? <span className="customize-row-control">
          <Feedback feedback={modelFeedback} pending={savingModel ? "Saving…" : undefined} />
          <ModelCatalogList id={`${ids}-model-list`} labelledBy={`${ids}-model`} models={connectedModels} value={selection} disabled={busy} onChange={(key) => void chooseModel(key)} />
        </span> : <span className="customize-row-control">
          <span className="customize-row-quiet">No AI Agent App Ready</span>
          {onOpenAiModels ? <button type="button" className="fm-btn is-small" onClick={onOpenAiModels}>Open AI Models</button> : null}
        </span>}
      </div>
      <form className="customize-block customize-instructions" onSubmit={(event) => void saveInstructions(event)}>
        <div className="customize-block-head">
          <span className="customize-label">
            <label htmlFor={`${ids}-instructions`}>Instructions</label>
            <InfoTip label="About Instructions">{workerInstructionsTip}</InfoTip>
          </span>
          <span className="customize-row-control">
            <Feedback feedback={instructionsFeedback?.error || !instructionsChanged ? instructionsFeedback : null} pending={instructionsChanged ? "Unsaved" : undefined} />
            <button type="submit" className="fm-btn is-small is-primary" disabled={busy || !instructionsChanged}>{savingInstructions ? "Saving…" : "Save"}</button>
          </span>
        </div>
        {instructionLoadError ? <div>
          <span className="customize-row-error" role="alert">{instructionLoadError}</span>{" "}
          <button type="button" className="fm-btn is-small" onClick={retry}>Try Again</button>
        </div> : null}
        {savedInstructions === null && !instructionLoadError ? <p role="status">Loading Instructions…</p> : null}
        <textarea
          disabled={savedInstructions === null}
          id={`${ids}-instructions`}
          className="customize-field"
          rows={4}
          value={instructions}
          placeholder={`Preferences for ${connectedFolder.name}’s Worker…`}
          onChange={(event) => { setInstructions(event.target.value); setInstructionsFeedback(null); }}
        />
      </form>
    </div>
    {onOpenAiModels && connectedModels.length ? <p className="customize-footnote">
      <button type="button" className="fm-text-button" onClick={onOpenAiModels}>Open AI Models</button>
    </p> : null}
  </>;
}

function Feedback({ feedback, pending }: { feedback: Feedback | null; pending?: string }) {
  if (!feedback && !pending) return null;
  return <span className={`customize-feedback${feedback?.error ? " is-error" : ""}`} role={feedback?.error ? "alert" : "status"}>{feedback?.text ?? pending}</span>;
}

/** The model selected for this Worker, as the dropdown keys it: the chosen one, or the first it could use. */
function selectionOf(result: { models: AgentModel[]; status: AgentStatus }): string {
  const first = result.models.find((item) => item.provider === result.status.provider && item.id === result.status.model)
    ?? result.models.find((item) => item.authConfigured);
  if (!first) return "";
  return modelCatalogKey({ provider: first.provider, id: resolveModelSelection(result.models, first.provider, result.status.model ?? "") });
}
