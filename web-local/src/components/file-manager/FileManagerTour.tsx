import { useEffect, useRef, useState } from "react";
import { providerStatusLabel, type ModelDefaults } from "../../../../src/shared/model-defaults";
import { useAiAgentApps } from "../../hooks/useAiAgentApps";
import { api, errorText } from "../../lib/api";
import { fixtureDefaultModel, setFixtureDefaultModel } from "../../fixtures/settings-fixture";
import { saveModelChoice } from "../../lib/model-choice";
import { AmpleFileLockup } from "../brand/AmpleFileBrand";
import { SettingsError } from "../../ui/SettingsControls";
import { HarnessHelp } from "../panes/HarnessSection";
import { ModelCatalogList, modelCatalogKey } from "../panes/ModelCatalogList";
import { TourSpotlight } from "./TourSpotlight";
import { tourCopy as copy } from "./product-tour-copy";
import { tourSteps, type TourStep } from "./product-tour";
import "./file-manager-tour.css";

export interface TourControls {
  step: TourStep;
  advance: (step: TourStep) => void;
  finish: () => void;
  aiConnected: () => void;
}

/** First launch and Take the Tour run the same steps over this window. */
export function FileManagerTour({ tour, fixture, folders, hasChats, standard, connect, choose, create, suggestions, send }: {
  tour: TourControls; fixture: boolean; folders: number; hasChats: boolean;
  standard: { id: string; name: string }[]; connect: (id: string) => Promise<void>;
  choose: () => void; create: () => void; suggestions: string[]; send: (text: string) => void;
}) {
  const { step, advance, finish } = tour;
  const index = tourSteps.indexOf(step);
  const { harnesses, error, check, checking } = useAiAgentApps(fixture);
  const apps = harnesses ?? [];
  const ready = apps.filter(app => providerStatusLabel(app) === "Ready");
  const others = apps.filter(app => providerStatusLabel(app) !== "Ready");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [choice, setChoice] = useState(() => fixture ? modelCatalogKey(fixtureDefaultModel()) : "");
  useEffect(() => {
    if (fixture || step !== "model") return;
    const controller = new AbortController();
    void api<ModelDefaults>("/api/agent/model-defaults", { signal: controller.signal }).then(result => {
      if (!controller.signal.aborted && result.default) {
        const value = modelCatalogKey({ provider: result.default.provider, id: result.default.model });
        setChoice(current => current || value);
      }
    }).catch(caught => { if (!controller.signal.aborted) setProblem(errorText(caught)); });
    return () => controller.abort();
  }, [step, fixture]);
  const waitingForFolder = useRef(false);
  useEffect(() => {
    if (step === "folders" && !folders) waitingForFolder.current = true;
    if (step === "folders" && folders && waitingForFolder.current) advance("model");
    if (step !== "folders") waitingForFolder.current = false;
  }, [folders, step, advance]);
  useEffect(() => {
    if (step !== "model") return;
    const refresh = () => { void check(); };
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [step, check]);

  const entry = copy[step];
  let body = entry.body;
  if (step === "folders" && !folders) body = copy.folders.empty;
  if (step === "model" && !checking && !ready.length) body = copy.model.empty;
  if (step === "message" && !ready.length) body = copy.message.empty;
  if (step === "chats" && !hasChats) body = copy.chats.empty;
  const next = tourSteps[index + 1];
  const action = step === "opening" ? copy.start : step === "model" && !ready.length ? copy.later : next ? copy.next : copy.done;
  const setup = step === "model" && <div className="fm-tour-apps">
    {others.map(app => <HarnessHelp key={app.id} harness={app} compact />)}
    {!checking && !error && !apps.length && <span>{copy.apps.empty}</span>}
    <button className="fm-text-button" type="button" disabled={checking} onClick={() => void check()}>{checking ? copy.apps.checking : copy.apps.check}</button>
  </div>;
  async function selectModel(value: string) {
    const [provider, model] = JSON.parse(value) as [string, string];
    setBusy(true); setProblem("");
    try {
      if (fixture) setFixtureDefaultModel(provider, model);
      else await saveModelChoice({ kind: "default" }, { provider, model });
      setChoice(value);
      tour.aiConnected();
    } catch (caught) { setProblem(errorText(caught)); }
    finally { setBusy(false); }
  }
  return <TourSpotlight step={step} live={step === "message" ? ready.length > 0 : ["chats", "history", "browser", "settings"].includes(step)} onClose={finish}>
    <h2 id="fm-tour-title">{step === "opening" ? <><span className="sr-only">{entry.title}</span><span aria-hidden="true"><AmpleFileLockup /></span></> : entry.title}</h2>
    <p id="fm-tour-body">{body}</p>
    {step === "folders" && !folders && <div className="fm-tour-options">
      {standard.map(folder => <button className="fm-btn" type="button" key={folder.id} disabled={busy} onClick={async () => {
        setBusy(true); try { await connect(folder.id); } finally { setBusy(false); }
      }}>{folder.name}</button>)}
      <button className="fm-btn" type="button" disabled={busy} onClick={choose}>{copy.chooseFolder}</button>
      <button className="fm-btn" type="button" disabled={busy} onClick={create}>{copy.newFolder}</button>
    </div>}
    {step === "model" && <>
      {ready.length ? <>
        <p className="fm-tour-ready">{copy.apps.ready(ready.map(app => app.name).join(", "))}</p>
        <div className="fm-tour-model">
          <span id="fm-tour-model-label">{copy.defaultModel}</span>
          <ModelCatalogList id="fm-tour-model" labelledBy="fm-tour-model-label" disabled={busy} value={choice} floatInWindow
            models={ready.flatMap(app => app.models.map(model => ({
              ...model, provider: app.id, providerName: app.name, group: model.group ? `${app.name} · ${model.group}` : app.name,
            })))}
            onChange={value => void selectModel(value)} />
        </div>
        {others.length > 0 && <details className="fm-tour-other-apps"><summary>{copy.apps.others}</summary>{setup}</details>}
      </> : setup}
      {(error || problem) && <SettingsError>{error || problem}</SettingsError>}
    </>}
    {step === "message" && <div className="fm-tour-options">{suggestions.map(text =>
      <button className="fm-btn fm-suggest" key={text} type="button" disabled={!ready.length} onClick={() => send(text)}>{text}</button>)}</div>}
    <footer>
      <div className="fm-tour-dots" role="img" aria-label={copy.progress(index + 1, tourSteps.length)}>{tourSteps.map(id => <i key={id} data-current={id === step} />)}</div>
      <button className="fm-text-button" type="button" onClick={finish}>{copy.skip}</button>
      <button className="fm-btn is-primary" type="button" disabled={busy || (step === "folders" && !folders) || (step === "model" && checking && !harnesses)} onClick={() => next ? advance(next) : finish()}>{action}</button>
    </footer>
  </TourSpotlight>;
}
