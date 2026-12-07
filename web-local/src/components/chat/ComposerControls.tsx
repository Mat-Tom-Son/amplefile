import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ChevronDown16Regular } from "@fluentui/react-icons";
import { providerStatusLabel, type ModelChoice } from "../../../../src/shared/model-defaults";
import { api, errorText } from "../../lib/api";
import { composerModelFilterThreshold, composerModelListView } from "../../lib/composer-model-list";
import { fixtureAiReady, fixtureDefaultModel } from "../../fixtures/settings-fixture";
import { requestConnectAi } from "../../lib/connect-ai";
import { nextMenuItemIndex, type MenuNavigationKey } from "../../lib/menu-navigation";
import { saveModelChoice } from "../../lib/model-choice";
import { displayModelLabel } from "../../lib/model-display";
import { thinkingLevelLabel } from "../../lib/thinking-levels";
import type { AgentHarness, AgentModel, AgentStatus, ComposerState, ConnectedFolderSummary, ConversationRuntime } from "../../types";
import { showToast } from "../../ui/feedback";
import { Loader2 } from "../chrome/icons";

export const fixtureConversationRuntime: ConversationRuntime = {
  model: { provider: "claudeAgent", id: "claude-sonnet-5-5", name: "Claude Sonnet 5.5" },
  usage: {
    contextTokens: 18_400,
    contextWindow: 128_000,
    contextPercent: 14.375,
    totalTokens: 26_700,
  },
  thinkingLevel: "medium",
  thinkingLevels: ["off", "minimal", "low", "medium", "high"],
  isStreaming: false,
  isCompacting: false,
  canCompact: false,
};

/** The context ring beside the model chip; its popover shows usage and compacts the Chat. */
export function ConversationContextControl({ runtime, busy, compacting, onCompact }: { runtime: ConversationRuntime; busy: boolean; compacting: boolean; onCompact: () => void }) {
  const [open, setOpen] = useState(false);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const menuId = useId();
  useDismissOnOutsideInteraction(open, containerRef, () => setOpen(false), triggerRef);
  const { contextTokens, contextWindow, totalTokens } = runtime.usage;
  const percent = runtime.usage.contextPercent === null
    ? null
    : Math.max(0, Math.min(100, runtime.usage.contextPercent));
  const warning = percent !== null && percent >= 85;
  const contextLabel = compacting ? "Compacting conversation context"
    : contextTokens === null || contextWindow === null || percent === null
      ? "Usage updates after the next reply"
      : `${Math.round(percent)}% used · ${formatTokenCount(contextTokens)} of ${formatTokenCount(contextWindow)} tokens`;
  const processed = totalTokens === null ? null : `${formatTokenCount(totalTokens)} tokens processed in this Chat`;
  return (
    <div className="composer-context-control" ref={containerRef} onBlurCapture={(event) => {
      if (event.relatedTarget instanceof Node && !event.currentTarget.contains(event.relatedTarget)) setOpen(false);
    }}>
      <button
        ref={triggerRef}
        className={`conversation-context-meter${warning ? " warning" : ""}${open ? " active" : ""}`}
        type="button"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        aria-label={`Context. ${contextLabel}`}
        title={processed ? `${contextLabel} · ${processed}` : contextLabel}
        onClick={() => setOpen((current) => !current)}
      >
        <span>{compacting ? "Compacting…" : "Context"}</span>
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <circle className="track" cx="12" cy="12" r="10" />
          {percent !== null ? <circle className="value" cx="12" cy="12" r="3.75" pathLength="100" strokeDasharray={`${percent} 100`} /> : null}
        </svg>
      </button>
      {open ? (
        <div className="composer-command-menu composer-context-menu" id={menuId} role="dialog" aria-label="Context">
          <div className="composer-context-body">
            {percent !== null && contextTokens !== null ? (
              <>
                <p className="composer-context-summary">
                  <strong>{Math.round(percent)}%</strong>
                  <span>{formatTokenCount(contextTokens)} of {formatTokenCount(contextWindow)} tokens</span>
                </p>
                <div className={warning ? "composer-context-bar warning" : "composer-context-bar"} aria-hidden="true">
                  <span style={{ width: `${percent}%` }} />
                </div>
              </>
            ) : (
              <p className="composer-context-summary pending">{compacting ? "Compacting…" : "Updates after the next reply"}</p>
            )}
            {processed && <p className="composer-context-detail">{processed}</p>}
          </div>
          <button
            className="composer-context-compact"
            type="button"
            disabled={!runtime.canCompact || busy || compacting}
            title={!runtime.canCompact ? "This harness does not offer compaction" : compacting ? undefined : busy ? "Compact between turns" : "Summarize earlier messages to free up context"}
            onClick={() => { setOpen(false); triggerRef.current?.focus(); onCompact(); }}
          >
            {compacting ? <Loader2 className="spin" size={13} aria-hidden="true" /> : null}
            {compacting ? "Compacting" : "Compact Chat"}
          </button>
        </div>
      ) : null}
    </div>
  );
}

// Composer chip menus are mutually exclusive: opening one closes any other,
// so no menu is left open (or half-closed) behind the one being used.
const openComposerChipMenus = new Set<() => void>();

/**
 * Keep chip menus inside the Chat, including the centered New Chat composer,
 * and inside the panel for the message box under Info, which has no Chat.
 */
function useComposerMenuBounds(open: boolean, containerRef: React.RefObject<HTMLElement | null>): void {
  useLayoutEffect(() => {
    const control = containerRef.current;
    const panel = control?.closest<HTMLElement>(".chat-panel, .fm-panel, .popover");
    if (!open || !control || !panel) return;
    const update = () => {
      const bounds = panel.getBoundingClientRect();
      const anchor = control.getBoundingClientRect();
      const above = Math.max(0, anchor.top - bounds.top - 9);
      const below = Math.max(0, bounds.bottom - anchor.bottom - 9);
      control.dataset.menuPlacement = below > above ? "below" : "above";
      control.style.setProperty("--composer-menu-available-height", `${Math.max(above, below)}px`);
      // Room for a menu that opens from the control's left edge toward the right.
      control.style.setProperty("--composer-menu-room-rightward", `${Math.max(0, bounds.right - anchor.left - 8)}px`);
      // And for one that opens from the control's right edge toward the left.
      control.style.setProperty("--composer-menu-room-leftward", `${Math.max(0, anchor.right - bounds.left - 8)}px`);
    };
    update();
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(update);
    observer?.observe(panel);
    observer?.observe(control);
    window.addEventListener("resize", update);
    return () => { observer?.disconnect(); window.removeEventListener("resize", update); };
  }, [open, containerRef]);
}

function useDismissOnOutsideInteraction(
  open: boolean,
  containerRef: React.RefObject<HTMLElement | null>,
  close: () => void,
  triggerRef?: React.RefObject<HTMLElement | null>,
): void {
  useComposerMenuBounds(open, containerRef);
  const closeRef = useRef(close);
  closeRef.current = close;
  useEffect(() => {
    if (!open) return;
    const closeThis = () => closeRef.current();
    for (const closeOther of [...openComposerChipMenus]) closeOther();
    openComposerChipMenus.add(closeThis);
    function handlePointerDown(event: PointerEvent): void {
      if (event.target instanceof Node && containerRef.current?.contains(event.target)) return;
      closeThis();
    }
    function handleKeyDown(event: KeyboardEvent): void {
      if (event.key !== "Escape" || event.isComposing || event.keyCode === 229) return;
      // Escape inside the menu (such as its search field) returns focus to
      // the chip instead of dropping it on the page when the menu unmounts.
      if (triggerRef?.current && document.activeElement instanceof Node && containerRef.current?.contains(document.activeElement)) {
        event.preventDefault();
        triggerRef.current.focus({ preventScroll: true });
      }
      event.stopPropagation();
      closeThis();
    }
    document.addEventListener("pointerdown", handlePointerDown, true);
    document.addEventListener("keydown", handleKeyDown, true);
    return () => {
      openComposerChipMenus.delete(closeThis);
      document.removeEventListener("pointerdown", handlePointerDown, true);
      document.removeEventListener("keydown", handleKeyDown, true);
    };
  }, [open, containerRef, triggerRef]);
}

interface ComposerModelPickerProps {
  connectedFolderId: string | null;
  ownerName: string;
  fixtureMode: boolean;
  revision: number;
  disabled?: boolean;
  composer: ComposerState | null;
  runtime?: ConversationRuntime | null;
  onSaved: () => void;
  onOpenModelSettings?: (page?: "providers") => void;
  conversationId?: string | null;
  onComposerChange: (state: ComposerState) => void;
  onRuntimeChange?: (runtime: ConversationRuntime) => void;
  onError: (error: string) => void;
}

type ComposerModelList = { connectedFolderId: string | null; revision: number; models: AgentModel[]; status: AgentStatus; harnesses?: AgentHarness[]; ownChoice?: boolean };

export function ComposerModelPicker({ connectedFolderId, fixtureMode, revision, disabled, composer, runtime,
  ownerName, onSaved, onOpenModelSettings, conversationId, onComposerChange, onRuntimeChange, onError }: ComposerModelPickerProps) {
  const shownModel = runtime?.model ?? composer?.model ?? null;
  const label = shownModel ? shownModel.name || displayModelLabel(shownModel.provider, shownModel.id) : "Choose Model";
  const ariaLabel = `Change the model saved for ${ownerName}. Selected model: ${label}`;
  const state = runtime ?? composer;
  const levels = state?.thinkingLevels ?? [];
  const reasoning = state && levels.length > 1 ? { level: state.thinkingLevel, levels } : null;
  const [open, setOpen] = useState(false);
  const [list, setList] = useState<ComposerModelList | null>(null);
  const [loading, setLoading] = useState(false);
  const [readAttempt, setReadAttempt] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [focusedLevel, setFocusedLevel] = useState<string | null>(null);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const optionsRef = useRef<HTMLDivElement | null>(null);
  const pendingFocusRef = useRef<"start" | "end" | null>(null);
  const menuId = useId();
  useDismissOnOutsideInteraction(open, containerRef, () => setOpen(false), triggerRef);
  useEffect(() => {
    if (disabled) setOpen(false);
  }, [disabled]);
  useEffect(() => {
    if (open) return;
    setList(null);
    setError(null);
    setQuery("");
    setFocusedLevel(null);
  }, [open]);
  useEffect(() => {
    if (!open || fixtureMode) return;
    const controller = new AbortController();
    setLoading(true);
    setError(null);
    const params = new URLSearchParams(connectedFolderId ? { scope: "connected-folder", connectedFolderId } : { scope: "agent" });
    void api<{ models: AgentModel[]; status: AgentStatus; harnesses?: AgentHarness[]; harnessOwnChoice?: boolean }>(`/api/agent/models?${params.toString()}`, { signal: controller.signal })
      .then((result) => {
        if (controller.signal.aborted) return;
        setList({ connectedFolderId, revision, models: result.models, status: result.status, harnesses: result.harnesses, ownChoice: result.harnessOwnChoice });
      })
      .catch((caught) => {
        if (!controller.signal.aborted) setError(errorText(caught));
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [open, fixtureMode, connectedFolderId, revision, readAttempt]);

  const currentList = list && list.connectedFolderId === connectedFolderId && list.revision === revision ? list : null;
  const fixtureModel = fixtureMode ? shownModel : null;
  const catalog = fixtureMode ? undefined : currentList?.models;
  const models = useMemo<AgentModel[]>(() => {
    if (!open) return [];
    if (fixtureModel) return [{ ...fixtureModel, authConfigured: true }];
    return catalog?.filter((model) => model.authConfigured) ?? [];
  }, [open, catalog, fixtureModel]);
  const saved = !fixtureMode && currentList?.status.configured && currentList.status.provider && currentList.status.model
    ? { provider: currentList.status.provider, id: currentList.status.model }
    : shownModel;
  const filterable = models.length > composerModelFilterThreshold;
  const filter = filterable ? query : "";
  const savedProvider = saved?.provider;
  const savedId = saved?.id;
  const view = useMemo(() => composerModelListView(models, filter, savedProvider && savedId ? { provider: savedProvider, id: savedId } : null),
    [models, filter, savedProvider, savedId]);
  const heading = "Model for Next Message";
  // Apps that cannot run a Chat still link to setup.
  const followsDefault = currentList?.ownChoice === false;
  const waitingApps = connectedFolderId ? currentList?.harnesses?.filter((harness) => !harness.ready || !harness.models.length) ?? [] : [];
  const noMatches = filterable && query.trim() !== "" && !view.current && !view.groups.length;

  // Keep one Tab stop across models, Use Default, and apps awaiting setup.
  // Arrow navigation moves that stop without saving a new model.
  function updateOptionTabStop() {
    const options = optionsRef.current?.querySelectorAll<HTMLButtonElement>('button[role="option"]:not(:disabled)');
    if (!options?.length) return;
    const focused = document.activeElement;
    const target = Array.from(options).find(option => option === focused)
      ?? optionsRef.current?.querySelector<HTMLButtonElement>('[aria-selected="true"]:not(:disabled)') ?? options[0];
    for (const option of options) option.tabIndex = option === target ? 0 : -1;
  }
  useLayoutEffect(updateOptionTabStop, [open, currentList, filter, saving]);

  function focusOption(edge: "start" | "end"): boolean {
    const options = optionsRef.current?.querySelectorAll<HTMLButtonElement>('button[role="option"]:not(:disabled)');
    const option = options?.[edge === "end" ? options.length - 1 : 0];
    option?.focus({ preventScroll: true });
    option?.scrollIntoView?.({ block: "nearest" });
    return Boolean(option);
  }

  useEffect(() => {
    if (!open) { pendingFocusRef.current = null; return; }
    if (pendingFocusRef.current && focusOption(pendingFocusRef.current)) pendingFocusRef.current = null;
  }, [open, models.length]);

  // The levels are one Tab stop: the chosen level, or while focus is among
  // them, the level it is on, so Tab and Shift+Tab leave the group from any
  // level. Arrow keys move among them and Space or Enter chooses one:
  // choosing saves it and closes the menu, so moving alone must not choose.
  const levelTabStop = focusedLevel && reasoning?.levels.includes(focusedLevel) ? focusedLevel
    : reasoning?.levels.includes(reasoning.level) ? reasoning.level : reasoning?.levels[0];

  function navigateLevels(event: React.KeyboardEvent<HTMLDivElement>): void {
    const key: MenuNavigationKey | null = event.key === "ArrowRight" || event.key === "ArrowDown" ? "ArrowDown"
      : event.key === "ArrowLeft" || event.key === "ArrowUp" ? "ArrowUp"
        : event.key === "Home" || event.key === "End" ? event.key : null;
    if (!key) return;
    const levels = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('button[role="radio"]'));
    const next = nextMenuItemIndex(levels.indexOf(document.activeElement as HTMLButtonElement), levels.length, key);
    if (next === null) return;
    event.preventDefault();
    levels[next]?.focus({ preventScroll: true });
  }

  function navigateOptions(event: React.KeyboardEvent<HTMLDivElement>): void {
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    const options = Array.from(optionsRef.current?.querySelectorAll<HTMLButtonElement>('button[role="option"]:not(:disabled)') ?? []);
    const next = nextMenuItemIndex(options.indexOf(document.activeElement as HTMLButtonElement), options.length, event.key as MenuNavigationKey);
    if (next === null) return;
    event.preventDefault();
    options[next]?.focus({ preventScroll: true });
    options[next]?.scrollIntoView?.({ block: "nearest" });
  }

  function renderOption(model: AgentModel) {
    const selected = saved?.provider === model.provider && saved.id === model.id;
    const key = `${model.provider}/${model.id}`;
    return (
      <button
        key={key}
        type="button"
        role="option"
        aria-selected={selected}
        className={selected ? "active" : undefined}
        disabled={Boolean(saving)}
        onClick={() => void chooseModel(model)}
      >
        <span className="composer-model-name">{model.name || model.id}</span>
        {saving === key ? <Loader2 className="spin" size={12} aria-hidden="true" /> : null}
      </button>
    );
  }

  const reasoningWrite = useRef(0);
  useEffect(() => () => { reasoningWrite.current++; }, [connectedFolderId, conversationId, shownModel?.provider, shownModel?.id]);
  async function changeReasoning(level: string) {
    const write = ++reasoningWrite.current;
    try {
      if (conversationId && runtime && onRuntimeChange) {
        const scope = connectedFolderId ? `connected-folders/${encodeURIComponent(connectedFolderId)}` : "amplefile-agent";
        const next = fixtureMode ? { ...runtime, thinkingLevel: level } : (await api<{ runtime: ConversationRuntime }>(
          `/api/${scope}/conversations/${encodeURIComponent(conversationId)}/thinking`, { method: "POST", body: { level } },
        )).runtime;
        if (write !== reasoningWrite.current) return;
        onRuntimeChange(next);
      } else {
        const scope = connectedFolderId ? { scope: "connected-folder", connectedFolderId } : { scope: "agent" };
        const next = fixtureMode && composer ? { ...composer, thinkingLevel: level } : (await api<{ composer: ComposerState }>(
          "/api/agent/thinking", { method: "POST", body: { ...scope, level } },
        )).composer;
        if (write !== reasoningWrite.current) return;
        onComposerChange(next);
      }
      if (connectedFolderId) showToast({ text: `Reasoning level: ${thinkingLevelLabel(level)}`, tone: "success" });
    } catch (caught) {
      if (write === reasoningWrite.current) onError(errorText(caught));
    }
  }

  function chooseModel(model: AgentModel) {
    return choose({ provider: model.provider, model: model.id }, `${model.provider}/${model.id}`, model.name || model.id);
  }

  async function choose(choice: ModelChoice | null, key: string, label: string): Promise<void> {
    if (saving) return;
    // Keep keyboard focus when the selected option is disabled or unmounted.
    triggerRef.current?.focus({ preventScroll: true });
    if (fixtureMode) {
      setOpen(false);
      return;
    }
    setSaving(key);
    setError(null);
    try {
      await saveModelChoice(connectedFolderId ? { kind: "connected-folder", connectedFolderId } : { kind: "agent" }, choice);
      setOpen(false);
      onSaved();
      if (connectedFolderId) showToast({ text: `${heading}: ${label}`, tone: "success" });
    } catch (caught) {
      setError(errorText(caught));
    } finally {
      setSaving(null);
    }
  }

  return (
    <div className="composer-model-control" ref={containerRef} onBlurCapture={(event) => {
      if (event.relatedTarget instanceof Node && !event.currentTarget.contains(event.relatedTarget)) setOpen(false);
    }}>
      <button
        ref={triggerRef}
        className={open ? "composer-model-chip configured active" : "composer-model-chip configured"}
        type="button"
        aria-disabled={disabled || undefined}
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        aria-label={reasoning ? `${ariaLabel}. Reasoning: ${thinkingLevelLabel(reasoning.level)}` : ariaLabel}
        title={[`Model for Next Message: ${label}`, reasoning ? `Reasoning: ${thinkingLevelLabel(reasoning.level)}` : null, disabled ? "Model and reasoning changes apply between turns" : null].filter(Boolean).join(" · ")}
        onClick={() => { if (!disabled) setOpen((current) => !current); }}
        onKeyDown={(event) => {
          if (disabled || (event.key !== "ArrowDown" && event.key !== "ArrowUp")) return;
          event.preventDefault();
          const edge = event.key === "ArrowUp" ? "end" : "start";
          pendingFocusRef.current = open && focusOption(edge) ? null : edge;
          setOpen(true);
        }}
      >
        <span className="conversation-context-model">{label}</span>
        {reasoning ? <span className="composer-model-reasoning">{thinkingLevelLabel(reasoning.level)}</span> : null}
        <ChevronDown16Regular className="composer-model-caret" aria-hidden="true" />
      </button>
      {open ? (
        <div className="composer-command-menu composer-model-menu" id={menuId}>
          <div className="composer-command-menu-heading"><span>{heading}</span></div>
          {filterable ? (
            <input
              className="composer-model-filter"
              type="search"
              value={query}
              placeholder="Search models"
              aria-label="Search models"
              autoFocus
              spellCheck={false}
              autoComplete="off"
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing || event.keyCode === 229) return;
                if (event.key === "Enter") {
                  // The composer is a form; Enter here picks, never sends.
                  event.preventDefault();
                  const first = query.trim() ? view.current ?? view.groups[0]?.models[0] : undefined;
                  if (first) void chooseModel(first);
                  return;
                }
                if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                  event.preventDefault();
                  focusOption(event.key === "ArrowUp" ? "end" : "start");
                }
              }}
            />
          ) : null}
          {models.length || (!filter.trim() && (currentList?.ownChoice || (onOpenModelSettings && waitingApps.length))) ? (
            <div className="composer-model-options" role="listbox" aria-label={heading} ref={optionsRef} onFocus={updateOptionTabStop} onKeyDown={navigateOptions}>
              {view.current ? (
                <div className="composer-model-group" role="group" aria-label={followsDefault ? "Default" : "Current"}>
                  {view.groups.length || followsDefault ? <div className="composer-model-provider" aria-hidden="true">{followsDefault ? "Default" : "Current"}</div> : null}
                  {renderOption(view.current)}
                </div>
              ) : null}
              {currentList?.ownChoice && !filter.trim() ? (
                <div className="composer-model-group">
                  <button type="button" role="option" aria-selected={false} disabled={Boolean(saving)} onClick={() => void choose(null, "default", "Default")}>
                    <span className="composer-model-name">Use Default</span>
                    {saving === "default" ? <Loader2 className="spin" size={12} aria-hidden="true" /> : null}
                  </button>
                </div>
              ) : null}
              {view.groups.map((group) => (
                <div className="composer-model-group" role="group" aria-label={group.name} key={group.provider}>
                  {view.providerCount > 1 ? <div className="composer-model-provider" aria-hidden="true">{group.name}</div> : null}
                  {group.models.map(renderOption)}
                </div>
              ))}
              {noMatches ? <div className="composer-model-status" role="status">No Matching Models</div> : null}
              {filter.trim() || !onOpenModelSettings ? null : waitingApps.map((harness) => (
                <button key={harness.id} type="button" role="option" aria-selected={false} className="composer-model-waiting" title={`Set up ${harness.name} in AI Providers`} onClick={() => { setOpen(false); onOpenModelSettings?.("providers"); }}>
                  <span className="composer-model-name">{harness.name}</span>
                  <span className="composer-model-waiting-status">{providerStatusLabel(harness)}</span>
                </button>
              ))}
            </div>
          ) : null}
          {!models.length && !error ? <div className="composer-model-status" role="status">{loading ? "Loading Models…" : "No AI Agent App Ready"}</div> : null}
          {error ? <div className="composer-model-error" role="alert">{error} {!currentList && <button type="button" onClick={() => setReadAttempt(value => value + 1)}>Try Again</button>}</div> : null}
          {reasoning ? (
            <div className="composer-reasoning">
              <div className="composer-command-menu-heading" id={`${menuId}-reasoning`}>
                <span>{runtime ? "Reasoning for This Chat" : "Reasoning"}</span>
              </div>
              <div
                className="composer-reasoning-levels"
                role="radiogroup"
                aria-labelledby={`${menuId}-reasoning`}
                onKeyDown={navigateLevels}
                onBlur={(event) => {
                  if (!(event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget))) setFocusedLevel(null);
                }}
              >
                {reasoning.levels.map((level) => (
                  <button
                    key={level}
                    type="button"
                    role="radio"
                    aria-checked={level === reasoning.level}
                    tabIndex={level === levelTabStop ? 0 : -1}
                    onFocus={() => setFocusedLevel(level)}
                    className={level === reasoning.level ? "active" : undefined}
                    onClick={() => {
                      setOpen(false);
                      triggerRef.current?.focus({ preventScroll: true });
                      if (level !== reasoning.level) void changeReasoning(level);
                    }}
                  >
                    {thinkingLevelLabel(level)}
                  </button>
                ))}
              </div>
            </div>
          ) : null}
          {onOpenModelSettings ? <button
            className="composer-model-settings"
            type="button"
            onClick={() => {
              setOpen(false);
              onOpenModelSettings?.();
            }}
          >
            Model Settings
          </button> : null}
        </div>
      ) : null}
    </div>
  );
}

export function useWorkerModel(connectedFolderId: string, fixtureMode: boolean, revision: number) {
  const [modelStatus, setModelStatus] = useState<AgentStatus | null>(null);
  const [composerState, setComposerState] = useState<ComposerState | null>(null);
  useEffect(() => {
    let cancelled = false;
    if (fixtureMode) {
      const model = fixtureAiReady() ? fixtureDefaultModel() : undefined;
      setModelStatus({ ready: !!model, configured: !!model, provider: model?.provider ?? null, model: model?.id ?? null, error: null });
      setComposerState({ model, thinkingLevel: fixtureConversationRuntime.thinkingLevel, thinkingLevels: fixtureConversationRuntime.thinkingLevels ?? [] });
      return;
    }
    void Promise.allSettled([
      api<{ status: AgentStatus }>(`/api/agent/status?connectedFolderId=${encodeURIComponent(connectedFolderId)}`),
      api<{ composer: ComposerState }>(`/api/agent/composer?scope=connected-folder&connectedFolderId=${encodeURIComponent(connectedFolderId)}`),
    ]).then(([statusResult, composerResult]) => {
      if (cancelled) return;
      setModelStatus(statusResult.status === "fulfilled" ? statusResult.value.status : null);
      setComposerState(composerResult.status === "fulfilled" ? composerResult.value.composer : null);
    });
    return () => { cancelled = true; };
  }, [connectedFolderId, fixtureMode, revision]);
  return { modelStatus, composerState, setComposerState };
}

/** Set Up AI, where the model would be, when no AI agent app can run a model. */
export function SetUpAiButton({ then }: { then?: () => void }) {
  return <button className="composer-connect-ai composer-set-up-ai" type="button" onClick={async () => { if (await requestConnectAi()) then?.(); }} title="Choose a default AI agent app">Set Up AI</button>;
}

/**
 * The model for this Connected Folder's new Chats, under the file manager's message
 * box (docs/product-model.md, the file manager window): the same chip
 * and menu as the Chat composer, or Set Up AI when no AI is connected yet.
 */
export function WorkerModelRow({ connectedFolder, fixtureMode, revision = 0, onOpenModelSettings }: {
  connectedFolder: Pick<ConnectedFolderSummary, "id" | "name">;
  fixtureMode: boolean;
  /** Changes when AI is connected or the model configuration changes elsewhere. */
  revision?: number;
  onOpenModelSettings?: (page?: "providers") => void;
}) {
  const [localRevision, setLocalRevision] = useState(0);
  const { modelStatus, composerState, setComposerState } = useWorkerModel(connectedFolder.id, fixtureMode, revision + localRevision);
  const reload = () => setLocalRevision((value) => value + 1);
  if (!modelStatus) return null;
  if (!modelStatus.ready) return <div className="composer-panel-meta"><SetUpAiButton then={reload} /></div>;
  return <div className="composer-panel-meta">
    <ComposerModelPicker connectedFolderId={connectedFolder.id} ownerName={connectedFolder.name} fixtureMode={fixtureMode}
      revision={revision} composer={composerState} onComposerChange={setComposerState} onError={text => showToast({ text, tone: "error" })}
      onOpenModelSettings={onOpenModelSettings} onSaved={reload} />
  </div>;
}

function formatTokenCount(value: number | null): string {
  if (value === null) return "unknown";
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(value >= 10_000_000 ? 0 : 1).replace(/\.0$/, "")}m`;
  if (value >= 1_000) return `${(value / 1_000).toFixed(value >= 100_000 ? 0 : 1).replace(/\.0$/, "")}k`;
  return value.toLocaleString();
}

