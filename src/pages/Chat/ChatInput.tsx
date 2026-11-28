import React, { useState, useRef } from "react";
import { Send, Square, Paperclip, X } from "lucide-react";
import { Button } from "@/components/ui/Button";
import { Select } from "@/components/ui/Select";
import "./ChatInput.css";

interface Model { id: string; name: string; provider: string; }

interface Props {
  onSend: (text: string, attachments: string[]) => void;
  onStop: () => void;
  isStreaming: boolean;
  model: string;
  onModelChange: (id: string) => void;
  models: Model[];
}

export function ChatInput({ onSend, onStop, isStreaming, model, onModelChange, models }: Props) {
  const [text, setText] = useState("");
  const [attachments, setAttachments] = useState<string[]>([]);
  const fileRef = useRef<HTMLInputElement>(null);

  const handleSend = () => {
    if (!text.trim() && attachments.length === 0) return;
    onSend(text.trim(), attachments);
    setText("");
    setAttachments([]);
  };

  const handleKey = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (!isStreaming) handleSend();
    }
  };

  const addAttachment = (files: FileList | null) => {
    if (!files) return;
    setAttachments((prev) => [...prev, ...Array.from(files).map((f) => f.name)]);
  };

  const removeAttachment = (name: string) => {
    setAttachments((prev) => prev.filter((a) => a !== name));
  };

  return (
    <div className="chat-input">
      {attachments.length > 0 && (
        <div className="attachment-list">
          {attachments.map((a) => (
            <span key={a} className="attachment-chip">
              {a}
              <button onClick={() => removeAttachment(a)} aria-label="Remove">
                <X size={12} />
              </button>
            </span>
          ))}
        </div>
      )}
      <div className="chat-input-row">
        <textarea
          className="chat-textarea"
          placeholder="Message NOVA…"
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={handleKey}
          rows={1}
        />
        <div className="chat-input-actions">
          <input
            ref={fileRef}
            type="file"
            multiple
            hidden
            onChange={(e) => addAttachment(e.target.files)}
          />
          <button className="attach-btn" onClick={() => fileRef.current?.click()} aria-label="Attach files">
            <Paperclip size={16} />
          </button>
          {isStreaming ? (
            <Button variant="secondary" size="sm" icon={<Square size={12} />} onClick={onStop}>
              Stop
            </Button>
          ) : (
            <Button variant="primary" size="sm" icon={<Send size={12} />} onClick={handleSend} disabled={!text.trim() && attachments.length === 0}>
              Send
            </Button>
          )}
        </div>
      </div>
      <div className="chat-input-footer">
        <Select value={model} onChange={(e) => onModelChange(e.target.value)} className="model-select">
          {models.map((m) => (
            <option key={m.id} value={m.id}>
              {m.name} · {m.provider}
            </option>
          ))}
        </Select>
        <span className="input-hint">Enter to send · Shift+Enter for newline</span>
      </div>
    </div>
  );
}