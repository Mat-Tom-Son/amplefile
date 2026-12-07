import type { ChatChild, ChatChildLink, ChatChildWork } from "../../../src/shared/chat-child";
import { childStatusLabels } from "../../../src/shared/chat-child";

const start = Date.now() - 45_000;
export const fixtureChildren: ChatChild[] = [
  ["scope", "Check the Scope", "provider_native", "completed", "Claude Code", "Sonnet 5"],
  ["dates", "Check the Dates", "provider_native", "running", "Claude Code", "Opus"],
  ["pricing", "Compare Prices", "app_owned", "waiting", "Codex", "GPT-6.2 Astra"],
  ["summary", "Summarize Allowances", "app_owned", "completed", "Codex", "GPT-6.2 Astra"],
].map(([id, title, origin, status, harness, model]) => ({ id, title, origin, status, harness, model,
  threadId: id, startedAt: start, completedAt: status === "completed" ? start + 9000 : null } as ChatChild));
export const fixtureChildLinks = fixtureChildren.map(c => ({ path: [c.id], harness: c.harness, model: c.model, title: c.title, status: c.status === "waiting" ? "Question" : childStatusLabels[c.status] }));
export const fixtureChildRows = fixtureChildren.map(child => ({ kind: "tool" as const, toolName: "subagent", text: child.title, child }));
export function answerFixtureChild<T extends { children?: ChatChildLink[] }>(chat: T, path: string[]): T {
  return { ...chat, children: chat.children?.map(link => link.path.length === path.length && link.path.every((id, i) => id === path[i])
    ? { ...link, status: "Working" } : link) };
}

export function fixtureChildWork(id: string, status?: string): ChatChildWork {
  const child = fixtureChildren.find(c => c.id === id)!;
  const assignment: Record<string, string> = {
    scope: "Check which parts of the remodel each contractor includes.",
    dates: "Compare the proposed start dates and flag any gaps in the schedule.",
    pricing: "Compare the two contractor estimates. Call out any allowances that make the totals hard to compare.",
    summary: "Summarize the cabinetry allowances in the two estimates.",
  };
  const answered = child.status === "waiting" && status === "Working";
  return { child: answered ? { ...child, status: "running" } : child, prompt: assignment[id]!, children: [],
    steps: [{ id: "read", title: "Read Estimates" }, { id: "reply", title: "Reply", text: "The quotes use different **cabinetry allowances**." }],
    questions: id === "pricing" && !answered ? [{ requestId: "fixture-question", questions: [{ id: "tax", question: "Should the comparison include sales tax?", options: [{ label: "Include Tax" }, { label: "Exclude Tax" }] }] }] : [] };
}
