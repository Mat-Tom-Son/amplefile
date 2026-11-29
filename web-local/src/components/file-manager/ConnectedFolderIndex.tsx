import { useEffect, useId, useState } from "react";
import { Chat16Regular } from "@fluentui/react-icons";

import { api } from "../../lib/api";
import type { ConnectedFolderIndexStatus } from "../../../../src/local/index/indexer";
import { describeEmbedder, describeEmbedderUnavailable } from "../../../../src/local/index/embedder-words";
import { isWeakHit, onlyWeakHits } from "../../../../src/local/index/hit-order";
import type { RecallCoverage, RecallFileHit, RecallHit, RecallResult } from "../../../../src/local/index/recall";
import { EntryIcon } from "./FileEntries";
import { parentPath } from "./file-manager-model";
import { readableLine } from "./useFileManagerSearch";
import "./file-manager-index.css";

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

/** A hit's place in its source in plain words: "Page 3", "Lines 12–18", a sheet, a heading; "Read from an image" for recognized text. */
export function recallLocationText(hit: Pick<RecallHit, "location">): string {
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
  // Recognized text can be misread: the hit says where it came from.
  const recognized = location.recognized ? (place ? "read from an image" : "Read from an image") : "";
  return [place, heading, recognized].filter(Boolean).join(" · ");
}

/** The coverage of every folder a search asked, as the one quiet line under Best Matches; null when nothing needs saying. */
export function rankedNoteText(coverages: readonly RecallCoverage[]): string | null {
  // A folder ranked by words only, with nothing left to read, needs no note.
  if (!coverages.length || coverages.every((coverage) => (coverage.complete || coverage.state === "words-only") && !coverage.running)) return null;
  const known = coverages.every((coverage) => coverage.files);
  const total = known ? coverages.reduce((sum, coverage) => sum + filesTotal(coverage.files!), 0) : 0;
  const indexed = known ? coverages.reduce((sum, coverage) => sum + coverage.files!.indexed, 0) : 0;
  const catchingUp = coverages.some((coverage) => coverage.running || coverage.state === "not-indexed" || (coverage.files?.pending ?? 0) > 0);
  if (!catchingUp) return "Not every file is in the index, so results may be incomplete.";
  return known && total > 0 ? `Still indexing (${count(indexed)} of ${count(total)} files); results may be incomplete.` : "Still indexing; results may be incomplete.";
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
type IndexStatusInput = Pick<RecallCoverage, "state" | "files" | "running" | "walk" | "chatMessages" | "partlyIndexed" | "stoppedTheApp"> & Partial<Pick<RecallCoverage, "ranking" | "embedder" | "lexicalOnlyReason" | "embedderUnavailableReason" | "embedderRequirement" | "chunks" | "stoppedTheReader" | "recognition" | "readerCopyProblem">> & { embedderMode?: "gpu" | "cpu"; recognitionNotWorking?: string };

/**
 * Info's index row, and its Details. Large PDFs read from a copy in
 * AmpleFile's data folder that are waiting for room to make one are said in
 * the row itself, where a person sees it without opening Details.
 */
export function indexStatusText(status: IndexStatusInput): { summary: string; reasons: string[] } | null {
  let text = indexStatusRow(status);
  if (!text) return text;
  // Reading pictures and scans is not working at all: said in the row, with why in Details.
  if (status.recognitionNotWorking) {
    text = { summary: `${text.summary} · Reading pictures and scans is not working`, reasons: [`Reading pictures and scans is not working: ${status.recognitionNotWorking}. AmpleFile tries again later; nothing is held against the files.`, ...text.reasons] };
  }
  if (!status.readerCopyProblem) return text;
  const waiting = status.readerCopyProblem === "disk-full" ? "Large PDFs are waiting for disk space" : "Large PDFs are waiting: AmpleFile's data folder cannot be written";
  return { summary: `${text.summary} · ${waiting}`, reasons: [waiting, ...text.reasons] };
}

function indexStatusRow(status: IndexStatusInput): { summary: string; reasons: string[] } | null {
  const reasons: string[] = [];
  const recognition = status.recognition;
  if (status.files) {
    const stopped = status.stoppedTheApp ?? 0;
    const stoppedReader = status.stoppedTheReader ?? 0;
    const waitingFiles = recognition?.waitingFiles ?? 0;
    for (const [key, say] of skippedReasons) {
      // Unreadable files that stopped the app or the reader, and pictures
      // waiting for recognition, are said apart, below.
      const value = key === "unreadable" ? status.files[key] - stopped - stoppedReader : key === "pending" ? Math.max(0, status.files[key] - waitingFiles) : status.files[key];
      if (value > 0) reasons.push(say(value));
    }
    if (waitingFiles > 0) reasons.push(`${count(waitingFiles)} ${waitingFiles === 1 ? "picture or scan" : "pictures and scans"} waiting to be looked at for text (${count(recognition?.waitingPages ?? waitingFiles)} ${(recognition?.waitingPages ?? waitingFiles) === 1 ? "page" : "pages"})`);
    if (stopped > 0) reasons.push(`${count(stopped)} skipped because reading ${stopped === 1 ? "it" : "them"} stopped AmpleFile`);
    if (stoppedReader > 0) reasons.push(`${count(stoppedReader)} skipped because reading ${stoppedReader === 1 ? "it" : "them"} stopped the index reader`);
    if (recognition?.files) reasons.push(`${count(recognition.files)} ${recognition.files === 1 ? "file" : "files"} read from images (${count(recognition.pages)} ${recognition.pages === 1 ? "page" : "pages"})`);
    if (recognition?.withoutText) reasons.push(`${count(recognition.withoutText)} ${recognition.withoutText === 1 ? "picture or page" : "pictures and pages"} looked at with no clear text`);
    if (recognition?.skipped) reasons.push(`${count(recognition.skipped)} scanned ${recognition.skipped === 1 ? "page" : "pages"} not read${recognition.turnedOff ? " (reading pictures and scans is off)" : " (past the limit per file)"}`);
    if (recognition?.tooLarge) reasons.push(`${count(recognition.tooLarge)} scanned ${recognition.tooLarge === 1 ? "page" : "pages"} not read (a picture too large to read)`);
    if (recognition?.retryLater) reasons.push(`${count(recognition.retryLater)} ${recognition.retryLater === 1 ? "PDF" : "PDFs"} whose scanned pages failed, tried again later`);
    if (status.partlyIndexed) reasons.push(`${count(status.partlyIndexed)} indexed only in part (too long to read in full)`);
    if (status.walk && !status.walk.complete) reasons.push("The folder is larger than the index reads, so some files were not seen");
  }
  if (status.chatMessages) reasons.push(`${count(status.chatMessages)} Chat ${status.chatMessages === 1 ? "message" : "messages"} indexed`);
  // Which model ranks by meaning, or why nothing does.
  const model = describeEmbedder(status.embedder);
  if (status.lexicalOnlyReason === "embedder-unavailable") {
    const why = describeEmbedderUnavailable(status.embedderUnavailableReason, status.embedderRequirement);
    reasons.push(`Ranked by words only: ${why}`);
  } else if (model && status.ranking === "hybrid") {
    reasons.push(`Ranked by words and meaning with the ${model}${status.embedderMode === "gpu" ? ", on the graphics processor" : status.embedderMode === "cpu" ? ", on the processor" : ""}`);
    const withoutVector = status.chunks?.withoutVector ?? 0;
    if (withoutVector > 0) reasons.push(`${count(withoutVector)} ${withoutVector === 1 ? "passage" : "passages"} ranked by words only`);
  }
  if (status.state === "not-indexed" || !status.files) return { summary: status.running ? "Indexing…" : "Not indexed yet", reasons: [] };
  const total = filesTotal(status.files);
  const indexed = status.files.indexed;
  if (!total) return { summary: status.running ? "Indexing…" : "No files to index", reasons };
  const counts = `${count(indexed)} of ${count(total)} ${total === 1 ? "file" : "files"} indexed`;
  // While only recognition is left, the row follows it: pictures and pages
  // looked at (each counts whether or not it held text), and how many held text.
  const waitingPages = recognition?.waitingPages ?? 0;
  if (status.running && waitingPages > 0 && status.files.pending <= (recognition?.waitingFiles ?? 0)) {
    const looked = (recognition?.pages ?? 0) + (recognition?.withoutText ?? 0);
    return { summary: `Looking for text in pictures and scans… ${count(looked)} of ${count(looked + waitingPages)}, ${count(recognition?.pages ?? 0)} with text`, reasons };
  }
  return { summary: status.running ? `Indexing… ${counts}` : counts, reasons };
}

const pollMs = 3000;

/** Info's index row for a Connected Folder at its top level: how much of it the index holds, and why not the rest. */
export function IndexStatusRow({ connectedFolderId, fixtureMode, fixtureStatus = null }: {
  connectedFolderId: string;
  fixtureMode: boolean;
  fixtureStatus?: ConnectedFolderIndexStatus | null;
}) {
  const [loaded, setLoaded] = useState<{ id: string; status: ConnectedFolderIndexStatus } | null>(null);
  const [open, setOpen] = useState(false);
  const [pictures, setPictures] = useState<{ id: string; on: boolean } | null>(null);
  const listId = useId();
  const status = fixtureMode ? fixtureStatus : loaded?.id === connectedFolderId ? loaded.status : null;

  useEffect(() => { setOpen(false); }, [connectedFolderId]);
  useEffect(() => {
    if (fixtureMode) return;
    let cancelled = false;
    let timer: number | undefined;
    const read = () => {
      void api<{ index: ConnectedFolderIndexStatus }>(`/api/connected-folders/${encodeURIComponent(connectedFolderId)}/index`)
        .then(({ index }) => {
          if (cancelled) return;
          setLoaded({ id: connectedFolderId, status: index });
          // While a sync runs or is due the counts move; read again until it stops.
          if (index.running || index.scheduled) timer = window.setTimeout(read, pollMs);
        })
        .catch(() => undefined);
    };
    read();
    return () => { cancelled = true; window.clearTimeout(timer); };
  }, [connectedFolderId, fixtureMode]);

  if (!status) return null;
  const text = indexStatusText(status);
  if (!text) return null;
  const title = text.reasons.length ? text.reasons.join("\n") : undefined;
  // Off for the whole computer (Settings → Search), the folder's own setting shows off and cannot be changed here.
  const everywhere = status.readPicturesAndScansEverywhere !== false;
  const readsPictures = everywhere && (pictures?.id === connectedFolderId ? pictures.on : status.readPicturesAndScans !== false);
  // The folder's setting, taken at once; the row reads its status again.
  const setReadsPictures = (on: boolean) => {
    setPictures({ id: connectedFolderId, on });
    if (fixtureMode) return;
    void api<{ index: ConnectedFolderIndexStatus }>(`/api/connected-folders/${encodeURIComponent(connectedFolderId)}/index/settings`, { method: "PUT", body: { readPicturesAndScans: on } })
      .then(({ index }) => setLoaded({ id: connectedFolderId, status: index }))
      .catch(() => undefined);
  };
  return <section className="fm-sec fm-index" aria-label="Index">
    <div className="fm-card">
      <div className="fm-crow fm-index-row" title={title}>
        <span className="fm-crow-n fm-index-text" aria-live="polite">{text.summary}</span>
        {/* Details: the reasons, and the folder's setting for pictures and scans once it has been indexed. */}
        {text.reasons.length || status.files ? <button type="button" className="fm-text-button" aria-expanded={open} aria-controls={listId} onClick={() => setOpen(!open)}>{open ? "Hide Details" : "Details"}</button> : null}
      </div>
      {open && (text.reasons.length || status.files) ? <div id={listId}>
        {text.reasons.length ? <ul className="fm-index-reasons">{text.reasons.map((reason) => <li key={reason}>{reason}</li>)}</ul> : null}
        <label className="fm-index-option" title="Reads the text in pictures and in scanned PDF pages, on this computer, so search finds it. Off, they are skipped; text already read stays until a file changes.">
          <input type="checkbox" checked={readsPictures} disabled={!everywhere} onChange={(event) => setReadsPictures(event.currentTarget.checked)} />
          <span>Read Text in Pictures and Scans</span>
        </label>
        {everywhere ? null : <p className="fm-index-option-note">Off for every folder in Settings → Search.</p>}
      </div> : null}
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
      void api<{ ranked?: RecallResult }>(`/api/connected-folders/${encodeURIComponent(connectedFolderId)}/search?similarTo=${encodeURIComponent(path)}&rankedLimit=${relatedLimit + 3}`, { signal: controller.signal })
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
