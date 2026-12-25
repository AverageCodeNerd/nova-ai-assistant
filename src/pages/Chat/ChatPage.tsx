import { useState, useEffect } from "react";
import { useApp } from "@/state/AppContext";
import { useAgent } from "@/state/AgentContext";
import { useConversations } from "@/state/ConversationContext";
import {
  answerChatApproval,
  getProviders,
  listAllModels,
  listModels,
  sendChat,
} from "@/services/agentService";
import { applyToolEvent, isToolEvent, loadFileAccess, saveFileAccess } from "@/services/chatTools";
import {
  cloudNotice,
  groupModels,
  needsCloudConfirmation,
  parseModelId,
  providerLabel,
  selectModel,
} from "@/services/cloudModels";
import { DEFAULT_CHAT_TITLE, titleFrom } from "@/services/savedChats";
import type { ListedModelWire, ProviderWire } from "@/types/providers";
import type { ChatMessage, MemoryProposalResult, MemoryReference } from "@/types/chat";
import { ConversationList } from "./ConversationList";
import { MessageList } from "./MessageList";
import { ChatInput } from "./ChatInput";
import "./ChatPage.css";

export function ChatPage() {
  const { connected } = useAgent();
  const {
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
  } = useConversations();
  const { chatModel: model, setChatModel: setModel } = useApp();
  const [models, setModels] = useState<ListedModelWire[]>([]);
  const [providers, setProviders] = useState<ProviderWire[]>([]);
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

  const sendMessage = (text: string, attachments: string[]): boolean => {
    // An unopened chat has no messages here yet; sending would lose its history.
    if (models.length === 0 || !model || active?.unloaded) return false;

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

    const currentActiveId = active ? activeId : create(confirmedProvider ? [confirmedProvider] : []);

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
          title: c.messages.length === 0 && c.title === DEFAULT_CHAT_TITLE ? titleFrom(text) : c.title,
          messages: [...c.messages, userMsg, assistantMsg],
          updatedAt: Date.now(),
          cloudConfirmed:
            confirmedProvider && !confirmed.includes(confirmedProvider) ? [...confirmed, confirmedProvider] : confirmed,
        };
      })
    );

    const controller = startStream();

    const currentConv = conversations.find((c) => c.id === currentActiveId);
    // Build context from existing messages (excluding the just-added assistant placeholder
    // and replies stopped before any text, which some providers reject).
    const contextMessages = [...(currentConv?.messages ?? []), userMsg]
      .filter((m) => m.content.trim())
      .map((m) => ({
        role: m.role === "assistant" ? "assistant" : "user",
        content: m.content,
      }));

    void sendChat(
      model,
      contextMessages,
      (content, done) => {
        if (controller.signal.aborted) return;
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
        if (done) endStream(controller);
      },
      (err) => {
        if (controller.signal.aborted) return;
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
                    }
                  : m
              ),
            };
          })
        );
        endStream(controller);
      },
      controller.signal,
      (event) => {
        if (controller.signal.aborted) return;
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
    ).finally(() => endStream(controller));
    return true;
  };

  return (
    <div className="chat-page">
      <ConversationList
        conversations={conversations}
        activeId={activeId}
        saving={saving}
        error={error}
        onSelect={(id) => void open(id)}
        onNew={() => create()}
        onRename={(id, title) => void rename(id, title)}
        onDelete={(id) => void remove(id)}
      />
      <div className="chat-main">
        {active?.unloaded ? (
          <div className="message-empty">
            <div className="message-empty-title">{error ? "Chat not opened" : "Opening chat…"}</div>
            {error && <div className="message-empty-desc">Select it again to retry.</div>}
          </div>
        ) : (
          (models.length > 0 || (active && active.messages.length > 0)) && (
            <MessageList
              messages={active?.messages ?? []}
              isStreaming={isStreaming && Boolean(active?.messages.some((m) => m.streaming))}
              onApprove={(messageId, approvalId, approve) =>
                void answerApproval(activeId, messageId, approvalId, approve)
              }
            />
          )
        )}
        {models.length === 0 ? (
          <div className={active?.messages.length ? "chat-no-models" : "message-empty"}>
            <div className="message-empty-title">{connected ? "No models installed" : "Agent unavailable"}</div>
            <div className="message-empty-desc">
              {connected
                ? "Open Models to find one that fits your computer, or connect a cloud provider in Settings."
                : "Start the NOVA agent and Ollama to begin chatting."}
            </div>
          </div>
        ) : (
          <ChatInput
            onSend={sendMessage}
            onStop={stopStream}
            isStreaming={isStreaming}
            model={model}
            onModelChange={setModel}
            groups={groupModels(models, providers)}
            notice={cloudNotice(model, providers)}
            fileAccess={fileAccess}
            onFileAccessChange={setFileAccess}
          />
        )}
      </div>
    </div>
  );
}
