/** The fields of an Engine user_input_request item used by the question card. */
export interface RuntimeQuestionField {
  id: string;
  header?: string;
  question: string;
  options: Array<{ label: string; value?: string; description?: string; preview?: string }>;
  multiSelect?: boolean;
  minSelections?: number;
  allowCustomAnswer?: boolean;
  initialAnswer?: string;
  required?: boolean;
}

export interface RuntimeQuestion {
  requestId: string;
  questions: RuntimeQuestionField[];
}

export type RuntimeAnswers = Record<string, string | string[]>;
export const unansweredRuntimeQuestion = "The question was not answered.";

export function runtimeOptionValue(option: RuntimeQuestionField["options"][number]): string {
  return option.value ?? option.label.trim();
}

export function acceptsCustomAnswer(field: RuntimeQuestionField): boolean {
  return field.allowCustomAnswer !== false && !(field.multiSelect && field.required && field.minSelections !== undefined);
}

/** Selections use provider values, in selection order. A custom answer is a string
 * even for multiple choice. An unanswered optional single choice has no entry. */
export function runtimeAnswer(field: RuntimeQuestionField, draft: string | string[]): string | string[] | undefined {
  if (Array.isArray(draft)) {
    const offered = new Set(field.options.map(runtimeOptionValue));
    if (!draft.every(value => offered.has(value)) || new Set(draft).size !== draft.length) return;
    if (field.multiSelect && !field.required && !draft.length) return [];
    if (!field.multiSelect) return draft.length === 1 ? draft[0] : undefined;
    return draft.length >= (field.minSelections ?? 1) ? draft : undefined;
  }
  if (acceptsCustomAnswer(field)) {
    if (field.initialAnswer !== undefined) return draft;
    if (draft.trim()) return draft.trim();
  }
  if (field.required === false && !field.options.length) return "";
  if (field.multiSelect && !field.required) return [];
}
