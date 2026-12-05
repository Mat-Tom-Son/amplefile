import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import type { ModelChoice, ModelDefaults, ModelDefaultsRow, ModelDefaultsTarget, ModelDefaultsUnavailable } from "../../../../src/shared/model-defaults";
import { api, errorText } from "../../lib/api";
import { subscribeControlEvents } from "../../lib/control-events";
import type { AgentModel } from "../../types";
import { ImageModelSection, type ImageModelSettings } from "./ImageModelSection";
import { ModelCatalogList, modelCatalogKey } from "./ModelCatalogList";

/** What the browser preview shows: two providers ready, one Connected Folder with a model of its own. */
export function fixtureModelDefaults(connectedFolders: Array<{ id: string; name: string }>): ModelDefaults {
  return {
    available: true,
    providers: [
      { id: "claudeAgent", name: "Claude Code", ready: true, status: "Ready", models: [{ id: "claude-opus-5-5", name: "Claude Opus 5.5" }, { id: "claude-sonnet-5-5", name: "Claude Sonnet 5.5" }, { id: "claude-haiku-5-5", name: "Claude Haiku 5.5" }] },
      { id: "codex", name: "Codex", ready: true, status: "Ready", models: [{ id: "gpt-5.5", name: "GPT-5.5" }, { id: "gpt-5.5-mini", name: "GPT-5.5 Mini" }] },
      { id: "antigravity", name: "Antigravity", ready: false, status: "Sign In Needed", models: [] },
      { id: "pi", name: "Pi", ready: false, status: "Not Installed", models: [] },
    ],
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
 * The image model, one for the whole computer, closes the page. Signing in to
 * a provider is Settings → AI Providers.
 */
export function ModelDefaultsPane({ fixtureMode = false, connectedFolders, focus, onOpenProviders, onChanged, unavailable }: {
  fixtureMode?: boolean;
  /** The Connected Folders the window knows, for the preview's rows. */
  connectedFolders: Array<{ id: string; name: string }>;
  /** The row to open on: the AmpleFile Agent's, or a Connected Folder's by id. */
  focus?: "agent" | string;
  onOpenProviders: () => void;
  /** Called after a choice is saved, so the rest of the window reads it again. */
  onChanged?: () => void;
  /** Shown instead where Chats do not run on the AmpleFile Engine. */
  unavailable: ReactNode;
}) {
  const [defaults, setDefaults] = useState<ModelDefaults | ModelDefaultsUnavailable | null>(null);
  const [imageModels, setImageModels] = useState<ImageModelSettings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [revision, setRevision] = useState(0);
  const root = useRef<HTMLDivElement>(null);
  const focused = useRef(false);

  useEffect(() => {
    if (fixtureMode) {
      setDefaults(fixtureModelDefaults(connectedFolders));
      const image = { provider: "openai-chatgpt", providerName: "ChatGPT", id: "gpt-image-2", name: "GPT Image 2" };
      setImageModels({ selected: null, selectedAvailable: true, automatic: image, models: [image] });
      return;
    }
    const controller = new AbortController();
    void Promise.all([
      api<ModelDefaults | ModelDefaultsUnavailable>("/api/agent/model-defaults", { signal: controller.signal }),
      api<ImageModelSettings>("/api/agent/image-models", { signal: controller.signal }).catch(() => null),
    ]).then(([next, images]) => {
      if (controller.signal.aborted) return;
      setDefaults(next);
      setImageModels(images);
      setError(null);
    }, (caught) => { if (!controller.signal.aborted) setError(errorText(caught)); });
    const unsubscribe = subscribeControlEvents((hint) => { if (hint === "models" || hint === "reset") setRevision((current) => current + 1); });
    return () => { controller.abort(); unsubscribe(); };
  }, [fixtureMode, revision]);

  const table = defaults?.available ? defaults : null;
  // Opened for one row: its model is where the keyboard starts, once.
  useEffect(() => {
    if (!table || !focus || focused.current) return;
    focused.current = true;
    const control = [...root.current?.querySelectorAll<HTMLElement>("[data-model-defaults-row]") ?? []].find((node) => node.dataset.modelDefaultsRow === focus)?.querySelector<HTMLElement>("button");
    control?.focus();
    control?.scrollIntoView({ block: "center" });
  }, [table, focus]);
  // Every model a ready provider offers, under its provider's name.
  const models = useMemo<AgentModel[]>(() => (table?.providers ?? []).filter((provider) => provider.ready).flatMap((provider) => provider.models.map((model) => ({
    provider: provider.id, providerName: provider.name, id: model.id, name: model.name,
    group: model.group ? `${provider.name} · ${model.group}` : provider.name, authConfigured: true, oauthSupported: false,
  }))), [table]);

  async function choose(target: ModelDefaultsTarget, choice: ModelChoice | null) {
    if (saving || !table) return;
    if (fixtureMode) {
      const own = (row: ModelDefaultsRow, mine: boolean) => mine ? { ...row, own: choice } : row;
      setDefaults({
        ...table,
        default: target.kind === "default" && choice ? choice : table.default,
        agent: own(table.agent, target.kind === "agent"),
        connectedFolders: table.connectedFolders.map((row) => own(row, target.kind === "connected-folder" && row.connectedFolderId === target.connectedFolderId)),
      });
      return;
    }
    setSaving(true);
    setError(null);
    try {
      setDefaults(await api<ModelDefaults>("/api/agent/model-defaults", { method: "PUT", body: { target, choice } }));
      onChanged?.();
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setSaving(false);
    }
  }

  if (defaults && !defaults.available) return <>{unavailable}</>;
  if (!table) return error
    ? <div className="ai-models-settings-section"><p className="ai-models-row-note error" role="alert">{error}</p><button className="ui-control" type="button" onClick={() => setRevision((current) => current + 1)}>Try Again</button></div>
    : <div className="professional-loading-row" role="status">Loading AI Models…</div>;

  const picker = (id: string, label: string, chosen: ModelChoice | null, onPick: (choice: ModelChoice) => void) => {
    // A model whose provider has since signed out stays named, so the row says what it is waiting for.
    const missing = chosen && !models.some((model) => modelCatalogKey(model) === key(chosen));
    const provider = chosen ? table.providers.find((item) => item.id === chosen.provider) : undefined;
    const listed = missing && chosen ? [...models, { provider: chosen.provider, providerName: provider?.name ?? chosen.provider, id: chosen.model, name: chosen.model, group: `${provider?.name ?? chosen.provider} · ${provider?.status ?? "Not Ready"}`, authConfigured: false, oauthSupported: false }] : models;
    return <ModelCatalogList id={id} labelledBy={label} models={listed} value={chosen ? key(chosen) : ""} groupByProvider disabled={saving || !models.length} onChange={(next) => {
      const picked = models.find((model) => modelCatalogKey(model) === next);
      if (picked) onPick({ provider: picked.provider, model: picked.id });
    }} />;
  };

  const row = (item: ModelDefaultsRow, target: ModelDefaultsTarget, id: string) => <div className="model-defaults-row" key={id} data-model-defaults-row={item.connectedFolderId ?? "agent"}>
    <span className="model-defaults-name" id={`${id}-label`} title={item.name}>{item.name}</span>
    <div className="model-defaults-choice">
      {picker(id, `${id}-label`, item.own ?? table.default, (choice) => void choose(target, choice))}
      {item.own
        ? <button type="button" className="ai-models-text-action" disabled={saving} onClick={() => void choose(target, null)} aria-label={`Use the default for ${item.name}`}>Use Default</button>
        : <span className="model-defaults-following">Default</span>}
    </div>
  </div>;

  return <div ref={root} className="assistant-settings-panel professional-setup model-defaults">
    {models.length ? null : <section className="ai-models-settings-section">
      <p className="ai-models-row-note">No AI provider is ready on this Mac yet.</p>
      <button className="ui-control ui-control--primary" type="button" onClick={onOpenProviders}>Open AI Providers</button>
    </section>}
    {error ? <p className="ai-models-row-note error" role="alert">{error}</p> : null}
    <section className="ai-models-settings-section" aria-labelledby="model-defaults-default-heading">
      <div className="ai-models-section-heading"><h3 id="model-defaults-default-heading">Default Model</h3></div>
      <div className="model-defaults-row" data-model-defaults-row="default">
        <span className="model-defaults-name" id="model-defaults-default-label">Everything</span>
        <div className="model-defaults-choice">{picker("model-defaults-default", "model-defaults-default-label", table.default, (choice) => void choose({ kind: "default" }, choice))}</div>
      </div>
      <p className="ai-models-row-note">Used by everything below that has no model of its own.</p>
    </section>
    <section className="ai-models-settings-section" aria-labelledby="model-defaults-own-heading">
      <div className="ai-models-section-heading"><h3 id="model-defaults-own-heading">AmpleFile Agent and Connected Folders</h3></div>
      {row(table.agent, { kind: "agent" }, "model-defaults-agent")}
      {table.connectedFolders.map((item) => row(item, { kind: "connected-folder", connectedFolderId: item.connectedFolderId! }, `model-defaults-folder-${item.connectedFolderId}`))}
    </section>
    {imageModels ? <ImageModelSection settings={imageModels} onChange={setImageModels} /> : null}
    <p className="ai-models-row-note">Sign-ins and keys are in <button type="button" className="ai-models-text-action" onClick={onOpenProviders}>AI Providers</button>.</p>
  </div>;
}
