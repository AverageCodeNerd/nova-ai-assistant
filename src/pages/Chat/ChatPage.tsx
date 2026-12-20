import { useState, useRef, useEffect } from "react";
import { useApp } from "@/state/AppContext";
import { useAgent } from "@/state/AgentContext";
import {
  answerChatApproval,
  getProviders,
  listAllModels,
  listModels,
  sendChat,
  cancelChat,
} from "@/services/agentService";
import { applyToolEvent, isToolEvent, loadFileAccess, saveFileAccess, settleSteps } from "@/services/chatTools";
import {
  cloudNotice,
  groupModels,
  needsCloudConfirmation,
  parseModelId,
  providerLabel,
  selectModel,
} from "@/services/cloudModels";
import type { ListedModelWire, ProviderWire } from "@/types/providers";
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
  const [models, setModels] = useState<ListedModelWire[]>([]);
  const [providers, setProviders] = useState<ProviderWire[]>([]);
  const [isStreaming, setIsStreaming] = useState(false);
  const abortRef = useRef<AbortController | null>(null);
  const [fileAccess, setFileAccessState] = useState(loadFileAccess);
  const setFileAccess = (on: boolean) => {
    setFileAccessState(on);
    saveFileAccess(on);
  };

  // Load installed models from agent.
  useEffect(() => {
    if (!connected) {
      setModels([]);
      return;
    }
    let cancelled = false;
    const load = async () => {
      // Local models plus consented cloud models; fall back to the plain
      // local list if the engine does not understand `scope=all`.
      let list = await listAllModels();
      if (list === null) {
        const local = await listModels();
        list = (local ?? []).map((m) => ({ ...m, provider: "ollama", location: "local" as const }));
      }
      const providerStatus = list.some((m) => m.location === "cloud") ? await getProviders() : null;
      if (cancelled) return;
      setModels(list);
      setProviders(providerStatus?.providers ?? []);
      setModel((current) => selectModel(list, current) ?? "");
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

  const updateMessage = (conversationId: string, messageId: string, change: (m: ChatMessage) => ChatMessage) => {
    setConversations((prev) =>
      prev.map((c) =>
        c.id === conversationId ? { ...c, messages: c.messages.map((m) => (m.id === messageId ? change(m) : m)) } : c
      )
    );
  };

  const answerApproval = async (conversationId: string, messageId: string, approvalId: string, approve: boolean) => {
    try {
      await answerChatApproval(approvalId, approve);
    } catch (e) {
      const reason = e instanceof Error ? e.message : "The answer could not be sent.";
      updateMessage(conversationId, messageId, (m) => ({
        ...m,
        notices: [...(m.notices ?? []), `Approval failed: ${reason}`],
      }));
    }
  };

  const newConversation = () => {
    const id = `c${Date.now()}`;
    const conv: Conversation = { id, title: "New conversation", updatedAt: Date.now(), messages: [] };
    setConversations((prev) => [conv, ...prev]);
    setActiveId(id);
  };

  const sendMessage = (text: string, attachments: string[]): boolean => {
    if (models.length === 0 || !model) return false;

    // The first message to a cloud provider in a conversation asks first.
    const target = parseModelId(model);
    if (needsCloudConfirmation(model, active?.cloudConfirmed ?? [])) {
      const name = providerLabel(target.provider!, providers);
      if (
        !window.confirm(
          `Send this conversation to ${name}?\n\n` +
            `The messages in this chat will leave your computer and be processed by ${name} under its own terms. ` +
            `Local models keep everything on this computer.`
        )
      ) {
        return false;
      }
    }
    const confirmedProvider = target.location === "cloud" ? target.provider : null;

    let currentActiveId = activeId;
    if (!active) {
      const id = `c${Date.now()}`;
      const conv: Conversation = {
        id,
        title: "New conversation",
        updatedAt: Date.now(),
        messages: [],
        cloudConfirmed: confirmedProvider ? [confirmedProvider] : [],
      };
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
      source: {
        model: target.model,
        location: target.location,
        provider: target.provider ? providerLabel(target.provider, providers) : "Ollama",
      },
    };

    setConversations((prev) =>
      prev.map((c) => {
        if (c.id !== currentActiveId) return c;
        const confirmed = c.cloudConfirmed ?? [];
        return {
          ...c,
          messages: [...c.messages, userMsg, assistantMsg],
          updatedAt: Date.now(),
          cloudConfirmed:
            confirmedProvider && !confirmed.includes(confirmedProvider) ? [...confirmed, confirmedProvider] : confirmed,
        };
      })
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
              return {
                ...c,
                title,
                messages: c.messages.map((m) =>
                  m.id === assistantId
                    ? { ...m, streaming: false, toolSteps: m.toolSteps && settleSteps(m.toolSteps) }
                    : m
                ),
              };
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
                m.id === assistantId
                  ? {
                      ...m,
                      content: m.content ? `${m.content}\n\n**Error:** ${err}` : `**Error:** ${err}`,
                      streaming: false,
                      toolSteps: m.toolSteps && settleSteps(m.toolSteps),
                    }
                  : m
              ),
            };
          })
        );
        setIsStreaming(false);
        abortRef.current = null;
      },
      controller.signal,
      (event) => {
        if (isToolEvent(event)) {
          updateMessage(currentActiveId, assistantId, (m) => ({
            ...m,
            toolSteps: applyToolEvent(m.toolSteps ?? [], event),
          }));
        } else if (event.type === "memory_context") {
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
        } else if (event.type === "cloud_notice") {
          const text = String(event.message ?? "Some context was kept on this computer.");
          setConversations((prev) =>
            prev.map((c) =>
              c.id === currentActiveId
                ? {
                    ...c,
                    messages: c.messages.map((m) =>
                      m.id === assistantId ? { ...m, notices: [...(m.notices ?? []), text] } : m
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
      },
      undefined,
      fileAccess
    );
    return true;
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
          messages: c.messages.map((m) =>
            m.streaming ? { ...m, streaming: false, toolSteps: m.toolSteps && settleSteps(m.toolSteps) } : m
          ),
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
                ? "Install a model in Ollama (e.g. qwen2.5-coder:14b), or connect a cloud provider in Settings."
                : "Start the NOVA agent and Ollama to begin chatting."}
            </div>
          </div>
        ) : (
          <>
            <MessageList
              messages={active?.messages ?? []}
              isStreaming={isStreaming}
              onApprove={(messageId, approvalId, approve) =>
                void answerApproval(activeId, messageId, approvalId, approve)
              }
            />
            <ChatInput
              onSend={sendMessage}
              onStop={stopStreaming}
              isStreaming={isStreaming}
              model={model}
              onModelChange={setModel}
              groups={groupModels(models, providers)}
              notice={cloudNotice(model, providers)}
              fileAccess={fileAccess}
              onFileAccessChange={setFileAccess}
            />
          </>
        )}
      </div>
    </div>
  );
}
