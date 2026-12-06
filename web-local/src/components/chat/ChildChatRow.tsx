import { createContext, useContext } from "react";
import { BranchFork16Regular, ChevronRight16Regular } from "@fluentui/react-icons";
import { activeChild, childStatusLabels, type ChatChild, type ChatChildLink } from "../../../../src/shared/chat-child";
import { childModelLabel } from "../../lib/model-display";
import { formatDuration } from "../../lib/format";

export const ChildNavigation = createContext<{
  open: (path: string[], title: string) => void;
  path: string[];
  links?: ChatChildLink[];
}>({ open: () => {}, path: [] });

export function childAt(links: ChatChildLink[] | undefined, path: string[]) {
  return links?.find(link => link.path.length === path.length && link.path.every((id, index) => id === path[index]));
}

export function ChildMark() {
  return <BranchFork16Regular className="child-mark" aria-hidden="true" />;
}

export function ChildStatus({ status }: { status: string }) {
  return <span className="child-status" data-status={status}>{status}</span>;
}

export function childElapsed(child: ChatChild, now: number) {
  const end = child.completedAt ?? (activeChild(child.status) ? now : null);
  return child.startedAt == null || end == null ? null : formatDuration(end - child.startedAt);
}

export function ChildRow({ child, now }: { child: ChatChild; now: number }) {
  const navigation = useContext(ChildNavigation);
  const path = [...navigation.path, child.id];
  const live = childAt(navigation.links, path);
  const status = live?.status ?? childStatusLabels[child.status];
  const model = [child.harness, childModelLabel(child.model ?? live?.model)].filter(Boolean).join(" · ");
  // A settled family link can arrive before the trail has its end time.
  const ticking = ["Starting", "Working", "Waiting", "Question"].includes(status);
  const time = ticking || child.completedAt != null ? childElapsed(child, now) : null;
  const label = [child.title, model, status, time].filter(Boolean).join(" · ");
  return <button type="button" className="work-step child-work-row" title={label} aria-label={label}
    onClick={() => navigation.open(path, child.title)}>
    <ChildMark />
    <span className="child-row-copy"><span className="child-row-title">{child.title}</span><small>{model}</small></span>
    <span className="child-row-state"><ChildStatus status={status} />{time && <small className="work-step-timer">{time}</small>}</span>
    <ChevronRight16Regular className="child-row-chevron" aria-hidden="true" />
  </button>;
}
