import { computerNoun } from "../../lib/platform";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import { providerStatusLabel, type ModelChoice, type ModelDefaults, type ModelDefaultsRow, type ModelDefaultsTarget } from "../../../../src/shared/model-defaults";
import { fixtureHarnesses } from "../../fixtures/settings-fixture";
import { api, errorText } from "../../lib/api";
import { subscribeControlEvents } from "../../lib/control-events";
import { saveModelChoice } from "../../lib/model-choice";
import type { AgentModel } from "../../types";
import { SettingsError } from "../../ui/SettingsControls";
import { TintedFolder } from "../file-manager/file-manager-folder";
import type { FolderLook } from "../file-manager/FileEntries";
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
 * Settings → AI Models: what runs on which model. The **Worker Model** comes
 * first: every Connected Folder's Worker uses it unless that folder has a
 * model of its own. The AmpleFile Agent follows it too until given its own.
 * Then each Connected Folder, drawn as the sidebar draws it, and **Use
 * Default** takes an own choice back. The image model, one for the whole
 * computer, closes the page. Set up AI agent apps in Settings → AI Providers.
 *
 * The API and storage still call the Worker Model the "default".
 */
export function ModelDefaultsPane({ fixtureMode = false, connectedFolders, folderLook, focus, onOpenProviders }: {
  fixtureMode?: boolean;
  /** The Connected Folders the window knows, for the preview's rows. */
  connectedFolders: Array<{ id: string; name: string }>;
  /** A Connected Folder's color and symbol by id, as the sidebar shows them. */
  folderLook?: (connectedFolderId: string) => FolderLook | undefined;
  /** The row to open on: the AmpleFile Agent's, or a Connected Folder's by id. */
  focus?: { modelRow?: string };
  onOpenProviders: () => void;
}) {
  const [table, setTable] = useState<ModelDefaults | null>(() => fixtureMode ? fixtureModelDefaults(connectedFolders) : null);
  const [imageModels, setImageModels] = useState<ImageModelSettings | null>(() => {
    if (!fixtureMode) return null;
    // As AI Providers' preview: Codex is Ready and a Google key is saved, so Automatic uses Google.
    const codex = { provider: "codex", providerName: "Codex", id: "codex", name: "Codex · ChatGPT sign-in" };
    const image = { provider: "google", providerName: "Google", id: "gemini-3.1-flash-image", name: "Nano Banana 2 (Gemini 3.1 Flash Image)" };
    return { selected: null, selectedAvailable: true, automatic: image, models: [codex, image] };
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

  const row = (item: ModelDefaultsRow, target: ModelDefaultsTarget, id: string, icon?: ReactNode) => (
    <ModelRow key={id} id={id} label={item.name} target={item.connectedFolderId ?? "agent"} icon={icon}
      note={item.own ? "Uses its own model." : "Follows the Worker Model."}
      action={item.own ? <button type="button" className="ai-models-text-action" disabled={saving} onClick={() => void choose(target, null)}
        aria-label={`Use the Worker Model for ${item.name}`}>Use Default</button> : null}>
      {picker(id, `${id}-label`, item.own ?? table?.default ?? null, (choice) => void choose(target, choice))}
    </ModelRow>
  );
  const folderIcon = (connectedFolderId: string) => {
    const look = folderLook?.(connectedFolderId);
    return look ? <TintedFolder color={look.color} symbol={look.symbol} /> : <span className="fm-ic fm-ic-folder" />;
  };

  const retry = () => setRevision((current) => current + 1);
  const needsChatApp = table && !models.length && !loadError;
  const needsPictureMaker = imageModels && (!imageModels.models.length || !imageModels.selectedAvailable);

  return <div ref={root} className="settings-models">
    {loadError && <SettingsError onRetry={retry}>{loadError}</SettingsError>}
    {saveError && <SettingsError>{saveError}</SettingsError>}
    {table ? <>
      <table className="settings-model-table" aria-label="Worker and AmpleFile Agent Models"><tbody>
        <ModelRow id="model-defaults-default" label="Worker Model" target="default" note="Every Worker uses this unless its folder has its own.">
          {picker("model-defaults-default", "model-defaults-default-label", table.default, (choice) => void choose({ kind: "default" }, choice))}
        </ModelRow>
        {row(table.agent, { kind: "agent" }, "model-defaults-agent")}
      </tbody></table>
      {table.connectedFolders.length > 0 && <div className="settings-model-group" role="group" aria-labelledby="model-defaults-folders-heading">
        <h3 id="model-defaults-folders-heading">Connected Folders</h3>
        <table className="settings-model-table" aria-labelledby="model-defaults-folders-heading"><tbody>
          {table.connectedFolders.map((item) => row(item, { kind: "connected-folder", connectedFolderId: item.connectedFolderId! }, `model-defaults-folder-${item.connectedFolderId}`, folderIcon(item.connectedFolderId!)))}
        </tbody></table>
      </div>}
    </> : !loadError && <p className="settings-model-loading" role="status">Loading Chat Models…</p>}
    <table className="settings-model-table" aria-label="Image Model"><tbody>
      {imageModels && <ImageModelSection settings={imageModels} fixtureMode={fixtureMode} onChange={setImageModels} />}
      {!imageModels && !imageError && <tr><td colSpan={2} role="status">Loading Image Models…</td></tr>}
    </tbody></table>
    {imageError && <SettingsError onRetry={retry}>Image Model · {imageError}</SettingsError>}
    {(needsChatApp || needsPictureMaker) && <div className="model-setup-note">
      {needsChatApp && <p>No AI agent app is ready on this {computerNoun()}.</p>}
      {needsPictureMaker && <p>{imageModels.selected && !imageModels.selectedAvailable
        ? "Automatic is in use until the selected image model is available again."
        : "Pictures need Codex signed in, or an OpenAI or Google API key."}</p>}
      <button type="button" className="ai-models-text-action" onClick={onOpenProviders}>Open AI Providers</button>
    </div>}
  </div>;
}
