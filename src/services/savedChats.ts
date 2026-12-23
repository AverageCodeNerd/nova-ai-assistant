/**
 * Conversion between chats on screen and chats saved by the engine.
 * Pure, so it can be tested without React.
 */
import { settleSteps } from "./chatTools.ts";
import type {
  ChatMessage,
  Conversation,
  ConversationSummaryWire,
  SavedConversationWire,
} from "../types/chat.ts";

export const DEFAULT_CHAT_TITLE = "New conversation";
/** The engine refuses longer titles. */
export const MAX_CHAT_TITLE = 200;

/** End a reply that was still being written, including its open file steps. */
export function settleMessage(message: ChatMessage): ChatMessage {
  const steps = message.toolSteps;
  const openSteps = steps?.some((s) => s.status === "running" || s.status === "waiting" || s.approval);
  if (!message.streaming && !openSteps) return message;
  return { ...message, streaming: false, toolSteps: steps && settleSteps(steps) };
}

/**
 * What gets saved. Replies in progress are stored as stopped, so an old
 * approval card can never come back. Memory excerpts are left out: deleting a
 * memory must not leave a copy of its text in saved chats.
 */
export function toSavedConversation(conversation: Conversation): SavedConversationWire {
  return {
    title: conversation.title.slice(0, MAX_CHAT_TITLE),
    updated_at: conversation.updatedAt,
    messages: conversation.messages.map((message) => {
      const settled = settleMessage(message);
      return settled.memoryRefs
        ? { ...settled, memoryRefs: settled.memoryRefs.map((ref) => ({ ...ref, excerpt: "" })) }
        : settled;
    }),
    cloud_confirmed: conversation.cloudConfirmed ?? [],
  };
}

export function fromSavedConversation(id: string, saved: SavedConversationWire): Conversation {
  return {
    id,
    title: saved.title,
    updatedAt: saved.updated_at,
    messages: saved.messages.map(settleMessage),
    cloudConfirmed: saved.cloud_confirmed,
  };
}

/**
 * Combine the engine's list with chats already on screen. Chats on screen win,
 * since they may hold newer messages; the rest are listed without messages
 * until they are opened.
 */
export function mergeSavedList(current: Conversation[], saved: ConversationSummaryWire[]): Conversation[] {
  const known = new Set(current.map((c) => c.id));
  return [
    ...current,
    ...saved
      .filter((s) => !known.has(s.id))
      .map((s) => ({ id: s.id, title: s.title, updatedAt: s.updated_at, messages: [], unloaded: true })),
  ];
}

/** A chat worth saving: it has messages, and all of them are here. */
export function canSave(conversation: Conversation): boolean {
  return !conversation.unloaded && conversation.messages.length > 0;
}

/** Title for a new chat, taken from its first message. */
export function titleFrom(text: string): string {
  return text.trim().split("\n")[0].slice(0, 40).trim() || DEFAULT_CHAT_TITLE;
}

/** Chats to list, newest first. `matches` holds ids whose messages match the query. */
export function visibleConversations(
  conversations: Conversation[],
  query: string,
  matches: ReadonlySet<string>
): Conversation[] {
  const needle = query.trim().toLowerCase();
  return conversations
    .filter(
      (c) =>
        !needle ||
        matches.has(c.id) ||
        c.title.toLowerCase().includes(needle) ||
        c.messages.some((m) => m.content.toLowerCase().includes(needle))
    )
    .sort((a, b) => b.updatedAt - a.updatedAt);
}
