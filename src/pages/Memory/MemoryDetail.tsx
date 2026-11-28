import { useState, useEffect } from "react";
import type { MemoryCategory, MemoryPersistence, MemoryRecordView } from "@/types/memory";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import { Textarea } from "@/components/ui/Textarea";
import { Select } from "@/components/ui/Select";
import { Badge } from "@/components/ui/Badge";
import { Trash2, Pencil, Save, X } from "lucide-react";
import "./MemoryDetail.css";

interface Props {
  memory: MemoryRecordView | null;
  editing: boolean;
  onEditToggle: () => void;
  onUpdate: (m: MemoryRecordView) => void;
  onDelete: (id: string) => void;
}

export function MemoryDetail({ memory, editing, onEditToggle, onUpdate, onDelete }: Props) {
  const [draft, setDraft] = useState<MemoryRecordView | null>(memory);

  useEffect(() => {
    setDraft(memory);
  }, [memory, editing]);

  if (!memory || !draft) {
    return (
      <div className="memory-detail memory-detail-empty">
        Select a memory to view details.
      </div>
    );
  }

  const save = () => {
    onUpdate(draft);
    onEditToggle();
  };

  const cancel = () => {
    setDraft(memory);
    onEditToggle();
  };

  return (
    <div className="memory-detail">
      <div className="memory-detail-header">
        <h2 className="memory-detail-title">{memory.title}</h2>
        <div className="memory-detail-actions">
          {editing ? (
            <>
              <Button variant="primary" size="sm" icon={<Save size={12} />} onClick={save}>Save</Button>
              <Button variant="ghost" size="sm" icon={<X size={12} />} onClick={cancel}>Cancel</Button>
            </>
          ) : (
            <>
              <Button variant="secondary" size="sm" icon={<Pencil size={12} />} onClick={onEditToggle}>Edit</Button>
              <Button variant="danger" size="sm" icon={<Trash2 size={12} />} onClick={() => onDelete(memory.id)}>Delete</Button>
            </>
          )}
        </div>
      </div>

      <div className="memory-detail-badges">
        <Badge tone={memory.persistence === "persistent" ? "accent" : "warning"}>
          {memory.persistence === "persistent" ? "Persistent" : "Temporary"}
        </Badge>
        <Badge tone="neutral">{memory.category}</Badge>
        <Badge tone="neutral">{memory.memoryType}</Badge>
        <Badge tone={memory.source === "inferred" ? "warning" : "neutral"}>{memory.source}</Badge>
        <Badge tone={memory.sensitivity === "ordinary" ? "neutral" : "warning"}>{memory.sensitivity}</Badge>
        {memory.tags.map((t) => (
          <Badge key={t} tone="neutral">{t}</Badge>
        ))}
      </div>

      {editing ? (
        <div className="memory-edit-form">
          <Textarea
            label="Content"
            value={draft.content}
            onChange={(e) => setDraft({ ...draft, content: e.target.value })}
            rows={8}
          />
          <Select
            label="Category"
            value={draft.category}
            onChange={(e) => setDraft({ ...draft, category: e.target.value as MemoryCategory })}
          >
            <option value="facts">Facts</option>
            <option value="preferences">Preferences</option>
            <option value="projects">Projects</option>
            <option value="people">People</option>
            <option value="notes">Notes</option>
          </Select>
          <Select
            label="Persistence"
            value={draft.persistence}
            onChange={(e) => setDraft({ ...draft, persistence: e.target.value as MemoryPersistence })}
          >
            <option value="persistent">Persistent</option>
            <option value="temporary">Temporary</option>
          </Select>
          <Input
            label="Tags (comma separated)"
            value={draft.tags.join(", ")}
            onChange={(e) => setDraft({ ...draft, tags: e.target.value.split(",").map((t) => t.trim()).filter(Boolean) })}
          />
        </div>
      ) : (
        <div className="memory-detail-content">
          {memory.content || <span className="memory-empty-content">No content.</span>}
        </div>
      )}

      <div className="memory-detail-meta">
        <div><span className="meta-key">Created</span> {new Date(memory.createdAt).toLocaleString()}</div>
        <div><span className="meta-key">Updated</span> {new Date(memory.updatedAt).toLocaleString()}</div>
        <div><span className="meta-key">Embedding</span> {memory.embeddingStatus}</div>
      </div>
    </div>
  );
}
