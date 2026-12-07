// A real external harness for Linux desktop acceptance. Its installation and
// model configuration belong only to the disposable fixture, outside the app.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { promisify } from "node:util";

export async function installFixturePi(engineHome) {
  await promisify(execFile)("npm", ["install", "--global", "--prefix", join(engineHome, "tools", "pi"),
    "--ignore-scripts", "--no-audit", "--no-fund", "@earendil-works/pi-coding-agent@1.8.0"], {
    timeout: 5 * 60_000,
  });
}

export async function configureFixtureModel(agentDir, { provider, model, baseUrl, input = ["text"], liveTimeoutMs, verify = false }) {
  const url = new URL(baseUrl);
  assert.ok(url.protocol === "http:" && url.hostname === "127.0.0.1" && url.port, "Fixture model must be on loopback");
  await mkdir(agentDir, { recursive: true, mode: 0o700 });
  const modelFile = join(agentDir, "models.json");
  const config = { api: "openai-completions", apiKey: "synthetic-not-a-secret", models: [{
    id: model, name: "Linux test model", reasoning: false, input, contextWindow: 32768, maxTokens: liveTimeoutMs ? 2048 : 1024,
    cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
  }] };
  if (verify) {
    const saved = JSON.parse(await readFile(modelFile, "utf8"));
    const { baseUrl: previousUrl, ...persisted } = saved.providers[provider];
    assert.deepEqual(persisted, config, "Pi model configuration survives restart");
    assert.match(previousUrl, /^http:\/\/127\.0\.0\.1:\d+\/v1$/);
  } else {
    await writeFile(join(agentDir, "settings.json"), JSON.stringify({
      ...(liveTimeoutMs ? { httpIdleTimeoutMs: liveTimeoutMs } : {}), retry: { enabled: false },
    }), { flag: "wx", mode: 0o600 });
  }
  // On a retained profile, only the fixture server's ephemeral address changes.
  await writeFile(modelFile, JSON.stringify({ providers: { [provider]: { ...config, baseUrl } } }), { mode: 0o600 });
  return `${provider}/${model}`;
}
