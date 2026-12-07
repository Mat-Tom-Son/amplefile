import { useEffect, useRef, useState } from "react";
import { providerStatusLabel, type ModelDefaults } from "../../../../src/shared/model-defaults";
import { useAiAgentApps } from "../../hooks/useAiAgentApps";
import { api, errorText } from "../../lib/api";
import { fixtureDefaultModel, setFixtureDefaultModel } from "../../fixtures/settings-fixture";
import { saveModelChoice } from "../../lib/model-choice";
import { AmpleFileLockup } from "../brand/AmpleFileBrand";
import { SettingsError } from "../../ui/SettingsControls";
import { Disclosure } from "../../ui/Disclosure";
import { HarnessHelp } from "../panes/HarnessSection";
import { ModelCatalogList, modelCatalogKey } from "../panes/ModelCatalogList";
import { TourSpotlight } from "./TourSpotlight";
import { tourCopy as copy } from "./product-tour-copy";
import type { useFirstFolderTour } from "./useFirstFolderTour";
import { firstFolderSteps, tourSteps, type TourStep } from "./product-tour";
import "./file-manager-tour.css";

export interface TourControls {
  step: TourStep;
  advance: (step: TourStep) => void;
  finish: () => void;
  aiConnected: () => void;
}

/** First launch and Take the Tour run the same steps over this window. */
export function FileManagerTour({ tour, fixture, folders, hasChats, standard, firstFolder, create, suggestions, send }: {
  tour: TourControls; fixture: boolean; folders: number; hasChats: boolean;
  standard: { id: string; name: string }[]; firstFolder: ReturnType<typeof useFirstFolderTour>;
  create: () => void; suggestions: string[]; send: (text: string) => void;
}) {
  const { step, advance, finish } = tour;
  const guided = useRef(!folders || step === "storage");
  if (step === "opening") guided.current = !folders;
  if (step === "makeFolder") guided.current = true;
  const steps: readonly TourStep[] = guided.current ? firstFolderSteps : tourSteps;
  const index = steps.indexOf(step);
  const waiting = step === "openFolder" || step === "connectFolder";
  const [choosing, setChoosing] = useState(false);
  const { harnesses, error, check, checking } = useAiAgentApps(fixture);
  const apps = harnesses ?? [];
  const ready = apps.filter(app => providerStatusLabel(app) === "Ready");
  // Ready apps come first, so the list says which apps can run a Worker now. Pi waits
  // under Other AI Agent Apps until it is installed, as in Settings.
  const tucked = apps.filter(app => app.id === "pi" && !app.installed);
  const listed = [...ready, ...apps.filter(app => !ready.includes(app) && !tucked.includes(app))];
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
  useEffect(() => {
    if (step !== "model") return;
    const refresh = () => { void check(); };
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [step, check]);

  const entry = copy[step];
  let body = entry.body;
  if ((step === "makeFolder" || waiting) && firstFolder.problem) body = firstFolder.problem;
  if (step === "model" && !checking && !ready.length) body = copy.model.empty;
  if (step === "message" && !ready.length) body = copy.message.empty;
  if (step === "chats" && !hasChats) body = copy.chats.empty;
  const next = steps[index + 1];
  const action = step === "opening" ? copy.start : step === "model" && !ready.length ? copy.later : next ? copy.next : copy.done;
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
  return <TourSpotlight step={step} live={step === "message" ? ready.length > 0 : (waiting && !firstFolder.problem) || ["chats", "history", "browser", "settings"].includes(step)} onClose={finish}>
    <h2 id="fm-tour-title">{step === "opening" ? <><span className="sr-only">{entry.title}</span><span aria-hidden="true"><AmpleFileLockup /></span></> : entry.title}</h2>
    <p id="fm-tour-body">{body}</p>
    {(step === "makeFolder" || (waiting && firstFolder.problem)) && <div className="fm-tour-options">
      {step === "makeFolder" && !firstFolder.problem && <button className="fm-btn is-primary" type="button" disabled={firstFolder.busy || !firstFolder.ready}
        onClick={() => void firstFolder.make()}>{copy.make}</button>}
      <button className="fm-text-button" type="button" aria-expanded={choosing} disabled={firstFolder.busy} onClick={() => setChoosing(!choosing)}>{copy.chooseAnother}</button>
      {choosing && <>
        {standard.map(folder => <button className="fm-btn" type="button" key={folder.id} disabled={firstFolder.busy}
          onClick={() => firstFolder.chooseStandard(folder.id)}>{folder.name}</button>)}
        <button className="fm-btn" type="button" disabled={firstFolder.busy} onClick={() => void firstFolder.choose()}>{copy.chooseFolder}</button>
        <button className="fm-btn" type="button" disabled={firstFolder.busy} onClick={create}>{copy.newFolder}</button>
      </>}
    </div>}
    {step === "model" && <>
      {ready.length > 0 && <div className="fm-tour-model">
        <span id="fm-tour-model-label">{copy.workerModel}</span>
        <ModelCatalogList id="fm-tour-model" labelledBy="fm-tour-model-label" disabled={busy} value={choice} floatInWindow
          models={ready.flatMap(app => app.models.map(model => ({
            ...model, provider: app.id, providerName: app.name, group: model.group ? `${app.name} · ${model.group}` : app.name,
          })))}
          onChange={value => void selectModel(value)} />
      </div>}
      {apps.length > 0 && <div className="fm-tour-app-list" role="group" aria-label={copy.apps.title}>
        {listed.map(app => <HarnessHelp key={app.id} harness={app} compact />)}
        {tucked.length > 0 && <Disclosure className="fm-tour-other-apps" label={copy.apps.others}>
          {tucked.map(app => <HarnessHelp key={app.id} harness={app} compact />)}
        </Disclosure>}
      </div>}
      {!checking && !error && !apps.length && <p className="fm-tour-note">{copy.apps.empty}</p>}
      {!ready.length && <button className="fm-text-button fm-tour-check" type="button" disabled={checking} onClick={() => void check()}>{checking ? copy.apps.checking : copy.apps.check}</button>}
      {(error || problem) && <SettingsError>{error || problem}</SettingsError>}
    </>}
    {step === "message" && <div className="fm-tour-options">{suggestions.map(text =>
      <button className="fm-btn fm-suggest" key={text} type="button" disabled={!ready.length} onClick={() => send(text)}>{text}</button>)}</div>}
    <footer>
      <div className="fm-tour-dots" role="img" aria-label={copy.progress(index + 1, steps.length)}>{steps.map(id => <i key={id} data-current={id === step} />)}</div>
      <button className="fm-text-button" type="button" onClick={finish}>{copy.skip}</button>
      {step !== "makeFolder" && !waiting && <button className="fm-btn is-primary" type="button" disabled={busy || (step === "model" && checking && !harnesses)} onClick={() => next ? advance(next) : finish()}>{action}</button>}
    </footer>
  </TourSpotlight>;
}
