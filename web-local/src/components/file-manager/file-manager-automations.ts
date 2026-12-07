import type { FolderAutomationView } from "../../../../src/shared/automation-presentation";
import { automationTemplateAutomationId, automationTemplates, type AutomationTemplateId } from "../../../../src/shared/automation-templates";

/** The rows of the Info panel's Automations card (docs/product-model.md). */
export interface AutomationCardRow {
  automationId: string;
  title: string;
  description?: string;
  on: boolean;
  templateId?: AutomationTemplateId;
  existing?: FolderAutomationView;
}

/** The folder's own Automations first, then each ready-made one as the Automation it is (or would be) here. */
export function automationCardRows(connectedFolderId: string, automations: readonly FolderAutomationView[], chosen?: readonly AutomationTemplateId[] | null): AutomationCardRow[] {
  const isOn = (automation: FolderAutomationView | undefined) => automation?.state === "on" || automation?.state === "running";
  const ready = automationTemplates.map((template) => {
    const automationId = automationTemplateAutomationId(template.id, connectedFolderId);
    const existing = automations.find((automation) => automation.automationId === automationId);
    return { automationId, title: template.title, description: template.description, on: isOn(existing), templateId: template.id, ...(existing ? { existing } : {}) };
  });
  const byId = new Map(ready.map(row => [row.automationId, row]));
  const own = automations.map(existing => byId.get(existing.automationId) ?? {
    automationId: existing.automationId, title: existing.title, description: existing.triggerSummary, on: isOn(existing), existing,
  });
  const ideas = chosen == null ? ready : chosen.flatMap(id => ready.filter(row => row.templateId === id));
  return [...own, ...ideas.filter(row => !row.existing)];
}
