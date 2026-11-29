// A stand-in index worker for tests (src/local/index/index-worker.ts speaks
// the same messages). Its behaviour comes from the "model" file the host
// hands it: a JSON description instead of a GGUF model.
//
//   { "pids": "<file to append '<pid> <gpu|cpu>' to at each start>",
//     "unavailable": "model-damaged" | ...,   answer the load with this
//     "exitOnLoad": true,                      end at load, before ready
//     "selfTest": "wrong" | "wrong-on-gpu" | "throw",
//     "wrongAbove": 2000,                      wrong vectors for longer self-test texts only
//     "crashAll": true,                        end on every text after the self-test
//     "ignoreTerm": true,                      ignore SIGTERM (only SIGKILL ends it)
//     "slowMs": 20 }                           take this long per text
//
// Per text: "CRASH" ends the process (as llama.cpp's abort does), "HANG"
// never answers, "THROW" answers with a failure, "EMPTY" gets no vector, and
// "NAN" gets a vector of NaN (a fault on the GPU).
import { appendFileSync, readFileSync } from "node:fs";
import { fakeVector } from "./fake-index-vectors.mjs";

let config = {};
let loaded = false;
let gpu = false;
const send = (message) => { if (process.connected) process.send(message); };

process.on("message", async (message) => {
  if (message.type === "load") {
    config = JSON.parse(readFileSync(message.modelPath, "utf8"));
    gpu = message.gpu === true;
    if (config.ignoreTerm) process.on("SIGTERM", () => undefined);
    if (config.pids) appendFileSync(config.pids, `${process.pid} ${gpu ? "gpu" : "cpu"}\n`);
    if (config.exitOnLoad) process.exit(3);
    if (config.unavailable) { send({ type: "unavailable", reason: config.unavailable, detail: "PLANTED-WORKER-TEXT at /Users/someone/model.gguf", facts: { errorName: "FakeRuntimeError", module: "/Users/someone/PLANTED-WORKER-TEXT" } }); return; }
    loaded = true;
    send({ type: "ready", gpu, threads: message.threads, verified: { size: 1, mtimeMs: 1 } });
    return;
  }
  if (message.type !== "embed" || !loaded) return;
  const selfTest = message.id === "self-test";
  const startUp = selfTest || message.id === "calibration";
  if (selfTest && config.selfTest === "throw") { send({ type: "failed", id: message.id, detail: "PLANTED-WORKER-TEXT", facts: { errorName: "FakeAllocationError" } }); return; }
  const wrong = selfTest && (config.selfTest === "wrong" || (config.selfTest === "wrong-on-gpu" && gpu));
  const vectors = [];
  for (const text of message.texts) {
    if (config.slowMs) await new Promise((resolve) => setTimeout(resolve, config.slowMs));
    if (!startUp && (config.crashAll || text.includes("CRASH"))) process.kill(process.pid, "SIGKILL");
    if (!selfTest && text.includes("HANG")) { for (;;) { /* Never answers. */ } }
    if (!selfTest && text.includes("THROW")) { send({ type: "failed", id: message.id, detail: `PLANTED-WORKER-TEXT ${text}`, facts: { errorName: "PLANTED WORKER TEXT" } }); return; }
    if (text.includes("EMPTY")) { vectors.push(null); continue; }
    if (text.includes("NAN")) { vectors.push(Array.from({ length: 384 }, () => Number.NaN)); continue; }
    const wrongHere = wrong || (selfTest && config.wrongAbove !== undefined && text.length > config.wrongAbove);
    vectors.push(Array.from(fakeVector(wrongHere ? `wrong ${text}` : text)));
  }
  send({ type: "embedded", id: message.id, vectors });
});
process.on("disconnect", () => process.exit(0));
