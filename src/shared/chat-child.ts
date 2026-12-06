/** The small part of an engine child that travels with a turn step. Work and answers stay on the engine. */
export interface ChatChild {
  id: string;
  threadId: string | null;
  origin: "app_owned" | "provider_native";
  title: string;
  harness: string;
  model: string | null;
  status: keyof typeof childStatusLabels;
  startedAt: number | null;
  completedAt: number | null;
}

export const childStatusLabels = {
  idle: "Idle", pending: "Starting", running: "Working", waiting: "Waiting",
  completed: "Done", failed: "Failed", cancelled: "Stopped", interrupted: "Interrupted",
} as const;

export function activeChild(status: ChatChild["status"]) {
  return status === "pending" || status === "running" || status === "waiting";
}

// Allows a twice-URI-encoded 256-character T3 client request key plus its command namespace.
export const maxChatChildIdLength = 8192;

export function parseChatChild(value: unknown): ChatChild | undefined {
  if (!value || typeof value !== "object") return;
  const row = value as ChatChild;
  const label = (text: unknown, limit: number) => typeof text === "string" && text.length > 0 && text.length <= limit;
  const timestamp = (time: unknown) => time === null || typeof time === "number" && Number.isFinite(time);
  if (!label(row.id, maxChatChildIdLength) || !(row.threadId === null || label(row.threadId, maxChatChildIdLength)) ||
    !["app_owned", "provider_native"].includes(row.origin) || !label(row.title, 200) || !label(row.harness, 120) ||
    !(row.model === null || label(row.model, 200)) || !Object.hasOwn(childStatusLabels, row.status) ||
    !timestamp(row.startedAt) || !timestamp(row.completedAt)) return;
  const { id, threadId, origin, title, harness, model, status, startedAt, completedAt } = row;
  return { id, threadId, origin, title, harness, model, status, startedAt, completedAt };
}

export interface ChildQuestion {
  requestId: string;
  questions: Array<{ id: string; question: string; options: { label: string; value?: string; description?: string; preview?: string }[];
    multiSelect?: boolean; minSelections?: number; allowCustomAnswer?: boolean; initialAnswer?: string; required?: boolean }>;
}

export interface ChatChildWork {
  child: ChatChild;
  prompt: string;
  steps: Array<{ id: string; title: string; text?: string }>;
  earlier?: string | null;
  questions: ChildQuestion[];
  children: ChatChild[];
}

export interface ChatChildLink {
  path: string[];
  harness: string;
  model: string | null;
  title: string;
  status: string;
}

export function childAttention(children: readonly ChatChildLink[] | undefined) {
  if (children?.some(child => child.status === "Question")) return "question";
  if (children?.some(child => ["Working", "Starting", "Waiting"].includes(child.status))) return "running";
}

export function childDetail(child: ChatChildLink) {
  return [child.status, child.harness, child.model].filter(Boolean).join(" · ");
}

export interface ChatChildBranch {
  child: ChatChildLink;
  children: ChatChildBranch[];
}

export function childBranches(children: readonly ChatChildLink[] = []): ChatChildBranch[] {
  const roots: ChatChildBranch[] = [];
  const byPath = new Map(children.map(child => [JSON.stringify(child.path), { child, children: [] as ChatChildBranch[] }]));
  for (const branch of byPath.values()) {
    const path = branch.child.path;
    if (path.length === 1) roots.push(branch);
    else byPath.get(JSON.stringify(path.slice(0, -1)))?.children.push(branch);
  }
  function rollUp(branch: ChatChildBranch) {
    branch.children.forEach(rollUp);
    const attention = childAttention(branch.children.map(entry => entry.child));
    if (attention && branch.child.status !== "Question") {
      branch.child = { ...branch.child, status: attention === "question" ? "Question" : "Working" };
    }
  }
  roots.forEach(rollUp);
  return roots;
}
