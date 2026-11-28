import { Plus, MessageSquare } from "lucide-react";
import type { Conversation } from "@/types/chat";
import { Button } from "@/components/ui/Button";
import "./ConversationList.css";

interface Props {
  conversations: Conversation[];
  activeId: string;
  onSelect: (id: string) => void;
  onNew: () => void;
}

export function ConversationList({ conversations, activeId, onSelect, onNew }: Props) {
  return (
    <aside className="conv-list">
      <div className="conv-header">
        <span className="conv-title">Conversations</span>
        <Button variant="ghost" size="sm" icon={<Plus />} onClick={onNew}>
          New
        </Button>
      </div>
      <div className="conv-items">
        {conversations.map((c) => (
          <button
            key={c.id}
            className={`conv-item ${c.id === activeId ? "conv-item-active" : ""}`}
            onClick={() => onSelect(c.id)}
          >
            <MessageSquare className="conv-icon" />
            <div className="conv-meta">
              <div className="conv-name">{c.title}</div>
              <div className="conv-date">{formatDate(c.updatedAt)}</div>
            </div>
          </button>
        ))}
        {conversations.length === 0 && (
          <div className="conv-empty">No conversations yet.</div>
        )}
      </div>
    </aside>
  );
}

function formatDate(ts: number): string {
  const d = new Date(ts);
  return d.toLocaleDateString(undefined, { month: "short", day: "numeric" });
}