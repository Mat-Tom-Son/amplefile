import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { answerFixtureChild } from "../../fixtures/chat-children";
import { api } from "../../lib/api";
import { chatActivityKey } from "../../lib/chat-lifecycle";
import { subscribeControlEvents } from "../../lib/control-events";
import { folderActivityStatuses, useChatActivity } from "../../hooks/useChatActivity";
import type { ConnectedFolderUiFixture } from "../../fixtures/connected-folder-fixture";
import type { ConversationSummary, ConnectedFolderSummary } from "../../types";

interface ChatIdentity { connectedFolderId: string; conversationId: string }
type FolderActivity = { running: ChatIdentity[]; questions?: ChatIdentity[] };

export function useFileManagerActivity(connectedFolders: readonly ConnectedFolderSummary[], fixture: ConnectedFolderUiFixture | null, watchedKey: string | null) {
  const activity = useChatActivity(Boolean(fixture));
  const [conversations, setConversations] = useState<Record<string, ConversationSummary[]>>(() => fixture?.conversations ?? {});
  const [questions, setQuestions] = useState<ReadonlySet<string>>(() => new Set(fixture?.chatActivity?.questions));
  const versions = useRef(new Map<string, number>());
  const watchedRef = useRef(watchedKey);
  watchedRef.current = watchedKey;
  const connectedFolderIds = connectedFolders.map(item => item.id).join("|");

  // A delayed read must never put a deleted Chat or the old title back on screen.
  const nextVersion = useCallback((id: string) => {
    const version = (versions.current.get(id) ?? 0) + 1;
    versions.current.set(id, version);
    return version;
  }, []);
  const loadConversations = useCallback((id: string) => {
    const version = nextVersion(id);
    void api<{ conversations: ConversationSummary[] }>(`/api/connected-folders/${encodeURIComponent(id)}/conversations`)
      .then(({ conversations: list }) => {
        if (versions.current.get(id) === version) setConversations(current => ({ ...current, [id]: list }));
      }).catch(() => undefined);
  }, [nextVersion]);

  useEffect(() => {
    if (fixture) {
      const running = Object.entries(fixture.conversations).flatMap(([id, chats]) => chats.filter(chat => chat.running).map(chat => chatActivityKey(id, chat.id)));
      activity.syncBackgroundRunning(new Set(running), () => false);
      for (const key of fixture.chatActivity?.unread ?? []) activity.setAttention(key, key !== watchedRef.current);
      return;
    }
    const ids = connectedFolderIds.split("|").filter(Boolean);
    for (const id of ids) loadConversations(id);
    let disposed = false;
    let generation = 0;
    let timer: number | null = null;
    const pending = new Set<string>();
    const refresh = (initial = false) => {
      const request = ++generation;
      for (const id of pending) loadConversations(id);
      const loaded = new Set(pending);
      pending.clear();
      void api<FolderActivity>("/api/connected-folders/activity").then(({ running, questions = [] }) => {
        if (disposed || request !== generation) return;
        setQuestions(new Set(questions.map(item => chatActivityKey(item.connectedFolderId, item.conversationId))));
        const finished = activity.syncBackgroundRunning(
          new Set(running.map(item => chatActivityKey(item.connectedFolderId, item.conversationId))),
          key => key === watchedRef.current,
        );
        if (initial) return;
        const changed = new Set([...running.map(item => item.connectedFolderId), ...finished.map(key => key.slice(0, key.indexOf(":")))]);
        for (const id of changed) if (!loaded.has(id)) loadConversations(id);
      }).catch(() => undefined);
    };
    refresh(true);
    const unsubscribe = subscribeControlEvents((hint, id) => {
      if (hint !== "activity" && hint !== "reset" && hint !== "connected-folders") return;
      if (hint !== "activity") for (const folder of id ? [id] : ids) pending.add(folder);
      if (timer !== null) window.clearTimeout(timer);
      timer = window.setTimeout(() => { timer = null; refresh(); }, 120);
    });
    return () => { disposed = true; if (timer !== null) window.clearTimeout(timer); unsubscribe(); };
  }, [activity.setAttention, activity.syncBackgroundRunning, fixture, loadConversations, connectedFolderIds]);

  useEffect(() => {
    if (watchedKey) activity.setAttention(watchedKey, false);
  }, [activity.setAttention, watchedKey]);

  function replaceChat(folderId: string, id: string, updated: ConversationSummary | null) {
    nextVersion(folderId);
    setConversations(current => {
      const chats = current[folderId] ?? [];
      return { ...current, [folderId]: updated ? chats.map(chat => chat.id === id ? { ...chat, ...updated } : chat) : chats.filter(chat => chat.id !== id) };
    });
  }

  function childAnswered(folderId: string, chat: ConversationSummary, path: string[]) {
    if (fixture) replaceChat(folderId, chat.id, answerFixtureChild(chat, path));
    else loadConversations(folderId);
  }

  async function updateChat(folderId: string, chat: ConversationSummary, patch: { title: string } | { archived: false } | { snoozedUntil: null }) {
    const updated = fixture ? { ...chat, ...patch, ...("archived" in patch ? { archivedAt: null } : {}) }
      : (await api<{ conversation: ConversationSummary }>(chatPath(folderId, chat.id), { method: "PATCH", body: patch })).conversation;
    replaceChat(folderId, chat.id, updated);
  }

  async function deleteChat(folderId: string, conversationId: string) {
    if (!fixture) await api(chatPath(folderId, conversationId), { method: "DELETE" });
    replaceChat(folderId, conversationId, null);
    activity.setAttention(chatActivityKey(folderId, conversationId), false);
  }

  const folderStatuses = useMemo(() => folderActivityStatuses(activity.statuses, conversations), [activity.statuses, conversations]);
  return { conversations, questions, folderStatuses, chatStatuses: activity.statuses, updateChat, deleteChat, childAnswered,
    closeFixtureQuestion: (key: string) => setQuestions(current => { const next = new Set(current); next.delete(key); return next; }),
    setRunning: activity.setRunning, setAttention: activity.setAttention };
}

function chatPath(folderId: string, conversationId: string) {
  return `/api/connected-folders/${encodeURIComponent(folderId)}/conversations/${encodeURIComponent(conversationId)}`;
}
