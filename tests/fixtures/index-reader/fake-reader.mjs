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
//   anything else: one page holding the bytes as text, recognized when it is a picture
//
// Each start appends its pid to the file named by AMPLEFILE_TEST_FAKE_READER_PIDS.
import { appendFileSync } from "node:fs";

const send = (message) => { if (process.connected) process.send(message); };
if (process.env.AMPLEFILE_TEST_FAKE_READER_PIDS) appendFileSync(process.env.AMPLEFILE_TEST_FAKE_READER_PIDS, `${process.pid}\n`);
const empty = { pageCount: 1, pages: [], needsRecognition: [], recognized: 0, withoutText: 0, skipped: 0, blank: 0, truncated: false, languages: [] };
const held = [];

process.on("message", (message) => {
  if (message.type !== "read") return;
  const text = Buffer.from(message.bytes).toString("utf8");
  const picture = message.kind === "image";
  const answer = () => {
    if (text.startsWith("SCAN")) {
      if (message.mode === "pages") {
        if (text.includes("CRASHPAGES")) process.exit(1);
        send({ type: "read", id: message.id, result: { ...empty, pages: [{ page: 1, text: text.slice(4).trim(), recognized: true }], recognized: 1, languages: ["deu+spa+eng"] } });
      } else {
        send({ type: "read", id: message.id, result: { ...empty, needsRecognition: [1] } });
      }
      return;
    }
    send({ type: "read", id: message.id, result: { ...empty, pages: [{ page: 1, text, ...(picture ? { recognized: true } : {}) }], recognized: picture ? 1 : 0, languages: picture ? ["deu+spa+eng"] : [] } });
  };
  if (text.startsWith("CRASH")) process.exit(1);
  if (text.startsWith("HANG")) return;
  if (text.startsWith("GROW")) { setInterval(() => held.push(Buffer.alloc(32 * 1024 * 1024, 1)), 20); return; }
  if (text.startsWith("TOOBIG")) { send({ type: "failed", id: message.id, reason: "too-large", detail: "too many pixels" }); return; }
  if (text.startsWith("BROKEN")) { send({ type: "failed", id: message.id, reason: "unreadable", detail: "damaged" }); return; }
  if (text.startsWith("TIMEOUT")) { send({ type: "failed", id: message.id, reason: "timed-out", detail: "slow" }); return; }
  if (text.startsWith("NORECOG")) { send({ type: "failed", id: message.id, reason: "no-recognition", detail: "no languages" }); setTimeout(() => process.exit(0), 200); return; }
  if (text.startsWith("SLOW")) {
    const timer = setInterval(() => send({ type: "progress", id: message.id, done: 0, total: 1 }), 50);
    setTimeout(() => { clearInterval(timer); answer(); }, 300);
    return;
  }
  answer();
});
process.on("disconnect", () => process.exit(0));
send({ type: "ready", heapLimit: 0, processType: null });
