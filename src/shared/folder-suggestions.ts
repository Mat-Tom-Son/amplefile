import type { AutomationTemplateId } from "./automation-templates.js";

export interface FolderSuggestions {
  suggestions: string[];
  /** Null keeps the full catalog. An empty list means the model found no fit. */
  templateIds: AutomationTemplateId[] | null;
}
