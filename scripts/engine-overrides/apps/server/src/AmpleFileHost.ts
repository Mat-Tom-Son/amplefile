// The engine's private loopback connection. Only the engine receives this per-launch token.
import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";
import { FetchHttpClient, HttpClient, HttpClientRequest, HttpClientResponse } from "effect/http";

const Reply = Schema.Struct({
  result: Schema.optional(Schema.Record(Schema.String, Schema.Unknown)),
  error: Schema.optional(Schema.Struct({ message: Schema.optional(Schema.String) })),
});

export const callAmpleFileHost = Effect.fn("AmpleFile.hostRequest")(function* (threadId: string, method: string, params: unknown) {
  const host = (globalThis as { amplefileHostTools?: { url?: string; token?: string } }).amplefileHostTools;
  if (!host?.url || !host.token) return yield* Effect.fail("The owning Chat is unavailable.");
  const request = yield* HttpClientRequest.post(host.url, {
    headers: { authorization: "Bearer " + host.token, "x-amplefile-thread": threadId },
  }).pipe(HttpClientRequest.bodyJson({ jsonrpc: "2.0", id: 1, method, params }));
  const client = yield* HttpClient.HttpClient;
  const reply = yield* client.execute(request).pipe(
    Effect.flatMap(HttpClientResponse.filterStatusOk),
    Effect.flatMap(HttpClientResponse.schemaBodyJson(Reply)),
  );
  if (!reply.result) return yield* Effect.fail(reply.error?.message ?? "AmpleFile could not answer the request.");
  return reply.result;
}, Effect.provide(FetchHttpClient.layer), Effect.provideService(FetchHttpClient.RequestInit, { redirect: "error" }),
  Effect.mapError(error => typeof error === "string" ? error : "The owning Chat is unavailable."));
