import type { MemoryRecordView } from "@/types/memory";
import type { BackupInfo, PendingMemoryItem } from "@/services/agentService";
import type { MemoryCategory } from "@/types/memory";
import { Button } from "@/components/ui/Button";
import { Badge } from "@/components/ui/Badge";
import { Search, Plus, FolderOpen } from "lucide-react";
import "./MemoryList.css";

interface Category { id: MemoryCategory | "all"; label: string; }

interface Props {
  memories: MemoryRecordView[];
  allCount: number;
  categories: Category[];
  category: MemoryCategory | "all";
  onCategoryChange: (c: MemoryCategory | "all") => void;
  query: string;
  onQueryChange: (q: string) => void;
  onSearch: () => void;
  selectedId: string | null;
  onSelect: (id: string) => void;
  onCreate: () => void;
  memoryDir: string;
  statusText: string;
  pending: PendingMemoryItem[];
  pendingDrafts: Record<string, string>;
  onPendingDraftChange: (id: string, value: string) => void;
  onApprove: (id: string) => void;
  onReject: (id: string) => void;
  backups: BackupInfo[];
  onReindex: () => void;
  onBackup: () => void;
  onRestore: (path: string) => void;
  onDeleteBackup: (name: string) => void;
}

export function MemoryList({
  memories,
  allCount,
  categories,
  category,
  onCategoryChange,
  query,
  onQueryChange,
  onSearch,
  selectedId,
  onSelect,
  onCreate,
  memoryDir,
  statusText,
  pending,
  pendingDrafts,
  onPendingDraftChange,
  onApprove,
  onReject,
  backups,
  onReindex,
  onBackup,
  onRestore,
  onDeleteBackup,
}: Props) {
  return (
    <aside className="memory-list">
      <div className="memory-list-header">
        <span className="memory-list-title">Memory</span>
        <div style={{ display: "flex", gap: 4 }}>
          <Button variant="ghost" size="sm" onClick={onReindex}>Reindex</Button>
          <Button variant="ghost" size="sm" onClick={onBackup}>Backup</Button>
          <Button variant="primary" size="sm" icon={<Plus />} onClick={onCreate}>
            New
          </Button>
        </div>
      </div>

      <div className="memory-search">
        <Search size={14} className="memory-search-icon" />
        <input
          className="memory-search-input"
          placeholder="Search memories…"
          value={query}
          onChange={(e) => onQueryChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") onSearch();
          }}
        />
      </div>

      <div className="memory-categories">
        {categories.map((c) => (
          <button
            key={c.id}
            className={`memory-cat ${category === c.id ? "memory-cat-active" : ""}`}
            onClick={() => onCategoryChange(c.id)}
          >
            {c.label}
          </button>
        ))}
      </div>

      <div className="memory-items">
        {memories.map((m) => (
          <button
            key={m.id}
            className={`memory-item ${m.id === selectedId ? "memory-item-active" : ""}`}
            onClick={() => onSelect(m.id)}
          >
            <div className="memory-item-top">
              <span className="memory-item-title">{m.title}</span>
              <Badge tone={m.persistence === "persistent" ? "accent" : "warning"}>
                {m.persistence === "persistent" ? "Perm" : "Temp"}
              </Badge>
            </div>
            <div className="memory-item-preview">{m.content.slice(0, 60) || "Empty"}</div>
          </button>
        ))}
        {memories.length === 0 && (
          <div className="memory-empty">No memories match.</div>
        )}
      </div>

      {pending.length > 0 && (
        <div className="memory-pending">
          <div className="memory-list-section-title">Pending approval</div>
          {pending.map((p) => (
            <div key={p.id} className="memory-pending-item">
              <textarea
                className="memory-pending-input"
                value={pendingDrafts[p.id] ?? p.content}
                onChange={(e) => onPendingDraftChange(p.id, e.target.value)}
                rows={2}
                aria-label="Edit proposed memory"
              />
              <div className="memory-pending-actions">
                <button onClick={() => onApprove(p.id)}>Approve</button>
                <button onClick={() => onReject(p.id)}>Reject</button>
              </div>
            </div>
          ))}
        </div>
      )}

      {backups.length > 0 && (
        <div className="memory-backups">
          <div className="memory-list-section-title">Backups</div>
          {backups.map((b) => (
            <div key={b.name} className="memory-backup-row">
              <span className="mono">{b.name}</span>
              <button onClick={() => onRestore(b.path)}>Restore</button>
              <button onClick={() => onDeleteBackup(b.name)}>Delete</button>
            </div>
          ))}
        </div>
      )}

      <div className="memory-dir">
        <FolderOpen size={13} />
        <div className="memory-dir-text">
          <div className="memory-dir-label">Directory</div>
          <div className="memory-dir-path mono">{memoryDir}</div>
          <div className="memory-dir-status">{statusText}</div>
        </div>
      </div>
      <div className="memory-count">{allCount} memories</div>
    </aside>
  );
}