import { useEffect, useRef, useState } from "react";
import { Plus, MessageSquare, Pencil, Trash2 } from "lucide-react";
import type { Conversation } from "@/types/chat";
import type { ChatSaving } from "@/state/ConversationContext";
import { searchConversations } from "@/services/agentService";
import { MAX_CHAT_TITLE, visibleConversations } from "@/services/savedChats";
import { Button } from "@/components/ui/Button";
import { IconButton } from "@/components/ui/IconButton";
import "./ConversationList.css";

interface Props {
  conversations: Conversation[];
  activeId: string;
  saving: ChatSaving;
  error: string;
  onSelect: (id: string) => void;
  onNew: () => void;
  onRename: (id: string, title: string) => void;
  onDelete: (id: string) => void;
}

export function ConversationList({
  conversations,
  activeId,
  saving,
  error,
  onSelect,
  onNew,
  onRename,
  onDelete,
}: Props) {
  const [query, setQuery] = useState("");
  const [matches, setMatches] = useState<ReadonlySet<string>>(new Set());
  const [editingId, setEditingId] = useState("");

  // Titles and open chats are searched here; the engine searches the rest.
  useEffect(() => {
    setMatches(new Set());
    if (!query.trim() || saving === "unavailable") return;
    let cancelled = false;
    const timer = setTimeout(async () => {
      const ids = await searchConversations(query);
      if (!cancelled) setMatches(new Set(ids ?? []));
    }, 200);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [query, saving]);

  const visible = visibleConversations(conversations, query, matches);

  const confirmDelete = (c: Conversation) => {
    if (window.confirm(`Delete "${c.title}"?\n\nThis can't be undone. Memories NOVA saved from this chat are kept.`)) {
      onDelete(c.id);
    }
  };

  return (
    <aside className="conv-list">
      <div className="conv-header">
        <span className="conv-title">Conversations</span>
        <Button variant="ghost" size="sm" icon={<Plus />} onClick={onNew}>
          New
        </Button>
      </div>
      {conversations.length > 0 && (
        <input
          type="search"
          className="input conv-search"
          placeholder="Search chats"
          aria-label="Search chats"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      )}
      <div className="conv-items">
        {visible.map((c) =>
          c.id === editingId ? (
            <TitleEditor
              key={c.id}
              title={c.title}
              onDone={(title) => {
                setEditingId("");
                if (title && title !== c.title) onRename(c.id, title);
              }}
            />
          ) : (
            <div key={c.id} className={`conv-item ${c.id === activeId ? "conv-item-active" : ""}`}>
              <button
                type="button"
                className="conv-open"
                aria-current={c.id === activeId}
                onClick={() => onSelect(c.id)}
              >
                <MessageSquare className="conv-icon" />
                <span className="conv-meta">
                  <span className="conv-name" title={c.title}>
                    {c.title}
                  </span>
                  <span className="conv-date">{formatDate(c.updatedAt)}</span>
                </span>
              </button>
              <span className="conv-actions">
                <IconButton icon={<Pencil size={12} />} label={`Rename ${c.title}`} onClick={() => setEditingId(c.id)} />
                <IconButton icon={<Trash2 size={12} />} label={`Delete ${c.title}`} onClick={() => confirmDelete(c)} />
              </span>
            </div>
          )
        )}
        {visible.length === 0 && (
          <div className="conv-empty">{query.trim() ? "No chats match." : "No conversations yet."}</div>
        )}
      </div>
      {error ? (
        <div className="conv-status conv-status-error" role="alert">
          {error}
        </div>
      ) : (
        (saving === "off" || saving === "unavailable") && (
          <div className="conv-status">New messages aren't saved. They disappear when NOVA closes.</div>
        )
      )}
    </aside>
  );
}

function TitleEditor({ title, onDone }: { title: string; onDone: (title: string) => void }) {
  const [text, setText] = useState(title);
  // Closing the editor can also fire blur; only the first answer counts.
  const done = useRef(false);
  const finish = (value: string) => {
    if (done.current) return;
    done.current = true;
    onDone(value);
  };
  return (
    <input
      className="input conv-rename"
      aria-label="Chat name"
      autoFocus
      maxLength={MAX_CHAT_TITLE}
      value={text}
      onFocus={(e) => e.target.select()}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => finish(text.trim())}
      onKeyDown={(e) => {
        if (e.key === "Enter") finish(text.trim());
        if (e.key === "Escape") finish("");
      }}
    />
  );
}

function formatDate(ts: number): string {
  const d = new Date(ts);
  const sameYear = d.getFullYear() === new Date().getFullYear();
  return d.toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: sameYear ? undefined : "numeric",
  });
}
