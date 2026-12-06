import { useEffect, useEffectEvent, useRef, useState } from "react";
import { useAiAgentApps } from "../../hooks/useAiAgentApps";
import { HarnessSection } from "./HarnessSection";
import { RefreshCw } from "../chrome/icons";
import { Eye20Regular, EyeOff20Regular } from "@fluentui/react-icons";
import { api, errorText } from "../../lib/api";
import { aiSettingsSaveDone, aiSettingsSaveUnderWay, beginAiSettingsSave, useAiSettingsSaveBusy } from "../../lib/ai-settings-lock";
import { subscribeControlEvents } from "../../lib/control-events";

type ImageProvider = { id: string; name: string; configured: boolean };
type ImageProvidersResponse = { providers: ImageProvider[] };
type Feedback = { provider: string; text: string; error?: boolean };

/**
 * Settings → AI Providers: what can run Chats and make pictures on this Mac.
 * **AI Agent Apps** are the apps Workers and the AmpleFile Agent run on, each
 * with its own sign-in. **Image Providers** are the API keys AmpleFile uses to
 * make pictures; a key goes in here and never comes back to the window. Which
 * model each Worker uses is Settings → AI Models.
 */
export function AiProvidersPane({ fixtureMode = false }: {
  fixtureMode?: boolean;
}) {
  const credentialsNeedReentry = useCredentialsNeedReentry(fixtureMode);
  const mutationBusy = useAiSettingsSaveBusy();
  const { harnesses, checking, error: appError, check } = useAiAgentApps(fixtureMode);
  const [providers, setProviders] = useState<ImageProvider[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [loadAttempt, setLoadAttempt] = useState(0);
  const [externalChange, setExternalChange] = useState(false);
  /** The provider whose key field is open. */
  const [editing, setEditing] = useState<string | null>(null);
  const [apiKey, setApiKey] = useState("");
  const [showApiKey, setShowApiKey] = useState(false);
  const [saving, setSaving] = useState<{ provider: string; kind: "save" | "remove" } | null>(null);
  const [feedback, setFeedback] = useState<Feedback | null>(null);
  const apiKeyField = useRef<HTMLInputElement>(null);
  const live = useRef(false);
  const localRevision = useRef(0);
  const editingNow = useRef(false);
  editingNow.current = editing !== null;

  useEffect(() => {
    live.current = true;
    return () => { live.current = false; };
  }, []);

  const applyLoaded = useEffectEvent((result: ImageProvidersResponse) => {
    setProviders(result.providers);
    setLoadError(null);
    setExternalChange(false);
  });

  const markExternalChange = useEffectEvent((next: ImageProvider[]) => {
    if (next.some((item) => item.configured !== providers.find((provider) => provider.id === item.id)?.configured)) setExternalChange(true);
  });

  useEffect(() => {
    const controller = new AbortController();
    const revision = localRevision.current;
    setLoading(true);
    setLoadError(null);
    async function load() {
      await aiSettingsSaveDone();
      if (controller.signal.aborted || revision !== localRevision.current || aiSettingsSaveUnderWay()) return;
      const result = fixtureMode ? fixtureAiProviders()
        : await api<ImageProvidersResponse>("/api/agent/auth", { signal: controller.signal });
      if (controller.signal.aborted || revision !== localRevision.current || aiSettingsSaveUnderWay()) return;
      applyLoaded(result);
    }
    void load().catch((caught) => {
      if (!controller.signal.aborted && revision === localRevision.current && !aiSettingsSaveUnderWay()) setLoadError(errorText(caught));
    }).finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => controller.abort();
  }, [fixtureMode, loadAttempt]);

  // Another window may have changed a key: read again, unless a key is being typed here.
  useEffect(() => {
    if (fixtureMode) return;
    let disposed = false;
    let controller: AbortController | null = null;
    const unsubscribe = subscribeControlEvents((hint) => {
      if ((hint !== "models" && hint !== "reset") || aiSettingsSaveUnderWay()) return;
      controller?.abort();
      const read = new AbortController();
      controller = read;
      const revision = localRevision.current;
      void api<ImageProvidersResponse>("/api/agent/auth", { signal: read.signal })
        .then((result) => {
          if (disposed || read.signal.aborted || revision !== localRevision.current || aiSettingsSaveUnderWay()) return;
          if (editingNow.current) markExternalChange(result.providers);
          else applyLoaded(result);
        }).catch(() => undefined);
    });
    return () => { disposed = true; controller?.abort(); unsubscribe(); };
  }, [fixtureMode]);

  useEffect(() => {
    if (editing) apiKeyField.current?.focus();
  }, [editing]);

  function openKey(provider: string | null) {
    setEditing(provider);
    setApiKey("");
    setShowApiKey(false);
    setFeedback(null);
  }

  async function change(provider: string, kind: "save" | "remove") {
    const key = apiKey.trim();
    if (kind === "save" && !key) return;
    const release = beginAiSettingsSave();
    if (!release) return;
    localRevision.current += 1;
    setSaving({ provider, kind });
    setFeedback(null);
    try {
      const result = fixtureMode
        ? { providers: providers.map((item) => item.id === provider ? { ...item, configured: kind === "save" } : item) }
        : await api<ImageProvidersResponse>(kind === "save" ? "/api/agent/configure" : "/api/agent/auth", {
          method: kind === "save" ? "POST" : "DELETE",
          body: { scope: "agent", provider, ...(kind === "save" ? { apiKey: key } : {}) },
        });
      if (!live.current) return;
      setProviders(result.providers);
      openKey(null);
      setFeedback({ provider, text: kind === "save" ? "API key saved" : "API key removed" });
    } catch (caught) {
      if (live.current) setFeedback({ provider, error: true, text: errorText(caught) });
    } finally {
      if (live.current) setSaving(null);
      release();
    }
  }

  return <div className="assistant-settings-panel professional-setup">
    {credentialsNeedReentry ? <p className="ai-models-credentials-notice" role="status">
      Saved API keys could not be read. Add your keys again.
    </p> : null}
    {externalChange ? <div className="ai-models-external-change"><span>Image keys changed in another window.</span><button className="ui-control" type="button" disabled={mutationBusy} onClick={() => { localRevision.current += 1; openKey(null); setLoading(true); setLoadAttempt((current) => current + 1); }}>Reload</button></div> : null}
    <HarnessSection harnesses={harnesses ?? []} checking={checking} error={appError} onCheck={() => void check()} />
    <section className="ai-models-connection-section" aria-labelledby="ai-models-connection-heading">
      <header className="ai-models-connections-header">
        <h3 id="ai-models-connection-heading">Image Providers</h3>
      </header>
      <p className="ai-models-row-note">API keys for image generation.</p>
      {loading ? <div className="professional-loading-row" role="status"><RefreshCw className="spin" />Loading Image Providers…</div> : null}
      {loadError ? <div><Status feedback={{ provider: "", error: true, text: loadError }} /> <button className="ui-control" type="button" onClick={() => setLoadAttempt((current) => current + 1)}>Try Again</button></div> : null}
      <div className="ai-models-provider-list">
        {providers.map((item) => {
          const busy = mutationBusy || saving !== null;
          return <div className="ai-models-provider-item" key={item.id} data-provider-id={item.id}>
            <div className="ai-models-provider-row">
              <span className="ai-models-provider-row-main">
                <span className={item.configured ? "ai-models-status-dot connected" : "ai-models-status-dot"} aria-hidden="true" />
                <span className="ai-models-provider-name">{item.name}</span>
                <span className="ai-models-auth-badge">{item.configured ? "API Key Saved" : "Not Connected"}</span>
              </span>
              {editing === item.id ? null : <span className="ai-models-drawer-actions">
                <button className="ui-control" type="button" disabled={busy} onClick={() => openKey(item.id)}>{item.configured ? "Change Key" : "Add Key"}</button>
                {item.configured ? <button className="ui-control danger ai-models-remove-credential" type="button" disabled={busy} onClick={() => void change(item.id, "remove")}>{saving?.provider === item.id && saving.kind === "remove" ? "Removing…" : "Remove"}</button> : null}
              </span>}
            </div>
            {editing === item.id ? <form className="ai-models-key-connection" onSubmit={(event) => { event.preventDefault(); void change(item.id, "save"); }}>
              <label className="professional-field"><span className="professional-field-label">{item.configured ? "New API Key" : "API Key"}</span>
                <span className="ai-models-key-input"><input ref={apiKeyField} id="ai-models-api-key" type={showApiKey ? "text" : "password"} value={apiKey} onChange={(event) => { setApiKey(event.target.value); setFeedback(null); }} placeholder={`Paste ${item.name} API key`} autoComplete="off" spellCheck={false} disabled={busy} />
                  <button className="ai-models-key-visibility" type="button" aria-label={showApiKey ? "Hide API Key" : "Show API Key"} aria-pressed={showApiKey} disabled={busy} onClick={() => setShowApiKey((current) => !current)}>{showApiKey ? <EyeOff20Regular aria-hidden="true" /> : <Eye20Regular aria-hidden="true" />}</button>
                </span>
              </label>
              <div className="ai-models-drawer-bar">
                <div className="ai-models-drawer-actions">
                  <button className="ui-control" type="button" disabled={busy} onClick={() => openKey(null)}>Cancel</button>
                  <button className="ui-control ui-control--primary" type="submit" disabled={busy || !apiKey.trim()}>{saving?.provider === item.id ? "Saving…" : "Save Key"}</button>
                </div>
              </div>
            </form> : null}
            {feedback?.provider === item.id ? <Status feedback={feedback} /> : null}
          </div>;
        })}
      </div>
    </section>
  </div>;
}

/** What the browser preview shows: two AI agent apps ready, one image provider with a key. */
function fixtureAiProviders(): ImageProvidersResponse {
  return {
    providers: [{ id: "google", name: "Google", configured: true }, { id: "openai", name: "OpenAI", configured: false }],
  };
}

function Status({ feedback }: { feedback: Feedback }) {
  return <span className={feedback.error ? "ai-models-operation-status error" : "ai-models-operation-status"} role={feedback.error ? "alert" : "status"}>{feedback.text}</span>;
}

/**
 * True while the desktop app reports that saved API keys could not be
 * decrypted and were set aside. Re-read on model changes and when the window
 * regains focus, so it clears once the person adds a key again.
 */
function useCredentialsNeedReentry(fixtureMode: boolean): boolean {
  const [needed, setNeeded] = useState(false);
  useEffect(() => {
    if (fixtureMode) return;
    const getStatus = window.ampleFileDesktop?.settings?.getStatus;
    if (!getStatus) return;
    let disposed = false;
    const read = () => { void getStatus().then((status) => { if (!disposed) setNeeded(status?.credentialsNeedReentry === true); }).catch(() => undefined); };
    read();
    const unsubscribe = subscribeControlEvents((hint) => { if (hint === "models" || hint === "reset") read(); });
    window.addEventListener("focus", read);
    return () => { disposed = true; unsubscribe(); window.removeEventListener("focus", read); };
  }, [fixtureMode]);
  return needed;
}
