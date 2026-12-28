import React, { useState, useRef } from "react";
import { Send, Square, Paperclip, X, Cloud, FolderOpen } from "lucide-react";
import { Button } from "@/components/ui/Button";
import { Select } from "@/components/ui/Select";
import { filterModelGroups, MODEL_SEARCH_MIN, type ModelGroup } from "@/services/cloudModels";
import "./ChatInput.css";

interface Props {
  /** Returns false when the message was not sent (e.g. the user declined a cloud confirmation). */
  onSend: (text: string, attachments: string[]) => boolean;
  onStop: () => void;
  isStreaming: boolean;
  model: string;
  onModelChange: (id: string) => void;
  groups: ModelGroup[];
  /** Shown above the box while a cloud model is selected. */
  notice: string | null;
  /** Let NOVA read and change files in the shared folders. */
  fileAccess: boolean;
  onFileAccessChange: (on: boolean) => void;
}

export function ChatInput({
  onSend,
  onStop,
  isStreaming,
  model,
  onModelChange,
  groups,
  notice,
  fileAccess,
  onFileAccessChange,
}: Props) {
  const [text, setText] = useState("");
  const [attachments, setAttachments] = useState<string[]>([]);
  const [modelQuery, setModelQuery] = useState("");
  const searchable = groups.reduce((n, g) => n + g.options.length, 0) > MODEL_SEARCH_MIN;
  const shownGroups = searchable ? filterModelGroups(groups, modelQuery, model) : groups;
  const matches = shownGroups.reduce((n, g) => n + g.options.filter((o) => o.id !== model).length, 0);
  const fileRef = useRef<HTMLInputElement>(null);

  const handleSend = () => {
    if (!text.trim() && attachments.length === 0) return;
    if (!onSend(text.trim(), attachments)) return;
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
    <div className={`chat-input${notice ? " chat-input-cloud" : ""}`}>
      {notice && (
        <div className="cloud-notice" role="note">
          <Cloud size={12} /> {notice}
        </div>
      )}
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
        {searchable && (
          <input
            type="search"
            className="input model-search"
            placeholder="Find a model"
            aria-label="Find a model"
            value={modelQuery}
            onChange={(e) => setModelQuery(e.target.value)}
          />
        )}
        <Select
          value={model}
          onChange={(e) => onModelChange(e.target.value)}
          className="model-select"
          aria-label="Model"
        >
          {model === "" && (
            <option value="" disabled>
              Choose a model
            </option>
          )}
          {shownGroups.map((g) => (
            <optgroup key={g.label} label={g.label}>
              {g.options.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.name}
                </option>
              ))}
            </optgroup>
          ))}
        </Select>
        {searchable && modelQuery.trim() !== "" && (
          <span className="input-hint" role="status">
            {matches === 1 ? "1 match" : `${matches} matches`}
          </span>
        )}
        <button
          type="button"
          className={`files-toggle${fileAccess ? " files-toggle-on" : ""}`}
          aria-pressed={fileAccess}
          onClick={() => onFileAccessChange(!fileAccess)}
          title={
            fileAccess
              ? "NOVA can read files in your shared folders and asks before changing them. Click to turn off."
              : "Let NOVA work with files in the folders you shared in Settings → Files."
          }
        >
          <FolderOpen size={12} /> Files {fileAccess ? "on" : "off"}
        </button>
        <span className="input-hint">Enter to send · Shift+Enter for newline</span>
      </div>
    </div>
  );
}