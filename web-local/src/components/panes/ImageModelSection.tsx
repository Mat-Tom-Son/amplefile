import { useState } from "react";

import { SettingsError } from "../../ui/SettingsControls";
import { ModelRow } from "./ModelRow";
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
export function ImageModelSection({ settings, fixtureMode = false, onChange, pictureMakers = [] }: {
  settings: ImageModelSettings;
  fixtureMode?: boolean;
  onChange: (settings: ImageModelSettings) => void;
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
    <ModelRow id="image-model" label="Image Model" detail={<>
      {makers && <small>Chats on {makers} use that app’s image tools.</small>}
      {error && <SettingsError>{error}</SettingsError>}
    </>}>
      <ModelCatalogList id="image-model" labelledBy="image-model-label" models={entries} value={value}
        disabled={saving || !settings.models.length} onChange={(key) => void choose(key)} />
    </ModelRow>
  );
}
