# The index and ranked search

Each Connected Folder has an index: a machine-local record of the text in its
files and Chats that answers a ranked search by words and by meaning. The
index lives in the folder's machine-local state, never in the folder, and is
rebuilt whenever it is missing or unreadable. Indexing, text recognition, and
embedding happen on this computer; nothing about the index is sent anywhere,
and nothing is fetched to make it.

The live search ([the CLI guide](amplefile-agent-and-cli.md)) is unchanged and
still answers every search. Ranked search is additive: a ranked request gets
the live result and, beside it, the index's best matches.

Source: `src/local/index/` (`content-policy.ts`, `store.ts`, `extract.ts`,
`embedder.ts`, `index-worker.ts`, `index-worker-process.ts`,
`embedder-self-test.ts`, `reader.ts`, `reader-process.ts`,
`reader-recognition-thread.ts`, `reader-bounds.ts`, `indexer.ts`, `recall.ts`,
`vector-cache.ts`).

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
| PDF | its text layer with PDF.js in the index reader process, handed the bytes AmpleFile read; then, as an addition, pages with little or no text layer by text recognition | page; recognized text is marked as read from an image |
| Pictures (`.png`, `.jpg`, `.jpeg`, `.jpe`, `.jfif`, `.gif`, `.webp`, `.bmp`, `.avif`) | text recognition in the index reader process | none; marked as read from an image |
| Chat messages | the Connected Folder's Chat records | conversation, message, and part |

Office documents are read with a bounded ZIP reader inside AmpleFile; neither
LibreOffice nor the included Documents tool's libraries are involved. Their
XML is untrusted, so it is read with linear scans (an opening tag, then its
close; with no close the scan stops), and members are inflated one at a time
on the thread pool. A spreadsheet's sheet names come from the workbook's
relationships. PDFs and pictures are read the same way on every platform
([Text in pictures and scans](#text-in-pictures-and-scans)). Older Office
formats, Pages, Numbers, Keynote, HEIC, TIFF, camera RAW, SVG, audio, video,
and archives are `unsupported`, and so are pictures when reading pictures and
scans is turned off (for the folder, or on this computer).
Text is chunked by paragraph into pieces of roughly 200 to 400 words, starting
a new piece at a Markdown heading and repeating a short closing paragraph at
the start of the next piece.

Only prose is ranked by meaning: Markdown, plain text (`.txt`, `.rst`, `.org`,
`.tex`, a file with no extension, and the like), Word, PowerPoint, PDF,
text recognized in pictures, and Chat messages. Source code, configuration, structured data, any other text
file, and spreadsheets are indexed as `code` and ranked by words only; a
sentence embedding adds little there and would cost most of the indexing
time. Coverage counts them apart (`chunks.embeddable` is the prose part).

Bounds: 4 MiB for a text file, 32 MiB for an Office document, 256 MiB for a
PDF, 64 MiB for a picture, 16 MiB
for one member of an Office document and 32 MiB for all its members together,
1,000 members and 200,000 paragraphs, rows, or shared strings per document,
500 PDF pages, 2,000 chunks per file, and 8,000 characters per chunk. 2,000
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
failed was not its bytes: the index reader failed for reasons of its own (it
timed out, could not start, or could not start recognition), the reader
process ended or stopped answering while it read the file, opening or reading the file
failed in a way that can pass (a permission or disk error), or the document
ran past its wall-clock limit. (A reader paused after failed starts tries
nothing: the file waits, untouched, and nothing counts against it.) Such a
file stays `pending` and is tried again
a minute later, then five minutes after that (the first pass after the app
starts tries a waiting one at once), before it is recorded `unreadable`
(reason `failed`, or `stopped-the-reader` when each try ended the reader
process). A file given up on this way is tried again on a slow
schedule that backs off with each failure: six hours, a day, then once a
week. Launches respect that schedule; they do not bring a slow retry forward,
and a slow retry is one try: one more failure gives the file up again. A file
whose reading ends the reader process costs a restart of that small process,
never the app or the embedder's loaded model, and is never tried again at
once; a PDF whose scanned pages do so keeps its text layer in the index while
they wait. Coverage counts the files given up on in `stoppedTheReader`, and
Info's Details, the `recall` tools, and the CLI say that reading them stopped
the index reader. A folder whose files end the reader three times in one pass
waits before it recognizes again: a minute, doubling with each such pass to
an hour.

A read is marked in progress before it starts and settled when it ends, so a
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
a quit through AmpleFile) counts for nothing. A PDF that PDF.js cannot read,
or a picture that does not decode, is `unreadable` at once, until it changes;
a picture claiming more pixels than the reader decodes, and a file that needs
more memory than the reader may use, are `too-large` until they change (a
PDF's scanned pages are read one at a time, across readers if need be, and
only a page that a fresh reader cannot hold is counted as not read for its
size, its text layer staying). A pass schedules itself for the earliest retry it left waiting.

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
none, so it is not offered again. A database of another schema version (the
current one is 8), or one SQLite cannot read, is deleted and rebuilt, so
vectors of an older scheme (the macOS embedder's sign bits) are never mixed
with new ones, and PDFs read by the earlier macOS helper and pictures recorded
as unsupported are read again. Files keep how many pages wait for
recognition; contents keep how many pages were read from an image, gave no
text, or were skipped.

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
retried in a new worker.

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

## Text in pictures and scans

Pictures, and PDF pages with little or no text layer, are read by text
recognition with [tesseract.js](https://github.com/naptha/tesseract.js) 7.0.0
(Tesseract's LSTM engine in WebAssembly), and PDF text with PDF.js, the same
on every platform. Both run in the **index reader**, a process of its own
(`reader-process.ts`), never in the host: PDF parsing, page rendering,
picture decoding, and recognition are untrusted input and heavy work. The host
starts the reader on first use with the same launcher as the index worker (an
Electron utility process in the app, whose entry is inside `app.asar`; a
forked Node child in tests and the development API), ends it after 30 seconds
idle and when the app quits. It is a separate process from the index worker:
a hostile PDF that ends the reader costs a restart of a small process, while
the worker keeps its loaded model, and the reader holds memory only while it
reads.

**What it is given.** A picture, and a PDF of up to 64 MiB: its bytes, from one
bounded read the host closes at once, hashed in slices with a turn of its event
loop between them, so it needs no disk space. A larger PDF (up to 256 MiB): a
private copy, made for one read and removed when that read ends. For each read
of such a PDF (its text layer, or one turn of recognition) the host copies the
file a megabyte at a time, with a turn of its event loop after each and
hashing as it goes, into a file of its own, closes its handle on the person's
file, and hands the reader the copy's path; the reader reads the copy. So the
host never holds a large PDF in its memory or sends it by message, a reader
started partway through a file is given the path again, and the reader never
opens a file in a Connected Folder: Eject, a deletion, or a disconnect never
waits on it. The index reads one file at a time with one reader, so at most one
copy exists. A large scan is copied again for each turn of its recognition (a
66-page, 246 MB scan read in five turns wrote 1.23 GB of copies, one at a time,
each in about 0.35 seconds). A copy's bytes are checked against the content its
text was read from; a file that changed in between is read again from its text
layer. Copies are in a folder of this process's own (named for its process and
the time it started) under `index-reader-copies/` in the app's state folder
(only the person can open it; each copy is readable only by them); the host
writes only into real folders it owns, never through a link. The reader is told
that folder once, when it starts, resolves it the first time it reads from it,
and reads only a plain, singly linked file named `<uuid>.pdf` directly inside
it: a path elsewhere, a link, or a file with another name for it is refused,
and a refusal or a copy gone missing is the host's to make again, not the
file's fault. The folder is removed when the index closes, when the process
exits, and when it is ended by SIGTERM, SIGINT, or SIGHUP (the signal then
does what it did before); a forced kill, a crash, or a power loss leaves it
until the next start, which removes the folders of processes that are gone
and never a live one's. A copy that cannot be written (it would leave less
than 256 MB free, the disk is full, or the state folder cannot be written) is
not the file's fault either: that PDF is not read and nothing counts against
it; the folder's large PDFs wait (a minute, doubling to an hour, counted once a
pass and for that folder only) while its pictures and smaller PDFs are read as
ever, and Info's index row says **Large PDFs are waiting for disk space**. A
stop (a reservation such as Eject, a deletion, the app quitting, a setting
changing) ends the reader at once. It runs at the lowest scheduling priority.
Measured on a 246 MB, 66-page scan, through the index's own functions: the
host grew by 5 MB at most (it had grown to 593 MB reading the text layer and
845 MB recognizing, when it read the whole file), the longest pause of its
event loop was 4 ms (74 to 84 ms before), and a reader replaced partway
through the file cost the host nothing more. A 62 MiB, 40-page scan sent by its bytes took the host from 97 MB to
225 MB reading the text layer and 288 MB recognizing (the bytes, and their
copy in the message), with pauses of 5 ms at most, a reader replaced partway
included.

**Its memory is bounded from outside it, a page at a time.** The bound is on
resident memory, all of it as the system counts it: the host reads the
reader's four times a second while it reads (the process's own figure in
Electron, `ps` for a Node child) and ends it past 1.5 GB. A PDF's pages come
back to the host one by one as they are read, so ending a reader loses
nothing read: past the bound partway through a file, a fresh reader goes on
from the next page with one thread, and a long scan is read in as many
readers' lifetimes as it takes. Only a page that a fresh reader with one
thread cannot hold on its own is counted as not read, for its size
(`recognition.tooLarge`); a picture file, or a PDF's text layer, past the
bound is recorded `too-large` until it changes, a fact about its bytes. A
reader that kept memory from earlier files is replaced before the next one.
Between pages the reader lets its event loop turn and collects garbage, so a
page's pixels are freed before the next is drawn. Inside, PDF.js's JavaScript
heap is bounded to 1 GB, an embedded picture past 72 megapixels is left out of
a rendering, and a watchdog thread of the reader's own ends it past 2 GB,
should the host not, and whenever its parent goes away, even while its main
thread is stuck in a PDF. (The index worker has the same parent watch.)
Measured, as a forked Node child with the host reading `ps` (Apple M5 Max):
a 24-page A4
scan at 600 dpi (34.8-megapixel JPEG pages), which a reader that kept every
page's pixels took past the bound after 20 pages (1.54 GB, 312 seconds,
settled as too large), is read in 34 seconds with two threads (peak 0.92 GB)
and 66 with one (0.63 GB); a 100-page one (156 MB) in 138 seconds with two
(1.41 GB, its bytes included) and 270 with one (1.14 GB). PDFs whose pictures
would decode to 3 to 15 GB (40 to 300 pictures on one page, constant or one
random row repeated) are stopped at 1.55 to 2.2 GB within 1.4 to 3.2 seconds:
the page is tried once more in a fresh reader, then counted as not read for
its size. After three pages of one file that no fresh reader could hold,
among its last six pages tried, the rest of that file is counted the same and
the file settled, so a file of bombs, or of bombs between ordinary pages,
costs a handful of readers, not one a page. A picture PDF.js leaves out for
its size costs nothing and does not count, so honest oversize pages (fold-out
plans) never end a document. A flate stream
inflating to gigabytes is recorded `too-large`; its reader reaches up to 2.9
GB first (measured 2.79 to 2.93 GB): the ceiling is the 2 GB backstop plus one
doubling of a buffer, which one allocation makes faster than either check can
see.
Reading a PDF's text takes about 135 MB.

**Offline.** tesseract.js fetches language data from a CDN by default; here
nothing reaches the network. The reader and each recognition thread make
`fetch`, `http`, `https`, `http2`, sockets (`net`, `tls`, `dgram`), name
lookups (`dns` and `dns/promises`), `WebSocket`, and Electron's own `net` throw,
refuse to start other programs (`child_process`), and allow a new thread only
for the reader's recognition threads. tesseract.js's own thread script is
replaced by one with the same message handling (`reader-recognition-thread.ts`)
whose fetch always fails, and its language reader serves only the bundled
models, chosen by language name; nothing is written to disk (no cache). This
is a guard inside the process, not a sandbox: it covers the ways JavaScript
reaches the network, not native code. The language models and the WebAssembly
cores ship inside the app ([macOS build](macos-build.md#the-index-reader-pdf-text-and-text-recognition)).

**PDFs: the text layer at once, recognition as an addition.** A PDF is read for
its text layer in the ordinary pass and indexed at once, every page of it.
Pages that may need recognition wait on its content: those whose text layer
holds fewer than 16 letters and digits, and those with a stamp's worth of
text (fewer than 200: a Bates number, a fax header, "Page 2 of 9"); the first
100 of them, and the scanned ones past that are counted as not read. In the
recognition step, a page with a stamp's worth of text is recognized only when
pictures cover at least half of it (a scan with a stamp), and a page with a
shorter text layer (a title page, "Appendix B") only when it draws a picture.
A page with no text layer is rendered small first: with almost no ink (less
than 0.05% of its pixels) it is blank and not recognized. A page that is one
picture (a scan) is read from the picture PDF.js decoded, scaled down in the
reader to the rendering resolution, rather than drawn: PDF.js scales a large
picture slowly, through canvases of its size (a Legal page at 600 dpi took 23
seconds and 1.25 GB drawn, 4 seconds and 0.7 GB so). A page whose picture is
past the 72-megapixel bound, and that therefore draws nothing, is counted as
not read for its size, never as blank: PDF.js says so only as a warning, which
the reader hears. What recognition reads is added after the content's own
chunks, marked as read from an image: a page's own text layer is never
replaced.

**Pictures: rows of text first, then a reading.** Pictures are decoded with
the bundled canvas library (PNG, JPEG, GIF's first frame, WebP, BMP, AVIF):
the format comes from the bytes, and the size from the header before anything
decodes. Past 120 megapixels, or a side of 30,000 pixels, a picture is
`too-large`: decoding holds every pixel at once, four bytes each, and 120
megapixels (an A2 page at 600 dpi) is 480 MB, which with recognition stays
within the reader's bound; past it, decoding itself is what is unsafe. A
picture within it is decoded and scaled down (an A3 page scanned at 600 dpi,
70 megapixels, is read). A GIF's size is the largest of its screen and every
frame's far edge, and a WebP's the largest of its canvas and every image
chunk, so a small header cannot hide a huge frame. Then a one-megapixel gray
copy is looked at without recognition, in 10 to 40 milliseconds: its paper
and marks are measured in tiles, so uneven light does not count against a
page, and marks are anything that stands out from the paper by more than the
paper's own spread (at least 6 gray levels), so faint print and pencil count.
With almost no marks (less than 0.05%: a sky, a wall), it holds no text. Then
its rows of text are counted, across and down: marks gathered into
letter-sized shapes, five or more of a like height standing on one line make
a row. With no row it holds no text this reader could read (a sky, a fabric, a
barcode, most photographs); with 20 rows or more among letter-sized clutter of
which less than one part in twenty-two stands in rows (foliage, gravel,
noise), its rows are chance. Measured on the review's 41 photographed
pictures: every one with text had a row (the 17 whose text Tesseract can read
7 or more, a sticky note the fewest), and every one with 20 rows or more had at
least 0.06 of its letter-sized marks in rows (a page in low light; pages and
screenshots 0.3 to 0.98); photographs had 0 to 9 rows (horizon and vineyard
crops), a pencil sketch 13, and dense synthetic textures 0.03 of their marks in
rows or less. A picture with 20 rows or more on paper covering 85% of it (a
page, a screenshot) is read in full at once. Any other is first read briefly
with only its rows left, the rest filled with their paper's tone, so clutter
around them (a desk, foliage, a pattern) costs recognition little: at most
three seconds, across and then down; only when that finds text (three words at
a confidence of 60 or more, or fifteen at 30 or more: clutter read as letters
comes back as many words below 30) is it read in full, at up to 12 megapixels:
with the same rows only, and in eight seconds at most, when fewer than three in
ten of its letter-sized marks stand in rows and it is not mostly paper (a sign
in a street, a label on a box), otherwise whole, so a slightly tilted page or
small type loses nothing. A picture whose paper is 40
gray levels lighter in one place than another (a shadow, a vignette) has its
ink told from its paper around each pixel (Sauvola) rather than with one
threshold for the whole picture, which lost the shaded side of a page. A
picture with no text found within its time (20 seconds in all)
gives no text, settled until it changes: it is never tried again. HEIC, TIFF,
camera RAW, and SVG are not read: they need decoders the app does not ship, or
can hold many pages or scripts.

**Gray pixels, not files.** Recognition is handed only gray pixels the reader
drew itself (a PGM: no encoding, and its decoder never sees a file's own
bytes). The canvas library's pixel read-back is freed by a collection after
the work that read it has returned; the reader lets its event loop turn and
collects between pages, and its memory stays flat over a long scan.

**Order and pacing.** Pictures and PDFs waiting for recognition are read after
the folder's other files and Chats are read and embedded, so a folder's text,
Office files, and PDFs' text layers are always searchable first; recognized
text is then embedded. PDFs with pages waiting come before loose pictures, and
smaller files before larger. Recognition uses one thread on a computer with
fewer than eight cores and two otherwise; pages of one file are shared between
them. On battery (the app asks at each file) it uses one thread and rests after
each page as long as the page took, so it keeps a core at most half busy.
Recognition has one minute per pass over a folder, checked between pages: a
long scan stops at the end of the slice (a page under way has its own time,
at least a page's time in all) and its other pages wait, and the folder's next
pass is asked for a second later and comes behind any other folder waiting.
Recognition is never on the query path, and searches never hold it back: a
search that arrives while a folder is being read waits briefly for the pass
and then answers from the index as it is; it asks for the
folder's next pass behind the running one, and never stops or restarts it.
Queries come first only for the embedder, so recognized text may be embedded
a little later while searches keep arriving; pages read stay read.

**When recognition is not working.** When recognition's engine cannot start
(a recognition thread does not come online, fails as it starts, or loads no
language), that is the app's fault, not the files': no file is charged a try
or recorded `unreadable` for it. Pictures and scanned pages stay waiting, and
pages of a PDF read before the failure are kept. Recognition is paused for
five minutes, doubling with each failure to an hour; while it is paused no
picture or PDF is opened, read, or copied for recognition, and the pause is
not kept across launches, so after a relaunch the folder's next pass that
reaches recognition tries again. Each start watches its own thread, so of two
starting at once neither is blamed for the other. An engine that started and
then fails on one file's pixels is that file's failure: the file is tried
again by its own retry rules, and nothing else pauses. Only a reading by the
engine clears the fault (a picture too blank to read never starts it, and a
PDF's text layer read well says nothing about it). Recognition uses only the
LSTM WebAssembly cores, the only ones the app ships: tesseract.js 7 would ask
for the legacy-engine core, so the reader's thread asks for the LSTM core by
its engine mode, and a test runs tesseract.js's own selector through its three
choices (relaxed SIMD, SIMD, neither) against the cores that ship.

**What failures say.** The reader and the embedder's worker report a failure
to the app as a code and a few safe facts (a system error code such as
`ENOENT`, an error's class such as `InvalidPDFException`, a module of the
app's own packages that would not load, a thread's state and exit code, a
time limit), never a library's message, which can quote the file it failed
on, a file's name, or a path; the app checks the facts again and says them
in its own fixed words. The last failure is written to standard error, which
the app log keeps, whatever the debug setting, and kept in the index status
as `readerDetail` (the embedder's as `embedderDetail`); while recognition is
not working, `recognitionNotWorking` holds the reason, and Info's summary
adds "Reading pictures and scans is not working", with the reason in
Details. A folder with reading pictures and scans turned off shows neither.
`AMPLEFILE_INDEX_DEBUG=1` writes each pass's steps to standard output: the
folder's opaque id and a step's name, never file content.

**Bounds.** Per file: PDFs up to 256 MiB (a scan holds a picture a page; a
100-page A4 scan at 600 dpi is 100 to 160 MB), the first 500 PDF pages read for
text, and 100 pages recognized. A page is rendered at 200 dpi, at most 12
megapixels. Text is bounded at 256 KiB characters a page and 16 MiB a file.
Time: 60 seconds to read a PDF's text layer (past it, a retry), 60 seconds for
one page's recognition and 20 for a picture's (past it, no text from that page
or picture), and 10 minutes of one file's recognition at a time: past it, the
pages read are kept and the pages not yet tried, and a page the time cut off
mid-reading, wait for the folder's next pass; a PDF is settled only once every
page has been tried. When a reader ends partway (a crash, a hang), what it
read is kept, the rest waits, and the ending counts against the file. When
reading is stopped (a reservation, Eject, quitting, a setting changing), what
was read is kept, the rest waits, and nothing counts against the file. The host ends a reader that reports no
progress for twice a page's time and 30 seconds.

**Measured cost** (Apple M5 Max, one recognition thread, the reader compiled
as in the app, every file of each folder): 200 photographs (4000 by
3000 JPEGs, synthetic, none with text) 0.15 seconds a picture, 29 seconds in
all (the reader before the review's fixes: 31 seconds a picture, 58 of them
ending the reader or failing, two given text that was not there); 200
screenshots and scans (2880 by 1800 PNGs and 1700 by 2200 JPEGs, all with
text) 1.73 seconds a picture, 5.8 minutes in all (1.69 before). Of the
review's 41 photographed pictures, all 17 whose text Tesseract can read are
kept, and a label in a photo and a product's packaging besides, and none of
the 18 without text; those with no rows cost 30 to 90 milliseconds, most of
the rest 0.2 to 1.6 seconds, and a cluttered picture whose text cannot be read
(a street sign, white text on a photo) at most 8.7. A cluttered picture whose
rows read as fragments is read whole as well, which about doubles its cost
(1.2 to 2.8 seconds for a slide over a picture). A dense letter
page as a picture: 1.1 to 1.6 seconds; a German page two to three times an
English one's (it is read twice); a page on its side or upside down 4.4 seconds (the
turns are tried). A page of a 600-dpi A4 scan in a PDF: 1.4 seconds with two
threads, 2.7 with one; a Legal page at 600 dpi 2.4 seconds, an A3 page 5.5.

**Languages.** Four models ship, one file each: English, Spanish, German, and
Japanese (`eng`, `spa`, `deu`, `jpn`), the `4.0.0_best_int` file of each
`@tesseract.js-data` package (the LSTM model with 8-bit integer weights, the
smallest variant, 1.3 to 3.0 MB, 8.4 MB together; the packages' `4.0.0` files
also carry the legacy engine, which is not used). A page is read first with the
three Latin-script models together, English first. A reading that looks German
is read again German first and kept when usable: one word in twelve or more is
a common German word that is not also French, Spanish, Portuguese, or English
("der", "und", "für"; not "des", "die", "den", "es", "am", "im", "sie", "das"),
or an umlaut or ß was read, or a word with German letter groups carries an
acute accent where an umlaut was ("Stromzáhler", "Múllgebúhr"), as on an
invoice with no function words. With English first, umlauts come back as
accents ("Gebühren" as "Gebúhren"), while German first for every page costs
about a third more time (measured on a dense English page: 2.95 seconds English
first, 4.0 German first) and French lost its accents ("comite", "reuni"). A file's later pages start with what read the last one. When the
reading is not usable (below) but has at least five words at a mean
confidence of 30 or more, the page is read again turned a quarter, three
quarters, and half a turn, and the first usable reading is kept. When it has at
least ten words, the page is read again with Japanese, and a usable reading is
kept. Pages in other scripts give no text (measured: Russian, Ukrainian,
Bulgarian, Greek, Arabic, Hebrew, Hindi, Chinese, Korean). A Latin-script
language with no model of its own is read by the three bundled ones, and its
letters those do not have come back as the nearest they do: French, Italian,
and Dutch are read with most accents ("Le comité du port s'est réuni");
Portuguese and Turkish lose some ("comissáo", "gúnú"); Polish and Vietnamese
are read but heavily misread ("zebrata sie", "omówié"; "thir Ba dé xem xét"),
and the wrong-script check below cannot tell them from French or Spanish, so
they are kept. These are known limits, as are a headline of very large letters
(the row finder looks for letters 4 to 80 pixels tall on its copy, and a
second, smaller copy did not find the review's 620-pixel ones) and a business
card turned 7 degrees (its rows do not stand on one line; only right-angle
turns are tried).

**What is kept.** A reading is kept when its mean confidence is 70 (of 100) or
more and it holds at least two words of three or more letters. Lines in which
three in ten words or more have the look of another script read as Latin (a
digit between small letters, "Co6paHue"; a capital, one small letter, and a
capital, "XnnbLoB"; a word ending in a capital after a small letter; capitals
inside small letters, "MopToBbIÄ") are dropped, so a page in English and
Russian keeps its English; a reading in which more than a quarter of the words
look so is not kept. Lines set in capitals in a reading otherwise in small
letters are headings ("CONFIDENTIAL INFORMATION", "ZAHLUNGSBEDINGUNGEN") or
Japanese read as Latin ("BERERRNERICERHEZ RET LOHICEXDI"); the page is read
in Japanese to tell: with Japanese text there, those lines are dropped and the
Japanese is kept in their place, and otherwise they stay. Ordinary names and codes do not: "iPhone", "McDonald",
"getElementById", "KMnO4", "M8X40", an IBAN. Measured on 58 pages (the review's
set, code, invoices, URLs, e-mail addresses, part numbers, chemical formulas,
and Cyrillic pages): every page in a bundled script that read above the
confidence floor was kept (a one-word logo is not: too little text), and every
page in an unbundled one was dropped; a calligraphic font read at confidence 60
was dropped by the floor. A page whose reading is not kept, or a picture with no
text, counts in `recognition.withoutText`; nothing of it is indexed. Pages
rotated by other than a right angle (15 degrees), and ruled tables, measured
as giving no text and are honestly dropped.

**Embedded, not words only.** Recognized text that is kept is ranked by
meaning like other prose. Measured with the real model on the spike's
recognized pages against their exact text: cosine 1.000 for clean pages, 0.999
for a phone photo, 0.97 for a receipt, 0.94 for a screenshot read out of its
visual order, 0.92 for a two-column page and for Japanese; an unrelated page
scored at most 0.69.

**In results.** A hit on recognized text carries `location.recognized: true`
(additive in `--json`), with `page` for a PDF. The `recall` tools add "read
from an image" to the place, the CLI writes "(read from an image)", and the
window's Best Matches show **Page 2 · read from an image** or **Read from an
image**. Recognized text can be misread: read the original before quoting it.

**Coverage.** `recognition` counts the indexed files holding text read from
images (`files`) and their pages (`pages`), pictures and pages looked at that
gave no text (`withoutText`), scanned pages not read (`skipped`: past the
per-file bound, or reading is off), pages not read for their size (`tooLarge`,
present when there are any: a picture past the bound PDF.js decodes, or a
page a fresh reader could not hold), the pictures and PDFs still waiting
(`waitingFiles`; waiting pictures are within `files.pending`, PDFs are already
indexed by their text layer) and their pages (`waitingPages`, which shrink as a
long scan's pages are read pass by pass), and PDFs whose scanned pages failed
and are tried again later (`retryLater`); `turnedOff` when the folder's
pictures and scans are not read. While only recognition is left, Info's row
reads **Looking for text in pictures and scans… 42 of 45, 12 with text**:
every picture and page looked at counts, whether or not it held text, so the
total does not shrink. Its Details list the pictures and scans waiting, the
files read from images, those looked at with no clear text, pages not read and
why, and PDFs tried again later; the `recall` tools and the CLI say the same in
one sentence.

**Turning it off.** It is on by default, and turned off in two places, both
machine-local in one file under the state root (`index-settings.json`), never
in a folder. **Settings → Search → Read Text in Pictures and Scans** turns it
off on this computer for every Connected Folder; a Connected Folder's Info
Details have the same checkbox for that folder alone, kept by its portable
Connected Folder id (as its model choice is), so it follows the folder when it
moves; it is forgotten when the folder is disconnected or deleted, and a
managed folder restored from Recently Deleted starts on again. Off in Settings, every folder's checkbox shows off and cannot be
changed, with a line saying why. Either takes effect at once: a pass running is
stopped and a new one started, which reads no picture or scanned page; pictures
become a kind not read, and scanned pages are counted as not read; text already
read stays until a file changes. Turning it on reads them again.
`PUT /api/index/settings` and `PUT /api/connected-folders/:id/index/settings`,
each with `{ "readPicturesAndScans": false }`, do the same; the index status
carries the folder's `readPicturesAndScans` and this computer's
`readPicturesAndScansEverywhere`. `AMPLEFILE_INDEX_RECOGNITION=off` turns
recognition off for the whole app (the test runner sets it); PDFs' text layers
are still read. Tests that read through the real reader draw their own
pictures and PDFs, so what they hold is known exactly
(`tests/connected-folder-index-reader.test.ts`).

## When the index updates

A sync walks metadata, compares size and modification time with the index,
hashes, extracts, and embeds what changed, and drops what is gone; then it
does the same for the folder's Chats. Only a complete walk drops anything: a
walk a bound or an unreadable directory cut short leaves what it did not see
in place, and a hit on it is checked against the disk when returned.
Embedding comes next, so words are searchable first (half a second for the
842-file folder above), and recognition last, followed by embedding what it
read. A sync runs:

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
see is dropped once its path is gone (up to 5,000 checked per pass).

## Ranked results

A folder's prose vectors are kept in memory between ranked searches as flat
arrays (8-bit values, a scale, and the chunk of each vector), reloaded only
when its vectors change, within 160 MiB for every folder together (about
420,000 vectors). Callers
asking at once share one load, which reads through its own handle and belongs
to none of them: a caller that gives up (a keystroke) stops only its own wait,
never the load a Worker's `recall` or another window is waiting on. Counts
over the whole index are kept until the index changes.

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
the hit is returned, for every path holding the same bytes (up to eight): the
hit names a path that still matches when there is one, `duplicates` lists the
other paths that still match, and a path whose size or modification time no
longer matches is queued for re-indexing. A hit with no matching path is
`fresh: false`, never returned as current.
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
full: `partlyIndexed` counts the indexed files cut at a per-file bound, and
the `recall` tool ("Index up to date: … only in part"), the CLI's words, and
Info's Details say so. Nor does `vectors: "complete"` mean every chunk is
ranked by meaning: only a file's first 400 chunks are embedded, and
`partlyEmbedded` counts the prose files longer than that (the `recall` tool
says how many are ranked by meaning only in their first part). A folder with every word indexed and no embedder is
`state: "words-only"`, never `complete`.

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
  queued; a window following the index keeps reading while either is true),
  and `stoppedFor: "reserved"` when the last sync stopped for a reservation.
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
(still being read, not downloaded, a kind the index does not read, too large,
unreadable), whether a sync is catching up, how the hits were ranked, how many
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
  **Part 2** of a long Chat message, and **read from an image** for text
  recognized in a picture or a scanned page), and the excerpt with its Markdown marks
  left out. Opening a hit does what opening the same file does from the
  name and text results, or what opening the Chat does from History. Searching all
  Connected Folders merges the hits strong first, then by score, and names
  each hit's folder. A weak hit, by words or by meaning, is shown marked
  **Possibly related**; when every Best Match is weak, a line under the
  heading says **Nothing clearly matches. These are only possibly related.**
  A hit whose `fresh` is false is still shown, marked **Changed since
  indexed**. When coverage says a sync is running, files are waiting, or the
  folder was never indexed, one quiet line says so (**Still indexing
  (1,204 of 1,260 files); results may be incomplete.**, with the counts only
  when every folder asked reports them); when a finished sync still left
  files out, the line says **Not every file is in the index, so results may
  be incomplete.** A complete index and a lexical-only ranking say nothing.
  A host that returns no `ranked` field leaves Search as it was.
- **The index row in Info.** At a Connected Folder's top level, below its
  Role, a quiet row reads **1,204 of 1,260 files indexed**, **Indexing…**
  (with the counts) while a sync runs, **Not indexed yet** before the first
  sync, **Reading scanned pages… 12 of 40** while only text recognition is
  left, or **No files to index**. **Details** (and hovering the row) list why
  files are not in the index: waiting, pictures and scans waiting for their
  text to be read, not downloaded, too large, of a kind that can't be read,
  not text, couldn't be read, skipped because reading them stopped AmpleFile
  or the index reader, a walk bound that left some unseen, files read from
  images, scanned pages not read, pages that gave no clear text, and the
  indexed Chat messages. While a sync runs the row re-reads
  every few seconds; it shows nothing when the host does not answer, and an
  unknown count is never shown as zero.
- **Related in Info.** With one file of a Connected Folder selected, Info
  lists up to five **Related** files from `similarTo`, never the file
  itself, each showing the file in the list when clicked. The window asks
  once the selection has settled (not on every arrow-key move) and shows
  nothing when there are none or the index has nothing for that file.

The preview at `/?fixture=connected-folder` shows sample Best Matches (search
for `quote`), index rows (a complete folder with skipped files, one still
indexing), and Related for `Kitchen refresh/ideas.md`.
