import { useEffect, useMemo, useRef, useState } from "react";

import { providerStatusLabel, providersThatMakePictures, type ModelChoice, type ModelDefaults, type ModelDefaultsRow, type ModelDefaultsTarget } from "../../../../src/shared/model-defaults";
import { fixtureHarnesses } from "../../fixtures/settings-fixture";
import { api, errorText } from "../../lib/api";
import { subscribeControlEvents } from "../../lib/control-events";
import { saveModelChoice } from "../../lib/model-choice";
import type { AgentModel } from "../../types";
import { SettingsError, SettingsStatus } from "../../ui/SettingsControls";
import { ModelRow } from "./ModelRow";
import { ImageModelSection, type ImageModelSettings } from "./ImageModelSection";
import { ModelCatalogList, modelCatalogKey } from "./ModelCatalogList";

/** What the browser preview shows: two AI agent apps ready, one Connected Folder with a model of its own. */
function fixtureModelDefaults(connectedFolders: Array<{ id: string; name: string }>): ModelDefaults {
  return {
    providers: fixtureHarnesses().map((app) => ({
      id: app.id, name: app.name, ready: app.ready, status: providerStatusLabel(app), models: app.models,
    })),
    default: { provider: "claudeAgent", model: "claude-sonnet-5-5" },
    agent: { name: "AmpleFile Agent", own: null },
    connectedFolders: connectedFolders.map((folder, index) => ({ connectedFolderId: folder.id, name: folder.name, own: index === 1 ? { provider: "codex", model: "gpt-5.5" } : null })),
  };
}

const key = (choice: ModelChoice) => modelCatalogKey({ provider: choice.provider, id: choice.model });

/**
 * Settings → AI Models: one table of what runs on which model. The default
 * comes first; the AmpleFile Agent and each Connected Folder's Worker follow
 * it until given a model of their own, and **Use Default** takes that back.
 * The image model, one for the whole computer, closes the page. Set up AI agent apps in Settings → AI Providers.
 */
export function ModelDefaultsPane({ fixtureMode = false, connectedFolders, focus, onOpenProviders }: {
  fixtureMode?: boolean;
  /** The Connected Folders the window knows, for the preview's rows. */
  connectedFolders: Array<{ id: string; name: string }>;
  /** The row to open on: the AmpleFile Agent's, or a Connected Folder's by id. */
  focus?: { modelRow?: string };
  onOpenProviders: () => void;
}) {
  const [table, setTable] = useState<ModelDefaults | null>(() => fixtureMode ? fixtureModelDefaults(connectedFolders) : null);
  const [imageModels, setImageModels] = useState<ImageModelSettings | null>(() => {
    if (!fixtureMode) return null;
    const image = { provider: "google", providerName: "Google", id: "gemini-3.1-flash-image", name: "Gemini 3.1 Flash Image" };
    return { selected: null, selectedAvailable: true, automatic: image, models: [image] };
  });
  const [loadError, setLoadError] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [imageError, setImageError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [revision, setRevision] = useState(0);
  const root = useRef<HTMLDivElement>(null);
  const focused = useRef<typeof focus>(undefined);

  useEffect(() => {
    if (fixtureMode) return;
    const controller = new AbortController();
    void api<ModelDefaults>("/api/agent/model-defaults", { signal: controller.signal }).then((next) => {
      if (controller.signal.aborted) return;
      setTable(next);
      setLoadError(null);
    }, (caught) => { if (!controller.signal.aborted) setLoadError(errorText(caught)); });
    void api<ImageModelSettings>("/api/agent/image-models", { signal: controller.signal }).then((images) => {
      if (controller.signal.aborted) return;
      setImageModels(images);
      setImageError(null);
    }, (caught) => { if (!controller.signal.aborted) setImageError(errorText(caught)); });
    return () => controller.abort();
  }, [fixtureMode, revision]);

  useEffect(() => {
    if (fixtureMode) return;
    const unsubscribe = subscribeControlEvents((hint) => {
      if (hint === "models" || hint === "connected-folders" || hint === "reset") setRevision((current) => current + 1);
    });
    return unsubscribe;
  }, [fixtureMode]);

  // Opened for one row: its model is where the keyboard starts, once.
  useEffect(() => {
    if (!table || !focus?.modelRow || focused.current === focus) return;
    const control = [...root.current?.querySelectorAll<HTMLElement>("[data-model-defaults-row]") ?? []]
      .find((node) => node.dataset.modelDefaultsRow === focus.modelRow)?.querySelector<HTMLElement>("button:not([disabled])");
    if (!control) return;
    focused.current = focus;
    control.focus();
    control.scrollIntoView({ block: "center" });
  }, [table, focus]);
  // Group the models under the app that runs them.
  const models = useMemo<AgentModel[]>(() => (table?.providers ?? []).filter((provider) => provider.ready).flatMap((provider) => provider.models.map((model) => ({
    provider: provider.id, providerName: provider.name, id: model.id, name: model.name,
    group: model.group ? `${provider.name} · ${model.group}` : provider.name, authConfigured: true,
  }))), [table]);

  async function choose(target: ModelDefaultsTarget, choice: ModelChoice | null) {
    if (saving || !table) return;
    if (fixtureMode) {
      const own = (row: ModelDefaultsRow, mine: boolean) => mine ? { ...row, own: choice } : row;
      setTable({
        ...table,
        default: target.kind === "default" && choice ? choice : table.default,
        agent: own(table.agent, target.kind === "agent"),
        connectedFolders: table.connectedFolders.map((row) => own(row, target.kind === "connected-folder" && row.connectedFolderId === target.connectedFolderId)),
      });
      return;
    }
    setSaving(true);
    setSaveError(null);
    try {
      setTable(await saveModelChoice(target, choice));
    } catch (caught) {
      setSaveError(errorText(caught));
    } finally {
      setSaving(false);
    }
  }

  const picker = (id: string, label: string, chosen: ModelChoice | null, onPick: (choice: ModelChoice) => void) => {
    // A model whose provider has since signed out stays named, so the row says what it is waiting for.
    const missing = chosen && !models.some((model) => modelCatalogKey(model) === key(chosen));
    const provider = chosen ? table?.providers.find((item) => item.id === chosen.provider) : undefined;
    const listed = missing && chosen ? [...models, { provider: chosen.provider, providerName: provider?.name ?? chosen.provider, id: chosen.model, name: chosen.model, group: `${provider?.name ?? chosen.provider} · ${provider?.status ?? "Not Ready"}`, authConfigured: false }] : models;
    return <ModelCatalogList id={id} labelledBy={label} models={listed} value={chosen ? key(chosen) : ""} disabled={saving || !models.length} onChange={(next) => {
      const picked = models.find((model) => modelCatalogKey(model) === next);
      if (picked) onPick({ provider: picked.provider, model: picked.id });
    }} />;
  };

  const row = (item: ModelDefaultsRow, target: ModelDefaultsTarget, id: string) => (
    <ModelRow key={id} id={id} label={item.name} target={item.connectedFolderId ?? "agent"} action={item.own
      ? <button type="button" className="ai-models-text-action" disabled={saving} onClick={() => void choose(target, null)} aria-label={`Use the default for ${item.name}`}>Use Default</button>
      : <SettingsStatus>Default</SettingsStatus>}>
      {picker(id, `${id}-label`, item.own ?? table?.default ?? null, (choice) => void choose(target, choice))}
    </ModelRow>
  );

  const retry = () => setRevision((current) => current + 1);
  const needsChatApp = table && !models.length && !loadError;
  const needsImageKey = imageModels && (!imageModels.models.length || !imageModels.selectedAvailable);

  return <div ref={root} className="settings-models">
    {loadError && <SettingsError onRetry={retry}>{loadError}</SettingsError>}
    {saveError && <SettingsError>{saveError}</SettingsError>}
    <table className="settings-model-table" aria-label="AI Models"><tbody>
      {table ? <>
        <ModelRow id="model-defaults-default" label="Default Model" target="default">
          {picker("model-defaults-default", "model-defaults-default-label", table.default, (choice) => void choose({ kind: "default" }, choice))}
        </ModelRow>
        {row(table.agent, { kind: "agent" }, "model-defaults-agent")}
        {table.connectedFolders.map((item) => row(item, { kind: "connected-folder", connectedFolderId: item.connectedFolderId! }, `model-defaults-folder-${item.connectedFolderId}`))}
      </> : !loadError && <tr><td colSpan={2} role="status">Loading Chat Models…</td></tr>}
      {imageModels && <ImageModelSection settings={imageModels} fixtureMode={fixtureMode} onChange={setImageModels}
        pictureMakers={(table?.providers ?? []).filter((provider) => provider.ready && providersThatMakePictures.includes(provider.id)).map((provider) => provider.name)} />}
      {!imageModels && !imageError && <tr><td colSpan={2} role="status">Loading Image Models…</td></tr>}
    </tbody></table>
    {imageError && <SettingsError onRetry={retry}>Image Model · {imageError}</SettingsError>}
    {(needsChatApp || needsImageKey) && <div className="model-setup-note">
      {needsChatApp && <p>No AI agent app is ready on this Mac.</p>}
      {needsImageKey && <p>{imageModels.selected && !imageModels.selectedAvailable
        ? "Automatic is in use until the selected model’s provider has a key."
        : "An OpenAI or Google API key enables AmpleFile’s image models."}</p>}
      <button type="button" className="ai-models-text-action" onClick={onOpenProviders}>Open AI Providers</button>
    </div>}
  </div>;
}
