import { useState } from "react";

import { SettingsError } from "../../ui/SettingsControls";
import { ModelRow } from "./ModelRow";
import { api, errorText } from "../../lib/api";
import { ModelCatalogList, modelCatalogKey, modelDisplayName } from "./ModelCatalogList";

interface ImageModelSummary { provider: string; providerName: string; id: string; name: string }
export interface ImageModelSettings {
  selected: { provider: string; id: string } | null;
  /** False when the saved model is unavailable (its key removed, or Codex signed out); Automatic is used meanwhile. */
  selectedAvailable: boolean;
  automatic: ImageModelSummary | null;
  /** Codex while it is Ready, then the models of every image provider with a key. */
  models: ImageModelSummary[];
}

/** The list's own entry for Automatic, kept apart from any real provider id. */
const automaticEntry = { provider: "amplefile", id: "automatic" };

const codexNote = "Chats on other AI agent apps ask Codex for each picture.";

/** What the row says the choice uses right now, in plain words. */
export function imageModelNote(settings: ImageModelSettings): string | null {
  if (settings.selected && settings.selectedAvailable) return settings.selected.provider === "codex" ? codexNote : null;
  const automatic = settings.automatic;
  // The page's setup note says what pictures need.
  if (!automatic) return null;
  if (automatic.provider === "codex") return `Automatic uses Codex with your ChatGPT sign-in. ${codexNote}`;
  return `Automatic uses ${modelDisplayName(automatic)} with your ${automatic.providerName} API key.`;
}

/**
 * Settings → AI Models → Image Model: one machine-wide choice for
 * every Worker and the AmpleFile Agent, saved as soon as it is picked.
 * Automatic uses an API-key model when a key is saved, otherwise Codex while it is Ready.
 */
export function ImageModelSection({ settings, fixtureMode = false, onChange }: {
  settings: ImageModelSettings;
  fixtureMode?: boolean;
  onChange: (settings: ImageModelSettings) => void;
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

  // Shown as the model Automatic would pick right now, tagged Automatic.
  const automaticName = settings.automatic ? modelDisplayName(settings.automatic) : "Automatic";
  const entries = [{ ...automaticEntry, name: automaticName, providerName: "Automatic" }, ...settings.models];
  const value = settings.selected && settings.selectedAvailable ? modelCatalogKey(settings.selected) : modelCatalogKey(automaticEntry);
  const note = imageModelNote(settings);

  return (
    <ModelRow id="image-model" label="Image Model" detail={<>
      {note && <small>{note}</small>}
      {error && <SettingsError>{error}</SettingsError>}
    </>}>
      <ModelCatalogList id="image-model" labelledBy="image-model-label" models={entries} value={value}
        disabled={saving || !settings.models.length} onChange={(key) => void choose(key)} />
    </ModelRow>
  );
}
