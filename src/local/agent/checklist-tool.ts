/**
 * `checklist`: the plan a Worker or the AmpleFile Agent keeps for its request.
 * The agent sends the whole list each time; the host keeps it
 * on the request record, shows it to the person beside the Chat's work, and
 * hands it back at the start of every later turn of that request, so a long
 * task keeps its shape across follow-ups and answered questions.
 */
import type { HostTool } from "../engine/host-tools.js";

import type { AmpleFileChecklist, AmpleFileChecklistItem } from "../requests/request-records.js";

export interface ChecklistToolHost {
  set(input: { taskId: string; items: unknown }): Promise<AmpleFileChecklist | null>;
}

interface ChecklistToolInput {
  host: ChecklistToolHost;
  taskId: string;
}

const statusMarks: Record<AmpleFileChecklistItem["status"], string> = { todo: "[ ]", doing: "[~]", done: "[x]" };

/** The list as the agent and the turn context read it. */
export function describeChecklist(items: readonly AmpleFileChecklistItem[]): string {
  return items.map((item) => `${statusMarks[item.status]} ${item.text}`).join("\n");
}

export function createChecklistTool(input: ChecklistToolInput): HostTool {
  return {
    name: "checklist",
    description: "Keep a short checklist for this request that the person can see while you work. Send the whole list every time, in order; mark the item you are on as doing and finished ones as done. AmpleFile keeps it with the request and gives it back at the start of every later turn of this work, so a long task keeps its shape. An empty list clears it.",
    parameters: {
      type: "object",
      properties: {
        items: {
          type: "array",
          description: "The whole checklist, in order.",
          items: {
            type: "object",
            properties: {
              text: { type: "string", minLength: 1, description: "One step, in a few plain words." },
              status: { type: "string", enum: ["todo", "doing", "done"] },
            },
            required: ["text", "status"],
            additionalProperties: false,
          },
        },
      },
      required: ["items"],
      additionalProperties: false,
    } as any,
    async execute(params) {
      const { taskId } = input;
      const saved = await input.host.set({ taskId, items: (params as { items?: unknown }).items });
      if (!saved) return { content: [{ type: "text" as const, text: "Checklist cleared." }], details: { items: [] } };
      const done = saved.items.filter((item) => item.status === "done").length;
      return {
        content: [{ type: "text" as const, text: `Checklist saved (${done} of ${saved.items.length} done):\n${describeChecklist(saved.items)}` }],
        details: { items: saved.items },
      };
    },
  };
}
