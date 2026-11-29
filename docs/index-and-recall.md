# The index and ranked search

**Settings → Search → Search by Meaning and Recall** is on by default for this computer.
Turning it off stops pending and running index work, ends both helpers, and deletes all
Connected Folder indexes and the AmpleFile Agent’s Chat index, including SQLite sidecars.
Files, Chats, Roles, History, and ordinary search by name and file text stay available.
The window hides Best Matches, Related, and Info’s index row. Ranked CLI searches and
the recall tools explain that the setting is off. Turning it on rebuilds indexes as
their usual triggers occur. [See the Search setting](images/search-index-setting.png).

With the setting on, each Connected Folder has an index: a machine-local record of the text in its
files and Chats that answers a ranked search by words and by meaning. The
index lives in the folder's machine-local state, never in the folder, and is
rebuilt whenever it is missing or unreadable. Indexing and embedding happen
on this computer; nothing about the index is sent anywhere.

The live search ([the CLI guide](amplefile-agent-and-cli.md)) is unchanged and
still answers every search. Ranked search is additive: a ranked request gets
the live result and, beside it, the index's best matches.

Source: `src/local/index/` (`content-policy.ts`, `store.ts`, `extract.ts`,
`embedder.ts`, `index-worker.ts`, `index-worker-process.ts`,
`embedder-self-test.ts`, `indexer.ts`, `recall.ts`, `vector-cache.ts`).

## What is indexed

The index reads the same files Search and History agree on, built from their
own rules rather than a new set:

- always-hidden entries (`.amplefile/`, `.pi/`, and the rest of the built-in
  hidden set) and Office lock files are left out, as Search leaves them out;
- the folder's ignore rules apply, as in Files and Search;
- a nested registered Connected Folder is left out of its parent's index and
  keeps its own;
- symbolic links are never followed;
- the History capture policy's directory skips apply: version-control
  internals, installed dependencies, virtual environments, `CACHEDIR.TAG`
  caches, and directories a `.gitignore` excludes.

The walk is bounded like the Automation file observer: 50,000 files, 200,000
visited entries, and 64 levels. Coverage says which bound stopped it.

On macOS, a cloud placeholder (a file a sync service has not downloaded)
reports no blocks on disk with a non-zero size. A sparse or compressed file
can look the same, so the walk confirms each such file with the file system's
dataless flag (read with the system's `stat` command, since Node does not
expose it). The index never opens a placeholder and records it as
`not-downloaded`. Files are asked about in batches; when a batch fails (one
of them vanished), each is asked alone, and one whose flag still cannot be
read is treated as a placeholder for that pass.

Each file has one status: `indexed`, `pending`, `not-downloaded`, `binary`,
`too-large`, `unsupported`, or `unreadable`.

| Kind | How its text is read | Location in a hit |
|---|---|---|
| Plain text and Markdown | Search's binary check, then UTF-8 | line range; Markdown also its headings |
| Word (`.docx`, `.docm`, `.dotx`, `.dotm`) | the document's XML, read in-process | paragraph range and headings |
| Excel (`.xlsx`, `.xlsm`, `.xltx`, `.xltm`) | shared strings and sheet XML | sheet name and row range |
| PowerPoint (`.pptx`, `.pptm`, `.potx`, `.potm`) | each slide's XML | slide |
| PDF | PDF.js in the index reader, a process of its own that is handed the bytes AmpleFile read ([the PDF reader](#the-pdf-reader)) | page |
| Chat messages | the Connected Folder's Chat records | conversation, message, and part |

Office documents are read with a bounded ZIP reader inside AmpleFile; neither
LibreOffice nor the included Documents tool's libraries are involved. Their
XML is untrusted, so it is read with linear scans (an opening tag, then its
close; with no close the scan stops), and members are inflated one at a time
on the thread pool. A spreadsheet's sheet names come from the workbook's
relationships. Older Office formats, Pages,
Numbers, Keynote, pictures, audio, video, and archives are `unsupported`.
Text is chunked by paragraph into pieces of roughly 200 to 400 words, starting
a new piece at a Markdown heading and repeating a short closing paragraph at
the start of the next piece.

Only prose is ranked by meaning: Markdown, plain text (`.txt`, `.rst`, `.org`,
`.tex`, a file with no extension, and the like), Word, PowerPoint, PDF, and
Chat messages. Source code, configuration, structured data, any other text
file, and spreadsheets are indexed as `code` and ranked by words only; a
sentence embedding adds little there and would cost most of the indexing
time. Coverage counts them apart (`chunks.embeddable` is the prose part).

Bounds: 4 MiB for a text file, 32 MiB for an Office document, 64 MiB for a PDF, 16 MiB
for one member of an Office document and 32 MiB for all its members together,
1,000 members and 200,000 paragraphs, rows, or shared strings per document,
500 PDF pages and 16 Mi characters of a PDF's text, 2,000 chunks per file, and 8,000 characters per chunk. 2,000
chunks hold about 4 MiB of ordinary prose (measured: 4,146,000 of a 4 MiB
file's 4,194,239 characters), so the text bound decides, not the chunk bound;
only a file's first 400 chunks are embedded, which keeps embedding time and
index size where they were, and the rest is found by words. Text is
bounded by characters as well as words, wherever a small input could be
multiplied: 64 KiB per paragraph, 8,000 characters per shared string, per
spreadsheet cell, and per row, and no more text per file than its 2,000
chunks can hold. Plain text is chunked in steps that give the event loop
back every 8 ms (pathological 4 MiB files held it at most 22 ms). A 1 KB spreadsheet whose cells repeat one long shared string
therefore reads in a few milliseconds. A larger file is `too-large`. A file
cut at a bound, or one with a member, sheet, shared string, cell, or row cut
or skipped, is indexed and marked truncated, and coverage counts it in
`partlyIndexed`. A document scan yields to the event loop every 8 ms and
gives up after 5 seconds of its own work, recording the file `too-large`. One
document's whole reading, inflating included, stops after 10 seconds of wall
clock; that can be the machine (a starved event loop, sleep) rather than the
bytes, so it is a retry, not `too-large`. Measured, a 16 MiB
`document.xml` of unclosed tags reads in about 35 ms and one of 370,000
paragraphs in about 50 ms, without holding the event loop more than 18 ms.
Wanted ZIP members whose bytes overlap (one header, or one deflate stream,
behind several entries) make a document unreadable, and a member that
inflates past its bound is charged to the document's budget, so a run of
them ends at once.

A file is recorded once and not read again until it changes, unless what
failed was not its bytes: opening or reading the file failed in a way that
can pass (a permission or disk error, a PDF included), or an Office document
ran past its wall-clock limit. Such a file stays `pending` and is tried again
a minute later, then five minutes after that (the first pass after the app
starts tries a waiting one at once), before it is recorded `unreadable`
(reason `failed`). A file given up on this way is tried again on a slow
schedule that backs off with each failure: six hours, a day, then once a
week. Launches respect that schedule; they do not bring a slow retry forward.

An Office document's or a text file's read is marked in progress before it starts and settled when it ends, so a
read that never finished (the app stopped while reading the file: a crash, a
force quit, or power loss) is known at the next pass. Such a file is read at
most five times in all: three times, then once more on a later launch, and a
last time on a launch after that, never on two launches in a row after the
third and never on a timer. Then it is `unreadable` (reason
`stopped-the-app`) until its size or modification time changes, so a file
that stops the app can cost at most five launches at one path. The count
belongs to the path in this index: a renamed, moved, or copied file, or an
index that is rebuilt, starts a new count of five. Coverage counts these
files in `stoppedTheApp`,
and Info's Details and the `recall` tool say they were skipped because
reading them stopped AmpleFile. A read that was only stopped (a reservation,
a quit through AmpleFile) counts for nothing. A PDF is read in a process of
its own, so its reading cannot stop the app and none of this counts it; the
PDF reader's own rules follow. A pass schedules itself for the earliest retry
it left waiting.

### The PDF reader

A PDF's text is read by PDF.js in the index reader, a process of its own
started on demand: an Electron utility process in the app (its entry inside
`app.asar`, under the app's fuses), a forked Node child in tests and the
development API. It is apart from the embedding worker. AmpleFile reads the
PDF's bytes in one bounded read and hands them over; the reader opens no file
of the person's, draws nothing, and fetches nothing (PDF.js's fonts and
character maps come from its own package). It reads one PDF at a time, ends
after 30 seconds idle, and ends with the app, or by itself when the app is
gone: a thread of its own watches for that, so it ends even while PDF.js
holds its main thread. Its JavaScript heap is bounded at launch (1 GiB); a PDF that would take
more ends the reader.

The reader sends back only page text, whole numbers, and values from closed
lists, never a message, path, or error text; AmpleFile checks each answer
against the bounds, copies only the validated page strings, and writes every word shown. A request ends in exactly one
of four ways:

| Outcome | Cause | What is recorded |
|---|---|---|
| read | the reader's answer | the text, like any file's; pages PDF.js could not read leave it read in part (`partlyIndexed`) |
| not read: `too-large` | over 64 MiB (checked before reading) | status `too-large`, at once |
| not read: `damaged` | PDF.js cannot open it, or attempted every page and could read none | `unreadable`, at once |
| not read: `locked` | it needs a password | `unreadable`, at once |
| not read: `timed-out` | the request passed 60 seconds; the reader is ended | nothing the first time; `unreadable` the second time for the same bytes |
| not read: `reader-ended` | the reader ended mid-request, ran out of heap, or sent a malformed answer (any other shape, key, or value); it is ended | nothing the first time; `unreadable` the second time for the same bytes |
| stopped | an outside stop (a reservation, the app quitting); the reader is ended | nothing: the PDF stays pending |
| unavailable | the reader would not start | nothing: the PDF stays pending |

A failure belongs to the file's bytes and the reader's version. A
`timed-out` or `reader-ended` could be collateral, so the first one leaves
the PDF pending and its confirming try, in a fresh reader, happens on the
folder's next pass, whatever starts it; no pass is scheduled on a PDF's
account. A second records it. A recorded PDF is not handed to the reader again until its
content hash changes (a new modification time with the same bytes is hashed
and kept as it is) or the reader's version changes (`indexReaderVersion`,
bumped whenever the reader or PDF.js changes). There are no timed retries for
PDFs. The row keeps `reason`, `reader_version`, and `reader_tries` (0, 1, or
2).

Whether the reader works is learned at its start: it says it is ready once
PDF.js has loaded and the parent-watch thread is online. A start that fails is never a file's failure. Two starts
that fail in a row make the reader unavailable until AmpleFile is opened
again: PDFs stay pending and coverage says `pdfReader: "unavailable"`. After a
good start, every failure is the file's.

An index from before the reader (schema 7) is migrated in place: the two
columns are added and PDFs not indexed are read again. Nothing is rebuilt or
embedded again, and PDFs already indexed keep their text. A migration that
cannot finish (the database busy) is rolled back and the index left exactly
as it was; that pass ends, and a later one migrates it.

Known limit: a recorded PDF whose file then fails to open for a reason that
can pass (a permission or disk error) takes the older retry path, which
clears the recorded outcome. An unchanged PDF with a confirmed timeout can
therefore take two more reads, including the confirming try.

## Storage

One SQLite database per Connected Folder, at `index/index.sqlite` in its
machine-local state directory. Text is keyed by content hash: files and Chat
messages point at a SHA-256, and chunks, their full-text rows (FTS5, porter
and unicode61), and their vectors belong to that hash. Renaming, moving, or
duplicating a file costs nothing. Each chunk's text is stored once,
deflated; the full-text index is contentless and keeps no copy. Each embedded
chunk has one vector, stored under the embedder's id (so another embedder
re-embeds lazily) as 8-bit integers with one scale: 390 bytes for the model's
384 dimensions. A chunk the embedder saw but gave no vector is recorded with
none, so it is not offered again. A database of schema 7 is migrated in place
([the PDF reader](#the-pdf-reader)); one of another schema version (the
current one is 8), or a populated database without a schema version, or a file SQLite identifies
as corrupt or not a database, is deleted and rebuilt, so
vectors of an older scheme (the macOS embedder's sign bits) are never mixed
with new ones. Other open failures leave the index in place.

Measured on this repository's 28 Markdown documents (0.67 MB of text), the
index is 1.14 MB; on 842 files of its docs, source, and tests (12.5 MB, most
of it code), 11 MB.

Disconnecting, unregistering, or deleting a Connected Folder deletes its
index first, so it is neither left behind nor carried into Recently Deleted.

## The embedder

The index embeds with **IBM Granite Embedding 107M Multilingual**
(`granite-embedding-107m-multilingual`, Apache-2.0; the Q8_0 GGUF conversion
by bartowski; 384 dimensions, 512 tokens, no prefixes), run with llama.cpp
through `node-llama-cpp` 3.22.4, pinned exactly: on 3.22.2 and 3.22.3 this
model loads and returns vectors that are silently wrong. Its embedder id is
`llama-granite-embedding-107m-multilingual-q8_0`. The model and the index's
code are the same on every platform; the prebuilt binaries are not, and each
platform's can need a minimum system (below).

**The model ships with the app.** `npm run desktop:index-model` (part of
`desktop:prepare`) fetches it once from its pinned URL into the ignored
`out/index-model/`, checks it against the SHA-256 and size pinned in
`src/shared/index-embedding-model.json`, and fails the build on a mismatch or
a failed fetch; `--source <file>` copies a local copy instead and checks it the
same way. The packaged app carries it in `Contents/Resources/index-model/`,
outside `app.asar`, with its licence and attribution and the licences of the
code in llama.cpp's binaries (`licenses/`). Development and tests read it from
`out/index-model/` (or `AMPLEFILE_INDEX_MODEL`) and work without it: the test
runner turns embedding off, and the tests use a fake worker; the few that use
the real model run only when it is there ([Development](development.md#verification)).

**The system it needs.** `src/shared/index-runtime.json` records, beside the
pinned node-llama-cpp version, the oldest system each platform's prebuilt
binaries declare; the build checks the record against the binaries it ships.
The Apple-silicon binaries need macOS 14.0. On an older system (AmpleFile
itself runs from macOS 12) the index never loads them: the embedder is
unavailable with the reason `system-too-old`, the index ranks by words, and
coverage carries `embedderRequirement` ("macOS 14.0 or later"), which the
`recall` tool, the CLI, and Info's Details say.

**It runs in a process of its own.** llama.cpp does not truncate input and
aborts the whole process past its context, so embedding never runs in the
host. The host starts an index worker on first use: an Electron utility
process in the app, whose entry is inside `app.asar` and runs under the app's
fuses, or a forked Node child in tests and the development API
(`index-worker-process.ts`). The worker checks the model against its
checksum (once per run of the app; later starts of the same file skip the
hash), loads the prebuilt llama.cpp binary only (it never compiles or
downloads anything), and lowers its own priority. Each text is tokenized as
plain text (a document that spells a special token is read as words) and cut
to the context less four tokens. It exits when the host's end of the channel
closes or its parent changes, so it never outlives the app; the host ends it
after a minute idle, which unloads the model, and when the app quits. A worker
told to stop has two seconds to exit before it is killed outright, and no new
worker starts until it has gone.

**GPU or CPU.** The worker holds about 0.9 GB on the CPU and 1.15 to 1.5 GB on
the GPU, where it embeds about three times faster. It uses the GPU only on a
computer with 16 GB of memory or more that is not running on battery (the
app asks at each worker start), and the CPU otherwise.
`AMPLEFILE_INDEX_EMBEDDER=cpu` keeps it on the CPU and `=gpu` on the GPU.
Threads are a small share of the computer, never all of it: one for up to
seven cores, two for eight, three for twelve, at most four.

**Every start is self-tested.** Before the host uses anything a new worker
makes, the worker embeds five fixed texts (short ones in English, German, and
Russian, a hand-written paragraph of 358 tokens, and one of 505 tokens, the
whole context but for the worker's margin) and the host compares them with
reference vectors stored in `embedder-self-test.ts`; each must exceed cosine
0.999. The GPU and the CPU agree with the references at 0.99992 or better;
3.22.3 gave the short texts 0.74 to 0.81.
`npx tsx scripts/index-self-test-reference.ts [--reference <file.json>]`
checks the references against the runtime on both and, given vectors computed
elsewhere from IBM's release, against those. Wrong vectors on the GPU are
tried once more on the CPU, which then serves the rest of the run if it
passes (the status says so). Wrong vectors on the CPU are refused: no vector is
stored, and the index ranks by words and says why. A self-test that throws (a
GPU allocation, memory) is a failed start with a pause, not a verdict.

**Bounds and failures.** Requests to the worker carry at most four texts of at
most 8,000 characters, one request at a time, and a query's request goes ahead
of indexing requests waiting for the worker. An answer must hold, per text,
either the worker's explicit "no vector" (an empty text) or a finite, nonzero
vector of 384 values; anything else, a NaN from a GPU fault included, is a
malformed answer: nothing from it is stored and the worker is paused. A start
has two minutes (the first load of a new install compiles GPU shaders, about
10 seconds) and an indexing request 30 seconds.

A query never waits long: two seconds once the worker is up, five while it
starts. Past that, the search answers by words with `lexicalOnlyReason:
"embedder-not-ready"` and says that ranking by meaning was not ready in time;
the window's 300 ms deadline and follow-up work as before. A query is never
retried in a new worker. A late answer still starts the worker’s idle shutdown.

When an indexing request ends the worker (a native abort, a crash), hangs past
its deadline, or throws, its texts are tried one at a time in a new worker. A
text that ends it alone is struck: it waits for the next pass, and the chunks
behind it go on. Struck in a second, separate pass, it is recorded without a
vector (counted in coverage as `chunks.withoutVector`) and tried again on a
slow schedule (six hours, a day, then weekly), so nothing is final while the
text is the same; a chunk whose worker died for other reasons simply embeds
next time. Strikes are kept in the index (`embed_strikes`). One embedding
call stops after three texts that ended the worker and leaves the rest for
later; the indexer then takes its next batch from the other end of the
folder's queue, since bad text tends to sit together, so healthy text is
embedded in the same pass; after nine strikes with no vector between them
the folder waits for its next pass. A pass that ends with strikes and no
vector at all makes that folder wait before its next one: a minute, doubling
with each such pass to an hour, until any vector is made (`embedHoldPasses`
and `embedHoldUntil` in the index). The wait is the folder's own: nothing is
paused for it, no other folder's indexing and no query (a worker that fails on
every text fails its self-test when it starts again). A worker that fails to start or answers wrongly is
paused for 5 seconds, doubling to 5 minutes, for everyone. A stopped worker
has two seconds to exit before it is killed, and the wait for its exit is
itself bounded, so a lost exit never stops embedding. Three failed starts in a row, a missing runtime, a damaged model, or
a refused self-test hold embedding back for an hour, then six, then a day,
and it is then tried again within the same run. The last failure the worker
reported (bounded, never file content) is written to the app log and kept in
the index status as `embedderDetail`, beside `embedderMode` (`gpu` or `cpu`:
the worker's now, or the last one's), which Info's Details also say.

When embedding is unavailable, coverage reports `embedder: "none"`,
`lexicalOnlyReason: "embedder-unavailable"`, and `embedderUnavailableReason`:
`turned-off` (`AMPLEFILE_INDEX_EMBEDDER=none`, which the test runner sets),
`platform-unsupported` (node-llama-cpp has no prebuilt binary for this
platform at all, so nothing is tried), `system-too-old`, `model-missing`, `model-damaged` (it fails its checksum),
`no-runtime` (no prebuilt llama.cpp for this computer, or it would not load),
`self-test-failed`, or `paused`.

**Other platforms (open).** On Linux and Windows, node-llama-cpp tests a
prebuilt binary before loading it, in a child process (on Linux every
prebuilt binary, on Windows the GPU ones). In Electron it asks for
`utilityProcess`, which only the main process has; inside the index worker it
would fall back to forking `process.execPath`, the app's own helper, which
with `RunAsNode` off does not run Node. The test would fail and the binary be
refused (`no-runtime`). Those lanes need the test run from the main process
before the worker loads the binary, or a supported way to skip it (3.22.4 has
none) with the index worker's crash handling as the safety net. Their
minimum-system records are empty until those lanes read their binary formats.

**Quality and cost.** One vector per chunk, of the whole chunk up to 512
tokens. Measured through the real worker and the 8-bit storage on the test
sets the model was chosen with (`npx tsx scripts/index-quality-eval.ts --data
<folder>`; the sets are not checked in), mean reciprocal rank is 0.69 to 0.72
on 43 paraphrased questions over this repository's documentation, 0.92 on 60
questions in six languages (1.00 for English questions over other languages'
passages), and 0.97 on 40 personal-document questions; 8-bit storage matches
float storage there. Embedding takes about 5 ms per 300-word chunk on an
Apple-silicon GPU and 18 ms on four CPU threads; a warm query about 1 ms;
starting the worker about a second (ten the first time a new install compiles
its GPU shaders).

While the embedding runtime is unavailable, content awaiting another embedding attempt schedules no pass. The next ordinary trigger checks the runtime again.

## When the index updates

A sync walks metadata, compares size and modification time with the index,
hashes, extracts, and embeds what changed, and drops what is gone; then it
does the same for the folder's Chats. Only a complete walk drops anything: a
walk a bound or an unreadable directory cut short leaves what it did not see
in place, and a hit on it is checked against the disk when returned.
Embedding comes last, so words are searchable first (half a second for the
842-file folder above). A sync runs:

- when the folder is searched with ranked results: the window's search
  answers from the index as it is and asks for a sync in the background, so
  a keystroke never queues a walk of its own; the CLI's `--ranked` waits up
  to three seconds for a sync first;
- a moment after the folder is shown in a window;
- a few seconds after file changes reported by the window's existing folder
  watcher, leaving out changes the index never reads (AmpleFile's own support
  files other than Chat records, version-control internals, installed
  dependencies, Office lock files, and ignored paths);
- after a Worker turn settles;
- a few seconds after a ranked search returns a stale hit (debounced like a
  file change, so a stale hit seen on every keystroke asks for one pass);
- a few seconds after the folder's ignore rules change (that raises no file
  event of its own).

The indexer works on one Connected Folder at a time, in small steps that can
stop at any wait, and never holds a file open beyond one bounded read. While a
deletion, restore, Eject, or any other reservation is held on a Connected
Folder, it stops at its next step and tries again later. Eject also waits for
it to let go: with the folders reserved, it stops the indexer's work on them
and waits up to three seconds for a read in flight to finish before the drive
is unmounted. A read the drive never answers cannot be aborted, so after that
wait Eject refuses (409, "still reading … Try again once its drive answers"),
as it refuses when it cannot reach a folder's drive. Removing a Connected
Folder waits the same three seconds and then deletes the index anyway; the
stopped sync, if it ever wakes, sees that it was stopped and writes nothing.
The indexer reserves nothing, so it never makes another act refuse as busy.
Metadata is compared 2,000 rows to a transaction, a file's chunks are
written 250 to a transaction (its content row and its indexed mark go in only
with the last, so no reader sees part of a file; 40 files of 4 MiB held the
event loop at most 40 ms, against 138 ms in one transaction), the text of removed files
is dropped 100 contents to a transaction, and the vector scan of a ranked
search yields to the event loop every 12 ms, so neither indexing nor a query
holds the app's main thread for long (dropping 30,000 files' text at once
measured 1.8 s in all, with a rare full-text segment merge holding a slice
for up to 100 ms). After an incomplete walk, a row it did not
see is dropped when current rules exclude its path, or when a check finds it gone
(up to 5,000 unseen paths checked for disappearance per pass). Unreadable ignore
rules leave the walk incomplete. The index skips the affected subtree until its
rules can be read. Missing rule files supply no exclusions.

## Ranked results

While the model is loaded, a folder’s prose vectors are kept in memory between ranked searches as flat
arrays (8-bit values, a scale, and the chunk of each vector), reloaded only
when its vectors change, within 160 MiB for every folder together (about
420,000 vectors). Callers
asking at once share one load, which reads through its own handle and belongs
to none of them: a caller that gives up (a keystroke) stops only its own wait,
never the load a Worker's `recall` or another window is waiting on. Counts
over the whole index are kept until the index changes. When the worker exits, its in-memory vector cache is released.

`recallConnectedFolder(root, query, options)` takes a limit (at most 50), a
path prefix, kinds (`files`, `chats`), and `similarTo` (a file path, for that
file's neighbours). It merges the best FTS5 (bm25) matches and the best
semantic matches by reciprocal rank fusion, with a small boost for recent
files and messages. Each rank is weighted by the strength of its evidence,
measured the same way in every folder, so a caller can run it for several
Connected Folders and merge the hits: strong before weak, then by score
(`src/local/index/hit-order.ts`, which the search across folders, the
Workers' and the AmpleFile Agent's `recall`, and the window all use).

No cosine threshold separates relevant from unrelated text with this model:
unrelated pairs score 0.50 at the median and up to 0.74, while a two-word
query against a 300-word note holding one relevant sentence scores 0.48. So
meaning contributes its best 200 chunks above a sanity floor of 0.4, and the
fusion weighs each rank by its evidence:

- A semantic rank by how far the cosine stands above what unrelated text
  scores for the same query: the query's cosines to 32 fixed reference
  sentences on everyday subjects in fourteen languages
  (`embedderRankingReferenceTexts` in `embedder-calibration.ts`), in standard
  deviations. Where that baseline sits moves with the
  query (0.45 to 0.54 for most), so it is measured per query, not per folder:
  a hit's weight depends on the query and the hit alone, and a tiny folder's
  best noise no longer counts as much as another folder's answer. It counts
  nothing at one deviation and in full at four and a half; without reference
  vectors a prior stands in (0.50, spread 0.05).
- A lexical rank by the share of the query's words the chunk holds, each word
  weighted by how rare it is among the folder's chunks, matched by their first
  letters or less one final letter ("dogs" holds "dog", "Hunde" holds
  "Hund"). Words found in half the folder's chunks or more (at least three,
  in folders of eight chunks or more) are left out of the lexical query when
  it has other words: measured on the index itself, so "the", "für", or "の"
  drop out in any language without a word list.
- Each rank keeps a tenth of its weight however weak.

**Strong and weak.** Every hit carries `strength` and, when it matched by
meaning, its `cosine` (both additive in `--json` and the routes). A hit is
`strong` when:

- by meaning, its cosine stands 3.5 deviations or more above what unrelated
  text scores for the same query, measured against all 56 reference texts:
  the 32 ranking sentences and 24 more (`embedderStrengthReferenceTexts`):
  text that is not prose (a code line, a hash, numbers, identifiers, a list,
  a path, an emoji run, a URL, a log line) and prose in eight further
  languages. A query that is not prose sits far from prose alone, so against
  the ranking sentences an ordinary chunk stood out for it; against all of
  them it does not. They decide strength only and are kept out of the ranking
  weights, where they moved the order of ordinary queries;
- or by words, its text holds half or more of the query's weighted words and
  either at least one rare one, or all of them. A rare word has three
  characters or more (any length in a script other than plain letters and
  digits) and is found in no more than 2% of the folder's chunks, and at least
  in three. All of them means every query word of that length left after the
  common-word filter (all of the query's words when every one is common), each
  as a whole word give or take one final letter, close together: within a run
  of the query's length and three more words. So "lease" is strong on every
  lease in a folder of leases, and "the lease" too; `a`, `ok`, or `N/A`
  matched in a large folder is weak, and so is "select users" where a long
  note says "select" in one sentence and "users" in another.

All 56 are embedded once per run, after the first self-test and before the
first answer: about 0.08 seconds on the GPU and 0.07 on the CPU of an M-series
Mac, against a 5-second budget for a query while the worker starts.

`strong` is a ranking aid, not a verdict. Strong hits come first. Every weak
hit is labelled "possibly related" by the `recall` tools (`matched` ends in
"possibly related"), the CLI, and the window, and a result whose hits are all
weak says that nothing clearly matches: the tools and the CLI in their
coverage line or header, the window under the Best Matches heading. At most
four weak hits found by meaning alone are kept in any result, merged ones
included: nothing in them shows why they came up. Weak word matches are not
capped, everywhere alike: their excerpt shows the words they hold, and a
folder ranked by words alone has nothing else to show.

**A right answer can be marked possibly related.** The rules favour saying
too little over calling noise a clear match. Measured with the real model on
mixed folders (this repository's docs with passages in five languages, a
personal folder, folders in four languages), these kinds of query often get
their right answer, near the top, as a weak hit:

- A paraphrase that shares no word with its answer ("tooth doctor visit" for
  a dentist's appointment, "power bill" for the energy supplier's rate): one
  of seven such queries had a strong answer.
- A paraphrase close in meaning to one of the reference sentences ("bus to
  the airport", "choir rehearsal"): it raises its own baseline; one of seven.
- Short queries answered by meaning in long notes ("cake", "heating
  repair").
- A relevant one-sentence passage in a long note, against a query that shares
  no word with it. When four weak meaning-only hits rank above it, it is not
  returned at all.

**What can still come back strong with no answer.** Measured on the same
folders:

- A word match on a rare word, without being about the same thing:
  "insurance for the car" in a folder of notes about a dog that mention
  insurance once, "Okonkwo wedding" where only the client Okonkwo appears,
  "passport photos for the lease" on a passport note.
- A query that is not prose but has rare words in a folder of technical
  text, such as a URL (one of the 13 such queries tried).
- Any note that holds a query's every word together, however ordinary the
  words: that is a word match, not a judgement that the note is about the
  query.

None of 18 prose and other-language queries with no answer had a strong hit,
nor did the no-answer searches merged across all of these folders.

`tests/fixtures/index-eval/relevance.json` is a small hand-written set for
this: 30 documents, including three long notes that hide one relevant
sentence, 64 queries (one-word, keywords, questions, other languages, seven
paraphrases that share no word with their answer, a word found in five notes
alone and with "the", and 26 with no answer,
among them 13 that are not prose and 8 in other languages), and a second
folder with three searches across both.
`tests/connected-folder-relevance.test.ts` requires, with the real model, the
best relevant document in the top three for every query, every relevant
document returned except those marked as too faint to tell from unrelated
text (`mayBeWeak`), the paraphrases' answers in the top three with their
strength not asserted (`weakAnswer`), every note holding the common word
strong (`strongAnswer`), no strong hit for a query with no answer
except the ones marked `knownStrong` (expected failures, none now, kept as an
exact list so a change either way fails the test), and, across folders, the
owner's answer
first with the other folder's hits weak; and, with a stand-in embedder of
chosen cosines, the strength rules, the cap, and the merge order.
`npx tsx scripts/index-relevance-eval.ts` prints the numbers.

Each hit has its path (or conversation id, message id, title, and role), a
location, a bounded excerpt, a score, its reasons (`lexical`, `semantic`), the
content's SHA-256, when it was indexed (and for a file `modifiedAt`, its
modification time as indexed), and `fresh`. `fresh` is checked when
the hit is returned. Recall checks current ownership and file policy for the
named path and each duplicate. It drops excluded paths and paths whose eligibility
it cannot establish. Among eligible paths holding the same bytes, the
hit names a path that still matches when there is one, `duplicates` lists the
other paths that still match (up to eight paths checked per hit), and a path whose size or modification time no
longer matches is queued for re-indexing. If all checked paths are ineligible,
the hit is dropped. An eligible path with changed file metadata has `fresh: false`.
The source kinds, path restriction and current-Chat exclusion apply before the lexical and semantic candidate limits. Related requests files only.
Read the original before relying on or quoting an excerpt.

`coverage` reports counts by status, Chat messages, chunks with how many are
prose (`embeddable`), how many of those the embedder has seen (`embedded`),
and how many of those it gave no vector (`withoutVector`, found by words
only), which embedder ranked (`ranking` is `hybrid` or `lexical`, with
`lexicalOnlyReason`: `embedder-unavailable` with `embedderUnavailableReason`
(and `embedderRequirement` for `system-too-old`), `not-embedded-yet`,
`no-query-vector`, or `embedder-not-ready` when a query's vector took longer
than a search waits; a status read with no query reports what a query would
use now), the last sync, whether one is running, and what the
walk left out and which bound stopped it. A folder never indexed reports
`state: "not-indexed"` with null counts; unknown is never reported as zero.
`wordsComplete` is true when every indexable file and Chat has been read for
words, each as far as the per-file bounds allow, and the walk saw the whole
folder; `vectors` is `complete`, `partial`, or `none` (no embedder
available). `complete` needs both. Neither means every file was read in
full: `partlyIndexed` counts the indexed files cut at a per-file bound or
with PDF pages that could not be read, and
the `recall` tool ("Index up to date: … only in part"), the CLI's words, and
Info's Details say so. Nor does `vectors: "complete"` mean every chunk is
ranked by meaning: only a file's first 400 chunks are embedded, and
`partlyEmbedded` counts the prose files longer than that (the `recall` tool
says how many are ranked by meaning only in their first part). A folder with every word indexed and no embedder is
`state: "words-only"`, never `complete`. `pdfsNotRead` counts, by reason,
the PDFs the reader did not read (within `files.unreadable`; only reasons
with files appear), and `pdfReader: "unavailable"` is set while the reader
would not start; the `recall` tool, the CLI's words, and Info's Details name
both.

## Surfaces

- `GET /api/connected-folders/:id/search?ranked=1` adds `ranked` (`query`,
  `hits`, `coverage`) to the first page; every existing field keeps its
  meaning. `rankedLimit` (1–50) bounds the hits, and `rankedScope` (`all`, `files`, or `chats`; `scope` when absent) sets what the ranked part covers apart from the live search. `similarTo=<path>` returns
  only `{ similarTo, ranked }` with that file's neighbours. The ranked part
  has its own deadline of 300 ms from the request: past it, the live result
  is sent alone with `rankedPending: true`, so names and text never wait on
  the embedder. The ranked work keeps going and is kept for ten seconds;
  `rankedOnly=1` (with the same parameters) asks for the ranked half alone,
  joins that work rather than doing it again, and answers `{ ranked }` when
  it is done. The window does this once per folder and shows "Ranking…" in
  the Best Matches place meanwhile. `searchSession` (up to 64 letters,
  digits, `-` or `_`) names one caller's chain of searches: each window sends
  its own, and a request for a different query stops only that chain's
  previous ranked work, so two windows never stop each other's. Without it a
  folder has one shared chain, as before. At most eight chains are kept per
  folder, the oldest stopped first. A request given up on before it was
  answered stops its own work. Ranked work stopped by anything else is
  answered `rankedPending: true` (in a `rankedOnly` answer too), and the
  window asks again, up to four times. A ranked half answered by words
  because ranking by meaning was not ready in time (`embedder-not-ready`, the
  search model still starting) is not kept: the window keeps **Ranking…**
  and asks again after a second and a half, within the same tries, cancelled
  by a new query or Stop. A finished result is kept only for its follow-up: a
  fresh identical search is ranked again, with freshness checked again.
- `GET /api/connected-folders/:id/index` returns `{ index }`: the same
  coverage with `connectedFolderId`, `scheduled: true` while a sync is due
  but waiting out a debounce or retry pause (`running` covers one running or
  queued, with `queued: true` when the pass is only queued). Info refreshes on its folder’s pass-start event and polls only while the pass runs.
  The field `stoppedFor: "reserved"` identifies a pass stopped for a reservation. When the setting is off, coverage includes `disabledReason` with a plain-language explanation.
- `amplefile search --connected-folder <id> --query <text> --ranked [--json]`
  adds `ranked` the same way; `--limit` also caps the ranked hits (default
  10, at most 50). The words output lists **Best matches** first.
- `amplefile search --everywhere --ranked --query <text> [--scope …] [--limit <n>] [--json]`
  asks every Connected Folder's index at once (see Everywhere search below).

## Recall for Workers

Every Worker session has a Pi tool, `recall`, registered beside the
collaboration tools (source: `src/local/agent/recall-tool.ts`, hosted by
`src/local/api/recall.ts`). Its parameters are `query`, and optionally `path`
(relative to the Worker's Connected Folder), `kinds` (`files`, `chats`),
`limit` (default 8, at most 20), and `scope` (`folder`, the default, or
`tree`). The AmpleFile Agent has its own `recall`, described under
[Recall for the AmpleFile Agent](#recall-for-the-amplefile-agent); the
Worker's tool is unchanged.

It returns pointers, not content. Each hit gives a path relative to the
Worker's own Connected Folder (or a Chat's title, conversation id, message id,
and role), where inside it (lines, paragraphs, page, slide, sheet and rows,
part, headings), why it matched (words, meaning, or both), how old it is (the
file's modification date or the message's, with a relative age), `fresh`, a
short excerpt (at most 240 characters), and up to three other paths holding
the same bytes. One coverage line follows: how much is indexed, what is not
(still being read while a sync runs, otherwise waiting to be indexed; not
downloaded, a kind the index does not read, too large, unreadable), whether a
sync is catching up, how the hits were ranked, how many
hits changed since indexed, and, when there are no hits, that this does not
prove absence. A folder never indexed is said to be not indexed yet, never
empty. The whole result stays well under 16 KB.

The tool and the operations guide teach the same rules: use recall to find
where to look; read the original before relying on or quoting anything; a hit
with `fresh: false` changed since it was indexed, so read it again; coverage
says what is not indexed, so a missing hit means look again with grep or
search. A step in the Chat records the query as its detail.

**Tree scope.** `scope: "tree"` also asks the index of every Connected Folder
registered anywhere inside the Worker's own folder, at any depth. The hits of
every folder are merged (strong first, then by score), the best `limit` kept, and then grouped by
the folder that owns them, best group first, each with its id, name, path
relative to the Worker's folder, and Role purpose. A `path` narrows the search
to the folders that hold it or sit under it. A nested folder whose index was
never built is asked to index and listed under `notIndexed`, not counted as
empty; one already indexed answers from its index as it stands and is asked
for a sync shortly after, so a tree search never queues a pass per query.
Tree scope reads nested folders' files only, never their Workers' Chats.
Managed Git working copies are left out. A parent may read a file such a hit
names; changing it still goes to that folder's Worker with a handoff
([the collaboration contract](collaboration-contract.md#connected-folders-inside-connected-folders)).

**The read-only helper** gets `recall` too, in folder scope only, beside its
read, grep, find, and ls, and its prompt says to read the original before
citing anything it points at.

## Recall for the AmpleFile Agent

The AmpleFile Agent's session has a Pi tool named `recall` too (source:
`src/local/agent/amplefile-agent-recall-tool.ts`, hosted by
`src/local/api/recall.ts`). It has no folder of its own and no tree, so its
scopes read differently from a Worker's. Parameters: `query`, and optionally
`scope` (`everywhere`, the default; `connected-folder`; or `my-chats`),
`connectedFolder` (an id or a name, for `connected-folder`; given alone it
implies that scope), `kinds` (`files`, `chats`; not with `my-chats`), and
`limit` (default 8, at most 20).

- **`everywhere`** asks every registered Connected Folder's index, the same
  search as [everywhere search](#everywhere-search) below. Hits are grouped by
  Connected Folder, best group first, each with its `connectedFolder` id,
  `name`, `root` (the folder's absolute path), and `role` (its Role purpose,
  when it has one); a hit's path is relative to that folder's `root`. A folder
  never indexed is listed under `notIndexed` (at most 20 named), asked to
  index, and described as not indexed yet, never empty. Managed Git working
  copies are left out and counted. Each folder's Worker Chats are searched
  with its files, as in the command.
- **`connected-folder`** asks one folder by id or name, with the same shape and
  the same rules (a working copy named this way is still left out).
- **`my-chats`** searches the Agent's own earlier Chats and nothing else, leaving out the Chat in progress before the limit applies, so a long current Chat never hides an older one (the coverage line says so). `includeThisChat: true` also searches this Chat, for something from earlier in it that is no longer in view (after compaction), but never the request in progress: messages from the person's latest non-steering message on are left out. Hits
  name the Chat's title, conversation id, message id, role, and when it was
  written; the excerpt is a pointer, and the Chat can be read further with
  `amplefile agent result --conversation <id> --messages <n>`, which returns that Chat's last n messages (default 10) with a `total`; raise n to reach further back. A hit in a Worker's Chat from `everywhere` is read with `amplefile chat result --connected-folder <folder-id> --conversation <id> --messages <n>`, the same.

The result keeps the Worker tool's bounds (at most 20 hits, excerpts of at most
240 characters, at most 20 named folders) and its pointer shape. The coverage
line adds how many folders were asked; for `my-chats` it says how many
messages are indexed, whether the index is up to date or still catching up,
how hits were ranked, and that deleted Chats are not searched. It says "up to date" only while no sync of that index is running, queued, or due. The `connected-folder` and `everywhere` scopes have their own wording (how many folders were asked, a never-indexed folder to search again or ask its Worker, a named working copy to search through its source folder); the Worker's coverage wording is unchanged.

**The Agent's Chat index.** Its transcripts are machine-local, under the
application-data `management/` root. Their index is a scope with Chats and no
files: the same store, the same Chat sync, the same recall and coverage code as
a Connected Folder's index, in one fixed machine-local folder under the state
root (`state/amplefile-agent/index/index.sqlite`, beside the transcript cache,
not keyed by a hash of the state path, so a moved profile leaves nothing
orphaned; the old hashed folder of an earlier build is removed at startup when it holds only the transcript cache and the index, and left alone, with one log line, when it holds anything else), with the same schema-version
rule: another version, or an unreadable database, is deleted and rebuilt.
`IndexedConnectedFolder.chatsOnly` (always true for the Agent's scope id) skips
the file walk, so the Agent's working folder is never walked as if it were a
Connected Folder, nothing is read from it as a file, and nothing of the index is
written into any Connected Folder. Its coverage reports no files and a walk
that is complete, so `my-chats` is "complete" when every Chat is read.

The index is built on the first `my-chats` search (which brings it up to date,
waiting a moment, like a Worker's own folder). Once it exists it is synced at
startup, shortly after each Agent turn settles, and at each `my-chats` search.
Deleting an Agent Chat removes its messages, and the text only they held,
from the index as part of the delete (a direct delete of that conversation's
rows, in small steps), then asks for an immediate sync as a backstop;
restoring a Chat from Recently Deleted asks for an immediate sync, so a
restored Chat comes back. Both are best-effort and never fail the delete or
the restore (the removal re-reads which text is orphaned for each slice, with no await between that check and the drop). The check for "is there an index to sync" after an Agent turn is a file-existence test, not a database open. Purging a Chat from Recently Deleted at the end of its retention
touches no index: it left the index when it was deleted, and the startup sync
catches a Chat that left any other way.

No search returns a Chat whose transcript is gone, whatever the index still
holds: a Chat hit is checked against the transcript at return, a missing one
is dropped (not marked stale) and its folder is asked to sync again. This holds
for a Worker's recall and the window's Best Matches too, so a busy indexer or a
skipped sync never lets a deleted Chat's text out.
Recall also verifies the live message id and digest before releasing an excerpt. A query reuses its transcript read while the Chat list's file identity matches. Changed messages are dropped and queue a sync.

The AmpleFile Agent's instructions teach the tool as its own way to the
everywhere search and to its memory: use it first to find which Worker knows
about something, then hand the work there or read the original; use `my-chats`
to find what was said or decided earlier; a hit is a pointer, read before
relying on it; not indexed yet is not empty. The `amplefile search --everywhere
--ranked` command below is the same search for shell agents outside AmpleFile.
A step in the Agent's Chat reads "Recalled" and records the query as its
detail, as a Worker's does.

## Everywhere search

`amplefile search --everywhere --ranked --query <text> [--scope files|chats|all] [--limit <n>] [--json]`
asks every registered Connected Folder's index at once. It takes no
`--connected-folder`: it is the one search that names no Connected Folder. It
is the command form of the AmpleFile Agent's `recall` with scope `everywhere`,
for shell agents outside AmpleFile; the Agent itself uses the tool to find
which Worker knows about something, then hands the work there. The result is `{ everywhere: true, scope, query, ranked }`,
where `ranked` holds:

- `groups`: the Connected Folders holding the merged best hits (at most
  `--limit`, default 10, at most 50), best first, each with `connectedFolder`
  (`id`, `name`, `connectedFolderRoot`, and `rolePurpose` when it has a Role),
  its `hits` (paths relative to that folder), and its `coverage`;
- `notIndexed`: folders never indexed, now asked to index;
- `searched`, `withoutHits`, `failed` (indexes that could not be read this
  time), and `leftOut` (`workingCopies`, and `beyondLimit` past the bound of
  200 folders per search);
- `coverage`: whether everything asked was complete, folders by state, files
  by status summed, `ranking` (`hybrid`, `lexical`, or `mixed`), stale hits,
  and whether any sync is running.

Managed Git working copies are left out. `--everywhere` without `--ranked`,
with `--connected-folder`, with `--path`, or with `--cursor` is a usage error.
Its receipt is an ordinary `search` receipt that names no Connected Folder,
like the `agent`, `requests`, and `receipts` families; its detail is the scope
and `everywhere`, never the query.

## The window

The window shows three things from the index, all in a Connected Folder and
none in a Standard Folder or other folder (a plain folder has no index):

- **Best Matches in Search.** The window's Search asks its one search
  request for ranked results too (`ranked=1`, up to 8 hits; Chats are asked
  for unless the search is inside a subfolder), on the same debounce as the
  name and text search, so a keystroke never fetches twice. **Best Matches**
  sits above the name and text results, which are unchanged. Each hit shows
  the file's name and the folders above it (or the Chat's title, marked
  **Chat**), its place in plain words (**Page 3**, **Lines 12–18**,
  **Slide 4**, **Sheet “Budget”, rows 2–40**, a Markdown or document heading,
  **Part 2** of a long Chat message), and the excerpt with its Markdown marks
  left out. Opening a hit does what opening the same file does from the
  name and text results, or what opening the Chat does from History. Searching all
  Connected Folders merges the hits strong first, then by score, and names
  each hit's folder. A weak hit, by words or by meaning, is shown marked
  **Possibly related**; when every Best Match is weak, a line under the
  heading says **Nothing clearly matches. These are only possibly related.**
  A hit whose `fresh` is false is still shown, marked **Changed since
  indexed**. When coverage reports a running or scheduled sync, one quiet line says so (**Still indexing (1,204 of 1,260 files);
  results may be incomplete.**, with the counts only when every folder asked
  reports them). Before the first index, idle coverage says **Not indexed yet**; files waiting with no sync running are said to be waiting
  (**3 files are waiting to be indexed, so results may be incomplete.**);
  when a finished sync still left
  files out, the line says **Not every file is in the index, so results may
  be incomplete.** A complete index and a lexical-only ranking say nothing.
  A host that returns no `ranked` field leaves Search as it was.
- **The index row in Info.** At a Connected Folder's top level, below its
  Role, a quiet row reads **1,204 of 1,260 files indexed**, **Indexing…**
  (with the counts) while a sync runs, **Not indexed yet** before the first
  sync, or **No files to index**. **Details** (and hovering the row) list why
  files are not in the index: waiting, not downloaded, too large, of a kind
  that can't be read, not text, couldn't be read, a walk bound that left some
  unseen, and the indexed Chat messages. While a sync runs the row re-reads
  every few seconds; it shows nothing when the host does not answer, and an
  unknown count is never shown as zero.
  When unreadable rules leave a walk incomplete, Info shows how many files it indexed and explains the omission. [See the Info row](images/recall-unreadable-rules.png).
- **Related in Info.** With one file of a Connected Folder selected, Info
  lists up to five **Related** files from `similarTo`, never the file
  itself, each showing the file in the list when clicked. The window asks
  once the selection has settled (not on every arrow-key move) and shows
  nothing when there are none or the index has nothing for that file.

The preview at `/?fixture=connected-folder` shows sample Best Matches (search
for `quote`), index rows (a complete folder with skipped files, one still
indexing), and Related for `Kitchen refresh/ideas.md`.
