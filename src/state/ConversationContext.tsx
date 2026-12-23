import React, { createContext, useCallback, useContext, useEffect, useRef, useState } from "react";
import { useAgent } from "@/state/AgentContext";
import { useApp } from "@/state/AppContext";
import {
  AgentRequestError,
  cancelChat,
  deleteAllConversations,
  deleteConversation,
  getConversation,
  listConversations,
  saveConversation,
  updateConversationSettings,
} from "@/services/agentService";
import { connectionConfigVersion } from "@/services/novaTransport";
import {
  canSave,
  DEFAULT_CHAT_TITLE,
  fromSavedConversation,
  mergeSavedList,
  settleMessage,
  toSavedConversation,
} from "@/services/savedChats";
import type { Conversation } from "@/types/chat";

/** "unavailable": this engine or connection can't save chats, so they last until NOVA closes. */
export type ChatSaving = "loading" | "on" | "off" | "unavailable";

const SAVE_DELAY_MS = 1000;
const RETRY_DELAY_MS = 5000;

interface ConversationContextValue {
  conversations: Conversation[];
  setConversations: React.Dispatch<React.SetStateAction<Conversation[]>>;
  activeId: string;
  saving: ChatSaving;
  /** Last problem with saving, opening or deleting chats. */
  error: string;
  isStreaming: boolean;
  startStream: () => AbortController;
  endStream: (controller: AbortController) => void;
  stopStream: () => void;
  open: (id: string) => Promise<void>;
  create: (cloudConfirmed?: string[]) => string;
  rename: (id: string, title: string) => Promise<void>;
  remove: (id: string) => Promise<void>;
  removeAll: () => Promise<boolean>;
  setSaving: (on: boolean) => Promise<void>;
}

const ConversationContext = createContext<ConversationContextValue | null>(null);

function reason(e: unknown): string {
  return e instanceof Error ? e.message : "the engine did not answer";
}

/**
 * Holds chats above the pages, so a reply keeps arriving while another page is
 * open, and saves them through the engine shortly after they change.
 */
export function ConversationProvider({ children }: { children: React.ReactNode }) {
  const { connected, status } = useAgent();
  const { newChatSignal } = useApp();
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const [activeId, setActiveId] = useState("");
  const [saving, setSavingState] = useState<ChatSaving>("loading");
  const [error, setError] = useState("");
  const [isStreaming, setIsStreaming] = useState(false);

  const latest = useRef(conversations);
  latest.current = conversations;
  const savingRef = useRef(saving);
  const abortRef = useRef<AbortController | null>(null);
  /** The version of each chat the engine has. A different object means unsaved changes. */
  const savedRef = useRef(new Map<string, Conversation>());
  const deletedRef = useRef(new Set<string>());
  /** Which connection the list came from; chats are never saved to another one. */
  const connectionRef = useRef<number | null>(null);
  const loadingRef = useRef(false);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  /** Saves and deletes run one at a time, so a late save can't restore a deleted chat. */
  const queueRef = useRef<Promise<unknown>>(Promise.resolve());

  const changeSaving = useCallback((next: ChatSaving) => {
    savingRef.current = next;
    setSavingState(next);
  }, []);

  const enqueue = useCallback(<T,>(job: () => Promise<T>): Promise<T> => {
    const run = queueRef.current.then(job);
    queueRef.current = run.catch(() => undefined);
    return run;
  }, []);

  const schedule = useCallback(
    (delay: number) => {
      if (timerRef.current) {
        if (delay > 0) return;
        clearTimeout(timerRef.current);
      }
      timerRef.current = setTimeout(() => {
        timerRef.current = null;
        void enqueue(async () => {
          for (const { id } of latest.current) {
            // Read again on each turn: an earlier save may have taken a while.
            const current = latest.current.find((c) => c.id === id);
            if (savingRef.current !== "on" || connectionRef.current !== connectionConfigVersion()) return;
            if (!current || !canSave(current) || deletedRef.current.has(id)) continue;
            if (savedRef.current.get(id) === current) continue;
            try {
              await saveConversation(id, toSavedConversation(current));
              savedRef.current.set(id, current);
              setError("");
            } catch (e) {
              if (e instanceof AgentRequestError && e.status === 409) {
                changeSaving("off");
              } else {
                setError(`Chats are not being saved: ${reason(e)}`);
                schedule(RETRY_DELAY_MS);
              }
              return;
            }
          }
        });
      }, delay);
    },
    [changeSaving, enqueue]
  );

  // Save changed chats, right away once a reply is finished.
  useEffect(() => {
    if (saving !== "on") return;
    if (conversations.some((c) => canSave(c) && savedRef.current.get(c.id) !== c)) {
      schedule(isStreaming ? SAVE_DELAY_MS : 0);
    }
  }, [conversations, isStreaming, saving, schedule]);

  // Load the list once per connection. `status` changes on every poll, which
  // retries a failed load and notices a switch to another engine.
  useEffect(() => {
    if (!connected || loadingRef.current) return;
    const version = connectionConfigVersion();
    if (connectionRef.current === version) return;
    if (connectionRef.current !== null) {
      abortRef.current?.abort();
      abortRef.current = null;
      setIsStreaming(false);
      savedRef.current.clear();
      deletedRef.current.clear();
      connectionRef.current = null;
      setConversations([]);
      setActiveId("");
      setError("");
      changeSaving("loading");
    }
    loadingRef.current = true;
    void (async () => {
      try {
        const list = await listConversations();
        if (version !== connectionConfigVersion()) return;
        setConversations((prev) => mergeSavedList(prev, list.conversations));
        connectionRef.current = version;
        changeSaving(list.saving ? "on" : "off");
      } catch (e) {
        if (version !== connectionConfigVersion()) return;
        if (e instanceof AgentRequestError && (e.status === 403 || e.status === 404)) {
          connectionRef.current = version;
          changeSaving("unavailable");
        }
      } finally {
        loadingRef.current = false;
      }
    })();
  }, [connected, status, changeSaving]);

  const create = useCallback((cloudConfirmed: string[] = []) => {
    const id = `c${Date.now()}`;
    setConversations((prev) => [
      { id, title: DEFAULT_CHAT_TITLE, updatedAt: Date.now(), messages: [], cloudConfirmed },
      ...prev,
    ]);
    setActiveId(id);
    return id;
  }, []);

  // New conversation signal from sidebar.
  useEffect(() => {
    if (newChatSignal > 0) create();
  }, [newChatSignal, create]);

  const load = async (id: string): Promise<boolean> => {
    if (!latest.current.find((c) => c.id === id)?.unloaded) return true;
    const version = connectionConfigVersion();
    try {
      const full = fromSavedConversation(id, await getConversation(id));
      if (version !== connectionConfigVersion()) return false;
      if (latest.current.find((c) => c.id === id)?.unloaded) {
        savedRef.current.set(id, full);
        setConversations((prev) => prev.map((c) => (c.id === id && c.unloaded ? full : c)));
      }
      setError("");
      return true;
    } catch (e) {
      setError(`This chat could not be opened: ${reason(e)}`);
      return false;
    }
  };

  const open = async (id: string) => {
    setActiveId(id);
    await load(id);
  };

  const rename = async (id: string, title: string) => {
    if (await load(id)) {
      setConversations((prev) => prev.map((c) => (c.id === id ? { ...c, title } : c)));
    }
  };

  const startStream = () => {
    const controller = new AbortController();
    abortRef.current = controller;
    setIsStreaming(true);
    return controller;
  };

  const endStream = useCallback((controller: AbortController) => {
    if (abortRef.current !== controller) return;
    abortRef.current = null;
    setIsStreaming(false);
    setConversations((prev) =>
      prev.map((c) => (c.messages.some((m) => m.streaming) ? { ...c, messages: c.messages.map(settleMessage) } : c))
    );
  }, []);

  const stopStream = () => {
    const controller = abortRef.current;
    if (!controller) return;
    controller.abort();
    void cancelChat();
    endStream(controller);
  };

  /** Delete chats by id with `request`, and keep them on screen if it fails. */
  const removeIds = async (ids: string[], request: () => Promise<unknown>): Promise<boolean> => {
    if (latest.current.some((c) => ids.includes(c.id) && c.messages.some((m) => m.streaming))) stopStream();
    ids.forEach((id) => deletedRef.current.add(id));
    try {
      if (savingRef.current !== "unavailable") await enqueue(request);
    } catch (e) {
      ids.forEach((id) => deletedRef.current.delete(id));
      setError(`Could not delete: ${reason(e)}`);
      return false;
    }
    ids.forEach((id) => savedRef.current.delete(id));
    setConversations((prev) => prev.filter((c) => !ids.includes(c.id)));
    setActiveId((current) => (ids.includes(current) ? "" : current));
    setError("");
    return true;
  };

  const remove = async (id: string) => {
    await removeIds([id], () => deleteConversation(id));
  };

  const removeAll = () =>
    removeIds(
      latest.current.map((c) => c.id),
      deleteAllConversations
    );

  const setSaving = async (on: boolean) => {
    try {
      await updateConversationSettings(on);
    } catch (e) {
      setError(`Could not change the setting: ${reason(e)}`);
      return;
    }
    // Chats from while saving was off stay unsaved unless they are continued.
    if (on) latest.current.forEach((c) => savedRef.current.set(c.id, c));
    changeSaving(on ? "on" : "off");
    setError("");
  };

  return (
    <ConversationContext.Provider
      value={{
        conversations,
        setConversations,
        activeId,
        saving,
        error,
        isStreaming,
        startStream,
        endStream,
        stopStream,
        open,
        create,
        rename,
        remove,
        removeAll,
        setSaving,
      }}
    >
      {children}
    </ConversationContext.Provider>
  );
}

export function useConversations(): ConversationContextValue {
  const ctx = useContext(ConversationContext);
  if (!ctx) throw new Error("useConversations must be used within ConversationProvider");
  return ctx;
}
