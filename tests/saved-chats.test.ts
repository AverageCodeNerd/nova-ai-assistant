import assert from "node:assert/strict";
import test from "node:test";
import {
  canSave,
  fromSavedConversation,
  mergeSavedList,
  titleFrom,
  toSavedConversation,
  visibleConversations,
} from "../src/services/savedChats.ts";
import type { ChatMessage, Conversation } from "../src/types/chat.ts";

const message = (extra: Partial<ChatMessage> = {}): ChatMessage => ({
  id: "m1",
  role: "assistant",
  content: "Hello",
  createdAt: 1,
  ...extra,
});

const chat = (id: string, updatedAt: number, extra: Partial<Conversation> = {}): Conversation => ({
  id,
  title: id,
  updatedAt,
  messages: [message()],
  ...extra,
});

test("a chat saved mid-reply comes back stopped, with no approval to answer", () => {
  const saved = toSavedConversation(
    chat("c1", 5, {
      cloudConfirmed: ["anthropic"],
      messages: [
        message({
          streaming: true,
          toolSteps: [
            {
              id: "s1",
              tool: "delete_file",
              summary: "Deleting a.txt",
              status: "waiting",
              approval: { approvalId: "a1", input: {}, paths: [], reason: "", reversible: true },
            },
          ],
        }),
      ],
    })
  );
  const opened = fromSavedConversation("c1", JSON.parse(JSON.stringify(saved)));
  assert.equal(opened.messages[0].streaming, false);
  assert.equal(opened.messages[0].toolSteps?.[0].status, "stopped");
  assert.equal(opened.messages[0].toolSteps?.[0].approval, undefined);
  assert.deepEqual(opened.cloudConfirmed, ["anthropic"]);
});

test("memory text is not copied into saved chats", () => {
  const ref = {
    id: "mem1",
    memory_type: "semantic",
    source: "chat",
    score: 1,
    matched_by: "keyword",
    excerpt: "private fact",
    source_reference: "",
  };
  const original = chat("c1", 5, { messages: [message({ memoryRefs: [ref] })] });
  assert.ok(!JSON.stringify(toSavedConversation(original)).includes("private fact"));
  assert.equal(original.messages[0].memoryRefs?.[0].excerpt, "private fact");
});

test("chats on screen win over the saved list, and unopened ones are never saved", () => {
  const merged = mergeSavedList(
    [chat("c1", 9, { title: "Newer" })],
    [
      { id: "c1", title: "Older", updated_at: 1 },
      { id: "c2", title: "Saved", updated_at: 2 },
    ]
  );
  assert.deepEqual(merged.map((c) => c.title), ["Newer", "Saved"]);
  assert.equal(canSave(merged[0]), true);
  assert.equal(canSave(merged[1]), false);
  assert.equal(canSave(chat("c3", 1, { messages: [] })), false);
});

test("the list is newest first and search covers titles, open chats and engine matches", () => {
  const chats = [
    chat("a", 1, { title: "Trip to Örebro", messages: [] }),
    chat("b", 3, { title: "Code", messages: [message({ content: "Rust lifetimes" })] }),
    chat("c", 2, { title: "Other", messages: [] }),
  ];
  const ids = (query: string, matches: string[] = []) =>
    visibleConversations(chats, query, new Set(matches)).map((c) => c.id);
  assert.deepEqual(ids(""), ["b", "c", "a"]);
  assert.deepEqual(ids("ÖREBRO"), ["a"]);
  assert.deepEqual(ids("rust", ["c"]), ["b", "c"]);
});

test("a title comes from the first line of the first message", () => {
  assert.equal(titleFrom("  Plan my week\nwith details"), "Plan my week");
  assert.equal(titleFrom("x".repeat(60)).length, 40);
  assert.equal(titleFrom("   "), "New conversation");
});
