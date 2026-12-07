import type { ImageProviderId, ImageProviderKeys } from "../../src/local/agent/image-provider-keys.js";

/** Image-provider keys held in memory, for tests. */
export function memoryImageKeys(initial: Partial<Record<ImageProviderId, string>> = {}): ImageProviderKeys {
  const keys = new Map(Object.entries(initial) as Array<[ImageProviderId, string]>);
  return {
    configured: async () => [...keys.keys()],
    get: async (provider) => keys.get(provider),
    set: async (provider, key) => { keys.set(provider, key); },
    remove: async (provider) => { keys.delete(provider); },
  };
}

export interface ProviderCall { url: string; auth: string | undefined; body: Record<string, any> }

/**
 * Answers AmpleFile's requests to OpenAI's and Google's image APIs in place of
 * the network, recording each one. `reply` returns the JSON body and status.
 */
export function stubImageProviders(reply: (call: ProviderCall) => { status?: number; body: unknown }): { calls: ProviderCall[]; restore(): void } {
  const original = globalThis.fetch;
  const calls: ProviderCall[] = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (!/^https:\/\/(api\.openai\.com|generativelanguage\.googleapis\.com)\//.test(url)) return original(input, init);
    const headers = new Headers(init?.headers);
    const call = { url, auth: headers.get("authorization") ?? headers.get("x-goog-api-key") ?? undefined, body: JSON.parse(String(init?.body ?? "{}")) };
    calls.push(call);
    const answer = reply(call);
    return new Response(JSON.stringify(answer.body), { status: answer.status ?? 200, headers: { "content-type": "application/json" } });
  }) as typeof fetch;
  return { calls, restore: () => { globalThis.fetch = original; } };
}
