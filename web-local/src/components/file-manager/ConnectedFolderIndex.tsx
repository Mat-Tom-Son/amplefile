import { subscribeControlEvents } from "../../lib/control-events";
import { useEffect, useId, useState } from "react";
import { Chat16Regular } from "@fluentui/react-icons";

import { api, errorText } from "../../lib/api";
import type { ConnectedFolderIndexStatus } from "../../../../src/local/index/indexer";
import { partialChatCoverageWords, describeEmbedder, describeEmbedderUnavailable } from "../../../../src/local/index/embedder-words";
import { isWeakHit, onlyWeakHits } from "../../../../src/local/index/hit-order";
import { pdfNotReadReasons, pdfNotReadText, pdfReaderUnavailableText } from "../../../../src/local/index/reader-contract";
import type { RecallCoverage, RecallFileHit, RecallHit, RecallResult } from "../../../../src/local/index/recall";
import { EntryIcon } from "./FileEntries";
import { parentPath } from "./file-manager-model";
import { readableLine } from "./useFileManagerSearch";

/**
 * What the window shows of a Connected Folder's index (docs/index-and-recall.md,
 * "The window"): Best Matches in Search, a status row in Info, and Related for a
 * selected file. The host ranks and counts; this file only words and draws it.
 * Unknown is never shown as zero, and a lexical-only ranking is never announced.
 */

/** One ranked hit and the Connected Folder it came from. */
export interface BestMatch { connectedFolderId: string; hit: RecallHit }

const number = new Intl.NumberFormat("en-US");
const count = (value: number) => number.format(value);

/** A hit's place in its source in plain words: "Page 3", "Lines 12–18", a sheet, a heading. */
export function recallLocationText(hit: Pick<RecallHit, "location"> & { path?: string }): string {
  const { location } = hit;
  const range = (start: number, end: number, one: string, many: string) => start === end ? `${one} ${start}` : `${many} ${start}–${end}`;
  const place = location.page !== undefined ? `Page ${location.page}`
    : location.slide !== undefined ? `Slide ${location.slide}`
    : location.sheet !== undefined ? `Sheet “${location.sheet}”${location.rows ? `, ${range(location.rows.start, location.rows.end, "row", "rows")}` : ""}`
    : location.lines ? range(location.lines.start, location.lines.end, "Line", "Lines")
    : location.paragraphs ? range(location.paragraphs.start, location.paragraphs.end, "Paragraph", "Paragraphs")
    : location.part !== undefined ? `Part ${location.part}`
    : "";
  const heading = location.headings?.length ? `“${location.headings[location.headings.length - 1]}”` : "";
  const precise = [place, heading].filter(Boolean).join(" · ");
  if (precise || !hit.path) return precise;
  return /\.(?:png|jpe?g|gif|bmp|webp|avif)$/iu.test(hit.path) ? "Text in Picture" : "Document Text";

}

/** The coverage of every folder a search asked, as the one quiet line under Best Matches; null when nothing needs saying. */
export function rankedNoteText(coverages: readonly (RecallCoverage & Pick<ConnectedFolderIndexStatus, "scheduled">)[]): string | null {
  // A folder ranked by words only, with nothing left to read, needs no note.
  if (!coverages.length || coverages.every((coverage) => (coverage.complete || coverage.state === "words-only") && !coverage.running && !coverage.scheduled)) return null;
  if (coverages.some(coverage => coverage.running || coverage.scheduled)) return "Smart Search is getting ready. More results may appear.";
  if (coverages.some(coverage => coverage.indexUnreadable)) return "Index unavailable. Ranked results may be incomplete.";
  if (coverages.every((coverage) => coverage.state === "not-indexed")) return "Not indexed yet";
  if (coverages.some((coverage) => coverage.state === "not-indexed")) return "Some folders are not indexed yet, so results may be incomplete.";
  const waiting = coverages.reduce((sum, coverage) => sum + (coverage.files?.pending ?? 0), 0);
  if (waiting) return `${count(waiting)} ${waiting === 1 ? "file is" : "files are"} waiting to be indexed, so results may be incomplete.`;
  if (coverages.some(coverage => coverage.chatsComplete === false)) return partialChatCoverageWords;
  if (coverages.every(coverage => coverage.wordsComplete)) return "Some text can only be found by its exact words.";
  return "Not every file is in the index, so results may be incomplete.";
}

function filesTotal(files: NonNullable<RecallCoverage["files"]>): number {
  return Object.values(files).reduce((sum, value) => sum + value, 0);
}

function hitName(hit: RecallHit): string {
  return hit.source === "chat" ? hit.title || "Chat" : hit.path.split("/").pop() || hit.path;
}

/** Best Matches above the name and text results: each hit's name and place, where in it, and the excerpt. */
export function BestMatches({ matches, note, folderName, onOpen }: {
  matches: readonly BestMatch[];
  note: string | null;
  /** Names the Connected Folder of each hit; given only when more than one Connected Folder was searched. */
  folderName?: (connectedFolderId: string) => string;
  onOpen: (match: BestMatch) => void;
}) {
  const headingId = useId();
  if (!matches.length && !note) return null;
  return <section className="fm-best" aria-labelledby={headingId}>
    {matches.length ? <h2 className="fm-best-h" id={headingId}>Best Matches</h2> : null}
    {onlyWeakHits(matches.map((match) => match.hit)) ? <p className="fm-best-none" role="status">Nothing clearly matches. These are only possibly related.</p> : null}
    {matches.length ? <ul className="fm-best-list">
      {matches.map((match, index) => {
        const { hit } = match;
        const place = hit.source === "chat"
          ? ["Chat", ...(folderName ? [folderName(match.connectedFolderId)] : [])].join(" · ")
          : [...(folderName ? [folderName(match.connectedFolderId)] : []), ...parentPath(hit.path).split("/").filter(Boolean)].join(" › ");
        const location = recallLocationText(hit);
        const excerpt = readableLine(hit.excerpt);
        return <li key={`${match.connectedFolderId}\0${hit.source === "chat" ? `${hit.conversationId}\0${hit.messageId}` : hit.path}\0${index}`}>
          <button type="button" className="fm-best-hit" onClick={() => onOpen(match)}>
            <span className="fm-best-icon" aria-hidden="true">{hit.source === "chat" ? <Chat16Regular /> : <EntryIcon entry={{ name: hitName(hit), path: hit.path, kind: "file" }} />}</span>
            <span className="fm-best-text">
              <span className="fm-best-title">
                <span className="fm-best-name">{hitName(hit)}</span>
                {place ? <span className="fm-best-where">{place}</span> : null}
              </span>
              {location || !hit.fresh || isWeakHit(hit) ? <span className="fm-best-meta">
                {location ? <span>{location}</span> : null}
                {!hit.fresh ? <span className="fm-best-stale" title="This file has changed since it was indexed. Open it to see what it says now.">Changed since indexed</span> : null}
                {isWeakHit(hit) ? <span className="fm-best-weak" title={hit.reasons.includes("lexical") ? "Holds only some of the words, or ones common here: not clearly a match." : "Close in meaning, but not clearly a match."}>Possibly related</span> : null}
              </span> : null}
              {excerpt ? <span className="fm-best-excerpt">{excerpt}</span> : null}
            </span>
          </button>
        </li>;
      })}
    </ul> : null}
    {note ? <p className="fm-best-note" role="status">{note}</p> : null}
  </section>;
}

/** The reasons a file is not in the index, in the order Info lists them. */
const skippedReasons: ReadonlyArray<[keyof NonNullable<RecallCoverage["files"]>, (n: number) => string]> = [
  ["pending", (n) => `${count(n)} waiting to be indexed`],
  ["not-downloaded", (n) => `${count(n)} not downloaded`],
  ["too-large", (n) => `${count(n)} too large`],
  ["unsupported", (n) => `${count(n)} of a kind that can’t be read`],
  ["binary", (n) => `${count(n)} not text`],
  ["unreadable", (n) => `${count(n)} couldn’t be read`],
];

/** The text of Info's index row, and the reasons behind it; null while nothing is known. */
export function indexStatusText(status: Pick<RecallCoverage, "state" | "files" | "running" | "walk" | "chatMessages" | "chatsComplete" | "partlyIndexed" | "stoppedTheApp"> & Partial<Pick<RecallCoverage, "indexUnreadable" | "pdfsNotRead" | "pdfReader" | "ranking" | "embedder" | "lexicalOnlyReason" | "embedderUnavailableReason" | "embedderRequirement" | "chunks">> & { embedderMode?: "gpu" | "cpu" }): { summary: string; reasons: string[] } | null {
  const reasons: string[] = [];
  if (status.files) {
    const stopped = status.stoppedTheApp ?? 0;
    const pdfs = pdfNotReadReasons.filter((reason) => status.pdfsNotRead?.[reason]);
    const pdfsNotRead = pdfs.reduce((sum, reason) => sum + status.pdfsNotRead![reason]!, 0);
    for (const [key, say] of skippedReasons) {
      // Files with two unfinished reads, and PDFs not read, are said apart, below.
      const value = key === "unreadable" ? status.files[key] - stopped - pdfsNotRead : status.files[key];
      if (value > 0) reasons.push(say(value));
    }
    if (stopped > 0) reasons.push(`${count(stopped)} ${stopped === 1 ? "file was" : "files were"} being read when AmpleFile stopped`);
    for (const reason of pdfs) reasons.push(pdfNotReadText(reason, status.pdfsNotRead![reason]!));
    if (status.pdfReader === "unavailable") reasons.push(pdfReaderUnavailableText);
    if (status.partlyIndexed) reasons.push(`${count(status.partlyIndexed)} indexed only in part (too long, or with pages that could not be read)`);
    if (status.walk?.excluded.unreadable) reasons.push("Some items or their indexing rules couldn’t be read");
    if (status.walk?.stoppedBy) reasons.push("The folder is larger than the index reads, so some files were not seen");
  }
  if (status.chatsComplete === false) reasons.push(partialChatCoverageWords);
  if (status.chatMessages) reasons.push(`${count(status.chatMessages)} Chat ${status.chatMessages === 1 ? "message" : "messages"} indexed`);
  // Which model ranks by meaning, or why nothing does.
  const model = describeEmbedder(status.embedder);
  if (status.lexicalOnlyReason === "embedder-unavailable") {
    const why = describeEmbedderUnavailable(status.embedderUnavailableReason, status.embedderRequirement);
    reasons.push(`Ranked by words only: ${why}`);
  } else if (status.ranking === "lexical" && status.chunks?.embeddable === 0) {
    reasons.push("Ranked by words only");
  } else if (model && status.ranking === "hybrid") {
    reasons.push(`Ranked by words and meaning with the ${model}${status.embedderMode === "gpu" ? ", on the graphics processor" : status.embedderMode === "cpu" ? ", on the processor" : ""}`);
  }
  const withoutVector = status.chunks?.withoutVector ?? 0;
  if (withoutVector > 0) reasons.push(`${count(withoutVector)} ${withoutVector === 1 ? "passage" : "passages"} ranked by words only`);
  if (status.state === "not-indexed" || !status.files) {
    return { summary: status.running ? "Indexing…" : status.indexUnreadable ? "Index unavailable" : "Not indexed yet", reasons: status.lexicalOnlyReason === "embedder-unavailable" ? reasons : [] };
  }
  const total = filesTotal(status.files);
  const indexed = status.files.indexed;
  if (!total) return { summary: status.running ? "Indexing…" : status.walk?.complete === false ? "0 files indexed" : "No files to index", reasons };
  const counts = `${count(indexed)} of ${count(total)} ${total === 1 ? "file" : "files"} indexed`;
  return { summary: status.running ? `Indexing… ${counts}` : counts, reasons };
}

const pollMs = 1200;

function phaseText(s: ConnectedFolderIndexStatus) {
  if (s.mode === "off") return "Smart Search Is Off for This Folder";
  if (s.pausedFor === "battery") return "Paused to Save Battery";
  if (s.pausedFor === "person" || s.mode === "paused") return "Paused";
  if (s.stoppedFor === "reserved" && !s.running) return "Waiting for This Folder to Finish Another Task";
  if (s.queued) return "Waiting for Another Folder to Finish";
  if (s.running) {
    if (s.phase === "checking") return "Checking for Changes";
    if (s.phase === "chats") return "Reading Chats";
    if (s.phase === "meaning" || s.files && !s.files.pending) return "Getting Ready for Smart Search";
    return "Reading Files";
  }
  if (s.scheduled || s.state === "not-indexed" && !s.indexUnreadable) return "Waiting to Start";
  if (s.indexUnreadable) return "Search Couldn’t Open";
  if (s.pdfReader === "unavailable" && s.files?.pending) return "Reopen AmpleFile to Read the Remaining Files";
  if (s.files?.pending) return "Some Files Are Waiting";
  if (s.watchUnavailable) return "Folder Changes Couldn’t Be Watched";
  return "Search Is Up to Date";
}

const issueWords: Record<string, string> = {
  "not-downloaded": "Download to this computer", "too-large": "Too large to read", unsupported: "File type can’t be read",
  partial: "Only part of this file is searchable", binary: "No readable text", empty: "No text found", damaged: "Couldn’t read this file", locked: "Needs a password",
  "timed-out": "Took too long to read", "reader-ended": "Couldn’t finish reading", unreadable: "Couldn’t open this file",
  "read-failed": "Couldn’t open this file",
};
type FileIssues = { total: number; reasons?: Record<string, number>; rows: Array<{path: string; reason: string}> };

export function IndexStatusRow({ connectedFolderId, fixtureMode, fixtureStatus = null, customize = false, onShow }: {
  connectedFolderId: string; fixtureMode: boolean; fixtureStatus?: ConnectedFolderIndexStatus | null;
  customize?: boolean; onShow?: (path: string) => void;
}) {
  const [loaded, setLoaded] = useState<ConnectedFolderIndexStatus | null>(null);
  const [open, setOpen] = useState(false);
  const [filesOpen, setFilesOpen] = useState(false);
  const [offset, setOffset] = useState(0);
  const [issues, setIssues] = useState<FileIssues | null>(null);
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  const [revision, setRevision] = useState(0);
  const listId = useId();
  const status = loaded?.connectedFolderId === connectedFolderId ? loaded : fixtureMode ? fixtureStatus : null;
  const endpoint = `/api/connected-folders/${encodeURIComponent(connectedFolderId)}/index`;
  useEffect(() => { setOpen(false); setFilesOpen(false); setOffset(0); setFailure(""); }, [connectedFolderId]);
  useEffect(() => {
    if (fixtureMode) return;
    let request: AbortController | undefined;
    let timer: number | undefined;
    const read = () => {
      window.clearTimeout(timer);
      request?.abort();
      const controller = request = new AbortController();
      void api<{ index: ConnectedFolderIndexStatus }>(endpoint, { signal: controller.signal })
        .then(({ index }) => {
          if (controller.signal.aborted) return;
          setLoaded(index);
          if (index?.running && !index.queued) timer = window.setTimeout(read, pollMs);
        }).catch(() => undefined);
    };
    read();
    const unsubscribe = subscribeControlEvents((hint, id) => {
      if ((hint === "index-started" && id === connectedFolderId) || hint === "index-setting" || hint === "reset") read();
    });
    return () => { unsubscribe(); request?.abort(); window.clearTimeout(timer); };
  }, [endpoint, connectedFolderId, fixtureMode, revision]);
  useEffect(() => {
    setIssues(null);
    if (!open || fixtureMode) return;
    const controller = new AbortController();
    void api<FileIssues>(endpoint + "/files?offset=" + offset, { signal: controller.signal }).then(result => {
      if (!controller.signal.aborted && Array.isArray(result?.rows)) setIssues(result);
    }).catch(() => undefined);
    return () => controller.abort();
  }, [open, fixtureMode, endpoint, offset, status?.lastSyncAt]);

  if (!status || status.disabledReason && status.mode !== "off") return null;
  const current = status;
  async function change(update: {mode?: "on" | "paused" | "off"; pictures?: boolean}) {
    setBusy(true); setFailure("");
    try {
      if (fixtureMode) setLoaded({ ...current, ...update, pausedFor: update.mode === "paused" ? "person" : undefined, running: false });
      else { const result = await api<{index: ConnectedFolderIndexStatus}>(endpoint, { method: "PUT", body: update }); setLoaded(result.index); setRevision(n => n + 1); }
    } catch (error) { setFailure(errorText(error)); }
    finally { setBusy(false); }
  }
  const phase = phaseText(status);
  const files = status.files;
  const total = files ? filesTotal(files) : 0;
  const active = status.running && !status.queued && !status.pausedFor && status.mode !== "off";
  const progress = status.progress ?? (files?.pending && !status.phase ? { done: total - files.pending, total } : undefined);
  const elapsed = progress?.secondsLeft;
  const estimate = elapsed === undefined ? null : elapsed < 60 ? "Less Than a Minute Left" : elapsed === 60 ? "About a Minute Left" : `About ${count(Math.ceil(elapsed / 60))} Minutes Left`;
  const reasons = Object.entries(issues?.reasons ?? {}).map(([key, value]) => `${count(value)} · ${issueWords[key] ?? "Couldn’t read this file"}`);
  const attention = issues?.total ?? (files ? total - files.indexed - files.pending : 0);
  const skipped = attention - (issues?.reasons?.partial ?? 0);
  const off = status.mode === "off";
  const paused = status.mode === "paused" || status.pausedFor === "person";
  const reason = indexStatusText(status);
  return <section className="fm-sec fm-index" aria-label="Smart Search">
    <div className="fm-card smart-search-card">
      <div className="fm-index-row">
        <span className="fm-index-text" role="status">{phase}</span>
        {status.indexUnreadable || status.watchUnavailable ? <button className="fm-btn is-small" disabled={busy} onClick={() => void change({mode: "on"})}>Try Again</button> : off || paused ? <button className="fm-btn is-small" disabled={busy} onClick={() => void change({mode: "on"})}>{off ? "Turn On" : "Resume"}</button> :
          active || status.queued || status.scheduled ? <button className="fm-btn is-small" disabled={busy} onClick={() => void change({mode: "paused"})}>Pause</button> : null}
        {!off && <button className="fm-text-button" aria-controls={listId} aria-expanded={open} onClick={() => setOpen(!open)}>{open ? "Hide Details" : "Details"}</button>}
      </div>
      {active && <div className="smart-search-progress">
        <progress aria-label={phase} max={progress?.total || 1} value={progress && progress.total > progress.done ? progress.done : undefined} />
        <div>{phase === "Reading Files" && progress ? <span>{count(progress.done)} of {count(progress.total)}</span> : null}{estimate && phase === "Getting Ready for Smart Search" && <span>{estimate}</span>}</div>
      </div>}
      {open && !off && <div id={listId} className="smart-search-details">
        {files && <p>{count(Math.max(0, total - skipped - files.pending))} of {count(total)} {total === 1 ? "file is" : "files are"} searchable.</p>}
        {attention > 0 && <p>{count(attention)} {attention === 1 ? "file needs" : "files need"} attention. {reasons.join(". ")} <button className="fm-text-button" onClick={() => setFilesOpen(!filesOpen)}>{filesOpen ? "Hide Files" : "Show Files"}</button></p>}
        {filesOpen && issues && <div><ul className="smart-search-files">{issues.rows.map(file => <li key={file.path}>{onShow ? <button className="fm-text-button" onClick={() => onShow(file.path)}>{file.path}</button> : <span>{file.path}</span>}<small>{issueWords[file.reason] ?? "Couldn’t read this file"}</small></li>)}</ul>
          {offset > 0 && <button onClick={() => setOffset(Math.max(0, offset - 50))}>Previous Files</button>}
          {offset + 50 < issues.total && <button onClick={() => setOffset(offset + 50)}>More Files</button>}</div>}
        {reason?.reasons.length ? <details><summary>Technical Details</summary><ul className="fm-index-reasons">{reason.reasons.map(line => <li key={line}>{line}</li>)}</ul></details> : null}
        {!customize && <button className="fm-text-button" disabled={busy} onClick={() => void change({mode: "off"})}>{active || paused || status.queued ? "Stop" : "Turn Off"}</button>}
      </div>}
      {customize && !off && <div className="smart-search-options">
        <label><input type="checkbox" checked={status.pictures !== false} disabled={busy} onChange={event => void change({pictures: event.target.checked})} /> Read Text in Pictures and Scans</label>
        <button className="fm-text-button" disabled={busy} onClick={() => void change({mode: "off"})}>Turn Off</button>
      </div>}
      {failure && <p role="alert">{failure}</p>}
    </div>
  </section>;
}

const settleMs = 300;
const relatedLimit = 5;

/** The files that read most like the selected one, from the index; hidden when there are none. */
export function RelatedFiles({ connectedFolderId, path, fixtureMode, fixtureRelated, onShow }: {
  connectedFolderId: string;
  path: string;
  fixtureMode: boolean;
  fixtureRelated?: Record<string, RecallFileHit[]>;
  onShow: (path: string) => void;
}) {
  const [loaded, setLoaded] = useState<{ key: string; hits: RecallFileHit[] } | null>(null);
  const key = `${connectedFolderId}\0${path}`;
  useEffect(() => {
    // Fetched once the selection settles, not on every arrow-key move.
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      const done = (hits: RecallHit[]) => {
        if (controller.signal.aborted) return;
        const seen = new Set([path]);
        const files = hits.flatMap((hit) => hit.source === "file" && !seen.has(hit.path) ? (seen.add(hit.path), [hit]) : []);
        setLoaded({ key, hits: files.slice(0, relatedLimit) });
      };
      if (fixtureMode) { done(fixtureRelated?.[path] ?? []); return; }
      void api<{ ranked?: RecallResult }>(`/api/connected-folders/${encodeURIComponent(connectedFolderId)}/search?similarTo=${encodeURIComponent(path)}&rankedScope=files&rankedLimit=${relatedLimit + 3}`, { signal: controller.signal })
        .then((result) => done(result.ranked?.hits ?? []))
        .catch(() => { if (!controller.signal.aborted) setLoaded({ key, hits: [] }); });
    }, settleMs);
    return () => { controller.abort(); window.clearTimeout(timer); };
  }, [connectedFolderId, path, fixtureMode, fixtureRelated, key]);

  const hits = loaded?.key === key ? loaded.hits : [];
  if (!hits.length) return null;
  return <section className="fm-sec fm-related" aria-label="Related">
    <h2 className="fm-sec-h">Related</h2>
    <div className="fm-card">
      {hits.map((hit) => {
        const dir = parentPath(hit.path);
        return <button type="button" className="fm-crow fm-related-row" key={hit.path} title={hit.path} onClick={() => onShow(hit.path)}>
          <span className="fm-related-icon" aria-hidden="true"><EntryIcon entry={{ name: hitName(hit), path: hit.path, kind: "file" }} /></span>
          <span className="fm-crow-t">
            <span>{hitName(hit)}</span>
            {dir ? <span className="fm-crow-s">{dir.split("/").join(" › ")}</span> : null}
          </span>
        </button>;
      })}
    </div>
  </section>;
}
