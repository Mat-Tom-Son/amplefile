import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { HarnessMark } from "./HarnessMark";
import { ArrowDown16Regular, ChevronLeft16Regular } from "@fluentui/react-icons";
import { activeChild, childStatusLabels, type ChatChild, type ChatChildLink, type ChatChildWork } from "../../../../src/shared/chat-child";
import { childModelLabel } from "../../lib/model-display";
import { api, errorText } from "../../lib/api";
import { useChatFileLinks } from "../../lib/chat-file-link-batches";
import { fixtureChildWork } from "../../fixtures/chat-children";
import type { ChatMessage, RuntimePreviewEntry, TreeEntry } from "../../types";
import { ChatStatusBadge } from "../chrome/ActivityDot";
import { ChildNavigation, ChildStatus, childAt, childElapsed } from "./ChildChatRow";
import { useTranscriptScroll } from "./useTranscriptScroll";
import { ChatMessageRow } from "./messages";
import { EarlierMessages, TranscriptRows } from "./TranscriptRows";
import { RuntimeQuestionForm } from "./WorkRequest";

function ChildMetadata({ child, question }: { child: ChatChild; question: boolean }) {
  const [now, setNow] = useState(Date.now);
  const running = activeChild(child.status) && child.startedAt != null && child.completedAt == null;
  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [running]);
  const status = question ? "Question" : childStatusLabels[child.status];
  return <div className="child-meta">
    <span className="child-meta-status">
      {(question || status === "Working") && <ChatStatusBadge status={question ? "question" : "running"} />}
      <ChildStatus status={status} />
    </span>
    <span>{[child.harness, childModelLabel(child.model), childElapsed(child, now)].filter(Boolean).join(" · ")}</span>
  </div>;
}

type ChildStep = ChatChildWork["steps"][number];

function activityEntry(step: ChildStep): RuntimePreviewEntry {
  if (step.title === "Thinking") return { id: step.id, kind: "thinking", text: step.text ?? "", phase: "complete" };
  const tool = ({ Command: "bash", "File Change": "edit", "File Search": "search", "Web Search": "web_search" })[step.title];
  return { id: step.id, kind: "tool", recordedTitle: step.title, toolName: tool ?? step.title,
    text: step.title, detail: step.text, phase: "complete" };
}

type ChildMessage = ChatMessage & { steps?: RuntimePreviewEntry[] };

/** The Engine supplies light records in transcript order. Keep each run of
 * activity with its reply, the same way a saved Worker message carries steps. */
function childMessages(work: ChatChildWork, older: ChildStep[] = []): ChildMessage[] {
  const messages: ChildMessage[] = [];
  const steps = new Map([...older, ...work.steps].map(step => [step.id, step]));
  let trail: RuntimePreviewEntry[] = [];
  function reply(id?: string, text = "") {
    if (text || trail.length) messages.push({ id: id ?? `steps:${trail[0]!.id}`, role: "assistant", content: text, createdAt: "", steps: trail });
    trail = [];
  }
  if (work.prompt) messages.push({ id: "assignment", role: "user", content: work.prompt,
    createdAt: work.child.startedAt == null ? "" : new Date(work.child.startedAt).toISOString() });
  for (const step of steps.values()) {
    if (step.text && step.title === "Message") {
      if (messages.length === 1 && !trail.length && step.text.trim() === work.prompt?.trim()) continue;
      reply();
      messages.push({ id: step.id, role: "user", content: step.text, createdAt: "" });
    } else if (step.text && (step.title === "Reply" || step.title === "Result")) reply(step.id, step.text);
    else trail.push(activityEntry(step));
  }
  for (const child of work.children) trail.push({ id: child.id, kind: "tool", toolName: "subagent", text: child.title, child });
  reply();
  return messages;
}

interface ChildFolder {
  id: string;
  root: string;
  openFile: (path: string) => void;
  fixtureEntries?: TreeEntry[];
}

function ChildTranscript({ url, work, folder, children }: { url: string; work: ChatChildWork; folder?: ChildFolder; children: ReactNode }) {
  const [older, setOlder] = useState<Pick<ChatChildWork, "steps" | "earlier">>();
  const [error, setError] = useState("");
  const cursor = older ? older.earlier : work.earlier;
  const resolveLinks = useChatFileLinks(folder?.id, folder?.fixtureEntries);
  const messages = useMemo(() => childMessages(work, older?.steps), [work, older]);
  const { viewportRef, rows, pinned, pauseFollowing, followLatest } = useTranscriptScroll(url, true, messages);
  async function loadEarlier() {
    if (!cursor) return;
    pauseFollowing();
    setError("");
    try {
      const page = await api<Pick<ChatChildWork, "steps" | "earlier">>(url + "&before=" + encodeURIComponent(cursor));
      setOlder(previous => ({ earlier: page.earlier, steps: [...page.steps, ...(previous?.steps ?? [])] }));
    } catch (caught) { setError(errorText(caught)); }
  }
  return <div className="child-chat-scroll">
    <div className={folder ? "message-list" : "popover-transcript"} ref={viewportRef} tabIndex={-1}>
      {cursor && <EarlierMessages load={loadEarlier} />}
      {error && <p className="work-error" role="alert">{error}</p>}
      <TranscriptRows messages={messages} {...rows}>{message =>
        <ChatMessageRow message={message} connectedFolderId={folder?.id} connectedFolderRoot={folder?.root} onOpenConnectedFolderFile={folder?.openFile}
          resolveConnectedFolderPathLinks={resolveLinks} runtimePreviews={message.steps} suppressEnterAnimation />
      }</TranscriptRows>
      {!work.steps.length && !older?.steps.length && !work.children.length && !work.questions.length && <p className="child-note">No steps recorded yet.</p>}
      {children}
    </div>
    {!pinned && <button className={folder ? "jump-to-latest" : "agent-jump-latest"} type="button" onClick={followLatest}>
      <ArrowDown16Regular aria-hidden="true" />Latest
    </button>}
  </div>;
}

function ChildView({ url, path, parentTitle, back, fixture, link, header, onAnswered, folder }: {
  url: string; path: string[]; parentTitle: string; back: () => void; fixture: boolean; folder?: ChildFolder;
  link?: ChatChildLink; header?: HTMLElement | null; onAnswered: () => void;
}) {
  const selected = path.at(-1)!;
  const fixtureStatus = fixture ? link?.status : undefined;
  const [work, setWork] = useState<ChatChildWork>();
  const [error, setError] = useState("");
  const [revision, refresh] = useState(0);
  const breadcrumb = useRef<HTMLButtonElement>(null);
  useEffect(() => { breadcrumb.current?.focus({ preventScroll: true }); }, []);
  useEffect(() => {
    const controller = new AbortController();
    let timer: number;
    const load = async () => {
      try {
        const next = fixture ? fixtureChildWork(selected, fixtureStatus) : await api<ChatChildWork>(url, { signal: controller.signal });
        if (controller.signal.aborted) return;
        setWork(next);
        setError("");
        if (!fixture && (activeChild(next.child.status) || next.questions.length)) timer = window.setTimeout(load, 1500);
      } catch (caught) { if (!controller.signal.aborted) setError(errorText(caught)); }
    };
    void load();
    return () => { controller.abort(); clearTimeout(timer); };
  }, [url, fixture, fixtureStatus, revision, selected]);
  const child = work?.child ?? link;
  const readError = error && <p className="work-error" role="alert">{error} <button className="work-text-button"
    onClick={() => refresh(n => n + 1)}>Try Again</button></p>;
  return <section className={`child-work-view${folder ? " panel chat-panel is-in-panel" : ""}`} aria-label="Subagent Work">
    {header && createPortal(<HarnessMark harness={child?.harness} model={childModelLabel(child?.model)} />, header)}
    <div className="child-chat-location">
      <button type="button" className="child-breadcrumb" ref={breadcrumb} onClick={back} title={`Back to ${parentTitle}`}
        aria-label={`Back to ${parentTitle}`}><ChevronLeft16Regular aria-hidden="true" /><span>{parentTitle}</span></button>
      {work && <ChildMetadata child={work.child} question={work.questions.length > 0} />}
    </div>
    {work ? <ChildTranscript work={work} url={url} folder={folder}>
      {work.questions.map(request => <section className="work-request" key={request.requestId} aria-label="Question" tabIndex={-1}>
        <RuntimeQuestionForm question={request} from={work.child.title} url={url} fixture={fixture} onAnswered={() => {
          if (fixture) setWork({ ...work, questions: work.questions.filter(q => q.requestId !== request.requestId), child: { ...work.child, status: "running" } });
          else refresh(n => n + 1);
          onAnswered();
        }} />
      </section>)}
      {readError}
    </ChildTranscript> : <div className="child-chat-loading">{readError || <p className="child-note" role="status">Loading Chat…</p>}</div>}
    <p className="child-chat-footer">{path.length > 1 ? "Follow up in the original Chat." : "Follow up in the parent Chat."}</p>
  </section>;
}

export function ChildWorkSurface({ base, header, path, parentTitle, links, folder, onOpen, onAnswered, fixture, children }: {
  base: string; header?: HTMLElement | null; path: string[]; parentTitle: string; links?: ChatChildLink[]; folder?: ChildFolder;
  onOpen: (path: string[], title?: string) => void; onAnswered: () => void; fixture: boolean; children: ReactNode;
}) {
  const url = base + "/children?" + new URLSearchParams(path.map(id => ["child", id]));
  const selected = path.at(-1);
  return <ChildNavigation.Provider value={{ open: onOpen, path, links }}>
    <div className="child-parent-chat" hidden={!!selected}>{children}</div>
    {selected && <ChildView key={url} url={url} path={path} parentTitle={parentTitle} folder={folder}
      onAnswered={onAnswered} fixture={fixture} header={header} link={childAt(links, path)} back={() => onOpen(path.slice(0, -1), parentTitle)} />}
  </ChildNavigation.Provider>;
}
