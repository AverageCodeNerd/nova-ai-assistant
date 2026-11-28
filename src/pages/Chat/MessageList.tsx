import React from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { Prism as SyntaxHighlighter } from "react-syntax-highlighter";
import { oneDark } from "react-syntax-highlighter/dist/esm/styles/prism";
import type { ChatMessage } from "@/types/chat";
import { User, Bot, Wrench, BookOpen, Sparkles } from "lucide-react";
import "./MessageList.css";

interface Props {
  messages: ChatMessage[];
  isStreaming: boolean;
}

export function MessageList({ messages, isStreaming }: Props) {
  const endRef = React.useRef<HTMLDivElement>(null);

  React.useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages]);

  if (messages.length === 0) {
    return (
      <div className="message-empty">
        <Bot className="message-empty-icon" />
        <div className="message-empty-title">Start a conversation</div>
        <div className="message-empty-desc">Ask NOVA anything. Attach files or pick a model below.</div>
      </div>
    );
  }

  return (
    <div className="message-list">
      {messages.map((m) => (
        <MessageBubble key={m.id} message={m} />
      ))}
      {isStreaming && <div className="streaming-indicator">Thinking…</div>}
      <div ref={endRef} />
    </div>
  );
}

function MessageBubble({ message }: { message: ChatMessage }) {
  const isUser = message.role === "user";
  return (
    <div className={`message ${isUser ? "message-user" : "message-assistant"}`}>
      <div className="message-avatar">
        {isUser ? <User size={14} /> : <Bot size={14} />}
      </div>
      <div className="message-body">
        <div className="message-role">{isUser ? "You" : "NOVA"}</div>
        <div className="message-content">
          {message.role === "tool" ? (
            <ToolBlock message={message} />
          ) : (
            <ReactMarkdown
              remarkPlugins={[remarkGfm]}
              components={{
                code({ className, children, ...props }) {
                  const match = /language-(\w+)/.exec(className || "");
                  const code = String(children).replace(/\n$/, "");
                  if (match) {
                    return (
                      <SyntaxHighlighter style={oneDark} language={match[1]} PreTag="div">
                        {code}
                      </SyntaxHighlighter>
                    );
                  }
                  return (
                    <code className="inline-code" {...props}>
                      {children}
                    </code>
                  );
                },
              }}
            >
              {message.content || (message.streaming ? "…" : "")}
            </ReactMarkdown>
          )}
          {message.streaming && <span className="caret" />}
        </div>
        {message.memoryRefs && message.memoryRefs.length > 0 && (
          <div className="memory-refs">
            <div className="memory-refs-title"><BookOpen size={12} /> Local memories used</div>
            {message.memoryRefs.map((ref) => (
              <div key={ref.id} className="memory-ref-row">
                <span className="mono">{ref.id.slice(0, 8)}</span>
                <span>{ref.memory_type} · {ref.source} · {ref.matched_by}</span>
                <span className="memory-ref-excerpt">{ref.excerpt}</span>
              </div>
            ))}
          </div>
        )}
        {message.memoryProposals && (
          <div className="memory-proposals">
            <Sparkles size={12} />
            Memory check: {message.memoryProposals.stored} stored · {message.memoryProposals.pending} awaiting approval · {message.memoryProposals.rejected} rejected · {message.memoryProposals.blocked_sensitive} blocked
          </div>
        )}
      </div>
    </div>
  );
}

function ToolBlock({ message }: { message: ChatMessage }) {
  const tc = message.toolCall;
  return (
    <div className="tool-block">
      <div className="tool-header">
        <Wrench size={12} />
        <span>{tc?.name ?? "tool"}</span>
        <span className={`tool-status tool-status-${tc?.status ?? "done"}`}>{tc?.status ?? "done"}</span>
      </div>
      {tc?.result && <pre className="tool-result">{tc.result}</pre>}
    </div>
  );
}