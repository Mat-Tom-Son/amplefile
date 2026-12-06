import { clientTurnIdentity, messageIdentity, steerChat } from "../lib/chat-delivery";
import { useTranscriptScroll } from "../components/chat/useTranscriptScroll";
import { readChatTranscript, visibleChatMessage, type ChatTranscript } from "../lib/chat-transcript";
import { EarlierMessages, TranscriptPath, TranscriptRows } from "../components/chat/TranscriptRows";
import { ComposerModelPicker } from "../components/chat/ComposerControls";
import { AttachmentChip } from "../components/chat/AttachmentChip";
import { ChatNotice } from "../components/chat/ChatNotice";
import { ChatComposer } from "../components/chat/ChatComposer";
import { AgentRequestDetails, activePhases, type AmpleFileAgentRequestView } from "./AgentRequestDetails";
import { ChatMessageRow, LiveReplyRow } from "../components/chat/messages";
import { useApplicationAppearance } from "../hooks/useApplicationAppearance";
import { useWorkRequest } from "../hooks/useWorkRequest";
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Chat16Regular } from "@fluentui/react-icons";
import { ArrowDown, ChevronLeft, ChevronRight, File, Folder, History, MoreHorizontal, Search, SquarePen } from "../components/chrome/icons";

import { ApiError, api, createEventSource, errorText } from "../lib/api";
import { requestedFixture } from "../lib/fixture";
import { groupChatsByRecency } from "../lib/chat-recency";
import { subscribeControlEvents } from "../lib/control-events";
import { addressedFolderIds, mentionNames } from "../lib/folder-mentions";
import { folderTreeRows } from "../lib/folder-nesting";
import type { MentionFolderOption } from "../components/chat/FolderMentionMenu";
import { AmpleFileLockup } from "../components/brand/AmpleFileBrand";
import { useLiveReply } from "../components/chat/useLiveReply";
import { TurnAnnouncer, type TurnStatus } from "../components/chat/TurnAnnouncer";
import type { ChatMessage, ComposerState, ConversationRuntime, ChatStreamEvent } from "../types";

interface AmpleFileAgentSummary {
  available: boolean;
  reason?: string;
  conversation: { id: string; title: string } | null;
  state: "idle" | "running" | "compacting";
  latestRequest: AmpleFileAgentRequestView | null;
  conversations?: AmpleFileAgentChat[];
  historyError?: string;
  transcriptRevision?: string | null;
}

interface StagedItem {
  value: string;
  label: string;
  isLink: boolean;
}

interface AmpleFileAgentChat {
  id: string;
  title: string;
  updatedAt: string;
  archivedAt?: string | null;
  snoozedUntil?: string | null;
  requestState: string | null;
  needsAnswer?: boolean;
}

// The preview's sample chats, dated relative to now so they group the way real ones do.
const fixtureHoursAgo = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();
const fixtureMentionFolders: MentionFolderOption[] = [
  { id: "fixture-home", name: "Home projects", rolePurpose: "Plans and tracks the home projects: budgets, contractor quotes, and weekend checklists.", icon: <Folder aria-hidden="true" /> },
  { id: "fixture-bathroom", name: "Bathroom remodel", rolePurpose: "Everything for the bathroom remodel: tile options, quotes, and the contractor schedule.", icon: <Folder aria-hidden="true" />, style: { paddingLeft: "24px" } },
  { id: "fixture-trip", name: "Japan trip", icon: <Folder aria-hidden="true" /> },
];
const fixtureChats: AmpleFileAgentChat[] = [
  { id: "fixture-agent", title: "What did my folders get done today?", updatedAt: fixtureHoursAgo(0.2), requestState: "done" },
  { id: "fixture-plan", title: "Gather the tax documents", updatedAt: fixtureHoursAgo(3), requestState: "waiting", needsAnswer: true },
  { id: "fixture-notes", title: "File the Downloads screenshots", updatedAt: fixtureHoursAgo(30), requestState: "done" },
  { id: "fixture-quotes", title: "Compare the contractor quotes", updatedAt: fixtureHoursAgo(75), requestState: "done" },
];

/** How a request's phase is announced: a turn that asked or handed work on did not reply. */
const popoverTurnStatus: Record<AmpleFileAgentRequestView["phase"], TurnStatus> = {
  working: "working", needs_you: "question", handed_off: "handed_off", done: "replied", failed: "failed", stopped: "stopped",
};
const pollIntervalMs = 1_500;
const idlePollIntervalMs = 5_000;
const popoverFixtureRequested = requestedFixture() === "agent";

const popoverFixtureMessages: ChatMessage[] = [
  {
    id: "fixture-user-1",
    role: "user",
    content: "What did my folders get done today?",
    createdAt: fixtureHoursAgo(0.25),
  },
  {
    id: "fixture-assistant-1",
    role: "assistant",
    content: [
      "Three Connected Folders moved forward today:",
      "",
      "- **Downloads**: Organize New Files filed 6 new files into their folders.",
      "- **Home Renovation**: the Worker compared three quotes and wrote Quote Comparison.docx.",
      "- **Taxes 2026**: the Worker renamed two statements and has a question for you about a missing 1099-DIV.",
      "",
      "Want me to open Taxes 2026?",
    ].join("\n"),
    createdAt: fixtureHoursAgo(0.2),
  },
];

const popoverFixtureComposer: ComposerState = {
  model: { provider: "claudeAgent", id: "claude-sonnet-5-5", name: "Claude Sonnet 5.5" },
  thinkingLevel: "medium",
  thinkingLevels: ["low", "medium", "high"],
};

function subscribeVisibility(changed: () => void) {
  document.addEventListener("visibilitychange", changed);
  return () => document.removeEventListener("visibilitychange", changed);
}

function documentIsVisible() {
  return document.visibilityState !== "hidden";
}

/** The menu-bar popover: its own window, so it owns the appearance preferences. */
export function PopoverApp() {
  useApplicationAppearance({ fixtureMode: popoverFixtureRequested });
  const shown = useSyncExternalStore(subscribeVisibility, documentIsVisible, () => true);
  const bridge = window.ampleFileDesktop;
  const [available, setAvailable] = useState<boolean | null>(popoverFixtureRequested ? true : null);
  const [unavailableReason, setUnavailableReason] = useState<string>("");
  const [request, setRequest] = useState<AmpleFileAgentRequestView | null>(null);
  const [conversationId, setConversationId] = useState<string | null>(popoverFixtureRequested ? "fixture-agent" : null);
  const [messages, setMessages] = useState<ChatMessage[]>(popoverFixtureRequested ? popoverFixtureMessages : []);
  const [staged, setStaged] = useState<StagedItem[]>([]);
  const [text, setText] = useState("");
  // Connected Folder Workers the AmpleFile Agent can be told to involve with @,
  // in the same nested order as the Connected Folder switcher.
  const [mentionFolders, setMentionFolders] = useState<MentionFolderOption[]>(popoverFixtureRequested ? fixtureMentionFolders : []);
  const [sending, setSending] = useState(false);
  const [startingNewChat, setStartingNewChat] = useState(false);
  const [chats, setChats] = useState<AmpleFileAgentChat[]>(popoverFixtureRequested ? fixtureChats : []);
  const [chatTitle, setChatTitle] = useState(popoverFixtureRequested ? fixtureChats[0].title : "New Chat");
  const [historyOpen, setHistoryOpen] = useState(false);
  const [historyQuery, setHistoryQuery] = useState("");
  const [historyError, setHistoryError] = useState("");
  const [chatAction, setChatAction] = useState<{ id: string; mode: "menu" | "rename"; title: string; error?: string } | null>(null);
  const [savingChat, setSavingChat] = useState(false);
  const [loadingChat, setLoadingChat] = useState(false);
  const workState = useWorkRequest(!popoverFixtureRequested && conversationId && !startingNewChat ? `/api/amplefile-agent/conversations/${encodeURIComponent(conversationId)}/work` : null, { shown: shown && !historyOpen });
  const [stopping, setStopping] = useState(false);
  const [banner, setBanner] = useState<string>("");
  const [dropActive, setDropActive] = useState(false);
  // The current turn's reply and steps, as the main window's Chat shows them (live-reply-model.ts).
  const liveReply = useLiveReply();
  const { apply: applyLiveEvent, clear: clearLiveReply, clearText: clearReplyText, streamClosed: closeLiveStream } = liveReply;
  const [ampleFileAgentComposer, setAmpleFileAgentComposer] = useState<ComposerState | null>(popoverFixtureRequested ? popoverFixtureComposer : null);
  const [conversationRuntime, setConversationRuntime] = useState<ConversationRuntime | null>(null);
  const now = Date.now();
  const composerRef = useRef<HTMLTextAreaElement | null>(null);
  const searchRef = useRef<HTMLInputElement | null>(null);
  const selectionRef = useRef<string | null>(popoverFixtureRequested ? "fixture-agent" : null);
  const refreshGeneration = useRef(0);
  const pendingRefresh = useRef<number | null>(null);
  const displayedTranscript = useRef<ChatTranscript | null>(null);
  const runtimeUpdateRevision = useRef(0);
  const draftsRef = useRef(new Map<string, { text: string; staged: StagedItem[] }>());
  const fixtureTranscripts = useRef(new Map<string, ChatMessage[]>());
  const { attach: attachTranscript, pinned: transcriptPinned, setPinned, onScroll, followLatest } =
    useTranscriptScroll(conversationId, shown && !historyOpen);
  const dragDepthRef = useRef(0);
  const requestRef = useRef<AmpleFileAgentRequestView | null>(null);
  const pendingSendIdentityRef = useRef<{
    signature: string;
    requestId: string;
    userMessageId: string;
  } | null>(null);
  const startingNewChatRef = useRef(false);
  requestRef.current = request;
  const composerRead = useRef(0);
  const refreshAmpleFileAgentComposer = useCallback(async () => {
    if (popoverFixtureRequested) return;
    const revision = ++composerRead.current;
    try {
      const result = await api<{ composer: ComposerState }>("/api/agent/composer?scope=agent");
      if (composerRead.current === revision) setAmpleFileAgentComposer(result.composer);
    } catch {
      // Model setup is a convenience affordance, not popover availability.
      // Keep the last known composer state if this optional read is unavailable.
    }
  }, []);

  const refreshConversationRuntime = useCallback(async (id: string) => {
    if (popoverFixtureRequested) return;
    const revision = ++runtimeUpdateRevision.current;
    try {
      const result = await api<{ runtime: ConversationRuntime }>(`/api/amplefile-agent/conversations/${encodeURIComponent(id)}/runtime`);
      if (selectionRef.current === id && revision === runtimeUpdateRevision.current) setConversationRuntime(result.runtime);
    } catch {
      if (selectionRef.current === id && revision === runtimeUpdateRevision.current) setConversationRuntime(null);
    }
  }, []);

  const refreshConversation = useCallback(async () => {
    if (popoverFixtureRequested) return;
    const generation = ++refreshGeneration.current;
    pendingRefresh.current = generation;
    const selectedId = selectionRef.current;
    try {
      const query = new URLSearchParams({ view: "popover" });
      if (selectedId) query.set("conversationId", selectedId);
      const summary = await api<AmpleFileAgentSummary>(`/api/amplefile-agent/summary?${query}`);
      if (generation !== refreshGeneration.current) return;
      if (summary.conversations) setChats(summary.conversations);
      setHistoryError(summary.historyError ?? "");
      setAvailable(summary.available);
      setUnavailableReason(summary.available ? "" : summary.reason ?? "");
      if (!summary.available || startingNewChatRef.current) return;
      const nextConversationId = summary.conversation?.id ?? null;
      if (!nextConversationId) {
        if (selectedId) {
          setBanner("This Chat is unavailable. Choose another in Chats or start a New Chat.");
        } else {
          // Another surface creating a Chat later must not become this empty draft's target.
          startingNewChatRef.current = true;
          setStartingNewChat(true);
        }
        displayedTranscript.current = null;
        setRequest(null);
        setMessages([]);
        clearReplyText();
        return;
      }
      const revision = summary.transcriptRevision;
      const displayed = displayedTranscript.current;
      const path = `/api/amplefile-agent/conversations/${encodeURIComponent(nextConversationId)}`;
      if (!revision || displayed?.path !== path || displayed.transcriptRevision !== revision) {
        const transcript = await readChatTranscript(path, displayed);
        if (generation !== refreshGeneration.current) return;
        displayedTranscript.current = transcript;
        const next = transcript.messages.filter(visibleChatMessage);
        setMessages((current) => {
          // A compaction notice can reach the live stream before the transcript read sees it.
          const ids = new Set(next.map(message => message.id));
          return [...next, ...current.filter(message => message.kind === "context_compaction" && !ids.has(message.id))];
        });
      }
      selectionRef.current = nextConversationId;
      setConversationId(nextConversationId);
      setChatTitle(summary.conversation?.title || "Untitled Chat");
      setRequest(summary.latestRequest);
      if (!summary.latestRequest || !activePhases.has(summary.latestRequest.phase)) {
        clearLiveReply();
      }
    } catch (error) {
      if (generation !== refreshGeneration.current) return;
      if (error instanceof ApiError && error.status === 404) {
        displayedTranscript.current = null;
        setRequest(null);
        setMessages([]);
        clearReplyText();
        setAvailable(true);
        setBanner("This Chat is unavailable. Choose another in Chats or start a New Chat.");
        return;
      }
      const message = errorText(error);
      setAvailable(false);
      setUnavailableReason(message);
    } finally {
      if (pendingRefresh.current === generation) pendingRefresh.current = null;
      if (generation === refreshGeneration.current) setLoadingChat(false);
    }
  }, [clearLiveReply, clearReplyText]);

  // Staged material handed over by the tray (macOS icon drops).
  useEffect(() => {
    if (popoverFixtureRequested) return;
    const unsubscribe = bridge?.ampleFileAgent?.onStaged((items) => {
      for (const item of items) {
        if (item.kind === "path") addStagedValue(item.value, setStaged);
        else if (looksLikeLink(item.value)) addStagedValue(item.value.trim(), setStaged);
        else {
          setHistoryOpen(false);
          setText((current) => (current ? `${current}\n${item.value}` : item.value));
          window.requestAnimationFrame(() => composerRef.current?.focus());
        }
      }
    });
    return () => unsubscribe?.();
  }, [bridge]);

  // Live turn events for the active request's conversation.
  useEffect(() => {
    if (!conversationId || popoverFixtureRequested) return;
    const stream = createEventSource(`/api/amplefile-agent/conversations/${encodeURIComponent(conversationId)}/events`);
    let observedRunning = false;
    stream.onmessage = (raw) => {
      if (selectionRef.current !== conversationId) return;
      let event: ChatStreamEvent;
      try {
        event = JSON.parse(raw.data) as ChatStreamEvent;
      } catch {
        return;
      }
      if (event.type === "runtime" && event.runtime) {
        runtimeUpdateRevision.current++;
        setConversationRuntime(event.runtime);
      }
      if (event.type === "context_compacted" && event.chatMessage?.kind === "context_compaction") {
        const notice = event.chatMessage;
        setMessages((current) => current.some((message) => message.id === notice.id) ? current : [...current, notice]);
      }
      if (event.type === "turn_state" || event.type === "turn_snapshot") {
        if (event.running === true && !observedRunning) clearLiveReply();
        observedRunning = event.running === true;
      }
      // The reply, its thinking, and its tool steps follow the live reply's
      // own rules (a snapshot replaces them at its cursor; an ended turn shows
      // its waiting text and closes its thinking).
      applyLiveEvent(event);
      if ((event.type === "turn_state" || event.type === "done" || event.type === "error") && documentIsVisible()) {
        if (event.type === "done" || event.type === "error" || event.running === false) void refreshConversationRuntime(conversationId);
        void refreshConversation();
      }
    };
    return () => {
      stream.close();
      closeLiveStream();
    };
  }, [conversationId, refreshConversation, refreshConversationRuntime, applyLiveEvent, clearLiveReply, closeLiveStream]);

  useEffect(() => {
    if (popoverFixtureRequested) return;
    clearReplyText();
    if (conversationId) void refreshConversationRuntime(conversationId);
    else setConversationRuntime(null);
  }, [conversationId, refreshConversationRuntime, clearReplyText]);

  // Refresh saved Chats without replacing the person's selected conversation.
  const phase = request?.phase ?? null;
  useEffect(() => {
    if (popoverFixtureRequested || !shown) return;
    const timer = window.setInterval(() => {
      if (pendingRefresh.current !== refreshGeneration.current) void refreshConversation();
    }, phase && activePhases.has(phase) ? pollIntervalMs : idlePollIntervalMs);
    return () => window.clearInterval(timer);
  }, [popoverFixtureRequested, shown, phase, refreshConversation]);

  // Electron keeps this renderer mounted while the popover is hidden. A turn
  // can settle while Chromium has throttled its timer and event stream, so a
  // newly shown/focused popover must reconcile the persisted request before it
  // renders the old Working state again.
  useEffect(() => {
    if (popoverFixtureRequested || !shown) return;
    let lastMentionRefresh = 0;
    const refreshMentionFolders = (force = false) => {
      // Focus and visibility often fire together on one show; read once.
      if (!force && Date.now() - lastMentionRefresh < 1000) return;
      lastMentionRefresh = Date.now();
      void api<{ connectedFolders: Array<{ id: string; name: string; connectedFolderRoot: string; rolePurpose?: string }> }>("/api/connected-folders/outline")
        .then(({ connectedFolders }) => { const names = mentionNames(connectedFolders); setMentionFolders(folderTreeRows(connectedFolders).map(({ connectedFolder, depth }) => ({
          id: connectedFolder.id,
          name: names.get(connectedFolder.id) ?? connectedFolder.name,
          ...(connectedFolder.rolePurpose ? { rolePurpose: connectedFolder.rolePurpose } : {}),
          icon: <Folder aria-hidden="true" />,
          style: { paddingLeft: `${8 + depth * 16}px` },
        }))); })
        .catch(() => {});
    };
    const unsubscribeControl = subscribeControlEvents((hint) => {
      if (hint === "connected-folders" || hint === "reset") refreshMentionFolders(true);
      if (hint === "models" || hint === "reset") {
        void refreshAmpleFileAgentComposer();
        if (selectionRef.current) void refreshConversationRuntime(selectionRef.current);
      }
    });
    const refreshWhenVisible = () => {
      if (document.visibilityState !== "hidden") {
        void refreshConversation();
        if (selectionRef.current) void refreshConversationRuntime(selectionRef.current);
        void refreshAmpleFileAgentComposer();
        refreshMentionFolders();
      }
    };
    window.addEventListener("focus", refreshWhenVisible);
    refreshWhenVisible();
    return () => {
      unsubscribeControl();
      window.removeEventListener("focus", refreshWhenVisible);
    };
  }, [popoverFixtureRequested, shown, refreshConversation, refreshConversationRuntime, refreshAmpleFileAgentComposer]);

  async function loadEarlierMessages() {
    const displayed = displayedTranscript.current;
    if (!displayed || displayed.before == null) return;
    setPinned(false);
    try {
      const view = await readChatTranscript(displayed.path, displayed, true);
      if (displayedTranscript.current !== displayed) return;
      displayedTranscript.current = view;
      setMessages(current => {
        const seen = new Set(current.map(message => message.id));
        return view.transcriptRevision === displayed.transcriptRevision
          ? [...view.messages.filter(message => visibleChatMessage(message) && !seen.has(message.id)), ...current]
          : view.messages.filter(visibleChatMessage);
      });
    } catch (error) {
      if (displayedTranscript.current === displayed) setBanner(errorText(error));
    }
  }

  // Restore typing focus on window activation without moving it from another control.
  useEffect(() => {
    if (available !== true) return;
    const focusComposerFirst = () => {
      if (document.visibilityState === "hidden") return;
      if (historyOpen) return;
      const active = document.activeElement;
      if (active && active !== document.body && active !== document.documentElement) return;
      composerRef.current?.focus();
    };
    focusComposerFirst();
    window.addEventListener("focus", focusComposerFirst);
    document.addEventListener("visibilitychange", focusComposerFirst);
    return () => {
      window.removeEventListener("focus", focusComposerFirst);
      document.removeEventListener("visibilitychange", focusComposerFirst);
    };
  }, [available, historyOpen]);

  // Hiding the popover releases focus parked on a button or strip: Chromium
  // keeps DOM focus across hide/show, and a stale button would otherwise
  // swallow both the reopen keystrokes and the composer's first-focus claim.
  // Text entry (the composer) keeps its focus across reopens.
  useEffect(() => {
    const releaseStaleFocus = () => {
      if (document.visibilityState !== "hidden") return;
      const active = document.activeElement;
      if (!(active instanceof HTMLElement) || active === document.body) return;
      if (active.matches("textarea, input, [contenteditable]")) return;
      active.blur();
    };
    document.addEventListener("visibilitychange", releaseStaleFocus);
    return () => document.removeEventListener("visibilitychange", releaseStaleFocus);
  }, []);

  const send = useCallback(async () => {
    const content = text.trim();
    const currentRequest = requestRef.current;
    if (!content || sending || loadingChat || stopping || (currentRequest && activePhases.has(currentRequest.phase))) return;
    if (popoverFixtureRequested) {
      const messageId = clientTurnIdentity("message");
      const previousId = selectionRef.current;
      const id = previousId ?? `fixture-${messageId}`;
      const title = previousId ? chatTitle : content.slice(0, 60);
      const createdAt = new Date().toISOString();
      const transcript = [...messages, { id: messageId, role: "user" as const, content, createdAt }];
      fixtureTranscripts.current.set(id, transcript);
      setMessages(transcript);
      setChats((current) => [{ id, title, updatedAt: createdAt, requestState: "done" }, ...current.filter((chat) => chat.id !== id)]);
      setChatTitle(title);
      draftsRef.current.delete(previousId ?? "new");
      startingNewChatRef.current = false;
      setStartingNewChat(false);
      selectionRef.current = id;
      setConversationId(id);
      setStaged([]);
      setText("");
      followLatest();
      return;
    }
    setSending(true);
    setBanner("");
    clearLiveReply();
    followLatest();
    try {
      const current = requestRef.current;
      const addressedConnectedFolderIds = addressedFolderIds(content, mentionFolders);
      // Match the host's request digest: a registry change may remove or
      // rename an addressed Worker between retries of the same message.
      const signature = JSON.stringify({
        content,
        attachments: staged.map((item) => item.value),
        newConversation: startingNewChatRef.current,
        conversationId: selectionRef.current,
        continuationTaskId: current?.phase === "needs_you" ? current.taskId : null,
      });
      const identity = pendingSendIdentityRef.current?.signature === signature
        ? pendingSendIdentityRef.current
        : { signature, ...messageIdentity() };
      pendingSendIdentityRef.current = identity;
      const body: Record<string, unknown> = {
        content,
        requestId: identity.requestId,
        userMessageId: identity.userMessageId,
      };
      if (staged.length) body.attachments = staged.map((item) => item.value);
      if (addressedConnectedFolderIds.length) body.addressedConnectedFolderIds = addressedConnectedFolderIds;
      if (startingNewChatRef.current) {
        body.newConversation = true;
      } else if (selectionRef.current) {
        body.conversationId = selectionRef.current;
        if (current?.phase === "needs_you") body.continuationTaskId = current.taskId;
      }
      const result = await api<{ taskId: string; conversationId: string }>(
        "/api/amplefile-agent/messages",
        { method: "POST", body, idempotent: true },
      );
      startingNewChatRef.current = false;
      pendingSendIdentityRef.current = null;
      setStartingNewChat(false);
      // Clear only what was submitted; keystrokes that landed while the send
      // was in flight stay in the box.
      setText((current) => (current === text ? "" : current));
      const sent = new Set(staged.map(item => item.value));
      setStaged(current => current.filter(item => !sent.has(item.value)));
      draftsRef.current.delete(selectionRef.current ?? "new");
      selectionRef.current = result.conversationId;
      setConversationId(result.conversationId);
      await refreshConversation();
    } catch (error) {
      setBanner(errorText(error));
    } finally {
      setSending(false);
    }
  }, [text, staged, sending, loadingChat, stopping, refreshConversation, clearLiveReply, mentionFolders, followLatest, popoverFixtureRequested, chatTitle, messages]);

  // Enter while the AmpleFile Agent is working reaches its running turn after
  // its current step, the way a Connected Folder Chat steers.
  const steer = useCallback(async () => {
    const content = text.trim();
    if (!content || sending || request?.phase !== "working" || request.conversationId !== selectionRef.current) return;
    const { conversationId, taskId: turnId } = request;
    followLatest();
    setSending(true);
    setBanner("");
    try {
      await steerChat(conversationId, turnId, content, messageIdentity());
      setText((current) => (current === text ? "" : current));
      await refreshConversation();
    } catch (error) {
      setBanner(errorText(error));
    } finally {
      setSending(false);
    }
  }, [text, sending, request, refreshConversation, followLatest]);

  const selectChat = useCallback((id: string | null) => {
    if (sending || stopping || workState.busy || savingChat) return;
    setHistoryOpen(false);
    setChatAction(null);
    setHistoryQuery("");
    if (id === selectionRef.current && (id || startingNewChatRef.current)) {
      window.setTimeout(() => composerRef.current?.focus(), 0);
      return;
    }
    draftsRef.current.set(selectionRef.current ?? "new", { text, staged });
    const draft = draftsRef.current.get(id ?? "new");
    setText(draft?.text ?? "");
    setStaged(draft?.staged ?? []);
    refreshGeneration.current++;
    selectionRef.current = id;
    displayedTranscript.current = null;
    startingNewChatRef.current = id === null;
    pendingSendIdentityRef.current = null;
    setStartingNewChat(id === null);
    setLoadingChat(Boolean(id) && !popoverFixtureRequested);
    setChatTitle(id ? chats.find((chat) => chat.id === id)?.title || "Untitled Chat" : "New Chat");
    setRequest(null);
    requestRef.current = null;
    setConversationId(id);
    setConversationRuntime(null);
    setMessages(popoverFixtureRequested && id ? fixtureTranscripts.current.get(id) ?? popoverFixtureMessages : []);
    clearLiveReply();
    setBanner("");
    void refreshConversation();
    window.setTimeout(() => composerRef.current?.focus(), 0);
  }, [sending, stopping, workState.busy, savingChat, text, staged, chats, refreshConversation, clearLiveReply]);
  async function changeChat(action: "rename" | "delete") {
    if (!chatAction || savingChat) return;
    const { id } = chatAction;
    const title = chatAction.title.replace(/\s+/g, " ").trim();
    if (action === "rename" && !title) return;
    setSavingChat(true);
    setChatAction(current => current && { ...current, error: undefined });
    // Invalidate reads started before this mutation so they cannot restore an old title/list.
    refreshGeneration.current++;
    try {
      if (!popoverFixtureRequested) await api(`/api/amplefile-agent/conversations/${encodeURIComponent(id)}${action === "rename" ? "/title" : ""}`, {
        method: action === "rename" ? "POST" : "DELETE",
        ...(action === "rename" ? { body: { title } } : {}),
      });
      if (action === "rename") {
        setChats((current) => current.map((chat) => chat.id === id ? { ...chat, title } : chat));
        if (selectionRef.current === id) setChatTitle(title);
      } else {
        setChats((current) => current.filter((chat) => chat.id !== id));
        draftsRef.current.delete(id);
        fixtureTranscripts.current.delete(id);
        if (selectionRef.current === id) {
          selectionRef.current = null;
          displayedTranscript.current = null;
          startingNewChatRef.current = true;
          setStartingNewChat(true);
          setConversationId(null);
          setChatTitle("New Chat");
          setMessages([]);
          setRequest(null);
          requestRef.current = null;
          setConversationRuntime(null);
          setText(draftsRef.current.get("new")?.text ?? "");
          setStaged(draftsRef.current.get("new")?.staged ?? []);
          clearReplyText();
        }
      }
      setChatAction(null);
      await refreshConversation();
      window.requestAnimationFrame(() => {
        if (action === "delete") searchRef.current?.focus();
        else [...document.querySelectorAll<HTMLButtonElement>("[data-chat-actions]")].find((button) => button.dataset.chatActions === id)?.focus();
      });
    } catch (error) {
      setChatAction(current => current?.id === id ? { ...current, error: errorText(error) } : current);
    }
    finally { setSavingChat(false); }
  }
  const closeChatAction = useCallback(() => {
    if (!chatAction || savingChat) return;
    const trigger = Array.from(document.querySelectorAll<HTMLButtonElement>("[data-chat-actions]")).find(button => button.dataset.chatActions === chatAction.id);
    setChatAction(null);
    trigger?.focus();
  }, [chatAction, savingChat]);
  const startNewChat = useCallback(() => selectChat(null), [selectChat]);

  useEffect(() => {
    if (historyOpen) searchRef.current?.focus();
  }, [historyOpen]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      // Cancelling an IME composition must not dismiss the surface.
      if (event.isComposing || event.defaultPrevented) return;
      if (event.key === "Escape") {
        if (chatAction) closeChatAction();
        else if (historyOpen) { setHistoryOpen(false); window.setTimeout(() => composerRef.current?.focus(), 0); }
        else bridge?.ampleFileAgent?.hide();
      }
      // ⌘N/Ctrl+N mirrors the direct header action.
      if ((event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "n") {
        event.preventDefault();
        startNewChat();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [bridge, startNewChat, historyOpen, chatAction, closeChatAction]);

  const stop = useCallback(async () => {
    const current = requestRef.current;
    if (!current || stopping) return;
    setStopping(true);
    try {
      const result = await api<{
        stopped: { ampleFileAgentAborted: boolean; children: Array<{ aborted: boolean }> };
      }>(`/api/amplefile-agent/requests/${encodeURIComponent(current.taskId)}/stop`, { method: "POST", body: {} });
      if (!result.stopped.ampleFileAgentAborted && !result.stopped.children.some((child) => child.aborted)) {
        setBanner("No running work was stopped. It may have finished just before the request arrived.");
      }
      await refreshConversation();
    } catch (error) {
      setBanner(errorText(error));
    } finally {
      setStopping(false);
    }
  }, [stopping, refreshConversation]);

  const onDrop = useCallback((event: React.DragEvent) => {
    event.preventDefault();
    dragDepthRef.current = 0;
    setDropActive(false);
    const transfer = event.dataTransfer;
    let added = false;
    for (const file of Array.from(transfer.files)) {
      const path = (bridge?.ampleFileAgent?.getPathForFile ?? bridge?.agent?.getPathForFile)?.(file) ?? "";
      if (path) {
        addStagedValue(path, setStaged);
        added = true;
      }
    }
    if (!added) {
      const uriList = transfer.getData("text/uri-list") || transfer.getData("text/plain");
      for (const line of uriList.split("\n")) {
        const value = line.trim();
        if (value && looksLikeLink(value)) {
          addStagedValue(value, setStaged);
          added = true;
        }
      }
    }
    if (!added && transfer.files.length) {
      setBanner("Dropped files need the AmpleFile desktop app; links and paths still work here.");
    }
    // A staged chip waits for its instruction — put the cursor where the
    // instruction goes.
    if (added) composerRef.current?.focus();
  }, [bridge]);

  const onDragEnter = useCallback((event: React.DragEvent) => {
    event.preventDefault();
    dragDepthRef.current += 1;
    setDropActive(true);
  }, []);

  const onDragLeave = useCallback((event: React.DragEvent) => {
    event.preventDefault();
    dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
    if (dragDepthRef.current === 0) setDropActive(false);
  }, []);

  // Pasting a lone link into an empty composer stages it as a reference chip,
  // the same treatment a dropped or tray-staged link gets. Pasting into or
  // around existing text stays plain text.
  const onComposerPaste = useCallback((event: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const pasted = event.clipboardData.getData("text/plain").trim();
    if (!pasted || !looksLikeLink(pasted) || /\s/.test(pasted)) return;
    if (event.currentTarget.value.trim()) return;
    event.preventDefault();
    addStagedValue(pasted, setStaged);
  }, []);

  const removeStaged = useCallback((value: string) => {
    setStaged((current) => current.filter((item) => item.value !== value));
  }, []);

  if (available === null) {
    return <div className="popover popover-loading"><AmpleFileLockup className="popover-loading-brand" animated /><p className="muted">Connecting…</p></div>;
  }
  if (available === false && !conversationId) {
    return (
      <div className="popover">
        <header className="popover-header">
          <h1 className="popover-chat-title">AmpleFile Agent</h1>
        </header>
        <div className="card">
          <p role="alert">The AmpleFile Agent is unavailable.</p>
          {unavailableReason ? <p className="muted small">{unavailableReason}</p> : null}
          <button type="button" onClick={() => void refreshConversation()}>Try Again</button>
        </div>
      </div>
    );
  }

  const requestRunning = request !== null && activePhases.has(request.phase);
  const canSteer = request?.phase === "working" && Boolean(conversationId) && !startingNewChat;
  const interruptedReply = messages.some(message => message.turnId === request?.taskId && message.interruption);
  const visibleBanner = banner || (available === false ? unavailableReason : "");
  const backgroundChats = chats.filter((chat) => chat.id !== conversationId && (chat.requestState === "working" || chat.requestState === "handed_off"));
  const query = historyQuery.trim().toLocaleLowerCase();
  const chatsByRecency = historyOpen
    ? groupChatsByRecency(query ? chats.filter(chat => chat.title.toLocaleLowerCase().includes(query)) : chats)
    : [];
  const navigationBusy = sending || stopping || workState.busy || savingChat;

  const closeHistory = () => {
    setHistoryOpen(false);
    setChatAction(null);
    window.setTimeout(() => composerRef.current?.focus(), 0);
  };

  return (
    <div
      className={`popover${dropActive ? " drop-active" : ""}${popoverFixtureRequested ? " popover-fixture" : ""}`}
      onDragEnter={onDragEnter}
      onDragOver={(event) => { event.preventDefault(); }}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
    >
      <header className="popover-header">
        {/* As a Chat in the file manager's panel: a back button and the title, icon buttons at the end. */}
        {historyOpen ? <button type="button" className="popover-capbtn" aria-label="Back to Chat" title="Back" onClick={closeHistory}><ChevronLeft aria-hidden="true" /></button> : null}
        <h1 className="popover-chat-title" title={historyOpen ? undefined : chatTitle}>{historyOpen ? "Chats" : chatTitle}</h1>
        <div className="popover-header-actions">
          {historyOpen ? null : <button className="popover-capbtn" type="button" aria-label="Chats" title="Chats" aria-expanded={historyOpen} aria-controls="agent-chat-history"
            onClick={() => { setHistoryOpen(true); void refreshConversation(); }}>
            <History aria-hidden="true" />
          </button>}
          <button
            className="popover-capbtn popover-new-chat"
            type="button"
            aria-label="New Chat"
            title="New Chat"
            onClick={startNewChat}
            disabled={navigationBusy}
          >
            <SquarePen aria-hidden="true" />
          </button>
        </div>
      </header>

      {visibleBanner && <ChatNotice text={visibleBanner} onDismiss={banner ? () => setBanner("") : undefined}
        onRetry={available === false ? refreshConversation : undefined} />}

      {historyOpen ? (
        <section className="agent-chat-history" id="agent-chat-history" aria-label="Saved AmpleFile Agent chats">
          <label className="agent-chat-search"><Search aria-hidden="true" size={14} /><input ref={searchRef} type="search" aria-label="Search chats" placeholder="Search Chats" value={historyQuery} onChange={(event) => setHistoryQuery(event.target.value)} /></label>
          {historyError ? <p className="error-line" role="alert">{historyError} <button type="button" onClick={() => void refreshConversation()}>Try Again</button></p> : null}
          <div className="agent-chat-list">
            {draftsRef.current.get("new")?.text || draftsRef.current.get("new")?.staged.length ? <div className="agent-chat-card">
              <div className="agent-chat-item">
                <button className="agent-chat-row" type="button" disabled={navigationBusy} onClick={startNewChat}>
                  <span className="agent-chat-glyph" aria-hidden="true"><Chat16Regular /></span>
                  <span className="agent-chat-text"><span>New Chat</span><small>Draft</small></span>
                </button>
              </div>
            </div> : null}
            {chatsByRecency.map(([label, groupedChats]) => <section className="agent-chat-group" key={label} aria-label={label}>
              <h2>{label}</h2>
              <div className="agent-chat-card">
              {groupedChats.map((chat) => {
                const working = chat.requestState === "working" || chat.requestState === "handed_off";
                const status = chat.needsAnswer ? "Needs Your Answer" : working ? "Working" : chat.archivedAt ? "Archived" : chat.snoozedUntil && Date.parse(chat.snoozedUntil) > now ? "Snoozed" : draftsRef.current.get(chat.id)?.text || draftsRef.current.get(chat.id)?.staged.length ? "Draft" : null;
                return (
                <div key={chat.id} className="agent-chat-item">
                <button className="agent-chat-row" type="button" aria-current={chat.id === conversationId ? "page" : undefined} disabled={navigationBusy} onClick={() => selectChat(chat.id)}>
                  <span className="agent-chat-glyph" aria-hidden="true"><Chat16Regular /></span>
                  <span className="agent-chat-text">
                    <span title={chat.title || "Untitled Chat"}>{chat.title || "Untitled Chat"}</span>
                    <small><time dateTime={chat.updatedAt}>{chatDateLabel(chat.updatedAt)}</time>{status ? <em>{` · ${status}`}</em> : null}</small>
                  </span>
                  {/* The file manager's activity dots: pulsing while it works, green when it needs you. */}
                  {working ? <span className="popover-dot is-run" aria-hidden="true" /> : chat.needsAnswer ? <span className="popover-dot is-done" aria-hidden="true" /> : null}
                </button>
                <button className="agent-chat-options" data-chat-actions={chat.id} type="button" aria-label={`Actions for ${chat.title}`} aria-expanded={chatAction?.id === chat.id} disabled={navigationBusy || working} onClick={() => setChatAction(chatAction?.id === chat.id ? null : { id: chat.id, mode: "menu", title: chat.title })}><MoreHorizontal aria-hidden="true" /></button>
                {chatAction?.id === chat.id ? <div className="agent-chat-actions">
                  {chatAction.error && <p className="error-line" role="alert">{chatAction.error}</p>}
                  {chatAction.mode === "rename" ? <form onSubmit={(event) => { event.preventDefault(); void changeChat("rename"); }}>
                    <input aria-label="Chat Title" autoFocus maxLength={80} value={chatAction.title} disabled={savingChat} onChange={(event) => setChatAction({ ...chatAction, title: event.target.value })} />
                    <button type="submit" className="is-primary" disabled={savingChat || !chatAction.title.trim()}>Save</button>
                    <button type="button" disabled={savingChat} onClick={closeChatAction}>Cancel</button>
                  </form> : <><button type="button" onClick={() => setChatAction({ ...chatAction, mode: "rename" })}>Rename</button><button type="button" title="Move this Chat to Recently Deleted" onClick={() => void changeChat("delete")}>Delete Chat</button></>}
                </div> : null}
                </div>
                );
              })}
              </div>
            </section>)}
            {!chatsByRecency.length ? <p className="agent-history-empty">{historyQuery ? "No matching Chats. Try another name." : "Send a message to start your first Chat."}</p> : null}
          </div>
        </section>
      ) : null}

      {!historyOpen && backgroundChats.length ? <button type="button" className="agent-background-work" onClick={() => backgroundChats.length === 1 ? selectChat(backgroundChats[0].id) : setHistoryOpen(true)} disabled={navigationBusy}><span className="popover-dot is-run" aria-hidden="true" /><span>{backgroundChats.length === 1 ? backgroundChats[0].title : `${backgroundChats.length} chats`} · Working</span><ChevronRight aria-hidden="true" size={14} /></button> : null}

      <TranscriptPath.Provider value={conversationId ? `/api/amplefile-agent/conversations/${encodeURIComponent(conversationId)}` : ""}>
      <div className="popover-chat" hidden={historyOpen}>
      <section className="agent-section agent-section-conversation">
        <section
          className="popover-transcript"
          id="popover-conversation"
          ref={attachTranscript}
          aria-label="AmpleFile Agent chat"
          tabIndex={-1}
          onScroll={onScroll}
        >
          {loadingChat ? <p className="agent-chat-loading" role="status">Loading Chat…</p> : null}
          {displayedTranscript.current?.before != null && <EarlierMessages key={conversationId} load={loadEarlierMessages} />}
          <TranscriptRows key={conversationId} messages={messages}>{message =>
            <ChatMessageRow message={message} onSetUp={bridge?.ampleFileAgent?.openAiModelsSettings} setupLabel="Open AI Models" />
          }</TranscriptRows>
          <div className="popover-live-reply">
            <LiveReplyRow reply={liveReply.reply} running={request?.phase === "working"} />
          </div>
          <AgentRequestDetails request={request} workState={workState} lastMessage={messages.at(-1)} interruptedReply={interruptedReply} />
        </section>
          {!transcriptPinned ? (
            <button className="agent-jump-latest" type="button" onClick={() => followLatest()}><ArrowDown aria-hidden="true" size={13} />Latest</button>
          ) : null}
          <TurnAnnouncer conversationKey={conversationId} status={request && !loadingChat ? popoverTurnStatus[request.phase] : null} who="The AmpleFile Agent" />
      </section>

      {staged.length ? (
        <ul className="chips" aria-label="Attachments">
          {staged.map(item => <li key={item.value}>
            <AttachmentChip path={item.value} name={item.label} link={item.isLink} onRemove={() => removeStaged(item.value)} />
          </li>)}
        </ul>
      ) : null}
      <section className="agent-composer">
        <ChatComposer actor="AmpleFile Agent" inputRef={composerRef} value={text} onChange={setText} folders={mentionFolders}
          onPaste={onComposerPaste} onSend={send} onStop={requestRunning ? stop : undefined} active={shown && !historyOpen}
          onSteer={canSteer && !staged.length && !addressedFolderIds(text, mentionFolders).length ? steer : undefined}
          disabled={sending || stopping || loadingChat || available === false} stopping={stopping} />
        <div className="composer-controls">
          <ComposerModelPicker connectedFolderId={null} ownerName="the AmpleFile Agent" fixtureMode={popoverFixtureRequested}
            revision={composerRead.current} disabled={requestRunning || loadingChat} composer={ampleFileAgentComposer}
            runtime={startingNewChat ? null : conversationRuntime} conversationId={startingNewChat ? null : conversationId}
            onComposerChange={state => { composerRead.current++; setAmpleFileAgentComposer(state); }} onError={setBanner}
            onRuntimeChange={runtime => { runtimeUpdateRevision.current++; setConversationRuntime(runtime); }}
            onOpenModelSettings={bridge?.ampleFileAgent?.openAiModelsSettings}
            onSaved={() => { void refreshAmpleFileAgentComposer(); if (conversationId) void refreshConversationRuntime(conversationId); }} />
        </div>
      </section>
      </div>
      </TranscriptPath.Provider>
      {dropActive ? (
        <div className="drop-overlay" role="status" aria-live="polite">
          <File aria-hidden="true" />
          <strong>Drop to Add</strong>
          <span>Files, folders, or links</span>
        </div>
      ) : null}
    </div>
  );
}

/** Today's and yesterday's chats show their time, since the group already names the day; older ones their date. */
function chatDateLabel(value: string): string {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "";
  const now = new Date();
  const dayStart = (when: Date) => new Date(when.getFullYear(), when.getMonth(), when.getDate()).getTime();
  const daysAgo = Math.round((dayStart(now) - dayStart(date)) / 86_400_000);
  if (daysAgo === 0 || daysAgo === 1) return date.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  return date.toLocaleDateString(undefined, { month: "short", day: "numeric", ...(date.getFullYear() !== now.getFullYear() ? { year: "numeric" } : {}) });
}

function looksLikeLink(value: string): boolean {
  return /^https?:\/\/\S+$/i.test(value.trim());
}

function addStagedValue(value: string, setStaged: React.Dispatch<React.SetStateAction<StagedItem[]>>): void {
  const trimmed = value.trim();
  if (!trimmed || trimmed.length > 4_096) return;
  const isLink = looksLikeLink(trimmed);
  const label = isLink
    ? trimmed.replace(/^https?:\/\//i, "").slice(0, 60)
    : trimmed.split(/[\\/]/).filter(Boolean).at(-1) ?? trimmed;
  setStaged((current) => {
    if (current.some((item) => item.value === trimmed)) return current;
    if (current.length >= 1_000) return current;
    return [...current, { value: trimmed, label, isLink }];
  });
}
