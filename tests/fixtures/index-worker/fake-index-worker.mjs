// A stand-in index worker for tests (src/local/index/index-worker.ts speaks
// the same messages). Its behaviour comes from the "model" file the host
// hands it: a JSON description instead of a GGUF model.
//
//   { "pids": "<file to append this process's pid to>",
//     "unavailable": "model-damaged" | ...,   answer the load with this
//     "exitOnLoad": true,                      end at load, before ready
//     "selfTest": "wrong",                     answer the self-test with wrong vectors
//     "crashAll": true,                        abort on every text after the self-test
//     "slowMs": 20 }                           take this long per text
//
// Per text: "CRASH" aborts the process (as llama.cpp does past its context),
// "HANG" never answers, "THROW" answers with a failure, "EMPTY" gets no vector.
import { appendFileSync, readFileSync } from "node:fs";
import { fakeVector } from "./fake-index-vectors.mjs";

let config = {};
let loaded = false;
const send = (message) => { if (process.connected) process.send(message); };

process.on("message", async (message) => {
  if (message.type === "load") {
    config = JSON.parse(readFileSync(message.modelPath, "utf8"));
    if (config.pids) appendFileSync(config.pids, `${process.pid}\n`);
    if (config.exitOnLoad) process.exit(3);
    if (config.unavailable) { send({ type: "unavailable", reason: config.unavailable, detail: "fake" }); return; }
    loaded = true;
    send({ type: "ready", gpu: false, threads: message.threads, verified: { size: 1, mtimeMs: 1 } });
    return;
  }
  if (message.type !== "embed" || !loaded) return;
  const selfTest = message.id === "self-test";
  const vectors = [];
  for (const text of message.texts) {
    if (config.slowMs) await new Promise((resolve) => setTimeout(resolve, config.slowMs));
    if (!selfTest && (config.crashAll || text.includes("CRASH"))) process.kill(process.pid, "SIGKILL");
    if (!selfTest && text.includes("HANG")) { for (;;) { /* Never answers. */ } }
    if (!selfTest && text.includes("THROW")) { send({ type: "failed", id: message.id, detail: "fake failure" }); return; }
    if (text.includes("EMPTY")) { vectors.push(null); continue; }
    vectors.push(Array.from(fakeVector(selfTest && config.selfTest === "wrong" ? `wrong ${text}` : text)));
  }
  send({ type: "embedded", id: message.id, vectors });
});
process.on("disconnect", () => process.exit(0));
