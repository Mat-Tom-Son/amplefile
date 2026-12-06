import type { ChatQueueState } from "./queued-message-sync";
import { apiGetRetryDelaysMs, eventStreamReconnectDelaysMs } from "../constants";
import type { LocalEventStream } from "../types";
import type { LocalEventConnectionFrame, LocalEventEnvelope } from "../../../src/shared/local-event-stream";
import { createLocalEventMultiplexer } from "./local-event-multiplexer";
import { requestedFixture } from "./fixture";

type ApiRequestInit = Omit<RequestInit, "headers"> & { headers?: Record<string, string> };

export class ApiError extends Error {
  constructor(readonly status: number, message: string, readonly code?: string) {
    super(message);
    this.name = "ApiError";
  }
}

export class ChatQueueConflict extends ApiError {
  constructor(message: string, readonly current: ChatQueueState) { super(409, message, "queue_conflict"); }
}

export async function api<T>(
  path: string,
  options: { method?: string; body?: unknown; signal?: AbortSignal; idempotent?: boolean } = {},
): Promise<T> {
  const method = (options.method ?? "GET").toUpperCase();
  const response = await fetchApiWithRetry(
    path,
    {
      method,
      headers: options.body === undefined ? undefined : { "content-type": "application/json" },
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      signal: options.signal,
    },
    method === "GET" || options.idempotent ? [...apiGetRetryDelaysMs] : [],
  );
  if (!response.ok) throw await readApiError(response);
  if (response.status === 204) return undefined as T;
  return response.json() as Promise<T>;
}

async function fetchApiWithRetry(
  path: string,
  init: ApiRequestInit,
  retryDelaysMs: readonly number[],
): Promise<Response> {
  for (let attempt = 0; ; attempt += 1) {
    try {
      return await fetchApi(path, init);
    } catch (error) {
      const message = rawErrorMessage(error);
      const retryDelay = retryDelaysMs[attempt];
      if (!isTransientNetworkError(message) || retryDelay === undefined) {
        throw isTransientNetworkError(message)
          ? new Error(userFriendlyErrorText(message))
          : error;
      }
      await delay(retryDelay);
    }
  }
}

export async function apiForm<T>(path: string, body: FormData): Promise<T> {
  const response = await fetchApi(path, { method: "POST", body });
  if (!response.ok) throw await readApiError(response);
  return response.json() as Promise<T>;
}

const localEventMultiplexer = createLocalEventMultiplexer((subscriptions, receive, failed) => {
  const connection = createDirectEventSource("/api/events", () => ({ method: "POST", body: { subscriptions: subscriptions() } }));
  connection.source.onmessage = ({ data }) => {
    try { receive(JSON.parse(data) as LocalEventEnvelope | LocalEventConnectionFrame); }
    catch (error) { failed(error); }
  };
  connection.source.onerror = failed;
  return { close: connection.closeAndWait };
}, async (connectionId, change) => {
  await api<void>(`/api/events/${encodeURIComponent(connectionId)}/subscriptions`, { method: "POST", body: change });
});

export function createEventSource(path: string): LocalEventStream {
  // One connection per window carries these: windows share a connection limit to the local API.
  if (/^\/api\/(?:amplefile-agent\/control-events|file-transfer\/events|volumes\/events|amplefile-agent\/conversations\/[^/]+\/events|connected-folders\/[^/]+\/(?:file-events|conversations\/[^/]+\/events))$/.test(path)) {
    return localEventMultiplexer.subscribe(path);
  }
  return createDirectEventSource(path).source;
}

function createDirectEventSource(path: string, request?: () => { method: string; body: unknown }): { source: LocalEventStream; closeAndWait: () => Promise<void> } {
  let closed = false;
  let exhausted = false;
  let controller: AbortController | null = null;
  let reconnectTimer: number | null = null;
  let reconnectAttempts = 0;
  let pendingRead: Promise<void> | null = null;
  const source: LocalEventStream = {
    onmessage: null,
    onopen: null,
    onerror: null,
    lastEventId: "",
    close: () => {
      closed = true;
      removeWakeListeners();
      controller?.abort();
      if (reconnectTimer !== null) window.clearTimeout(reconnectTimer);
    },
  };

  // A stream can exhaust its finite retry ladder while Windows is asleep or
  // Electron is hidden. Give it a fresh ladder when the user returns instead
  // of leaving a background chat permanently detached.
  const reviveOnWake = () => {
    if (closed || !exhausted || document.visibilityState === "hidden") return;
    exhausted = false;
    reconnectAttempts = 0;
    connect();
  };
  const removeWakeListeners = () => {
    window.removeEventListener("focus", reviveOnWake);
    document.removeEventListener("visibilitychange", reviveOnWake);
  };

  const connect = () => {
    if (closed) return;
    controller = new AbortController();
    const activeController = controller;
    pendingRead = readEventStream(path, activeController, source, () => {
      reconnectAttempts = 0;
      exhausted = false;
    }, request?.())
      .then(() => {
        if (!closed && !activeController.signal.aborted) {
          scheduleReconnect(new Error("Local service event stream ended."));
        }
      })
      .catch((streamError) => {
        if (closed) return;
        const effectiveError = activeController.signal.aborted && activeController.signal.reason instanceof Error
          ? activeController.signal.reason
          : streamError;
        if (shouldReconnectEventStream(effectiveError, reconnectAttempts)) {
          scheduleReconnect(effectiveError);
          return;
        }
        if (isTransientNetworkError(rawErrorMessage(effectiveError))) exhausted = true;
        source.onerror?.(effectiveError);
      });
  };

  const scheduleReconnect = (streamError: unknown) => {
    if (closed) return;
    const delayMs = eventStreamReconnectDelaysMs[reconnectAttempts];
    if (delayMs === undefined) {
      exhausted = true;
      source.onerror?.(new Error(userFriendlyErrorText(rawErrorMessage(streamError))));
      return;
    }
    reconnectAttempts += 1;
    reconnectTimer = window.setTimeout(() => {
      reconnectTimer = null;
      connect();
    }, delayMs);
  };

  window.addEventListener("focus", reviveOnWake);
  document.addEventListener("visibilitychange", reviveOnWake);
  connect();
  return { source, closeAndWait: async () => { source.close(); await pendingRead; } };
}

export async function readEventStream(
  path: string,
  controller: AbortController,
  source: LocalEventStream,
  onOpen?: () => void,
  request?: { method: string; body: unknown },
): Promise<void> {
  const response = await fetchApi(path, {
    ...(request ? { method: request.method, body: JSON.stringify(request.body) } : {}),
    headers: {
      accept: "text/event-stream",
      ...(request ? { "content-type": "application/json" } : {}),
      ...(source.lastEventId ? { "last-event-id": source.lastEventId } : {}),
    },
    signal: controller.signal,
  });
  if (!response.ok) throw await readApiError(response);
  const reader = response.body?.getReader();
  if (!reader) throw new Error("Event stream is not readable.");
  onOpen?.();
  source.onopen?.();
  const decoder = new TextDecoder();
  let buffer = "";
  let inactivityTimer: number | null = null;
  const resetInactivityTimer = () => {
    if (inactivityTimer !== null) window.clearTimeout(inactivityTimer);
    inactivityTimer = window.setTimeout(() => {
      controller.abort(new Error("Local service event stream became inactive."));
    }, 45_000);
  };
  resetInactivityTimer();
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return;
      resetInactivityTimer();
      buffer += decoder.decode(value, { stream: true });
      if (buffer.length > 2 * 1024 * 1024) throw new Error("Local service event stream frame exceeded its safety limit.");
      let boundary = nextSseBoundary(buffer);
      while (boundary >= 0) {
        const frame = buffer.slice(0, boundary);
        buffer = buffer.slice(boundary + (buffer[boundary] === "\r" ? 4 : 2));
        dispatchSseFrame(frame, source);
        boundary = nextSseBoundary(buffer);
      }
    }
  } finally {
    if (inactivityTimer !== null) window.clearTimeout(inactivityTimer);
    await reader.cancel().catch(() => undefined);
    reader.releaseLock();
  }
}

export function nextSseBoundary(buffer: string): number {
  const unix = buffer.indexOf("\n\n");
  const windows = buffer.indexOf("\r\n\r\n");
  if (unix < 0) return windows;
  if (windows < 0) return unix;
  return Math.min(unix, windows);
}

export function dispatchSseFrame(frame: string, source: LocalEventStream): void {
  const id = frame
    .split(/\r?\n/)
    .find((line) => line.startsWith("id:"))
    ?.slice(3).trimStart();
  if (id !== undefined && !id.includes("\u0000")) source.lastEventId = id;
  const data = frame
    .split(/\r?\n/)
    .filter((line) => line.startsWith("data:"))
    .map((line) => line.slice(5).trimStart())
    .join("\n");
  if (data) source.onmessage?.({ data, ...(source.lastEventId ? { lastEventId: source.lastEventId } : {}) });
}

export async function fetchApi(path: string, init: ApiRequestInit = {}): Promise<Response> {
  if (requestedFixture()) throw new Error("The preview uses sample data.");
  const connection = await window.ampleFileDesktop?.api.getConnection?.();
  return fetch(connection ? new URL(path, connection.baseUrl).toString() : path, {
    ...init,
    // The local API authenticates the desktop with its session header alone.
    credentials: "omit",
    headers: { ...init.headers, ...connection?.headers },
  });
}

async function readApiError(response: Response): Promise<ApiError> {
  try {
    const body = await response.json() as { error?: string | { message?: string; code?: string }; code?: string } & Partial<ChatQueueState>;
    const nested = typeof body.error === "object" && body.error ? body.error : null;
    const message = typeof body.error === "string" ? body.error : nested?.message;
    if (response.status === 409 && body.code === "queue_conflict" && typeof body.revision === "number"
      && (body.queued === null || typeof body.queued?.content === "string")) {
      return new ChatQueueConflict(message || "The queued message changed. Review it and try again.", { revision: body.revision, queued: body.queued });
    }
    return new ApiError(response.status, message || response.statusText || `Request failed (${response.status}).`, body.code || nested?.code);
  } catch {
    return new ApiError(response.status, response.statusText || `Request failed (${response.status}).`);
  }
}

export function errorText(error: unknown): string {
  return userFriendlyErrorText(rawErrorMessage(error));
}

export function rawErrorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function userFriendlyErrorText(message: string): string {
  return isTransientNetworkError(message)
    ? "AmpleFile is still reconnecting. Wait a moment and try again; your local files remain available."
    : message;
}

export function isTransientNetworkError(message: string): boolean {
  const normalized = message.toLowerCase();
  return [
    "err_name_not_resolved",
    "err_internet_disconnected",
    "err_network_changed",
    "err_connection_reset",
    "err_connection_timed_out",
    "err_timed_out",
    "enotfound",
    "eai_again",
    "etimedout",
    "econnreset",
    "socket hang up",
    "network socket disconnected",
    "failed to fetch",
    "fetch failed",
    "load failed",
    "name not resolved",
    "temporary failure in name resolution",
    "still reconnecting",
  ].some((needle) => normalized.includes(needle));
}

export function shouldReconnectEventStream(error: unknown, attempts: number): boolean {
  if (eventStreamReconnectDelaysMs[attempts] === undefined) return false;
  const message = rawErrorMessage(error);
  return isTransientNetworkError(message)
    || message === "Local service event stream ended."
    || message === "Local service event stream became inactive.";
}

export function delay(ms: number): Promise<void> {
  return new Promise((resolveDelay) => window.setTimeout(resolveDelay, ms));
}

export function safeExternalHref(href: string | undefined): string | null {
  if (!href) return null;
  try {
    const url = new URL(href, window.location.href);
    if (url.protocol === "https:" || url.protocol === "mailto:") return url.toString();
  } catch {
    return null;
  }
  return null;
}
