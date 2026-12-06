import { clientTurnIdentity, messageIdentity, steerChat } from "../../lib/chat-delivery";
import { useTranscriptScroll } from "./useTranscriptScroll";
import { readChatTranscript, visibleChatMessage, type ChatTranscript } from "../../lib/chat-transcript";
import { EarlierMessages, TranscriptPath, TranscriptRows } from "./TranscriptRows";
import { ChatNotice } from "./ChatNotice";
import { ChatComposer } from "./ChatComposer";
import type { MentionFolderOption } from "./FolderMentionMenu";
import { addressedFolderIds } from "../../lib/folder-mentions";
import { useConnectedFolderIdentityResolver } from "../../lib/connected-folder-appearance-context";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useWorkRequest } from "../../hooks/useWorkRequest";
import { WorkRequest, openWorkFile } from "./WorkRequest";
import type * as React from "react";
import { ArrowDown20Regular } from "@fluentui/react-icons";
import { Archive, Clock3, Loader2, X } from "../chrome/icons";

import { chatDraftDebounceMs, connectedFolderPathDragType } from "../../constants";
import { createFixtureContextAttachment, fixtureConversationSummary } from "../../fixtures/shared";
import { ChatQueueConflict, ApiError, api, createEventSource, errorText, isTransientNetworkError, rawErrorMessage } from "../../lib/api";
import { requestConnectAi } from "../../lib/connect-ai";
import { createChatTurnStateGate, observeChatTurnState } from "../../lib/chat-turn-state";
import { draggedConnectedFolderPaths, hasNativeFiles } from "../../lib/file-actions";
import {
  chatDisplayTitle,
  chatDraftStorageKey,
  clearStoredChatDraft,
  clearStoredPendingChatSend,
  latestTranscriptTime,
  modelConversationTitle,
  readStoredChatDraft,
  readStoredPendingChatSend,
  writeStoredChatDraft,
  writeStoredPendingChatSend,
} from "../../lib/format";
import { latestAssistantMessage as findLatestAssistantMessage, settledTurnHasNewAssistantMessage } from "../../lib/chat-turn-artifacts";
import { useLiveReply } from "./useLiveReply";
import { batchChatFileLinks } from "../../lib/chat-file-link-batches";
import { resolveFixtureConnectedFolderPathCandidates } from "../../lib/connected-folder-path-links";
import { connectedFolderIdentityStyle } from "../../lib/connected-folder-identity";
import type {
  ChatLifecycleView, ChatSendFailure, ChatSendRequest, ChatMessage, ChatStreamEvent, ContextAttachment, ConversationRuntime, ConversationSummary, PendingChatSend, RuntimePreviewEntry, TreeEntry, ConnectedFolderCustomizationMap, ConnectedFolderFixtureConversation, ConnectedFolderSummary } from "../../types";
import { ComposerModelPicker, ConversationContextControl, fixtureConversationRuntime, SetUpAiButton, useWorkerModel } from "./ComposerControls";
export { WorkerModelRow } from "./ComposerControls";
import { AttachmentChip } from "./AttachmentChip";
import { FluentGlyph, ConnectedFolderIconGlyph } from "../chrome/common";
import { isVisibleStep } from "./activity";
import { QueuedMessageSync, type ChatQueueState } from "../../lib/queued-message-sync";
import { ChatMessageRow, LiveReplyRow, continueInterruptedTurnMessage, copyMarkdownToClipboard } from "./messages";
import { TurnAnnouncer, chatTurnStatus } from "./TurnAnnouncer";
import { showToast } from "../../ui/feedback";

const emptyFixtureTreeEntries: TreeEntry[] = [];

/**
 * Extracts pasted image files from the clipboard as a fresh DataTransfer with
 * descriptive names, or null when the paste carries no images (plain text
 * pastes stay untouched).
 */
function pastedImageTransfer(clipboard: DataTransfer | null, now: Date = new Date()): DataTransfer | null {
  if (!clipboard) return null;
  const images = Array.from(clipboard.files).filter((file) => file.type.startsWith("image/"));
  if (!images.length) return null;
  const stamp = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")} ${String(now.getHours()).padStart(2, "0")}.${String(now.getMinutes()).padStart(2, "0")}.${String(now.getSeconds()).padStart(2, "0")}`;
  const transfer = new DataTransfer();
  images.forEach((file, index) => {
    const extension = file.name.includes(".") ? file.name.slice(file.name.lastIndexOf(".")) : `.${file.type.split("/")[1] ?? "png"}`;
    const name = file.name && file.name !== `image${extension}`
      ? file.name
      : `Pasted image ${stamp}${images.length > 1 ? ` (${index + 1})` : ""}${extension}`;
    transfer.items.add(new File([file], name, { type: file.type, lastModified: file.lastModified }));
  });
  return transfer;
}

const emptyMentionFolders: readonly MentionFolderOption[] = [];

export function ChatPanel({
  surfaceTabId,
  connectedFolder,
  connectedFolderCustomizations,
  modelConfigurationRevision = 0,
  active = true,
  targetConversationId = null,
  sendRequest = null,
  onSendRequestConsumed,
  failedSend,
  onSendFailureChange,
  onAddPathToChatContext,
  onUploadDroppedFiles,
  onOpenConnectedFolderFile,
  onConversationActivated,
  onConversationsChanged,
  onRunningChange,
  onSettled,
  onViewed,
  lifecycleView = "active",
  onResumeConversation,
  onAgentFinished,
  onOpenModelSettings,
  fixtureMode = false,
  fixtureConversations,
  fixtureTreeEntries = emptyFixtureTreeEntries,
  mentionFolders = emptyMentionFolders,
}: {
  surfaceTabId: string;
  connectedFolder: ConnectedFolderSummary;
  connectedFolderCustomizations: ConnectedFolderCustomizationMap;
  modelConfigurationRevision?: number;
  active?: boolean;
  targetConversationId?: string | null;
  /** Sends at once with these references (the file manager's message box). */
  sendRequest?: ChatSendRequest | null;
  onSendRequestConsumed?: (id: number) => void;
  failedSend?: ChatSendFailure | null;
  onSendFailureChange?: (failure: ChatSendFailure | null) => void;
  onAddPathToChatContext?: (paths: readonly string[]) => void;
  onUploadDroppedFiles?: (dataTransfer: DataTransfer) => Promise<string[]>;
  onOpenConnectedFolderFile?: (path: string) => void;
  onConversationActivated?: (conversation: ConversationSummary | null) => void;
  onConversationsChanged?: (conversations: ConversationSummary[]) => void;
  onRunningChange?: (conversationId: string, running: boolean) => void;
  onSettled?: (conversationId: string, needsAttention: boolean) => void;
  onViewed?: (conversationId: string) => void;
  lifecycleView?: ChatLifecycleView;
  onResumeConversation?: () => void | Promise<void>;
  onAgentFinished: () => void | Promise<void>;
  onOpenModelSettings?: (page?: "providers") => void;
  fixtureMode?: boolean;
  fixtureConversations?: ConnectedFolderFixtureConversation[];
  fixtureTreeEntries?: TreeEntry[];
  /** Workers this composer can address with @, nested Connected Folders first. */
  mentionFolders?: readonly MentionFolderOption[];
}) {
  const [conversation, setConversation] = useState<ConversationSummary | null>(null);
  const workState = useWorkRequest(!fixtureMode && conversation ? `/api/connected-folders/${encodeURIComponent(connectedFolder.id)}/conversations/${encodeURIComponent(conversation.id)}/work` : null, { shown: active });
  const requestBusy = Boolean(workState.work?.canStop && workState.work.state !== "waiting");
  const activeRef = useRef(active);
  const onRunningChangeRef = useRef(onRunningChange);
  const onSettledRef = useRef(onSettled);
  const onViewedRef = useRef(onViewed);
  activeRef.current = active;
  onRunningChangeRef.current = onRunningChange;
  onSettledRef.current = onSettled;
  onViewedRef.current = onViewed;
  const [conversations, setConversations] = useState<ConversationSummary[]>([]);
  const [listedFolderId, setListedFolderId] = useState<string | null>(null);
  const conversationsRef = useRef<ConversationSummary[]>([]);
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  // The past Chat whose messages are still on their way.
  const [openingConversationId, setOpeningConversationId] = useState<string | null>(null);
  const messagesRef = useRef<ChatMessage[]>([]);
  const conversationIdRef = useRef<string | null>(null);
  const targetIdRef = useRef(targetConversationId);
  targetIdRef.current = targetConversationId;
  const turnPreviousAssistantMessageIdRef = useRef<string | null | undefined>(undefined);
  const [draft, setDraft] = useState("");
  const queueOwner = useRef<{ folderId: string; chatId?: string; sync: QueuedMessageSync } | null>(null);
  if (!queueOwner.current || queueOwner.current.folderId !== connectedFolder.id || queueOwner.current.chatId !== conversation?.id) {
    queueOwner.current = { folderId: connectedFolder.id, chatId: conversation?.id, sync: new QueuedMessageSync() };
  }
  const queueSync = queueOwner.current.sync;
  const [, refreshQueue] = useState(0);
  const publishQueue = () => refreshQueue(count => count + 1);
  const queuedSend = queueSync.content;
  const queuedHeld = queueSync.held;
  const [running, setRunning] = useState(false);
  const runningRef = useRef(false);
  const [settlementPending, setSettlementPending] = useState(false);
  // The turn's reply, thinking, and tool steps as they stream (live-reply-model.ts).
  const liveReply = useLiveReply();
  const {
    text: streamingAssistant,
    steps: runtimePreviews,
  } = liveReply.reply;
  const activeStreamTurnIdRef = useRef<string | null>(null);
  const [notice, setNotice] = useState<{ text: string; retry?: () => void } | null>(null);
  const error = notice?.text;
  function setError(text: string | null, retry?: () => void) {
    setNotice(text ? { text, retry } : null);
  }
  const [contextAttachments, setContextAttachments] = useState<ContextAttachment[]>([]);
  const [attachingPath, setAttachingPath] = useState<string | null>(null);
  const [copiedMessageId, setCopiedMessageId] = useState<string | null>(null);
  const [dragActive, setDragActive] = useState(false);
  const [conversationRuntime, setConversationRuntime] = useState<ConversationRuntime | null>(null);
  const [compactPending, setCompactPending] = useState(false);
  const [composerModelRevision, setComposerModelRevision] = useState(0);
  const { modelStatus, composerState, setComposerState } = useWorkerModel(connectedFolder.id, fixtureMode, modelConfigurationRevision + composerModelRevision);
  const connectedFolderIdentityFor = useConnectedFolderIdentityResolver();
  const connectedFolderIdentity = useMemo(
    () => connectedFolderIdentityFor(connectedFolder, connectedFolderCustomizations),
    [connectedFolder, connectedFolderCustomizations, connectedFolderIdentityFor],
  );

  // A Chat reports running only while it is mounted and showing that
  // conversation. Leaving it (unmount, or another conversation) withdraws the
  // report; the host activity report keeps the dot for a turn still running.
  useEffect(() => {
    const conversationId = conversation?.id;
    if (!conversationId) return;
    const busy = running || requestBusy;
    onRunningChangeRef.current?.(conversationId, busy);
    if (!busy) return;
    return () => { onRunningChangeRef.current?.(conversationId, false); };
  }, [conversation?.id, running, requestBusy]);

  useEffect(() => {
    if (active && conversation?.id) onViewedRef.current?.(conversation.id);
  }, [active, conversation?.id]);
  // The composer takes focus whenever this Chat tab becomes the active one, so
  // typing works immediately — without stealing from a dialog, another text
  // field, or an editor the person is already in.
  useEffect(() => {
    if (!active || lifecycleView !== "active") return;
    // A zero timeout (not rAF) so the focus claim also lands while the window
    // is occluded or freshly restored, after the activation commit settles.
    const timer = window.setTimeout(() => {
      const focused = document.activeElement;
      if (focused instanceof HTMLElement && focused !== document.body
        && (focused.matches("input, textarea, select, [contenteditable]") || focused.closest('[role="dialog"]'))) return;
      composerTextareaRef.current?.focus({ preventScroll: true });
    }, 0);
    return () => window.clearTimeout(timer);
  }, [active, conversation?.id, lifecycleView]);
  const { attach: attachTranscript, pinned: userPinnedToBottom, setPinned, onScroll: updateScrollPosition, followLatest: scrollMessagesToBottom } =
    useTranscriptScroll(conversation?.id ?? null, active);
  const composerTextareaRef = useRef<HTMLTextAreaElement | null>(null);
  const connectedFolderIdRef = useRef(connectedFolder.id);
  const messagesLoadGenerationRef = useRef(0);
  // The transcript last read and its revision: a read the host answers
  // "unchanged" reuses it instead of fetching the whole transcript again.
  const transcriptReadRef = useRef<ChatTranscript | null>(null);
  const runtimeUpdateRevisionRef = useRef(0);
  const compactionNoticeOwnersRef = useRef(new Map<string, string>());
  const settlingTurnRef = useRef(false);
  const settlementRetryTimerRef = useRef<number | null>(null);
  useEffect(() => () => {
    messagesLoadGenerationRef.current++;
    cancelSettlementRetry();
  }, [connectedFolder.id]);
  const eventStreamReadyConversationIdRef = useRef<string | null>(null);
  const pendingSendRef = useRef<PendingChatSend | null>(null);
  const postingPendingSendRef = useRef(false);
  const suppressMessageEnterIdsRef = useRef<Set<string>>(new Set());
  const transientConversationIdsRef = useRef<Set<string>>(new Set());
  const scriptPlaybackStateRef = useRef<"idle" | "playing" | "done">("idle");
  const scriptPlaybackTimerRef = useRef<number | null>(null);
  const activeDraftStorageKeyRef = useRef<string | null>(null);
  const draftRef = useRef(draft);
  const draftStorageKey = useMemo(
    () => chatDraftStorageKey(
      connectedFolder.id,
      targetConversationId ?? conversation?.id ?? null,
      surfaceTabId === `chat:${connectedFolder.id}:new` ? null : surfaceTabId,
    ),
    [connectedFolder.id, targetConversationId, conversation?.id, surfaceTabId],
  );
  runningRef.current = running;
  messagesRef.current = messages;
  conversationIdRef.current = conversation?.id ?? null;

  function beginTurnArtifactTracking(): void {
    if (turnPreviousAssistantMessageIdRef.current !== undefined) return;
    turnPreviousAssistantMessageIdRef.current = findLatestAssistantMessage(messagesRef.current)?.id ?? null;
  }

  function resetTurnArtifactTracking(): void {
    turnPreviousAssistantMessageIdRef.current = undefined;
  }

  function cancelSettlementRetry(): void {
    if (settlementRetryTimerRef.current !== null) window.clearTimeout(settlementRetryTimerRef.current);
    settlementRetryTimerRef.current = null;
  }

  function clearTurnSettlement(): void {
    messagesLoadGenerationRef.current++;
    cancelSettlementRetry();
    settlingTurnRef.current = false;
    setSettlementPending(false);
  }

  function commitConversations(next: ConversationSummary[] | ((current: ConversationSummary[]) => ConversationSummary[])): void {
    const nextConversations = typeof next === "function" ? next(conversationsRef.current) : next;
    conversationsRef.current = nextConversations;
    setConversations(nextConversations);
    onConversationsChanged?.(nextConversations);
  }

  useEffect(() => {
    draftRef.current = draft;
  }, [draft]);

  useEffect(() => () => {
    if (!fixtureMode && activeDraftStorageKeyRef.current) writeStoredChatDraft(activeDraftStorageKeyRef.current, draftRef.current);
    activeDraftStorageKeyRef.current = null;
    releaseScriptPlayback();
  }, []);

  useEffect(() => {
    connectedFolderIdRef.current = connectedFolder.id;
    clearTurnSettlement();
    clearRuntimePreviews();
    resetTurnArtifactTracking();
    pendingSendRef.current = null;
    postingPendingSendRef.current = false;
    eventStreamReadyConversationIdRef.current = null;
    transientConversationIdsRef.current = new Set();
  }, [connectedFolder.id]);

  useEffect(() => {
    if (fixtureMode) return;
    const previousKey = activeDraftStorageKeyRef.current;
    if (previousKey === draftStorageKey) return;
    if (previousKey) writeStoredChatDraft(previousKey, draft);
    activeDraftStorageKeyRef.current = draftStorageKey;
    setDraft(readStoredChatDraft(draftStorageKey));
  }, [draftStorageKey, fixtureMode]);

  useEffect(() => {
    if (fixtureMode) return;
    const key = draftStorageKey;
    const timerId = window.setTimeout(() => {
      if (activeDraftStorageKeyRef.current === key) writeStoredChatDraft(key, draft);
    }, chatDraftDebounceMs);
    return () => window.clearTimeout(timerId);
  }, [draft, draftStorageKey, fixtureMode]);

  useEffect(() => {
    if (fixtureMode) return;
    void loadConversationList();
  }, [connectedFolder.id, fixtureMode]);

  useEffect(() => {
    runtimeUpdateRevisionRef.current++;
    compactionNoticeOwnersRef.current.clear();
    setConversationRuntime(null);
  }, [connectedFolder.id, conversation?.id]);

  useEffect(() => {
    let cancelled = false;
    const conversationId = conversation?.id;
    if (!conversationId || messages.length === 0) {
      setConversationRuntime(null);
      return;
    }
    if (!modelStatus || !modelStatus.configured) {
      setConversationRuntime(null);
      return;
    }
    if (fixtureMode) {
      setConversationRuntime(fixtureConversationRuntime);
      return;
    }
    const revision = runtimeUpdateRevisionRef.current;
    void loadConversationRuntime(conversationId).then((runtime) => {
      if (!cancelled && revision === runtimeUpdateRevisionRef.current) setConversationRuntime(runtime);
    });
    return () => {
      cancelled = true;
    };
  }, [connectedFolder.id, conversation?.id, messages.length, running, fixtureMode, modelStatus?.configured, modelConfigurationRevision, composerModelRevision]);

  useEffect(() => {
    if (!fixtureMode) return;
    const script = fixtureScriptPlayback();
    const scriptConversation = script
      ? (fixtureConversations ?? []).find((item) => item.id === script.conversationId) ?? null
      : null;
    const scriptTargeted = Boolean(scriptConversation) && (!targetConversationId || targetConversationId === scriptConversation?.id);
    if (scriptPlaybackStateRef.current === "playing") {
      // Benign re-run mid-playback (e.g. the conversation is activated at send time) — leave the show alone.
      if (scriptTargeted) return;
      // The tab moved to a different conversation mid-playback — stop and hydrate normally below.
      cancelScriptPlayback();
    }
    if (script && scriptConversation && scriptTargeted && scriptPlaybackStateRef.current === "idle" && !fixtureScriptPlaybackClaimed) {
      fixtureScriptPlaybackClaimed = true;
      startScriptPlayback(scriptConversation, script.delayMs);
      return;
    }
    const fixtureConversation = targetConversationId
      ? fixtureConversations?.find((item) => item.id === targetConversationId) ?? null
      : fixtureConversations?.[0] ?? null;
    const fixtureConversationSummaryValue = fixtureConversation ? fixtureConversationSummary(fixtureConversation) : null;
    const fixtureRunning = fixtureConversation?.running ?? fixtureAgentRunning();
    setError(null);
    // `?agentEvents=1` previews the live steps strip and wins over a Chat's own
    // saved trail; while it runs, no reply text is shown so the rows stay open.
    const eventPreviews = fixtureRuntimePreviews();
    const fixturePreviews = eventPreviews.length ? eventPreviews : fixtureConversation?.runtimePreviews ?? [];
    commitConversations((fixtureConversations ?? []).map(fixtureConversationSummary));
    if (fixtureConversation && fixtureConversationSummaryValue) {
      setConversation(fixtureConversationSummaryValue);
      onConversationActivated?.(fixtureConversationSummaryValue);
      setMessages(fixtureConversation.messages.filter(visibleChatMessage));
      liveReply.show({ text: fixtureConversation.streamingAssistant ?? (fixtureRunning && !eventPreviews.length ? "I’m reading the selected files and checking the generated outputs now." : "") });
      setContextAttachments(fixtureConversation.contextAttachments ?? []);
    } else {
      setConversation(null);
      onConversationActivated?.(null);
      setMessages([]);
      liveReply.clearText();
      setContextAttachments([]);
    }
    setRunning(fixtureRunning);
    liveReply.show({ steps: fixturePreviews });
  }, [connectedFolder.id, fixtureMode, targetConversationId, fixtureConversations]);

  useEffect(() => {
    if (fixtureMode) return;
    if (targetConversationId) {
      if (conversation?.id === targetConversationId) return;
      const selected = conversations.find(item => item.id === targetConversationId);
      if (selected) { void switchConversation(selected); return; }
      if (listedFolderId !== connectedFolder.id) return;
    }
    if (!conversation) return;
    clearTurnSettlement();
    pendingSendRef.current = null;
    postingPendingSendRef.current = false;
    eventStreamReadyConversationIdRef.current = null;
    setConversation(null);
    setMessages([]);
    setError(null);
    liveReply.clearText();
    setRunning(false);
    clearRuntimePreviews();
    setContextAttachments([]);
    setPinned(true);
    onConversationActivated?.(null);
  }, [targetConversationId, conversations, conversation?.id, fixtureMode, listedFolderId, connectedFolder.id]);

  const shouldKeepEventStreamOpen = !fixtureMode && Boolean(conversation) && (
    active || running || settlementPending || Boolean(pendingSendRef.current)
  );

  useEffect(() => {
    if (!conversation || !shouldKeepEventStreamOpen) return;
    const conversationId = conversation.id;
    let closed = false;
    const turnStateGate = createChatTurnStateGate();
    eventStreamReadyConversationIdRef.current = null;
    // Queue numbers belong to one Chat's stream; a new Chat starts from its own.
    let queueSnapshot = true;
    const source = createEventSource(`/api/connected-folders/${connectedFolder.id}/conversations/${conversationId}/events`);
    source.onopen = () => {
      eventStreamReadyConversationIdRef.current = conversationId;
      setError(null);
      const revision = runtimeUpdateRevisionRef.current;
      void loadConversationRuntime(conversationId).then((runtime) => {
        if (!closed && runtime && revision === runtimeUpdateRevisionRef.current) setConversationRuntime(runtime);
      });
      if (!pendingSendRef.current && !postingPendingSendRef.current) {
        // A newly reopened stream may belong to an inactive tab, not just a
        // reconnect. Reconcile saved compaction notices in both
        // cases. Runtime previews remain intact while a turn is active.
        void loadMessages(conversationId, false).catch(() => undefined);
      }
      if (pendingSendRef.current?.conversation.id === conversationId) void postPendingMessage();
    };
    source.onerror = (streamError) => {
      queueSnapshot = true;
      if (eventStreamReadyConversationIdRef.current === conversationId) eventStreamReadyConversationIdRef.current = null;
      const pending = pendingSendRef.current;
      if (pending?.conversation.id === conversationId) {
        if (isTransientNetworkError(rawErrorMessage(streamError))) {
          setError(errorText(streamError));
          return;
        }
        pendingSendRef.current = null;
        clearStoredPendingChatSend(connectedFolder.id, conversationId);
        postingPendingSendRef.current = false;
        runningRef.current = false;
        setRunning(false);
        clearRuntimePreviews();
        setError(errorText(streamError));
        setDraft(pending.content);
        setMessages((current) => current.filter((message) => message.id !== pending.localUserMessage.id));
        if (pending.transientConversation) {
          transientConversationIdsRef.current.delete(conversationId);
          setConversation(null);
          commitConversations((current) => current.filter((item) => item.id !== conversationId));
        }
        reportChatSettled(conversationId);
      } else {
        setError(errorText(streamError));
      }
    };
    source.onmessage = (event) => {
      const data = JSON.parse(event.data) as ChatStreamEvent;
      if (data.conversationId !== conversationId) return;
      if (data.type === "runtime" && data.runtime) {
        runtimeUpdateRevisionRef.current++;
        setConversationRuntime(data.runtime);
      }
      if (data.type === "context_compacted" && data.chatMessage?.kind === "context_compaction") {
        const notice = data.chatMessage;
        compactionNoticeOwnersRef.current.set(notice.id, `${connectedFolder.id}:${conversationId}`);
        setMessages((current) => current.some((message) => message.id === notice.id) ? current : [...current, notice]);
      }
      const turnFrame = data.type === "turn_state" || data.type === "turn_snapshot";
      if (!turnFrame && data.turnId && activeStreamTurnIdRef.current && data.turnId !== activeStreamTurnIdRef.current) return;
      if (data.type === "turn_state" || data.type === "turn_snapshot") {
        const sendTransitioning = pendingSendRef.current?.conversation.id === conversationId
          || postingPendingSendRef.current;
        const startingTurn = data.running === true && (!runningRef.current || settlingTurnRef.current
          || Boolean(data.turnId && activeStreamTurnIdRef.current && data.turnId !== activeStreamTurnIdRef.current));
        if (startingTurn) {
          // An answer or CLI message can start a turn without this composer's
          // send path. Retire the last reply and any older transcript request.
          clearTurnSettlement();
          setError(null);
          liveReply.clearText();
          clearRuntimePreviews();
          resetTurnArtifactTracking();
          if (!sendTransitioning) void loadMessages(conversationId, false).catch(() => undefined);
        }
        if (data.running && data.turnId) activeStreamTurnIdRef.current = data.turnId;
        const decision = observeChatTurnState(turnStateGate, data.running === true, sendTransitioning);
        if (decision === "running") {
          beginTurnArtifactTracking();
          runningRef.current = true;
          setRunning(true);
        } else if (
          decision === "settle"
          && runningRef.current
        ) {
          // A reconnect can miss the terminal `done` frame. The server's
          // snapshot is authoritative, so settle from the persisted transcript.
          runningRef.current = false;
          void loadMessages(conversationId, false, { settleStreamingTurn: true }).catch(() => undefined);
          void onAgentFinished();
          reportChatSettled(conversationId);
        }
      }
      // The reply, its thinking, and its tool steps follow the live reply's
      // own rules (a snapshot replaces them at its cursor; an ended turn shows
      // its waiting text and closes its thinking). This handler keeps the
      // turn's bookkeeping.
      liveReply.apply(data);
      if (data.type === "tool") beginTurnArtifactTracking();
      if (data.type === "assistant_thinking" || (data.type === "assistant_delta" && data.text)) {
        beginTurnArtifactTracking();
        runningRef.current = true;
        setRunning(true);
      }
      if (data.type === "assistant_message" && typeof data.text === "string") beginTurnArtifactTracking();
      if (data.type === "queued_message") {
        // The app's copy wins; an empty one clears only a message the app held,
        // never one this window is still holding for a turn not yet accepted.
        if (data.sentContextPaths?.length) {
          // Those files went out with the queued message; later messages do not repeat them.
          const sent = new Set(data.sentContextPaths);
          setContextAttachments((current) => current.filter((attachment) => !sent.has(attachment.sourcePath)));
        }
        if (data.revision !== undefined) {
          queueSync.observe({ revision: data.revision, queued: data.queued ?? null }, queueSnapshot);
          queueSnapshot = false;
          publishQueue();
        }
      }
      if (data.type === "error") {
        setError(data.message ?? "The Worker stopped because of an error.");
        runningRef.current = false;
        setRunning(false);
        void loadMessages(conversationId, false, { settleStreamingTurn: true })
          .catch(() => undefined);
        reportChatSettled(conversationId);
      }
      if (data.type === "done") {
        runningRef.current = false;
        // Keep the streamed bubble on screen until the persisted transcript
        // arrives, then swap in one commit so the reply never blinks out.
        void loadMessages(conversationId, false, { settleStreamingTurn: true }).catch(() => undefined);
        void onAgentFinished();
        reportChatSettled(conversationId);
      }
    };
    return () => {
      closed = true;
      if (eventStreamReadyConversationIdRef.current === conversationId) eventStreamReadyConversationIdRef.current = null;
      source.close();
      liveReply.streamClosed();
    };
  }, [conversation?.id, shouldKeepEventStreamOpen, connectedFolder.id]);

  // A send request goes out once, after this Chat has loaded. Scheduling it
  // lets a cleanup cancel a run React repeats, so it can never send twice.
  const handledSendRequestRef = useRef<number | null>(null);
  useEffect(() => {
    if (!sendRequest || handledSendRequestRef.current === sendRequest.id) return;
    const request = sendRequest;
    const timer = window.setTimeout(() => {
      handledSendRequestRef.current = request.id;
      onSendRequestConsumed?.(request.id);
      const reportFailure = (message: string) => {
        if (onSendFailureChange) onSendFailureChange({ id: request.id, text: request.text, message });
        else {
          setError(message);
          setDraft((current) => current.trim() ? current : request.text);
        }
      };
      void (async () => {
        const staged: ContextAttachment[] = [];
        for (const path of request.paths) {
          if (fixtureMode) { staged.push(createFixtureContextAttachment(path)); continue; }
          try {
            staged.push((await api<{ attachment: ContextAttachment }>(`/api/connected-folders/${connectedFolder.id}/context-attachments`, { method: "POST", body: { path } })).attachment);
          } catch (caught) {
            reportFailure(errorText(caught));
            return;
          }
        }
        await sendMessage(request.text, { attachments: staged, onPreparationFailed: reportFailure });
      })();
    }, 0);
    return () => window.clearTimeout(timer);
  }, [sendRequest?.id]);

  useEffect(() => {
    if (!failedSend) return;
    setError(failedSend.message);
    setDraft((current) => current.trim() ? current : failedSend.text);
    onSendFailureChange?.(null);
  }, [failedSend]);

  async function showEarlierMessages() {
    if (!conversation) return;
    setPinned(false);
    try { await loadMessages(conversation.id, false, { earlier: true }); }
    catch { /* loadMessages shows the error. */ }
  }

  function clearRuntimePreviews() {
    liveReply.clearSteps();
    activeStreamTurnIdRef.current = null;
  }

  function reportChatSettled(conversationId: string): void {
    onSettledRef.current?.(conversationId, !activeRef.current);
  }

  function cancelScriptPlayback() {
    if (scriptPlaybackTimerRef.current !== null) {
      window.clearTimeout(scriptPlaybackTimerRef.current);
      scriptPlaybackTimerRef.current = null;
    }
    if (scriptPlaybackStateRef.current === "playing") scriptPlaybackStateRef.current = "done";
  }

  // Unmount variant of cancelScriptPlayback: releases the page-level claim instead of marking the
  // playback done, so React StrictMode's simulated dev unmount/remount replays cleanly.
  function releaseScriptPlayback() {
    if (scriptPlaybackTimerRef.current !== null) {
      window.clearTimeout(scriptPlaybackTimerRef.current);
      scriptPlaybackTimerRef.current = null;
    }
    if (scriptPlaybackStateRef.current === "playing") {
      scriptPlaybackStateRef.current = "idle";
      fixtureScriptPlaybackClaimed = false;
    }
  }

  // Dev-only fixture script playback (`?fixture=connected-folder&script=<conversationId>`): replays the
  // conversation's first user+assistant pair as live action — typed prompt,
  // model reasoning, and streamed reply — for product-video recording.
  function startScriptPlayback(conversation: ConnectedFolderFixtureConversation, initialDelayMs: number) {
    scriptPlaybackStateRef.current = "playing";
    setError(null);
    commitConversations((fixtureConversations ?? []).map(fixtureConversationSummary));
    setConversation(null);
    setMessages([]);
    liveReply.clearText();
    setRunning(false);
    liveReply.show({ steps: [] });
    setContextAttachments(conversation.contextAttachments ?? []);
    setDraft("");
    setPinned(true);
    composerTextareaRef.current?.focus();
    const firstUser = conversation.messages.find((message) => message.role === "user");
    const firstAssistant = conversation.messages.find((message) => message.role === "assistant");
    if (!firstUser || !firstAssistant) {
      scriptPlaybackStateRef.current = "done";
      return;
    }
    const firstPreview = (conversation.runtimePreviews ?? []).find((entry) => entry.kind === "thinking") ?? null;
    const prompt = firstUser.content;
    const chunks = scriptAssistantChunks(firstAssistant.content);

    const schedule = (delayMs: number, step: () => void) => {
      scriptPlaybackTimerRef.current = window.setTimeout(() => {
        scriptPlaybackTimerRef.current = null;
        if (scriptPlaybackStateRef.current !== "playing") return;
        step();
      }, delayMs);
    };

    const finish = () => {
      setMessages([firstUser, firstAssistant]);
      liveReply.clearText();
      setRunning(false);
      liveReply.show({ steps: conversation.runtimePreviews ?? [] });
      scriptPlaybackStateRef.current = "done";
      reportChatSettled(conversation.id);
    };

    const streamChunk = (index: number) => {
      if (index >= chunks.length) {
        schedule(350, finish);
        return;
      }
      liveReply.apply({ type: "assistant_delta", conversationId: conversation.id, text: chunks[index] });
      schedule(30 + Math.random() * 30, () => streamChunk(index + 1));
    };

    const startStreaming = () => {
      if (firstPreview) liveReply.show({ steps: [firstPreview] });
      schedule(420, () => streamChunk(0));
    };

    const sendPrompt = () => {
      const summary = fixtureConversationSummary(conversation);
      setDraft("");
      setConversation(summary);
      onConversationActivated?.(summary);
      setMessages([firstUser]);
      setRunning(true);
      setPinned(true);
      scrollMessagesToBottom("auto");
      schedule(650, startStreaming);
    };

    const typeChar = (index: number) => {
      setDraft(prompt.slice(0, index + 1));
      if (index + 1 >= prompt.length) {
        schedule(400, sendPrompt);
        return;
      }
      schedule(26 + Math.random() * 20, () => typeChar(index + 1));
    };

    schedule(initialDelayMs, () => typeChar(0));
  }

  async function loadConversationList() {
    if (fixtureMode) return;
    pendingSendRef.current = null;
    postingPendingSendRef.current = false;
    eventStreamReadyConversationIdRef.current = null;
    transientConversationIdsRef.current = new Set();
    setError(null);
    setRunning(false);
    liveReply.clearText();
    clearRuntimePreviews();
    resetTurnArtifactTracking();
    setContextAttachments([]);
    setConversation(null);
    setMessages([]);
    onConversationActivated?.(null);
    setPinned(true);
    setListedFolderId(null);
    try {
      const result = await api<{ conversations: ConversationSummary[] }>(`/api/connected-folders/${connectedFolder.id}/conversations`);
      if (connectedFolderIdRef.current !== connectedFolder.id) return;
      commitConversations(result.conversations);
      setListedFolderId(connectedFolder.id);
    } catch (conversationError) {
      if (connectedFolderIdRef.current !== connectedFolder.id) return;
      setError(errorText(conversationError), loadConversationList);
    }
  }

  async function switchConversation(selected: ConversationSummary) {
    if (fixtureMode) return;
    clearTurnSettlement();
    setConversation(selected);
    onConversationActivated?.(selected);
    setRunning(false);
    setError(null);
    liveReply.clearText();
    clearRuntimePreviews();
    setContextAttachments([]);
    setPinned(true);
    setMessages([]);
    setOpeningConversationId(selected.id);
    let transcript: ChatMessage[];
    try {
      transcript = await loadMessages(selected.id, true);
    } catch (caught) {
      if (connectedFolderIdRef.current === connectedFolder.id && targetIdRef.current === selected.id) {
        setError(errorText(caught), () => void switchConversation(selected));
      }
      return;
    } finally {
      setOpeningConversationId((current) => current === selected.id ? null : current);
    }
    if (connectedFolderIdRef.current !== connectedFolder.id || targetIdRef.current !== selected.id) return;
    const stored = readStoredPendingChatSend(connectedFolder.id, selected.id);
    if (!stored) return;
    if (transcript.some((message) => message.role === "user" && message.id === stored.userMessageId)) {
      clearStoredPendingChatSend(connectedFolder.id, selected.id);
      return;
    }
    const localUserMessage: ChatMessage = {
      id: stored.userMessageId,
      role: "user",
      content: stored.content,
      createdAt: stored.createdAt,
      requestId: stored.requestId,
    };
    pendingSendRef.current = {
      conversation: selected,
      content: stored.content,
      requestId: stored.requestId,
      userMessageId: stored.userMessageId,
      localUserMessage,
      contextPaths: stored.contextPaths,
      transientConversation: stored.transientConversation,
      draftStorageKey: stored.draftStorageKey,
      ...(stored.addressedConnectedFolderIds?.length ? { addressedConnectedFolderIds: stored.addressedConnectedFolderIds } : {}),
    };
    if (stored.transientConversation) transientConversationIdsRef.current.add(selected.id);
    beginTurnArtifactTracking();
    runningRef.current = true;
    setRunning(true);
    setMessages((current) => [...current, localUserMessage]);
    if (eventStreamReadyConversationIdRef.current === selected.id) void postPendingMessage();
  }

  const hasVisibleRuntimePreview = runtimePreviews.some(isVisibleStep);
  const hasTranscript = messages.length > 0 || Boolean(streamingAssistant) || hasVisibleRuntimePreview || running;
  // Includes the initial list read before the requested Chat is selected.
  const openingPastChat = !fixtureMode && Boolean(targetConversationId)
    && (conversation?.id !== targetConversationId || openingConversationId === targetConversationId);
  const missingChat = openingPastChat && listedFolderId === connectedFolder.id && !conversations.some(item => item.id === targetConversationId);
  async function loadConversationRuntime(conversationId: string): Promise<ConversationRuntime | null> {
    try {
      const result = await api<{ runtime: ConversationRuntime }>(
        `/api/connected-folders/${connectedFolder.id}/conversations/${conversationId}/runtime`,
      );
      return result.runtime;
    } catch {
      return null;
    }
  }

  async function loadMessages(
    conversationId: string,
    pinToBottom = false,
    options: { settleStreamingTurn?: boolean; earlier?: boolean } = {},
  ): Promise<ChatMessage[]> {
    // Reconnection may replace a pending settlement read. Its newer read
    // must carry the same settlement until an actual new turn cancels it.
    const settleStreamingTurn = options.settleStreamingTurn === true || settlingTurnRef.current;
    cancelSettlementRetry();
    if (settleStreamingTurn) {
      settlingTurnRef.current = true;
      setSettlementPending(true);
      // The host has settled the turn; a delayed transcript read must not
      // keep the Worker running or its composer in steering mode.
      runningRef.current = false;
      setRunning(false);
    }
    const generation = ++messagesLoadGenerationRef.current;
    let keepSettledTurnArtifacts = false;
    let transcript: ChatMessage[] = [];
    try {
      if (fixtureMode) return [];
      const path = `/api/connected-folders/${connectedFolder.id}/conversations/${conversationId}`;
      const page = await readChatTranscript(path, transcriptReadRef.current, options.earlier);
      const persisted = page.messages;
      transcript = persisted.filter(visibleChatMessage);
      if (generation !== messagesLoadGenerationRef.current) return transcript;
      transcriptReadRef.current = page;
      if (settleStreamingTurn) {
        keepSettledTurnArtifacts = settledTurnHasNewAssistantMessage(
          turnPreviousAssistantMessageIdRef.current,
          transcript,
        );
      }
      setMessages((current) => {
        // Rows that replace content already on screen (the streamed reply)
        // must not replay the message-enter animation when they mount.
        if (settleStreamingTurn) {
          const knownIds = new Set(current.map((message) => message.id));
          for (const message of transcript) {
            if (!knownIds.has(message.id)) suppressMessageEnterIdsRef.current.add(message.id);
          }
        } else {
          suppressMessageEnterIdsRef.current.clear();
        }
        // A read begun before a compaction may arrive after its
        // saved notice event. Keep that notice until the next read includes it.
        const ids = new Set(transcript.map((message) => message.id));
        const next = [...transcript, ...current.filter((message) => message.kind === "context_compaction" && !ids.has(message.id)
          && compactionNoticeOwnersRef.current.get(message.id) === `${connectedFolder.id}:${conversationId}`)];
        // An unchanged transcript is the same rows: keep the list as it is.
        return next.length === current.length && next.every((message, index) => message === current[index]) ? current : next;
      });
      setNotice(current => current?.retry ? null : current);
      applyModelConversationTitle(conversationId, persisted);
      if (pinToBottom) {
        setPinned(true);
        scrollMessagesToBottom("auto");
      }
      if (settleStreamingTurn) {
        settlingTurnRef.current = false;
        setSettlementPending(false);
        setError(null);
        const hasPersistedWorkTrail = findLatestAssistantMessage(transcript)?.workTrail?.length;
        if (!keepSettledTurnArtifacts || hasPersistedWorkTrail) {
          clearRuntimePreviews();
        }
        resetTurnArtifactTracking();
        liveReply.clearText();
        setRunning(false);
      }
    } catch (error) {
      if (generation === messagesLoadGenerationRef.current) {
        setError(errorText(error), () => {
          void loadMessages(conversationId, pinToBottom, options).catch(() => undefined);
        });
        if (settleStreamingTurn && (isTransientNetworkError(rawErrorMessage(error)) || error instanceof ApiError && error.status >= 500)) {
          // Retain the last visible reply and steps until an authoritative
          // transcript replaces them. Only this read's owner may retry.
          settlementRetryTimerRef.current = window.setTimeout(() => {
            settlementRetryTimerRef.current = null;
            if (generation !== messagesLoadGenerationRef.current || !settlingTurnRef.current) return;
            void loadMessages(conversationId, false, { settleStreamingTurn: true }).catch(() => undefined);
          }, 1_500);
        }
      }
      throw error;
    }
    return transcript;
  }

  function applyModelConversationTitle(conversationId: string, transcript: ChatMessage[]) {
    const title = modelConversationTitle(transcript);
    if (!title) return;
    const updatedAt = latestTranscriptTime(transcript) ?? new Date().toISOString();
    const existing = conversationsRef.current.find((item) => item.id === conversationId) ?? conversation;
    if (!existing || (existing.title === title && existing.updatedAt === updatedAt)) return;
    const updatedConversation = { ...existing, title, updatedAt };
    setConversation((current) => current?.id === conversationId ? updatedConversation : current);
    commitConversations((current) => {
      const next = current.some((item) => item.id === conversationId)
        ? current.map((item) => item.id === conversationId ? updatedConversation : item)
        : [updatedConversation, ...current];
      return next.sort((left, right) => right.updatedAt.localeCompare(left.updatedAt));
    });
    if (conversation?.id === conversationId || targetConversationId === conversationId) {
      onConversationActivated?.(updatedConversation);
    }
  }

  async function sendMessage(contentOverride?: string, options: { withoutAttachments?: boolean; attachments?: ContextAttachment[]; onPreparationFailed?: (message: string) => void } = {}) {
    const content = (contentOverride ?? draft).trim();
    // Continue sends only its own words: files staged for the person's draft stay staged.
    const attachmentsForSend = options.withoutAttachments ? [] : options.attachments ?? contextAttachments;
    if (!content || running) return;
    // While a fixture script is replaying, the composer belongs to the playback — ignore manual sends.
    if (fixtureMode && scriptPlaybackStateRef.current === "playing") return;
    // A typed `/compact` takes this Chat's compaction route, as `chat compact`
    // does (docs/act-ledger.md): the kernel compaction task and the capability
    // fence, not a turn. A Chat not created yet has nothing to compact.
    const compactCommand = /^\/compact(?:\s+([\s\S]*))?$/i.exec(content);
    if (compactCommand && !fixtureMode) {
      if (contentOverride === undefined) setDraft("");
      if (!conversation) {
        showToast({ text: "This Chat has no working context to compact yet.", tone: "info" });
        return;
      }
      void compactConversation(compactCommand[1]?.trim() || undefined, contentOverride === undefined ? content : undefined);
      return;
    }
    clearTurnSettlement();
    resetTurnArtifactTracking();
    beginTurnArtifactTracking();
    liveReply.clearText();
    const sentDraftStorageKey = draftStorageKey;
    const addressedConnectedFolderIds = addressedFolderIds(content, mentionFolders);
    if (contentOverride === undefined) setDraft("");
    setRunning(true);
    setError(null);
    clearRuntimePreviews();
    setPinned(true);
    const now = Date.now();
    const { requestId, userMessageId } = messageIdentity();
    const sentAttachments = attachmentsForSend.map((attachment) => ({ kind: attachment.sourceKind === "folder" ? "folder" as const : "file" as const, target: attachment.sourcePath, name: attachment.sourceFileName }));
    const localUserMessage: ChatMessage = {
      id: userMessageId,
      role: "user",
      content,
      createdAt: new Date(now).toISOString(),
      ...(sentAttachments.length ? { attachments: sentAttachments } : {}),
    };
    setMessages((current) => [...current, localUserMessage]);
    scrollMessagesToBottom("auto");
    if (fixtureMode) {
      const fixtureConversation = conversation ?? { id: "fixture-chat", title: "New Chat", updatedAt: new Date(now).toISOString() };
      if (!options.withoutAttachments) setContextAttachments([]);
      setConversation(fixtureConversation);
      onConversationActivated?.(fixtureConversation);
      commitConversations((current) => current.some((item) => item.id === fixtureConversation.id) ? current : [fixtureConversation, ...current]);
      window.setTimeout(() => {
        setMessages((current) => [
          ...current,
          {
            id: `fixture-reply-${now}`,
            role: "assistant",
            content: "This is a saved preview. Open the live app to continue with the Worker.",
            createdAt: new Date().toISOString(),
          },
        ]);
        setRunning(false);
        reportChatSettled(fixtureConversation.id);
      }, 240);
      return;
    }
    try {
      const activeConversation = conversation ?? (await api<{ conversation: ConversationSummary }>(`/api/connected-folders/${connectedFolder.id}/conversations`, {
        method: "POST",
        idempotent: true,
        body: { conversationId: clientTurnIdentity("chat") },
      })).conversation;
      const shouldActivateConversation = !conversation || transientConversationIdsRef.current.has(activeConversation.id) || activeConversation.title === "amplefile chat";
      const activatedConversation = shouldActivateConversation
        ? { ...activeConversation, title: chatDisplayTitle({ serverTitle: activeConversation.title }), updatedAt: localUserMessage.createdAt }
        : activeConversation;
      if (!conversation) {
        transientConversationIdsRef.current.add(activeConversation.id);
        // The first send gives this draft Chat its id. Keep follow-ups entered during creation.
        if (queueOwner.current?.sync === queueSync) queueOwner.current.chatId = activeConversation.id;
      }
      if (shouldActivateConversation) {
        setConversation(activatedConversation);
        onConversationActivated?.(activatedConversation);
        commitConversations((current) => [activatedConversation, ...current.filter((item) => item.id !== activatedConversation.id)]);
      }
      const pending: PendingChatSend = {
        conversation: activeConversation,
        content,
        requestId,
        userMessageId,
        localUserMessage,
        contextPaths: attachmentsForSend.map((attachment) => attachment.sourcePath),
        transientConversation: transientConversationIdsRef.current.has(activeConversation.id),
        draftStorageKey: sentDraftStorageKey,
        ...(addressedConnectedFolderIds.length ? { addressedConnectedFolderIds } : {}),
      };
      pendingSendRef.current = pending;
      writeStoredPendingChatSend(connectedFolder.id, activeConversation.id, {
        version: 1,
        requestId,
        userMessageId,
        content,
        createdAt: localUserMessage.createdAt,
        contextPaths: pending.contextPaths,
        transientConversation: pending.transientConversation,
        draftStorageKey: sentDraftStorageKey,
        ...(pending.addressedConnectedFolderIds ? { addressedConnectedFolderIds: pending.addressedConnectedFolderIds } : {}),
      });
      if (eventStreamReadyConversationIdRef.current === activeConversation.id) void postPendingMessage();
    } catch (sendError) {
      setRunning(false);
      clearRuntimePreviews();
      resetTurnArtifactTracking();
      if (options.onPreparationFailed) options.onPreparationFailed(errorText(sendError));
      else {
        setError(errorText(sendError));
        setDraft((current) => current.trim() ? current : content);
      }
      window.requestAnimationFrame(() => composerTextareaRef.current?.focus());
      setMessages((current) => current.filter((message) => message.id !== localUserMessage.id));
    }
  }

  async function steerMessage(content: string, turnId: string): Promise<void> {
    if (!conversation) return;
    const { requestId, userMessageId } = messageIdentity();
    const localMessage: ChatMessage = {
      id: userMessageId,
      role: "user",
      content,
      createdAt: new Date().toISOString(),
      turnId,
      delivery: "steer",
    };
    setMessages((current) => [...current, localMessage]);
    scrollMessagesToBottom("auto");
    try {
      const result = await steerChat(conversation.id, turnId, content, { requestId, userMessageId }, connectedFolder.id);
      if (conversationIdRef.current !== conversation.id) return;
      suppressMessageEnterIdsRef.current.add(result.message.id);
      setMessages((current) => current.map((message) => message.id === localMessage.id ? result.message : message));
    } catch (caught) {
      restoreDraftText(content);
      if (conversationIdRef.current !== conversation.id) return;
      setMessages((current) => current.filter((message) => message.id !== localMessage.id));
      setError(errorText(caught));
      window.requestAnimationFrame(() => composerTextareaRef.current?.focus());
    }
  }

  async function postPendingMessage() {
    const pending = pendingSendRef.current;
    if (!pending || postingPendingSendRef.current) return;
    if (eventStreamReadyConversationIdRef.current !== pending.conversation.id) return;
    postingPendingSendRef.current = true;
    pendingSendRef.current = null;
    try {
      const result = await api<{ accepted: boolean; message: ChatMessage }>(`/api/connected-folders/${connectedFolder.id}/conversations/${pending.conversation.id}/messages`, {
        method: "POST",
        idempotent: true,
        body: {
          content: pending.content,
          contextPaths: pending.contextPaths,
          requestId: pending.requestId,
          userMessageId: pending.userMessageId,
          ...(pending.addressedConnectedFolderIds?.length ? { addressedConnectedFolderIds: pending.addressedConnectedFolderIds } : {}),
        },
      });
      clearStoredChatDraft(pending.draftStorageKey);
      clearStoredPendingChatSend(connectedFolder.id, pending.conversation.id);
      // An attachment belongs to the message it went out with. Files attached
      // while this one was being delivered stay for the next message.
      const sentPaths = new Set(pending.contextPaths);
      if (sentPaths.size && conversationIdRef.current === pending.conversation.id) {
        setContextAttachments((current) => current.filter((attachment) => !sentPaths.has(attachment.sourcePath)));
      }
      const updatedConversation = {
        ...pending.conversation,
        title: chatDisplayTitle({ serverTitle: pending.conversation.title }),
        updatedAt: result.message.createdAt,
      };
      transientConversationIdsRef.current.delete(pending.conversation.id);
      setConversation((current) => current?.id === pending.conversation.id ? updatedConversation : current);
      commitConversations((current) => [updatedConversation, ...current.filter((item) => item.id !== updatedConversation.id)]);
      onConversationActivated?.(updatedConversation);
      // The optimistic bubble is already visible; its persisted replacement
      // must mount without replaying the enter animation.
      suppressMessageEnterIdsRef.current.add(result.message.id);
      setMessages((current) => current.map((message) => message.id === pending.localUserMessage.id ? result.message : message));
    } catch (sendError) {
      if (isTransientNetworkError(rawErrorMessage(sendError))) {
        pendingSendRef.current = pending;
        setError(errorText(sendError));
        return;
      }
      clearStoredPendingChatSend(connectedFolder.id, pending.conversation.id);
      setRunning(false);
      clearRuntimePreviews();
      resetTurnArtifactTracking();
      setError(errorText(sendError));
      setDraft((current) => (current.trim() ? current : pending.content));
      window.requestAnimationFrame(() => composerTextareaRef.current?.focus());
      setMessages((current) => current.filter((message) => message.id !== pending.localUserMessage.id));
      if (pending.transientConversation) {
        transientConversationIdsRef.current.delete(pending.conversation.id);
        setConversation(null);
        commitConversations((current) => current.filter((item) => item.id !== pending.conversation.id));
      }
    } finally {
      postingPendingSendRef.current = false;
    }
  }

  // A message the app holds is sent by the app when the turn ends; only one
  // this window still holds (its turn was not accepted yet) is sent from here.
  useEffect(() => {
    if (running || workState.work?.canStop || !queueSync.local || lifecycleView !== "active") return;
    const content = queueSync.local;
    queueSync.local = null;
    publishQueue();
    void sendMessage(content);
  }, [running, queuedSend, queueSync, lifecycleView, workState.work?.canStop]);

  // One stable Continue handler, so a message row re-renders only when Continue appears or goes.
  const sendMessageRef = useRef(sendMessage);
  sendMessageRef.current = sendMessage;
  const continueInterruptedTurn = useCallback(() => {
    void sendMessageRef.current(continueInterruptedTurnMessage, { withoutAttachments: true });
  }, []);

  /** Adds to the Chat's queued message and hands it to the app while a turn runs. */
  function queueFollowUp(content: string) {
    const next = queueSync.content ? `${queueSync.content}\n${content}` : content;
    if (queueSync.local || !conversation || fixtureMode || pendingSendRef.current) {
      queueSync.local = next;
      publishQueue();
      return;
    }
    void editQueue(next, content);
  }

  function restoreDraftText(text: string) {
    const prepend = (current: string) => current.trim() ? `${text}\n${current}` : text;
    if (activeDraftStorageKeyRef.current === draftStorageKey || fixtureMode) setDraft(prepend);
    else writeStoredChatDraft(draftStorageKey, prepend(readStoredChatDraft(draftStorageKey)));
  }

  async function editQueue(content: string | null, addition?: string) {
    const path = `/api/connected-folders/${connectedFolder.id}/conversations/${conversation!.id}/queue`;
    const draft = content === null ? {} : { content, contextPaths: contextAttachments.map(attachment => attachment.sourcePath),
      addressedConnectedFolderIds: addressedFolderIds(content, mentionFolders) };
    const edit = queueSync.edit(content, expectedRevision => api<ChatQueueState>(path, {
      method: content === null ? "DELETE" : "PUT", body: { ...draft, expectedRevision },
    }));
    publishQueue();
    try {
      const result = await edit;
      if (content === null && result.queued) restoreDraftText(result.queued.content);
    } catch (error) {
      if (error instanceof ChatQueueConflict) queueSync.observe(error.current);
      if (addition) restoreDraftText(addition);
      if (activeDraftStorageKeyRef.current === draftStorageKey) setError(errorText(error));
    } finally { publishQueue(); }
  }

  function returnQueuedSendToComposer() {
    if (queueSync.local) {
      restoreDraftText(queueSync.local);
      queueSync.local = null;
      publishQueue();
    } else if (conversation && queueSync.content) void editQueue(null);
    window.requestAnimationFrame(() => composerTextareaRef.current?.focus());
  }

  async function abortTurn() {
    if (!running && !workState.work?.canStop) return;
    // Stop means everything: a queued follow-up returns to the composer
    // instead of firing into the stopped turn's aftermath.
    returnQueuedSendToComposer();
    if (pendingSendRef.current) {
      const pending = pendingSendRef.current;
      pendingSendRef.current = null;
      clearStoredPendingChatSend(connectedFolder.id, pending.conversation.id);
      postingPendingSendRef.current = false;
      setRunning(false);
      clearRuntimePreviews();
      resetTurnArtifactTracking();
      setMessages((current) => current.filter((message) => message.id !== pending.localUserMessage.id));
      if (pending.transientConversation) {
        transientConversationIdsRef.current.delete(pending.conversation.id);
        setConversation(null);
      }
      return;
    }
    if (fixtureMode) {
      cancelScriptPlayback();
      setRunning(false);
      liveReply.clearText();
      clearRuntimePreviews();
      resetTurnArtifactTracking();
      return;
    }
    if (!conversation) return;
    try {
      if (workState.work?.canStop) { await workState.act("stop"); return; }
      await api<{ aborted: boolean }>(`/api/connected-folders/${connectedFolder.id}/conversations/${conversation.id}/abort`, { method: "POST" });
    } catch (abortError) {
      setError(errorText(abortError));
    }
  }

  /** Compact Chat in the context popover; the inert preview only pretends. */
  function compactFromContextMenu(): void {
    if (fixtureMode) {
      setConversationRuntime((current) => {
        if (!current) return current;
        const contextTokens = Math.min(current.usage.contextTokens ?? 0, 4_200);
        const contextPercent = current.usage.contextWindow ? (contextTokens / current.usage.contextWindow) * 100 : null;
        return { ...current, usage: { ...current.usage, contextTokens, contextPercent } };
      });
      showToast({ text: "Compacted this Chat's working context.", tone: "success" });
      return;
    }
    void compactConversation();
  }

  async function compactConversation(customInstructions?: string, typedCommand?: string) {
    if (running || fixtureMode || !conversation) return;
    setRunning(true);
    setCompactPending(true);
    setError(null);
    try {
      await api<{ compacted: boolean }>(`/api/connected-folders/${connectedFolder.id}/conversations/${conversation.id}/compact`, {
        method: "POST",
        ...(customInstructions ? { body: { customInstructions } } : {}),
      });
      setRunning(false);
      showToast({ text: "Compacted this Chat's working context.", tone: "success" });
      setConversationRuntime(await loadConversationRuntime(conversation.id));
    } catch (compactError) {
      setRunning(false);
      setError(errorText(compactError));
      // Put the command back only into an empty composer, as a failed send does.
      if (typedCommand) setDraft((current) => (current.trim() ? current : typedCommand));
    } finally {
      setCompactPending(false);
    }
  }

  function handleComposerModelSaved(): void {
    // Re-read the composer (its reasoning levels follow the model) and this Chat's runtime.
    setComposerModelRevision((current) => current + 1);
  }

  async function attachContextPath(path: string) {
    setError(null);
    setAttachingPath(path);
    try {
      if (contextAttachments.some((attachment) => attachment.sourcePath === path)) return;
      if (fixtureMode) {
        setContextAttachments((current) => [...current, createFixtureContextAttachment(path)]);
        return;
      }
      const result = await api<{ attachment: ContextAttachment }>(`/api/connected-folders/${connectedFolder.id}/context-attachments`, {
        method: "POST",
        body: { path },
      });
      setContextAttachments((current) => current.some((item) => item.sourcePath === result.attachment.sourcePath)
        ? current
        : [...current, result.attachment]);
    } catch (attachError) {
      setError(errorText(attachError));
    } finally {
      setAttachingPath(null);
      setDragActive(false);
    }
  }

  function removeContextAttachment(sourcePath: string) {
    setContextAttachments((current) => current.filter((attachment) => attachment.sourcePath !== sourcePath));
  }

  const copyMessage = useCallback(async (messageId: string, content: string) => {
    try {
      await copyMarkdownToClipboard(content);
      setCopiedMessageId(messageId);
      window.setTimeout(() => setCopiedMessageId((current) => current === messageId ? null : current), 1600);
    } catch (copyError) {
      setError(errorText(copyError));
    }
  }, []);

  const resolveConnectedFolderPathLinks = useMemo(() => batchChatFileLinks(async (paths, signal) => {
    if (fixtureMode) return resolveFixtureConnectedFolderPathCandidates(paths, fixtureTreeEntries);
    const result = await api<{ links: Array<[string, string]> }>(`/api/connected-folders/${connectedFolder.id}/paths-exist?view=links`, {
      method: "POST", body: { paths }, signal,
    });
    return new Map(result.links);
  }), [fixtureMode, fixtureTreeEntries, connectedFolder.id]);

  function hasConnectedFolderPathDrag(event: React.DragEvent<HTMLElement>): boolean {
    return Array.from(event.dataTransfer.types).includes(connectedFolderPathDragType);
  }

  function composerAcceptsConnectedFolderPathDrag(event: React.DragEvent<HTMLElement>): boolean {
    return hasConnectedFolderPathDrag(event) && Boolean(onAddPathToChatContext);
  }

  function composerAcceptsNativeFileDrag(event: React.DragEvent<HTMLElement>): boolean {
    return !fixtureMode && Boolean(onUploadDroppedFiles) && hasNativeFiles(event);
  }

  function handleComposerDragEnter(event: React.DragEvent<HTMLDivElement>): void {
    if (!composerAcceptsConnectedFolderPathDrag(event) && !composerAcceptsNativeFileDrag(event)) return;
    event.preventDefault();
    setDragActive(true);
  }

  function handleComposerDragOver(event: React.DragEvent<HTMLDivElement>): void {
    if (!composerAcceptsConnectedFolderPathDrag(event) && !composerAcceptsNativeFileDrag(event)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "copy";
    setDragActive(true);
  }

  function handleComposerDragLeave(event: React.DragEvent<HTMLDivElement>): void {
    if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDragActive(false);
  }

  function handleComposerDrop(event: React.DragEvent<HTMLDivElement>): void {
    const acceptsConnectedFolderPath = composerAcceptsConnectedFolderPathDrag(event);
    if (!acceptsConnectedFolderPath && !composerAcceptsNativeFileDrag(event)) return;
    event.preventDefault();
    setDragActive(false);
    if (acceptsConnectedFolderPath) {
      const paths = draggedConnectedFolderPaths(event.dataTransfer);
      if (paths.length) onAddPathToChatContext?.(paths);
      return;
    }
    void attachDroppedNativeFiles(event.dataTransfer);
  }

  async function attachDroppedNativeFiles(dataTransfer: DataTransfer): Promise<void> {
    if (!onUploadDroppedFiles) return;
    setError(null);
    // Start the upload callback synchronously: dropped directory entries are
    // only readable while the drop event's DataTransfer is alive.
    const upload = onUploadDroppedFiles(dataTransfer);
    setAttachingPath("__dropped_files__");
    try {
      for (const path of await upload) await attachContextPath(path);
    } catch (dropError) {
      setError(errorText(dropError));
    } finally {
      setAttachingPath(null);
    }
  }

  const latestAssistantMessage = useMemo(() => findLatestAssistantMessage(messages), [messages]);
  const latestAssistantMessageId = latestAssistantMessage?.id ?? null;
  const suggestedNextPrompt = !running && !streamingAssistant
    ? latestAssistantMessage?.landing?.followUpPrompt?.trim() ?? ""
    : "";
  function applySuggestedPrompt(prompt: string): void {
    if (!prompt || running) return;
    setDraft(prompt);
    window.requestAnimationFrame(() => {
      composerTextareaRef.current?.focus();
      composerTextareaRef.current?.setSelectionRange(prompt.length, prompt.length);
    });
  }

  const openProviders = useCallback(() => onOpenModelSettings?.("providers"), [onOpenModelSettings]);
  const steerTurnId = running && !pendingSendRef.current && !fixtureMode && !contextAttachments.length
    && !addressedFolderIds(draft, mentionFolders).length ? activeStreamTurnIdRef.current : null;

  function queueDraft() {
    queueFollowUp(draft.trim());
    setDraft("");
    scrollMessagesToBottom("auto");
  }

  return (
    <section className="panel chat-panel is-in-panel">
      <div className={error ? "chat-top-chrome" : "chat-top-chrome empty"}>
        <div className="chat-top-notice">
          {error ? <ChatNotice text={error} onRetry={notice?.retry} onDismiss={() => setError(null)} /> : null}
        </div>
      </div>
      <div className="chat-scroll-shell">
        <TurnAnnouncer
          conversationKey={conversation?.id ?? null}
          // Unknown until the Chat's transcript and request record have been read.
          status={openingConversationId || !workState.loaded ? null : chatTurnStatus(running || requestBusy || settlementPending, workState.work?.state, messages[messages.length - 1])}
          who="The Worker"
        />
        <TranscriptPath.Provider value={conversation ? `/api/connected-folders/${connectedFolder.id}/conversations/${conversation.id}` : ""}>
        <div className="message-list" ref={attachTranscript} onScroll={updateScrollPosition} tabIndex={-1}>
          {transcriptReadRef.current?.before != null && <EarlierMessages key={conversation?.id} load={showEarlierMessages} />}
          <TranscriptRows key={conversation?.id} messages={messages}>{(message, index) => {
            const isLatestAssistantAtRest = message.role === "assistant" && message.id === latestAssistantMessageId && !running && !settlementPending && !streamingAssistant;
            // Continue is offered only where it means something: the Chat's last
            // message, interrupted, with nothing running or queued behind it.
            const canContinue = isLatestAssistantAtRest && !!message.interruption && message.id === messages[messages.length - 1]?.id
              && !requestBusy && !queuedSend && lifecycleView === "active";
            return (
              <ChatMessageRow
                message={message}
                copied={copiedMessageId === message.id}
                showLanding={isLatestAssistantAtRest}
                suppressEnterAnimation={index < messages.length - 1 || suppressMessageEnterIdsRef.current.has(message.id)}
                runtimePreviews={isLatestAssistantAtRest && hasVisibleRuntimePreview ? runtimePreviews : undefined}
                connectedFolderId={connectedFolder.id}
                connectedFolderRoot={connectedFolder.connectedFolderRoot}
                onOpenConnectedFolderFile={onOpenConnectedFolderFile}
                resolveConnectedFolderPathLinks={resolveConnectedFolderPathLinks}
                onCopyMessage={copyMessage}
                onSetUp={onOpenModelSettings ? openProviders : requestConnectAi}
                setupLabel={onOpenModelSettings ? "Open AI Providers" : "Set Up AI"}
                onContinue={canContinue ? continueInterruptedTurn : undefined}
                key={message.id}
              />
            );
          }}</TranscriptRows>
          {running || settlementPending ? (
            <article className="message assistant streaming">
              <LiveReplyRow reply={liveReply.reply} running={running} connectedFolderRoot={connectedFolder.connectedFolderRoot}
                onOpenConnectedFolderFile={onOpenConnectedFolderFile} resolveConnectedFolderPathLinks={resolveConnectedFolderPathLinks} />
            </article>
          ) : null}
          {!hasTranscript && !error && (openingPastChat
            ? <p className="chat-empty-folder" role="status">{missingChat ? "This Chat is unavailable. Go back and choose a Chat in History." : "Loading Chat…"}</p>
            : <div className="chat-empty-folder" style={connectedFolderIdentityStyle(connectedFolderIdentity)}>
                <ConnectedFolderIconGlyph icon={connectedFolderIdentity.Icon} size={18} />
                <span>{connectedFolder.name}</span>
              </div>)}
          {queuedSend ? (
            <div className="queued-send-row">
              <div className="queued-send-bubble">
                {queuedSend}
                {queuedHeld ? <span className="queued-send-held">Not sent: the work was stopped.</span> : null}
              </div>
              <button type="button" className="queued-send-cancel" aria-label="Cancel Queued Message" title="Cancel" onClick={returnQueuedSendToComposer}>
                <X size={13} />
              </button>
            </div>
          ) : null}
          <WorkRequest {...workState} lastMessage={messages.at(-1)} showProgress={!running} showStop={!running && !requestBusy} onOpenFile={(connectedFolderId, path) => {
            if (connectedFolderId === connectedFolder.id && onOpenConnectedFolderFile) onOpenConnectedFolderFile(path); else return openWorkFile(connectedFolderId, path);
          }} />
        </div>
        </TranscriptPath.Provider>
        {!userPinnedToBottom ? (
          <button className="jump-to-latest" type="button" onClick={() => scrollMessagesToBottom("smooth")}>
            <FluentGlyph icon={ArrowDown20Regular} size={15} />
            Latest
          </button>
        ) : null}
      </div>
      {lifecycleView !== "active" ? (
        <div className={`chat-lifecycle-gate ${lifecycleView}`} role="note">
          <span className="chat-lifecycle-gate-icon" aria-hidden="true">
            {lifecycleView === "archived" ? <Archive size={16} /> : <Clock3 size={16} />}
          </span>
          <span>
            <strong>{lifecycleView === "archived" ? "This Chat is archived" : "This Chat is snoozed"}</strong>
          </span>
          <button type="button" onClick={() => void onResumeConversation?.()}>
            {lifecycleView === "archived" ? "Restore" : "Resume Now"}
          </button>
        </div>
      ) : null}
      <div
        className={dragActive ? "composer composer-drop-active" : "composer"}
        hidden={lifecycleView !== "active"}
        onDragEnter={handleComposerDragEnter}
        onDragOver={handleComposerDragOver}
        onDragLeave={handleComposerDragLeave}
        onDrop={handleComposerDrop}
      >
        {dragActive ? <div className="composer-drop-affordance" aria-hidden="true">Attach to Chat</div> : null}
        {suggestedNextPrompt ? (
          <div className="suggested-prompt-row">
            <button
              className="suggested-prompt-button"
              type="button"
              onClick={() => applySuggestedPrompt(suggestedNextPrompt)}
              title={suggestedNextPrompt}
              aria-label={`Use suggested prompt: ${suggestedNextPrompt}`}
            >
              <span>{suggestedNextPrompt}</span>
            </button>
          </div>
        ) : null}
        {contextAttachments.length || attachingPath ? (
          <div
            className="context-tray"
            aria-label="Attached files"
          >
            {contextAttachments.length ? (
              <div className="context-pill-list">
                {contextAttachments.map((attachment) => (
                  <AttachmentChip key={attachment.sourcePath} path={attachment.sourcePath} name={attachment.sourceFileName} onRemove={() => removeContextAttachment(attachment.sourcePath)} />
                ))}
              </div>
            ) : null}
            {attachingPath ? (
              <div className="context-chip checking">
                <span className="file-icon">
                  <Loader2 className="spin" size={13} />
                </span>
                <span className="context-chip-name">Attaching</span>
              </div>
            ) : null}
          </div>
        ) : null}
        <ChatComposer actor="Worker" inputRef={composerTextareaRef} value={draft} onChange={setDraft} folders={mentionFolders}
          disabled={Boolean(attachingPath) || openingPastChat} active={active && lifecycleView === "active"} onSend={() => void sendMessage()}
          onStop={running || requestBusy ? abortTurn : undefined} onStopWaiting={workState.work?.canStop ? abortTurn : undefined}
          onQueue={running && !compactPending ? queueDraft : undefined}
          onSteer={steerTurnId ? () => { setDraft(""); void steerMessage(draft.trim(), steerTurnId); } : undefined}
          onPaste={event => {
            const transfer = pastedImageTransfer(event.clipboardData);
            if (!transfer || !onUploadDroppedFiles) return;
            event.preventDefault();
            void attachDroppedNativeFiles(transfer);
          }} />
        <div className="composer-panel-meta">
          {modelStatus?.configured ? <>
            <ComposerModelPicker connectedFolderId={connectedFolder.id} ownerName={connectedFolder.name} fixtureMode={fixtureMode}
              revision={modelConfigurationRevision} disabled={running || requestBusy} composer={composerState} runtime={conversationRuntime}
              conversationId={conversation?.id} onComposerChange={setComposerState} onError={setError}
              onRuntimeChange={runtime => { runtimeUpdateRevisionRef.current++; setConversationRuntime(runtime); }}
              onSaved={handleComposerModelSaved} onOpenModelSettings={onOpenModelSettings} />
            {conversationRuntime && <ConversationContextControl runtime={conversationRuntime} busy={running || requestBusy}
              compacting={conversationRuntime.isCompacting || compactPending} onCompact={compactFromContextMenu} />}
          </> : modelStatus ? <SetUpAiButton /> : null}
        </div>
      </div>
    </section>
  );
}

function fixtureAgentRunning(): boolean {
  return new URLSearchParams(window.location.search).get("agentState") === "running";
}

// One playback per page load: the first ChatPanel whose fixture conversations contain the script
// conversation claims it, so extra tabs for the same Connected Folder never restart the show.
let fixtureScriptPlaybackClaimed = false;

function fixtureScriptPlayback(): { conversationId: string; delayMs: number } | null {
  if (!import.meta.env.DEV) return null;
  const params = new URLSearchParams(window.location.search);
  if (params.get("fixture") !== "connected-folder") return null;
  const conversationId = params.get("script");
  if (!conversationId) return null;
  const parsedDelay = Number.parseInt(params.get("scriptDelay") ?? "", 10);
  const delayMs = Number.isFinite(parsedDelay) && parsedDelay >= 0 ? parsedDelay : 1500;
  return { conversationId, delayMs };
}

function scriptAssistantChunks(content: string): string[] {
  const parts = content.split(/(\s+)/);
  const chunks: string[] = [];
  let buffer = "";
  for (const part of parts) {
    buffer += part;
    if (buffer.trim().length >= 8) {
      chunks.push(buffer);
      buffer = "";
    }
  }
  if (buffer) chunks.push(buffer);
  return chunks;
}

function fixtureRuntimePreviews(): RuntimePreviewEntry[] {
  if (new URLSearchParams(window.location.search).get("agentEvents") !== "1") return [];
  const running = fixtureAgentRunning();
  const previews: RuntimePreviewEntry[] = [
    {
      id: "fixture-thinking-context",
      kind: "thinking",
      text: "I need to compare the project notes, inspect the spreadsheet, and identify the decisions that need the user’s attention.\n\n**Checking the files**\n\nI’m matching the notes against the budget so the answer can point to the exact files involved.",
      phase: "complete",
      durationMs: 6_400,
    },
    {
      id: "fixture-tool-read",
      kind: "tool",
      toolName: "read",
      text: "Read finished",
      detail: "Kitchen refresh/ideas.md",
      phase: "complete",
    },
    {
      id: "fixture-thinking-hidden",
      kind: "thinking",
      text: "",
      phase: "complete",
      durationMs: 2_800,
    },
    {
      id: "fixture-tool-search",
      kind: "tool",
      toolName: "bash",
      text: "Bash finished",
      detail: "rg -n \"allowance|cabinetry\" \"Kitchen refresh/ideas.md\" | head -20 && wc -l \"Kitchen refresh/ideas.md\"",
      phase: "complete",
    },
    {
      id: "fixture-thinking-formatting",
      kind: "thinking",
      text: "**Organizing the result**\n\nI’m separating the cost differences from the open questions so the next action is easy to see:\n\n```\n| Option | Best for | Main risk | A note that is only here so the line is long enough to need wrapping inside the thought |\n```",
      phase: "complete",
      durationMs: 3_100,
    },
    {
      id: "fixture-tool-read-budget",
      kind: "tool",
      toolName: "read",
      text: running ? "Read running" : "Read finished",
      detail: "Kitchen refresh/budget.xlsx",
      phase: running ? "running" : "complete",
    },
  ];
  if (running) {
    previews.push({
      id: "fixture-thinking-next",
      kind: "thinking",
      text: "",
      phase: "streaming",
      startedAt: Date.now() - 1_500,
    });
  }
  return previews;
}
