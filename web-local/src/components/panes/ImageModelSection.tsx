import { useState } from "react";

import { api, errorText } from "../../lib/api";
import { ModelCatalogList, modelCatalogKey, modelDisplayName } from "./ModelCatalogList";

interface ImageModelSummary { provider: string; providerName: string; id: string; name: string }
export interface ImageModelSettings {
  selected: { provider: string; id: string } | null;
  /** False when the saved model's provider has no API key; Automatic is used until it has one again. */
  selectedAvailable: boolean;
  automatic: ImageModelSummary | null;
  models: ImageModelSummary[];
}

/** The list's own entry for Automatic, kept apart from any real provider id. */
const automaticEntry = { provider: "amplefile", id: "automatic" };

/**
 * Settings → AI Models → Image model: one machine-wide choice for
 * every Worker and the AmpleFile Agent, saved as soon as it is picked.
 * Automatic follows AmpleFile's own preference among the models of providers with a key.
 */
export function ImageModelSection({ settings, fixtureMode = false, onChange, onOpenProviders, pictureMakers = [] }: {
  settings: ImageModelSettings;
  fixtureMode?: boolean;
  onChange: (settings: ImageModelSettings) => void;
  /** Opens Settings → AI Providers, where an image provider's key is added. */
  onOpenProviders: () => void;
  /** The ready AI agent apps whose Chats make pictures themselves, by name. */
  pictureMakers?: string[];
}) {
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  async function choose(key: string) {
    if (saving) return;
    const picked = key === modelCatalogKey(automaticEntry)
      ? null
      : settings.models.find((item) => modelCatalogKey(item) === key);
    if (picked === undefined) return;
    const model = picked ? { provider: picked.provider, id: picked.id } : null;
    if (fixtureMode) {
      onChange({ ...settings, selected: model, selectedAvailable: true });
      return;
    }
    setSaving(true);
    setError(null);
    try {
      onChange(await api<ImageModelSettings>("/api/agent/image-model", {
        method: "POST",
        body: { model },
      }));
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setSaving(false);
    }
  }

  const makers = pictureMakers.join(" and ");
  // Shown as the model Automatic would pick right now, tagged Automatic.
  const automaticName = settings.automatic ? modelDisplayName(settings.automatic) : "Automatic";
  const entries = [{ ...automaticEntry, name: automaticName, providerName: "Automatic" }, ...settings.models];
  const value = settings.selected && settings.selectedAvailable ? modelCatalogKey(settings.selected) : modelCatalogKey(automaticEntry);

  return (
    <section className="ai-models-settings-section ai-models-image-section" aria-labelledby="image-model-heading">
      <div className="ai-models-section-heading"><h3 id="image-model-heading">Image Model</h3></div>
      <div className="model-defaults-row">
        <span className="model-defaults-name" id="image-model-label">Everything</span>
        <div className="model-defaults-choice">
          <ModelCatalogList id="image-model" labelledBy="image-model-label" models={entries} value={value} disabled={saving} onChange={(key) => { void choose(key); }} />
        </div>
      </div>
      {makers ? <p className="ai-models-row-note">Chats on {makers} use that app’s image tools.</p> : null}
      {!settings.models.length ? <p className="ai-models-row-note">Add an OpenAI or Google API key to use AmpleFile’s image models. <button type="button" className="ai-models-text-action" onClick={onOpenProviders}>Add a Key</button></p> : null}
      {settings.selected && !settings.selectedAvailable ? <p className="ai-models-row-note">Using Automatic until the chosen model's provider has an API key again.</p> : null}
      {error ? <p className="ai-models-row-note error" role="alert">{error}</p> : null}
    </section>
  );
}
