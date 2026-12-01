import { useEffect, useId, useMemo, useRef, useState, type FormEvent } from "react";

import { api, errorText } from "../../lib/api";
import { subscribeControlEvents } from "../../lib/control-events";
import { resolveModelSelection } from "../../lib/model-selection";
import { InfoTip } from "../../ui/info-tip";
import type { AgentModel, AgentStatus, ConnectedFolderSummary } from "../../types";
import { aiModelsMutationDone, beginAiModelsMutation, fixtureAiModelsSettings, useAiModelsMutationBusy, type AiModelsSettingsResponse } from "./AiModelsPane";
import { ModelCatalogList, modelCatalogKey } from "./ModelCatalogList";

type Feedback = { text: string; error?: boolean };

/** What the Instructions note says, beside the Role's note in the same dialog. */
export const workerInstructionsTip = "How this folder’s Worker should work. It follows them on every turn, whoever asks: you, another Worker, or the AmpleFile Agent. They stay on this computer.";

/**
 * Customize Connected Folder's Worker section: this Worker's model for new
 * Chats and its Worker instructions. They are the same two settings Settings →
 * AI Models keeps under This Worker, read and saved through the same routes and
 * the same save lock, so either place shows what the other saved. Provider
 * connections stay in Settings → AI Models, which `onOpenAiModels` opens.
 */
export function WorkerSettings({ connectedFolder, status, fixtureMode, onOpenAiModels }: {
  connectedFolder: ConnectedFolderSummary;
  status: AgentStatus;
  fixtureMode: boolean;
  onOpenAiModels?: () => void;
}) {
  const busy = useAiModelsMutationBusy();
  const [loaded, setLoaded] = useState<AiModelsSettingsResponse | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const [selection, setSelection] = useState("");
  const [savedInstructions, setSavedInstructions] = useState("");
  const [instructions, setInstructions] = useState("");
  const [modelFeedback, setModelFeedback] = useState<Feedback | null>(null);
  const [instructionsFeedback, setInstructionsFeedback] = useState<Feedback | null>(null);
  const [savingModel, setSavingModel] = useState(false);
  const [savingInstructions, setSavingInstructions] = useState(false);
  const live = useRef(true);
  const pendingRead = useRef<AbortController | null>(null);
  const draftRef = useRef({ instructions: "", saved: "" });
  draftRef.current = { instructions, saved: savedInstructions };
  const ids = useId();
  const statusRef = useRef(status);
  statusRef.current = status;
  const params = new URLSearchParams({ scope: "connected-folder", connectedFolderId: connectedFolder.id }).toString();

  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);

  useEffect(() => {
    const controller = new AbortController();
    const read = async () => {
      await aiModelsMutationDone();
      if (controller.signal.aborted) return;
      pendingRead.current = controller;
      const result = fixtureMode ? fixtureAiModelsSettings("connected-folder", statusRef.current)
        : await api<AiModelsSettingsResponse>(`/api/agent/models?${params}`, { signal: controller.signal });
      if (controller.signal.aborted) return;
      setLoaded(result);
      setLoadError(null);
      setSelection(selectionOf(result));
      const saved = result.instructions ?? "";
      // An unsaved draft stays as typed when the saved instructions change elsewhere.
      const dirty = draftRef.current.instructions.trim() !== draftRef.current.saved;
      setSavedInstructions(saved);
      if (!dirty) setInstructions(saved);
    };
    void read().catch((caught) => { if (!controller.signal.aborted) setLoadError(errorText(caught)); })
      .finally(() => { if (pendingRead.current === controller) pendingRead.current = null; });
    const unsubscribe = fixtureMode ? () => {} : subscribeControlEvents((hint) => {
      if (hint === "models" || hint === "reset") setRevision((current) => current + 1);
    });
    return () => { controller.abort(); unsubscribe(); };
  }, [params, fixtureMode, revision]);

  const models = loaded?.models;
  const connectedModels = useMemo(() => models?.filter(item => item.authConfigured) ?? [], [models]);
  const instructionsChanged = instructions.trim() !== savedInstructions;

  // A refresh already reading the old settings must read again after the save settles.
  function restartPendingRead() {
    if (!pendingRead.current) return;
    pendingRead.current.abort();
    setRevision(current => current + 1);
  }

  async function chooseModel(key: string) {
    const chosen = connectedModels.find((item) => modelCatalogKey(item) === key);
    if (!chosen || (chosen.provider === loaded?.status.provider && chosen.id === loaded.status.model)) return;
    const release = beginAiModelsMutation();
    if (!release) return;
    restartPendingRead();
    const previous = selection;
    setSelection(key);
    setSavingModel(true);
    setModelFeedback(null);
    try {
      const result = fixtureMode
        ? { status: { ...(loaded?.status ?? status), configured: true, provider: chosen.provider, model: chosen.id } }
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
    if (!instructionsChanged || !loaded) return;
    const release = beginAiModelsMutation();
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

  if (loadError && !loaded) return <div className="customize-card">
    <div className="customize-row">
      <span className="customize-row-text customize-row-error" role="alert">{loadError}</span>
      <button type="button" className="fm-btn is-small" onClick={() => setRevision((current) => current + 1)}>Try Again</button>
    </div>
  </div>;
  if (!loaded) return <div className="customize-card"><div className="customize-row"><span className="customize-row-text customize-row-quiet" role="status">Loading…</span></div></div>;

  return <>
    <div className="customize-card">
      <div className="customize-row customize-model-row">
        <span className="customize-row-text">
          <span id={`${ids}-model`}>Model</span>
          <small>Used for new Chats</small>
        </span>
        {connectedModels.length ? <span className="customize-row-control">
          <Feedback feedback={modelFeedback} pending={savingModel ? "Saving…" : undefined} />
          <ModelCatalogList id={`${ids}-model-list`} labelledBy={`${ids}-model`} models={connectedModels} value={selection} groupByProvider disabled={busy} onChange={(key) => void chooseModel(key)} />
        </span> : <span className="customize-row-control">
          <span className="customize-row-quiet">No AI connected</span>
          {onOpenAiModels ? <button type="button" className="fm-btn is-small" onClick={onOpenAiModels}>Set Up AI…</button> : null}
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
        <textarea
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
      Provider connections and the AmpleFile Agent’s model are in <button type="button" className="fm-text-button" onClick={onOpenAiModels}>AI Models Settings</button>.
    </p> : null}
  </>;
}

function Feedback({ feedback, pending }: { feedback: Feedback | null; pending?: string }) {
  if (!feedback && !pending) return null;
  return <span className={`customize-feedback${feedback?.error ? " is-error" : ""}`} role={feedback?.error ? "alert" : "status"}>{feedback?.text ?? pending}</span>;
}

/** The model this Worker starts new Chats on, as the dropdown keys it: the chosen one, or the first it could use. */
function selectionOf(result: { models: AgentModel[]; status: AgentStatus }): string {
  const first = result.models.find((item) => item.provider === result.status.provider && item.id === result.status.model)
    ?? result.models.find((item) => item.authConfigured);
  if (!first) return "";
  return modelCatalogKey({ provider: first.provider, id: resolveModelSelection(result.models, first.provider, result.status.model ?? "") });
}
