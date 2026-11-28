import { useState, useRef, useEffect } from "react";
import { useApp } from "@/state/AppContext";
import { useAgent } from "@/state/AgentContext";
import { listModels, sendChat, cancelChat, type OllamaModel } from "@/services/agentService";
import { selectDefaultModel } from "@/services/modelSelection";
import type { Conversation, ChatMessage, MemoryProposalResult, MemoryReference } from "@/types/chat";
import { ConversationList } from "./ConversationList";
import { MessageList } from "./MessageList";
import { ChatInput } from "./ChatInput";
import "./ChatPage.css";

export function ChatPage() {
  const { newChatSignal } = useApp();
  const { connected } = useAgent();
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const [activeId, setActiveId] = useState<string>("");
  const [model, setModel] = useState<string>("");
  const [models, setModels] = useState<OllamaModel[]>([]);
  const [isStreaming, setIsStreaming] = useState(false);
  const abortRef = useRef<AbortController | null>(null);

  // Load installed models from agent.
  useEffect(() => {
    if (!connected) {
      setModels([]);
      return;
    }
    let cancelled = false;
    const load = async () => {
      const m = await listModels();
      if (cancelled) return;
      const list = m ?? [];
      setModels(list);
      setModel((current) => selectDefaultModel(list, current) ?? "");
    };
    load();
    const interval = setInterval(load, 10000);
    return () => {
      cancelled = true;
      clearInterval(interval);
    };
  }, [connected]);

  // New conversation signal from sidebar.
  useEffect(() => {
    if (newChatSignal === 0) return;
    const id = `c${Date.now()}`;
    const conv: Conversation = { id, title: "New conversation", updatedAt: Date.now(), messages: [] };
    setConversations((prev) => [conv, ...prev]);
    setActiveId(id);
  }, [newChatSignal]);

  const active = conversations.find((c) => c.id === activeId);

  const newConversation = () => {
    const id = `c${Date.now()}`;
    const conv: Conversation = { id, title: "New conversation", updatedAt: Date.now(), messages: [] };
    setConversations((prev) => [conv, ...prev]);
    setActiveId(id);
  };

  const sendMessage = (text: string, attachments: string[]) => {
    if (models.length === 0) return;

    let currentActiveId = activeId;
    if (!active) {
      const id = `c${Date.now()}`;
      const conv: Conversation = { id, title: "New conversation", updatedAt: Date.now(), messages: [] };
      setConversations((prev) => [conv, ...prev]);
      setActiveId(id);
      currentActiveId = id;
    }

    const userMsg: ChatMessage = {
      id: `m${Date.now()}`,
      role: "user",
      content: text + (attachments.length ? `\n\n_Attachments: ${attachments.join(", ")}_` : ""),
      createdAt: Date.now(),
    };

    const assistantId = `m${Date.now() + 1}`;
    const assistantMsg: ChatMessage = {
      id: assistantId,
      role: "assistant",
      content: "",
      createdAt: Date.now(),
      streaming: true,
    };

    setConversations((prev) =>
      prev.map((c) =>
        c.id === currentActiveId ? { ...c, messages: [...c.messages, userMsg, assistantMsg], updatedAt: Date.now() } : c
      )
    );

    setIsStreaming(true);
    const controller = new AbortController();
    abortRef.current = controller;

    const currentConv = conversations.find((c) => c.id === currentActiveId);
    // Build context from existing messages (excluding the just-added assistant placeholder).
    const contextMessages = [...(currentConv?.messages ?? []), userMsg].map((m) => ({
      role: m.role === "assistant" ? "assistant" : "user",
      content: m.content,
    }));

    sendChat(
      model,
      contextMessages,
      (content, done) => {
        setConversations((prev) =>
          prev.map((c) => {
            if (c.id !== currentActiveId) return c;
            return {
              ...c,
              messages: c.messages.map((m) =>
                m.id === assistantId ? { ...m, content: m.content + content, streaming: !done } : m
              ),
            };
          })
        );
        if (done) {
          setIsStreaming(false);
          abortRef.current = null;
          setConversations((prev) =>
            prev.map((c) => {
              if (c.id !== currentActiveId) return c;
              const title =
                c.messages.length <= 2 && c.title === "New conversation" ? text.slice(0, 40) || c.title : c.title;
              return { ...c, title, messages: c.messages.map((m) => (m.id === assistantId ? { ...m, streaming: false } : m)) };
            })
          );
        }
      },
      (err) => {
        setConversations((prev) =>
          prev.map((c) => {
            if (c.id !== currentActiveId) return c;
            return {
              ...c,
              messages: c.messages.map((m) =>
                m.id === assistantId ? { ...m, content: `**Error:** ${err}`, streaming: false } : m
              ),
            };
          })
        );
        setIsStreaming(false);
        abortRef.current = null;
      },
      controller.signal,
      (event) => {
        if (event.type === "memory_context") {
          const refs = (event.memories ?? []) as MemoryReference[];
          setConversations((prev) =>
            prev.map((c) =>
              c.id === currentActiveId
                ? {
                    ...c,
                    messages: c.messages.map((m) =>
                      m.id === assistantId ? { ...m, memoryRefs: refs } : m
                    ),
                  }
                : c
            )
          );
        } else if (event.type === "memory_proposals") {
          const result = event.result as MemoryProposalResult;
          setConversations((prev) =>
            prev.map((c) =>
              c.id === currentActiveId
                ? {
                    ...c,
                    messages: c.messages.map((m) =>
                      m.id === assistantId ? { ...m, memoryProposals: result } : m
                    ),
                  }
                : c
            )
          );
        }
      }
    );
  };

  const stopStreaming = () => {
    abortRef.current?.abort();
    cancelChat();
    setIsStreaming(false);
    abortRef.current = null;
    setConversations((prev) =>
      prev.map((c) => {
        if (c.id !== activeId) return c;
        return {
          ...c,
          messages: c.messages.map((m) => (m.streaming ? { ...m, streaming: false } : m)),
        };
      })
    );
  };

  return (
    <div className="chat-page">
      <ConversationList
        conversations={conversations}
        activeId={activeId}
        onSelect={setActiveId}
        onNew={newConversation}
      />
      <div className="chat-main">
        {models.length === 0 ? (
          <div className="message-empty">
            <div className="message-empty-title">{connected ? "No models installed" : "Agent unavailable"}</div>
            <div className="message-empty-desc">
              {connected
                ? "Install a model in Ollama (e.g. qwen2.5-coder:14b) and refresh."
                : "Start the NOVA agent and Ollama to begin chatting."}
            </div>
          </div>
        ) : (
          <>
            <MessageList messages={active?.messages ?? []} isStreaming={isStreaming} />
            <ChatInput
              onSend={sendMessage}
              onStop={stopStreaming}
              isStreaming={isStreaming}
              model={model}
              onModelChange={setModel}
              models={models.map((m) => ({ id: m.name, name: m.name, provider: "Ollama" }))}
            />
          </>
        )}
      </div>
    </div>
  );
}
