// A stand-in index reader for tests (src/local/index/reader-process.ts speaks
// the same messages). What it does depends on the bytes it is handed:
//
//   "CRASH…"     ends the process (as a decoder's abort would)
//   "HANG…"      never answers
//   "SLOW…"      answers after 300 ms, reporting progress meanwhile
//   "TOOBIG…"    answers that the picture is too large
//   "BROKEN…"    answers that the file cannot be read
//   "TIMEOUT…"   answers that it ran out of time (the reader's own failure; it goes on)
//   "NORECOG…"   answers that recognition would not start, then ends itself, as the real reader does
//   "GROW…"      takes more and more memory and never answers
//   "SCAN…"      a PDF: no text layer on page 1; recognizing page 1 reads the rest of the bytes,
//                and "SCAN CRASHPAGES" ends the process when its pages are recognized
//   "MANY<n> …"  a PDF of n scanned pages, each read as "page <p> of the north quay ledger", one
//                at a time and handed over as it is read; with "GROWAT<p>" page p takes more and
//                more memory in any reader, with "GROWAFTER<k>" a reader takes more and more memory
//                after reading k pages, with "CRASHAFTER<k>" it ends after reading k pages, and with
//                "SLOWPAGE" each page takes 150 ms (the file's time is the request's own limit); with
//                "GROWEVEN" every even page takes more and more memory; with "LEFTOUT<k>" its first k
//                pages draw a picture too large to decode (reported, costing nothing); with
//                "STARTFAILAFTER<k>" recognition would not start after k pages (the engine's fault); with
//                "RECOGFAILAFTER<k>" recognition fails on this file after k pages, the reader running on
//   "RECOGFAIL…" an engine that started and failed on this file (the file's failure)
//   "LEAK…"      a failure whose code, text, and facts quote the file (the host must say none of it)
//   "BLANK…"     a picture too blank to recognize: read, but the engine never ran
//   "NORECOGOTHER…" the Latin engine read, then the Japanese ("other") engine would not start
//   "OTHERREAD…" a picture read by the Latin and the Japanese engines
//   anything else: one page holding the bytes as text, recognized when it is a picture (the engine ran)
//
// Each start appends its pid to the file named by AMPLEFILE_TEST_FAKE_READER_PIDS.
import { appendFileSync, readFileSync } from "node:fs";

const send = (message) => { if (process.connected) process.send(message); };
if (process.env.AMPLEFILE_TEST_FAKE_READER_PIDS) appendFileSync(process.env.AMPLEFILE_TEST_FAKE_READER_PIDS, `${process.pid}\n`);
const empty = { pageCount: 1, pages: [], needsRecognition: [], mayNeedRecognition: [], recognized: 0, withoutText: 0, skipped: 0, blank: 0, unread: [], truncated: false, languages: [] };
const held = [];
const grow = () => setInterval(() => held.push(Buffer.alloc(32 * 1024 * 1024, 1)), 20);
let readThisLifetime = 0;

async function many(message, text) {
  const total = Number(/^MANY(\d+)/.exec(text)[1]);
  if (message.mode !== "pages") {
    send({ type: "read", id: message.id, result: { ...empty, pageCount: total, needsRecognition: Array.from({ length: total }, (_, index) => index + 1) } });
    return;
  }
  const option = (name) => { const found = new RegExp(`${name}(\\d+)`).exec(text); return found ? Number(found[1]) : null; };
  const growAt = option("GROWAT");
  const growAfter = option("GROWAFTER");
  const crashAfter = option("CRASHAFTER");
  const startFailAfter = option("STARTFAILAFTER");
  const recogFailAfter = option("RECOGFAILAFTER");
  const leftOut = option("LEFTOUT");
  const slow = text.includes("SLOWPAGE");
  // Pages read by this reader for this file.
  readThisLifetime = 0;
  const until = Date.now() + (message.limits?.recognitionFileMs ?? 600_000);
  const pages = message.pages;
  for (let index = 0; index < pages.length; index++) {
    if (Date.now() > until) { send({ type: "read", id: message.id, result: { ...empty, pageCount: total, unread: pages.slice(index) } }); return; }
    const page = pages[index];
    if (page === growAt || (text.includes("GROWEVEN") && page % 2 === 0)) { grow(); return; }
    await new Promise((resolve) => setTimeout(resolve, slow ? 150 : 5));
    // A picture PDF.js leaves out for its size costs nothing: the page is reported, not read.
    if (leftOut !== null && page <= leftOut) { send({ type: "page", id: message.id, page, outcome: "tooLarge" }); continue; }
    send({ type: "page", id: message.id, page, outcome: "recognized", text: `page ${page} of the north quay ledger`, language: "eng+spa+deu", engines: ["latin"] });
    readThisLifetime++;
    if (crashAfter !== null && readThisLifetime === crashAfter) process.exit(1);
    if (recogFailAfter !== null && readThisLifetime === recogFailAfter) {
      send({ type: "failed", id: message.id, reason: "recognition-failed", code: "recognition-failed", engines: ["latin"] });
      return;
    }
    // The next recognition thread would not start: the engine's fault, as the real reader reports it.
    if (startFailAfter !== null && readThisLifetime === startFailAfter) {
      send({ type: "failed", id: message.id, reason: "no-recognition", code: "recognition-start", facts: { thread: "failed" } });
      setTimeout(() => process.exit(0), 50);
      return;
    }
    if (growAfter !== null && readThisLifetime === growAfter) { grow(); return; }
  }
  send({ type: "read", id: message.id, result: { ...empty, pageCount: total } });
}

process.on("message", (message) => {
  if (message.type !== "read") return;
  // A PDF comes as the path of the host's private copy, a picture as its bytes.
  const text = (typeof message.path === "string" ? readFileSync(message.path) : Buffer.from(message.bytes)).toString("utf8");
  const picture = message.kind === "image";
  const answer = () => {
    if (text.startsWith("SCAN")) {
      if (message.mode === "pages") {
        if (text.includes("CRASHPAGES")) process.exit(1);
        send({ type: "page", id: message.id, page: 1, outcome: "recognized", text: text.slice(4).trim(), language: "eng+spa+deu" });
        send({ type: "read", id: message.id, result: { ...empty, pages: [{ page: 1, text: text.slice(4).trim(), recognized: true }], recognized: 1, languages: ["eng+spa+deu"] } });
      } else {
        send({ type: "read", id: message.id, result: { ...empty, needsRecognition: [1] } });
      }
      return;
    }
    if (picture && text.startsWith("BLANK")) { send({ type: "read", id: message.id, result: { ...empty, blank: 1 } }); return; }
    send({ type: "read", id: message.id, result: { ...empty, pages: [{ page: 1, text, ...(picture ? { recognized: true } : {}) }], recognized: picture ? 1 : 0, languages: picture ? ["eng+spa+deu"] : [] }, ...(picture ? { engines: text.startsWith("OTHERREAD") ? ["latin", "other"] : ["latin"] } : {}) });
  };
  if (text.startsWith("MANY")) { void many(message, text); return; }
  if (text.startsWith("CRASH")) process.exit(1);
  if (text.startsWith("HANG")) return;
  if (text.startsWith("GROW")) { grow(); return; }
  if (text.startsWith("TOOBIG")) { send({ type: "failed", id: message.id, reason: "too-large", code: "picture-too-many-pixels" }); return; }
  if (text.startsWith("BROKEN")) { send({ type: "failed", id: message.id, reason: "unreadable", code: "pdf-unreadable", detail: `PLANTED-READER-TEXT ${text}`, facts: { errorName: "InvalidPDFException", module: "/Users/someone/PLANTED", errno: "PLANTED text" } }); return; }
  if (text.startsWith("TIMEOUT")) { send({ type: "failed", id: message.id, reason: "timed-out", code: "pdf-text-slow" }); return; }
  if (text.startsWith("NORECOGOTHER")) { send({ type: "failed", id: message.id, reason: "no-recognition", code: "recognition-start", facts: { engine: "other", thread: "failed" }, engines: ["latin"] }); setTimeout(() => process.exit(0), 200); return; }
  if (text.startsWith("NORECOG")) { send({ type: "failed", id: message.id, reason: "no-recognition", code: "recognition-start", facts: { module: "tesseract.js-core/tesseract-core-relaxedsimd", thread: "failed" } }); setTimeout(() => process.exit(0), 200); return; }
  // An engine that started and failed on this file: the file's failure, with a planted string the host must drop.
  if (text.startsWith("RECOGFAIL")) { send({ type: "failed", id: message.id, reason: "recognition-failed", code: "recognition-failed", detail: `PLANTED-READER-TEXT ${text}` }); return; }
  // A failure whose code is unknown and whose text quotes the file.
  if (text.startsWith("LEAK")) { send({ type: "failed", id: message.id, reason: "reader-error", code: `PLANTED ${text}`, detail: `PLANTED-READER-TEXT ${text}`, facts: { errorName: `PLANTED${text}Error` } }); return; }
  if (text.startsWith("SLOW")) {
    const timer = setInterval(() => send({ type: "progress", id: message.id, done: 0, total: 1 }), 50);
    setTimeout(() => { clearInterval(timer); answer(); }, 300);
    return;
  }
  answer();
});
process.on("disconnect", () => process.exit(0));
send({ type: "ready", heapLimit: 0, processType: null });
