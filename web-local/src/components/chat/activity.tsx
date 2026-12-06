import { activeChild } from "../../../../src/shared/chat-child";
import { ChildRow } from "./ChildChatRow";
import { formatDuration } from "../../lib/format";
export { formatDuration } from "../../lib/format";
import { api, errorText } from "../../lib/api";
import { TranscriptPath } from "./TranscriptRows";
import { useContext, useEffect, useId, useRef, useState, type ReactNode } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
// The window's rows use the 16px glyphs, so the steps do too. Thinking and
// WindowConsole are drawn only at 20px and are scaled down.
import {
  BookOpen16Regular,
  BranchFork16Regular,
  Chat16Regular,
  ChevronDown16Regular,
  ChevronRight16Regular,
  DocumentAdd16Regular,
  DocumentEdit16Regular,
  Folder16Regular,
  Globe16Regular,
  Search16Regular,
  Thinking20Regular,
  WindowConsole20Regular,
  Wrench16Regular,
  type FluentIcon,
} from "@fluentui/react-icons";

import { collectConnectedFolderPathCandidates, connectedFolderPathCandidate } from "../../lib/connected-folder-path-links";
import { rehypeSingleLineBreaks } from "../../lib/markdown-line-breaks";
import type { AgentActivityPhase, RuntimePreviewEntry } from "../../types";
import { FluentGlyph } from "../chrome/common";

export type ConnectedFolderPathLinkResolver = (paths: string[], signal?: AbortSignal) => Promise<Map<string, string>>;

interface RuntimeContextPreviewProps {
  entries: RuntimePreviewEntry[];
  /** The turn is still running: rows stay open and the active one shimmers. */
  running?: boolean;
  /** Reply text has started, so the steps fold into their summary line. */
  replyStarted?: boolean;
  connectedFolderRoot?: string;
  onOpenConnectedFolderFile?: (path: string) => void;
  resolveConnectedFolderPathLinks?: ConnectedFolderPathLinkResolver;
  /** The Chat supplies its existing Markdown renderer without a module cycle. */
  renderText: (text: string, links: Map<string, string> | null) => ReactNode;
}

/**
 * The Worker's steps for one turn, in the order they happened. Thinking rows
 * carry only model-supplied reasoning; tool rows carry the safe summaries the
 * runtime already emitted. While the turn runs the rows stay open and the
 * active one shimmers; once reply text starts they fold into one plain
 * summary line that opens on click.
 */
export function RuntimeContextPreview({ entries, running = false, replyStarted = false, ...targets }: RuntimeContextPreviewProps) {
  const working = running && !replyStarted;
  // A saved reply starts with just its summary. Once shown, keep the rows so
  // folding animates and an opened command or edit keeps its place.
  const stepsId = useId();
  const [expanded, setExpanded] = useState<boolean | null>(null);
  const steps = entries.filter(isVisibleStep);
  const toolCount = steps.filter(step => step.kind === "tool").length;
  // With no final answer the progress is the reply. Keep it beside the work
  // in order, and use the row's own disclosure for a lone command.
  const showProgress = !replyStarted && steps.some(step => step.kind === "progress" || step.kind === "command");
  const children = steps.filter(step => step.child);
  const grouped = children.length > 1 || (!working && steps.length > 1 && !(showProgress && toolCount <= 1));
  const open = !grouped || (expanded ?? (showProgress || children.some(step => activeChild(step.child!.status))));
  const wasOpen = useRef(false);
  if (open && (steps.length || working)) wasOpen.current = true;
  if (!steps.length && !working) return null;
  const summary = grouped ? workStepsSummary(steps) : "";
  return (
    <section className={`work-steps ${working ? "running" : "settled"}${open ? " open" : ""}`} aria-label="Turn Steps">
      {summary ? (
        <button type="button" className="work-steps-summary" aria-expanded={open} aria-controls={stepsId} onClick={() => setExpanded(!open)}>
          <FluentGlyph icon={summaryIcon(steps)} size={16} filled={false} className="work-steps-icon" />
          <span className="work-steps-label">{summary}</span>
          <FluentGlyph icon={ChevronRight16Regular} size={14} filled={false} className="work-steps-chevron" />
        </button>
      ) : null}
      <div id={stepsId} className="work-steps-rows" inert={!open || undefined}>
        <div className="work-steps-list">
          {wasOpen.current && <WorkStepRows entries={steps} working={working} visible={open} {...targets} />}
        </div>
      </div>
    </section>
  );
}

function WorkStepRows({ entries, working, visible, connectedFolderRoot, onOpenConnectedFolderFile, resolveConnectedFolderPathLinks, renderText }:
  Omit<RuntimeContextPreviewProps, "running" | "replyStarted"> & { working: boolean; visible: boolean }) {
  const [openSteps, setOpenSteps] = useState<ReadonlySet<string>>(() => new Set());
  const liveThought = working && entries.some(entry => entry.kind === "thinking" && isActivePhase(entry.phase) && !entry.text.trim());
  const timedChild = entries.some(entry => entry.child && entry.child.startedAt !== null && activeChild(entry.child.status));
  const now = useClock(visible && (liveThought || timedChild), liveThought ? 250 : 1000);
  const connectedFolderLinks = useConnectedFolderPathLinks(entries, connectedFolderRoot, resolveConnectedFolderPathLinks);
  const toggleStep = (id: string) => setOpenSteps((current) => {
    const next = new Set(current);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    return next;
  });
  return <>
    {working && !entries.length ? (
      <div className="work-step working active">
        <FluentGlyph icon={Thinking20Regular} size={16} filled={false} className="work-step-icon" />
        <div className="work-step-line"><span className="work-step-verb work-step-shimmer">Working…</span></div>
      </div>
    ) : null}
    {entries.map((entry) => (entry.child ? <ChildRow key={entry.id} child={entry.child} now={now} /> : entry.kind === "tool" ? (
      <ToolStep
        entry={entry}
        open={openSteps.has(entry.id)}
        onToggle={() => toggleStep(entry.id)}
        connectedFolderRoot={connectedFolderRoot}
        connectedFolderLinks={connectedFolderLinks}
        onOpenConnectedFolderFile={onOpenConnectedFolderFile}
        key={entry.id}
      />
    ) : entry.kind === "progress" || entry.kind === "command" ? (
      <div className={`work-step progress${isActivePhase(entry.phase) ? " active" : ""}`} key={entry.id}>
        <FluentGlyph icon={Chat16Regular} size={16} filled={false} className="work-step-icon" />
        <div className="work-step-body work-step-progress">{renderText(entry.text, connectedFolderLinks)}</div>
      </div>
    ) : (
      <ThoughtStep
        entry={entry}
        live={working && isActivePhase(entry.phase)}
        now={now}
        open={openSteps.has(entry.id)}
        onToggle={() => toggleStep(entry.id)}
        key={entry.id}
      />
    )))}
  </>;
}

function ToolStep({
  entry,
  open,
  onToggle,
  connectedFolderRoot,
  connectedFolderLinks,
  onOpenConnectedFolderFile,
}: {
  entry: RuntimePreviewEntry;
  /** A command step opens to its recorded command; other tool steps have nothing more to show. */
  open: boolean;
  onToggle: () => void;
  connectedFolderRoot?: string;
  connectedFolderLinks: Map<string, string> | null;
  onOpenConnectedFolderFile?: (path: string) => void;
}) {
  const key = toolKey(entry);
  const active = isActivePhase(entry.phase);
  // A step that did not finish says so: it failed, or the turn was stopped while it ran.
  const target = entry.edit?.path ?? entry.detail?.trim() ?? "";
  const command = commandTools.has(key);
  const recordedDetail = entry.recordedTitle && target && !command;
  const checklist = key === "todo_list";
  const candidate = !command && !checklist && target ? connectedFolderRelativeToolPath(target, connectedFolderRoot) : null;
  const resolved = candidate ? connectedFolderLinks?.get(candidate) ?? null : null;
  const display = stepTarget(key, target);
  const verb = entry.recordedTitle ?? stepVerb(entry, Boolean(display));
  const shimmer = active ? " work-step-shimmer" : "";
  const canOpen = command && Boolean(display) || checklist && Boolean(target) || Boolean(recordedDetail);
  const showCommand = command && open;
  return (
    <div className={`work-step tool ${entry.phase ?? "running"}${active ? " active" : ""}${showCommand ? " open" : ""}`}>
      <FluentGlyph icon={toolIcon(key)} size={16} filled={false} className="work-step-icon" />
      <div className="work-step-body">
        {canOpen ? (
          <button type="button" className="work-step-line work-step-toggle" aria-label={command ? `${verb} ${display}` : undefined}
            aria-expanded={open} onClick={onToggle}>
            <span className={`work-step-verb${shimmer}`}>{verb}</span>
            {open || checklist || recordedDetail ? null : <span className={`work-step-target command${shimmer}`} title={display}>{display}</span>}
            <FluentGlyph icon={open ? ChevronDown16Regular : ChevronRight16Regular} size={12} filled={false} />
          </button>
        ) : (
          <div className="work-step-line">
            <span className={`work-step-verb${shimmer}`}>{verb}</span>
            {display ? (resolved && onOpenConnectedFolderFile ? (
              <button type="button" className={`work-step-target file${shimmer}`} title={resolved} onClick={() => onOpenConnectedFolderFile(resolved)}>
                {display}
              </button>
            ) : (
              <span className={`work-step-target${shimmer}`} title={target}>{display}</span>
            )) : null}
          </div>
        )}
        {checklist && open ? <ul className="work-step-checklist">{target.split("\n").map((line, index) => <li key={index}>{line}</li>)}</ul> : null}
        {recordedDetail && open && <pre className="work-step-recorded-detail">{target}</pre>}
        {showCommand ? <StepCommand command={target} /> : null}
        {(entry.edit || entry.editDetail) && entry.toolName === "edit" && entry.phase === "complete"
          ? <EditPreview key={entry.editDetail?.query} entry={entry} /> : null}
      </div>
    </div>
  );
}

function EditPreview({ entry }: { entry: RuntimePreviewEntry }) {
  const transcript = useContext(TranscriptPath);
  const [open, setOpen] = useState(false);
  const [saved, setSaved] = useState<RuntimePreviewEntry["edit"]>();
  const [error, setError] = useState("");
  const [attempt, setAttempt] = useState(0);
  const edit = entry.edit ?? saved;
  const query = entry.editDetail?.query;
  useEffect(() => {
    if (!open || edit || !query || !transcript) return;
    const controller = new AbortController();
    setError("");
    void api<{ edit: NonNullable<typeof entry.edit> }>(`${transcript}?${query}`, { signal: controller.signal })
      .then(result => { if (!controller.signal.aborted) setSaved(result.edit); })
      .catch(reason => { if (!controller.signal.aborted) setError(errorText(reason)); });
    return () => controller.abort();
  }, [open, edit, query, transcript, attempt]);
  const line = (edit ?? entry.editDetail)?.firstChangedLine;
  return <details className="work-step-edit" onToggle={event => setOpen(event.currentTarget.open)}>
    <summary>View Edit{line ? ` at Line ${line}` : ""}</summary>
    {open && (edit ? <>
      <p className="work-step-evidence-note">Captured when this edit completed.{edit.truncated ? " This edit preview is incomplete." : ""}</p>
      <pre aria-label={`Captured edit to ${edit.path}`}><code>{edit.diff.split("\n").map((text, index) =>
        <span className={text.startsWith("+") ? "added" : text.startsWith("-") ? "removed" : undefined} key={index}>{index > 0 && "\n"}{text}</span>)}</code></pre>
    </> : error ? <p role="alert">{error} <button type="button" onClick={() => setAttempt(value => value + 1)}>Try Again</button></p> : <p role="status">Loading Edit…</p>)}
  </details>;
}

/**
 * An opened command step: the step's record of its command, wrapped in the
 * code font. The record is one line, has secrets redacted, and is cut short
 * when long, so it is shown to read and is never offered to copy and run.
 */
function StepCommand({ command }: { command: string }) {
  return (
    <div className="work-step-command">
      <div className="work-step-command-bar">Recorded Command</div>
      <pre><code>{command}</code></pre>
    </div>
  );
}

function ThoughtStep({
  entry,
  live,
  now,
  open,
  onToggle,
}: {
  entry: RuntimePreviewEntry;
  live: boolean;
  now: number;
  open: boolean;
  onToggle: () => void;
}) {
  const text = entry.text.trim();
  const silent = !text;
  const canOpen = !live && !silent;
  const showBody = !silent && (live || open);
  const elapsedMs = live && silent && entry.startedAt ? Math.max(0, now - entry.startedAt) : null;
  return (
    <div className={`work-step thinking${live ? " live active" : ""}${open ? " open" : ""}${silent ? " silent" : ""}`}>
      <FluentGlyph icon={Thinking20Regular} size={16} filled={false} className="work-step-icon" />
      <div className="work-step-body">
        {canOpen ? (
          <button type="button" className="work-step-line work-step-toggle" aria-expanded={open} onClick={onToggle}>
            <span className="work-step-verb">Thought</span>
            {open ? null : <span className="work-step-target">{thoughtPreview(text)}</span>}
          </button>
        ) : (
          <div className="work-step-line">
            <span className={`work-step-verb${live ? " work-step-shimmer" : ""}`}>
              {live ? "Thinking…" : `Thought for ${formatDuration(entry.durationMs ?? 0)}`}
            </span>
            {elapsedMs !== null ? <span className="work-step-timer">{formatDuration(elapsedMs)}</span> : null}
          </div>
        )}
        {showBody ? (
          <div className={`work-step-thought${live ? " live" : ""}`}>
            <ReactMarkdown
              remarkPlugins={[remarkGfm, repairReasoningMarkdownArtifacts]}
              rehypePlugins={[rehypeSingleLineBreaks]}
              components={{
                a: ({ children }) => <>{children}</>,
                img: ({ alt }) => <span>{alt ?? ""}</span>,
              }}
            >
              {text}
            </ReactMarkdown>
          </div>
        ) : null}
      </div>
    </div>
  );
}

function useClock(active: boolean, interval: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), interval);
    return () => window.clearInterval(timer);
  }, [active, interval]);
  return now;
}

function useConnectedFolderPathLinks(
  steps: RuntimePreviewEntry[],
  connectedFolderRoot: string | undefined,
  resolver: ConnectedFolderPathLinkResolver | undefined,
): Map<string, string> | null {
  const key = resolver ? toolPathCandidates(steps, connectedFolderRoot).join("\n") : "";
  const [links, setLinks] = useState<Map<string, string> | null>(null);
  useEffect(() => {
    if (!key || !resolver) return;
    const controller = new AbortController();
    void resolver(key.split("\n"), controller.signal)
      .then((resolved) => {
        if (controller.signal.aborted || !resolved.size) return;
        setLinks((current) => new Map([...(current ?? []), ...resolved]));
      })
      .catch(() => undefined);
    return () => controller.abort();
  }, [key, resolver]);
  return links;
}

/** A Connected Folder file a turn changed: "saved" when a write tool wrote it whole, else "edited". */
export interface TurnChangedFile {
  path: string;
  change: "saved" | "edited";
}

/** The Connected Folder files a turn's write and edit tools changed, in the order first changed. */
export function turnChangedFiles(steps: RuntimePreviewEntry[], connectedFolderRoot: string | undefined): TurnChangedFile[] {
  const files = new Map<string, TurnChangedFile>();
  for (const entry of steps) {
    if (entry.kind !== "tool" || entry.phase === "error" || entry.phase === "interrupted") continue;
    const key = toolKey(entry);
    if (key !== "write" && key !== "edit") continue;
    const path = entry.detail?.trim() ? connectedFolderRelativeToolPath(entry.detail, connectedFolderRoot) : null;
    if (!path) continue;
    const known = files.get(path);
    if (!known) files.set(path, { path, change: key === "write" ? "saved" : "edited" });
    else if (key === "write") known.change = "saved";
  }
  return [...files.values()];
}

function toolPathCandidates(steps: RuntimePreviewEntry[], connectedFolderRoot: string | undefined): string[] {
  const candidates = new Set<string>();
  for (const entry of steps) {
    if (entry.kind === "progress" || entry.kind === "command") {
      for (const path of collectConnectedFolderPathCandidates(entry.text)) candidates.add(path);
      continue;
    }
    if (entry.kind !== "tool" || !entry.detail?.trim()) continue;
    const key = toolKey(entry);
    if (commandTools.has(key) || key === "todo_list") continue;
    const candidate = connectedFolderRelativeToolPath(entry.detail, connectedFolderRoot);
    if (candidate) candidates.add(candidate);
  }
  return [...candidates];
}

/**
 * Tool calls name files by absolute path more often than not. A path inside the
 * Connected Folder becomes Connected Folder–relative so it resolves and opens like a link in a
 * reply; anything outside stays plain text.
 */
export function connectedFolderRelativeToolPath(detail: string, connectedFolderRoot?: string): string | null {
  const value = detail.trim().replace(/\\/g, "/");
  if (!value) return null;
  const root = connectedFolderRoot?.replace(/\\/g, "/").replace(/\/+$/, "");
  if (root && value.startsWith(`${root}/`)) return connectedFolderPathCandidate(value.slice(root.length + 1), { allowConnectedFolders: true });
  if (value.startsWith("/") || value.startsWith("~") || /^[A-Za-z]:\//.test(value)) return null;
  return connectedFolderPathCandidate(value, { allowConnectedFolders: true });
}

function targetFileName(target: string): string {
  const normalized = target.replace(/\\/g, "/").replace(/\/+$/, "");
  const name = normalized.split("/").pop();
  return name || target;
}

/**
 * `many` takes how many distinct things the turn's steps of that kind named.
 * It says the number only where a step names what it touched: a file, a
 * command, a web address. A search names a pattern and a page read names
 * nothing, so those stay uncounted.
 */
const toolVerbs: Record<string, { running: string; done: string; one: string; many: (count: number) => string }> = {
  read: { running: "Reading", done: "Read", one: "Read a file", many: (count) => `Read ${count} files` },
  write: { running: "Writing", done: "Wrote", one: "Wrote a file", many: (count) => `Wrote ${count} files` },
  edit: { running: "Editing", done: "Edited", one: "Edited a file", many: (count) => `Edited ${count} files` },
  bash: { running: "Running", done: "Ran", one: "Ran a command", many: (count) => `Ran ${count} commands` },
  grep: { running: "Searching", done: "Searched", one: "Searched files", many: () => "Searched files" },
  search: { running: "Searching", done: "Searched", one: "Searched", many: () => "Searched" },
  recall: { running: "Recalling", done: "Recalled", one: "Recalled", many: () => "Recalled" },
  find: { running: "Finding", done: "Found", one: "Found files", many: () => "Found files" },
  ls: { running: "Listing", done: "Listed", one: "Listed files", many: () => "Listed files" },
  browser_open: { running: "Opening", done: "Opened", one: "Opened a web page", many: (count) => `Opened ${count} web pages` },
  browser_navigate: { running: "Going to", done: "Went to", one: "Went to a web page", many: (count) => `Went to ${count} web pages` },
  browser_read: { running: "Reading", done: "Read", one: "Read a web page", many: () => "Read web pages" },
  browser_screenshot: { running: "Looking at", done: "Looked at", one: "Looked at a web page", many: () => "Looked at web pages" },
  browser: { running: "Using the browser", done: "Used the browser", one: "Used the browser", many: () => "Used the browser" },
};
const commandTools = new Set(["bash"]);
/** Built-in browser steps whose detail is a web address, shown without its scheme. */
const addressTools = new Set(["browser_open", "browser_navigate"]);
/** Clicks, typing, and the rest of a Worker's work inside a page read as one kind of step. */
const browserActionTools = new Set(["browser_tabs", "browser_click", "browser_hover", "browser_drag", "browser_upload", "browser_downloads", "browser_type", "browser_press", "browser_scroll", "browser_evaluate", "browser_wait", "browser_close"]);

function toolIcon(key: string): FluentIcon {
  switch (key) {
    case "subagent": return BranchFork16Regular;
    case "read": return BookOpen16Regular;
    case "write": return DocumentAdd16Regular;
    case "edit": return DocumentEdit16Regular;
    case "bash": return WindowConsole20Regular;
    case "grep":
    case "search":
    case "recall":
    case "find": return Search16Regular;
    case "ls": return Folder16Regular;
    default: return key.startsWith("browser") ? Globe16Regular : Wrench16Regular;
  }
}

function summaryIcon(steps: RuntimePreviewEntry[]): FluentIcon {
  const firstTool = steps.find((entry) => entry.kind === "tool");
  return firstTool ? toolIcon(toolKey(firstTool)) : Thinking20Regular;
}

function toolKey(entry: RuntimePreviewEntry): string {
  const key = (entry.toolName?.trim() || entry.text
    .replace(/\s+(?:queued|running|updating|finished|failed)$/i, "")
    .trim() || "tool").toLowerCase();
  return browserActionTools.has(key) ? "browser" : key;
}

/** What a step names after its verb: a command, a web address, or a file's name; nothing for clicks and typing in a page. */
function stepTarget(key: string, target: string): string {
  if (!target || key === "todo_list") return "";
  if (commandTools.has(key)) return commandLabel(target);
  if (addressTools.has(key)) return compactAddress(target);
  if (key.startsWith("browser")) return "";
  return targetFileName(target);
}

/** Strip only shell launchers around a single quoted script. The disclosure
 * always uses the original bounded command record, including its quoting. */
function commandLabel(command: string): string {
  let text = command.trim();
  for (;;) {
    // The bounded record folds newlines into spaces, including the one after set -e.
    text = text.replace(/^set -e(?:\s*;\s*|\s+(?![-+;|&]))(?=\S)/u, "") || text;
    const match = /^(?:\/(?:usr\/)?bin\/)?(?:ba|z|da|k)?sh\s+-(?:l?c|cl)\s+(['"])([\s\S]*)$/u.exec(text);
    if (!match) {
      // Only the quoted -c forms above have an inner script we can identify.
      const launcher = /^(?:(?:\/usr\/bin\/)?env\s+)?['"]?(?:[^\s]*\/)?(?:sh|bash|dash|zsh|ksh|fish|csh|tcsh)['"]?(?=\s|$)/u;
      return launcher.test(text) ? "a shell script" : text;
    }
    const [, quote, body] = match;
    const complete = body!.endsWith(quote!);
    // Saved command records can end mid-script, without a closing quote or ellipsis.
    const script = complete ? body!.slice(0, -1) : body!;
    // An interior closing quote could introduce another argument or command.
    if (quote === "'" ? script.replaceAll("'\\''", "").includes("'") : /(?:^|[^\\])(?:\\\\)*"/u.test(script)) return "a shell script";
    const decoded = quote === "'" ? script.replaceAll("'\\''", "'") : script.replace(/\\(["\\`$])/gu, "$1");
    if (!decoded.trim()) return "a shell script";
    text = decoded.trim();
  }
}

/** A step with nothing to name still reads as a phrase: "Read a web page", not "Read". */
const bareBrowserVerbs: Record<string, { running: string; done: string }> = {
  browser_open: { running: "Opening a web page", done: "Opened a web page" },
  browser_navigate: { running: "Going to a web page", done: "Went to a web page" },
  browser_read: { running: "Reading a web page", done: "Read a web page" },
  browser_screenshot: { running: "Looking at a web page", done: "Looked at a web page" },
};

function bareToolVerb(key: string, active: boolean, title: string): string {
  const bare = bareBrowserVerbs[key];
  return bare ? (active ? bare.running : bare.done) : toolVerb(key, active, title);
}

/** A web address without its scheme or a trailing slash: "example.com/docs". */
function compactAddress(target: string): string {
  const address = target.replace(/^https?:\/\//i, "").replace(/\/$/, "");
  return address.length > 60 ? `${address.slice(0, 59)}…` : address;
}

function humanizeTool(key: string): string {
  return key.replace(/[_-]+/g, " ").replace(/\b\w/g, (character) => character.toUpperCase());
}

function toolTitle(entry: RuntimePreviewEntry): string {
  return entry.toolTitle?.trim() || humanizeTool(toolKey(entry));
}

function toolVerb(key: string, active: boolean, title = humanizeTool(key)): string {
  const verbs = toolVerbs[key];
  if (verbs) return active ? verbs.running : verbs.done;
  return `${active ? "Using" : "Used"} ${title}`;
}

/** One finished tool call as a sentence fragment: "Read Character Map.md". */
function toolStepLabel(entry: RuntimePreviewEntry): string {
  const key = toolKey(entry);
  const target = entry.detail?.trim() ?? "";
  const display = stepTarget(key, target);
  return [stepVerb(entry, Boolean(display)), display].filter(Boolean).join(" ");
}

function stepVerb(entry: RuntimePreviewEntry, hasTarget: boolean): string {
  const key = toolKey(entry);
  const status = toolStepStatus(entry);
  if (status && commandTools.has(key)) {
    if (!hasTarget) return `Command ${status.toLowerCase()}`;
    return status === "Stopped" ? "Stopped" : "Failed to run";
  }
  const active = status !== null || isActivePhase(entry.phase);
  const verb = hasTarget ? toolVerb(key, active, toolTitle(entry)) : bareToolVerb(key, active, toolTitle(entry));
  return status ? `${status} while ${verb[0]!.toLowerCase()}${verb.slice(1)}` : verb;
}

function toolStepStatus(entry: RuntimePreviewEntry): "Failed" | "Stopped" | null {
  return entry.phase === "error" ? "Failed" : entry.phase === "interrupted" ? "Stopped" : null;
}

/**
 * The folded line for a finished turn. Tool kinds appear in first-use order
 * and count what they touched; reasoning is only named when nothing else ran.
 */
export function workStepsSummary(entries: RuntimePreviewEntry[]): string {
  const tools = entries.filter((entry) => entry.kind === "tool");
  const thoughts = entries.filter((entry) => entry.kind === "thinking");
  if (!tools.length) {
    if (entries.some((entry) => entry.kind === "progress" || entry.kind === "command")) return "Progress Updates";
    if (thoughts.some((entry) => entry.text.trim())) return "Thought it through";
    const total = thoughts.reduce((sum, entry) => sum + (entry.durationMs ?? 0), 0);
    return total > 0 ? `Thought for ${formatDuration(total)}` : "";
  }
  const children = tools.filter(tool => tool.child);
  if (children.length) {
    const other = entries.filter(entry => !entry.child);
    const count = children.length === 1 ? "1 Child Chat" : `${children.length} Child Chats`;
    return [count, other.length ? workStepsSummary(other) : ""].filter(Boolean).join(" · ");
  }
  if (tools.length === 1 && tools[0]) return tools[0].recordedTitle ?? toolStepLabel(tools[0]);
  if (tools.every(tool => tool.recordedTitle)) return `${entries.length} Steps`;
  const order: string[] = [];
  const touched = new Map<string, Set<string>>();
  const titles = new Map<string, string>();
  let failed = 0;
  let stopped = 0;
  let running = 0;
  for (const tool of tools) {
    const status = toolStepStatus(tool);
    if (status === "Failed") { failed++; continue; }
    if (status === "Stopped") { stopped++; continue; }
    if (isActivePhase(tool.phase)) { running++; continue; }
    const key = toolKey(tool);
    let targets = touched.get(key);
    if (!targets) {
      targets = new Set();
      touched.set(key, targets);
      titles.set(key, toolTitle(tool));
      order.push(key);
    }
    targets.add(commandTools.has(key) ? tool.id : tool.detail?.trim() || tool.id);
  }
  const phrases = order.map((key) => {
    const verbs = toolVerbs[key];
    const count = touched.get(key)?.size ?? 1;
    return verbs ? (count > 1 ? verbs.many(count) : verbs.one) : `Used ${titles.get(key) ?? humanizeTool(key)}`;
  });
  if (failed) phrases.push(`${failed} ${failed === 1 ? "step" : "steps"} failed`);
  if (stopped) phrases.push(`${stopped} ${stopped === 1 ? "step" : "steps"} stopped`);
  if (running) phrases.push(`${running} ${running === 1 ? "step" : "steps"} in progress`);
  return phrases.map((phrase, index) => index === 0 ? phrase : `${phrase.charAt(0).toLowerCase()}${phrase.slice(1)}`).join(", ");
}

/** The first sentence of a finished thought, without Markdown or code. */
export function thoughtPreview(text: string): string {
  const plain = text
    .replace(/```[\s\S]*?(?:```|$)/g, " ")
    .replace(/~~~[\s\S]*?(?:~~~|$)/g, " ")
    .replace(/[*_`#>]/g, "")
    .replace(/\s+/g, " ")
    .trim();
  const sentence = /^(.+?[.!?]["')\]]*)(?:\s|$)/.exec(plain)?.[1] ?? plain;
  return sentence.length > 110 ? `${sentence.slice(0, 107).trimEnd()}…` : sentence;
}

function isActivePhase(phase: AgentActivityPhase | undefined): boolean {
  return phase === "queued" || phase === "running" || phase === "streaming";
}

/** Tool rows always show; a thinking row needs text, a live phase, or a recorded duration. */
export function isVisibleStep(entry: RuntimePreviewEntry): boolean {
  if (entry.kind === "tool") return true;
  return Boolean(entry.text.trim()) || isActivePhase(entry.phase) || (entry.durationMs ?? 0) > 0;
}

type MarkdownNode = { type: string; value?: string; children?: MarkdownNode[] };

/**
 * CommonMark has already converted valid emphasis into `strong` nodes by the
 * time this runs. Only plain text nodes still contain stray model-authored
 * markers, so code and legitimate Markdown remain byte-for-byte untouched.
 */
function repairReasoningMarkdownArtifacts() {
  return (tree: MarkdownNode) => visitMarkdownNodes(tree, (node) => {
    if (node.type === "text" && typeof node.value === "string") {
      node.value = cleanReasoningTextNode(node.value);
    }
  });
}

function cleanReasoningTextNode(value: string): string {
  return value.replace(/(^|[\s(—:])(?:\*\*|__)(?=[\p{L}\p{N}_])/gu, "$1");
}

function visitMarkdownNodes(node: MarkdownNode, visit: (node: MarkdownNode) => void): void {
  visit(node);
  for (const child of node.children ?? []) visitMarkdownNodes(child, visit);
}
