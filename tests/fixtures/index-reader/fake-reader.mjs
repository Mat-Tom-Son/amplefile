// A stand-in index reader for tests (src/local/index/reader-process.ts speaks
// the same messages). What it does depends on the bytes it is handed:
//
//   "CRASH…"  ends the process (as a decoder's abort would)
//   "HANG…"   never answers
//   "SLOW…"   answers after 300 ms, reporting progress meanwhile
//   "TOOBIG…" answers that the picture is too large
//   "BROKEN…" answers that the file cannot be read
//   "TIMEOUT…" answers that it ran out of time (the reader's own failure)
//   anything else: one page holding the bytes as text, recognized when asked
//
// Each start appends its pid to the file named by AMPLEFILE_TEST_FAKE_READER_PIDS.
import { appendFileSync } from "node:fs";

const send = (message) => { if (process.connected) process.send(message); };
if (process.env.AMPLEFILE_TEST_FAKE_READER_PIDS) appendFileSync(process.env.AMPLEFILE_TEST_FAKE_READER_PIDS, `${process.pid}\n`);

process.on("message", (message) => {
  if (message.type !== "read") return;
  const text = Buffer.from(message.bytes).toString("utf8");
  const answer = () => send({
    type: "read", id: message.id,
    result: message.recognize || message.kind === "pdf" && !text.startsWith("SCAN")
      ? { pageCount: 1, pages: [{ page: 1, text, ...(message.recognize ? { recognized: true } : {}) }], needsRecognition: [], recognized: message.recognize ? 1 : 0, withoutText: 0, skipped: 0, truncated: false, languages: message.recognize ? ["eng+spa+deu"] : [] }
      : { pageCount: 1, pages: [], needsRecognition: [1], recognized: 0, withoutText: 0, skipped: 0, truncated: false, languages: [] },
  });
  if (text.startsWith("CRASH")) process.exit(1);
  if (text.startsWith("HANG")) return;
  if (text.startsWith("TOOBIG")) { send({ type: "failed", id: message.id, reason: "too-large", detail: "too many pixels" }); return; }
  if (text.startsWith("BROKEN")) { send({ type: "failed", id: message.id, reason: "unreadable", detail: "damaged" }); return; }
  if (text.startsWith("TIMEOUT")) { send({ type: "failed", id: message.id, reason: "timed-out", detail: "slow" }); return; }
  if (text.startsWith("SLOW")) {
    const timer = setInterval(() => send({ type: "progress", id: message.id, done: 0, total: 1 }), 50);
    setTimeout(() => { clearInterval(timer); answer(); }, 300);
    return;
  }
  answer();
});
process.on("disconnect", () => process.exit(0));
send({ type: "ready", heapLimit: 0 });
