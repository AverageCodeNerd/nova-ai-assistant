import { useState, useEffect } from "react";
import { useAgent } from "@/state/AgentContext";
import {
  listMemories,
  createMemory,
  updateMemory,
  deleteMemory,
  searchMemories,
  listPendingMemories,
  approvePendingMemory,
  rejectPendingMemory,
  reindexMemories,
  backupMemories,
  listBackups,
  restoreBackup,
  deleteBackup,
  getMemoryStatus,
  type BackupInfo,
  type MemoryRecord,
  type PendingMemoryItem,
  type MemoryStatus,
} from "@/services/agentService";
import type { MemoryCategory, MemoryRecordView } from "@/types/memory";
import { MemoryList } from "./MemoryList";
import { MemoryDetail } from "./MemoryDetail";
import "./MemoryPage.css";

const CATEGORIES: { id: MemoryCategory | "all"; label: string }[] = [
  { id: "all", label: "All" },
  { id: "facts", label: "Facts" },
  { id: "preferences", label: "Preferences" },
  { id: "projects", label: "Projects" },
  { id: "people", label: "People" },
  { id: "notes", label: "Notes" },
];

interface MemoryView extends MemoryRecordView {
  raw: MemoryRecord;
}

function mapTypeToCategory(type: string, category: string): MemoryCategory {
  const value = `${type} ${category}`.toLowerCase();
  if (value.includes("preference") || type === "profile") return "preferences";
  if (value.includes("project")) return "projects";
  if (value.includes("semantic") || value.includes("fact")) return "facts";
  if (value.includes("episodic") || value.includes("people")) return "people";
  return "notes";
}

function mapMemory(m: MemoryRecord): MemoryView {
  return {
    id: m.id,
    title: m.content.slice(0, 48) || "Memory",
    content: m.content,
    category: mapTypeToCategory(m.memory_type, m.category),
    persistence: m.persistence === "temporary" ? "temporary" : "persistent",
    memoryType: m.memory_type,
    source: m.source,
    sensitivity: m.sensitivity,
    confidence: m.confidence,
    embeddingStatus: m.embedding_status,
    tags: m.tags ?? [],
    createdAt: m.created_at * 1000,
    updatedAt: m.updated_at * 1000,
    raw: m,
  };
}

export function MemoryPage() {
  const { connected } = useAgent();
  const [memories, setMemories] = useState<MemoryView[]>([]);
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState<MemoryCategory | "all">("all");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [editing, setEditing] = useState(false);
  const [pending, setPending] = useState<PendingMemoryItem[]>([]);
  const [pendingDrafts, setPendingDrafts] = useState<Record<string, string>>({});
  const [backups, setBackups] = useState<BackupInfo[]>([]);
  const [status, setStatus] = useState<MemoryStatus | null>(null);
  const [notice, setNotice] = useState("");

  const load = async () => {
    if (!connected) {
      setMemories([]);
      setPending([]);
      setBackups([]);
      setStatus(null);
      return;
    }
    const [list, proposed, currentStatus, savedBackups] = await Promise.all([
      listMemories(),
      listPendingMemories(),
      getMemoryStatus(),
      listBackups(),
    ]);
    if (list) {
      const mapped = list.map(mapMemory);
      setMemories(mapped);
      setSelectedId((current) => (current && mapped.some((m) => m.id === current) ? current : mapped[0]?.id ?? null));
    }
    if (proposed) setPending(proposed);
    if (currentStatus) setStatus(currentStatus);
    if (savedBackups) setBackups(savedBackups);
  };

  useEffect(() => {
    void load();
    const interval = setInterval(() => void load(), 10000);
    return () => clearInterval(interval);
  }, [connected]);

  const filtered = memories.filter((m) => {
    if (category !== "all" && m.category !== category) return false;
    if (query && !`${m.title} ${m.content} ${m.tags.join(" ")}`.toLowerCase().includes(query.toLowerCase())) return false;
    return true;
  });

  const selected = memories.find((m) => m.id === selectedId) ?? null;

  const createNew = async () => {
    const content = window.prompt("Memory content")?.trim();
    if (!content) return;
    const created = await createMemory({
      content,
      memory_type: "semantic",
      category: "notes",
      tags: [],
      source: "user",
      confidence: 1,
      sensitivity: "ordinary",
      persistence: "persistent",
    });
    if (!created) {
      setNotice("Could not create memory. Check the agent and memory directory.");
      return;
    }
    const mapped = mapMemory(created);
    setMemories((prev) => [mapped, ...prev]);
    setSelectedId(mapped.id);
    setEditing(true);
    setNotice("Memory created. Its Markdown mirror is in the memory directory.");
  };

  const updateSelected = async (updated: MemoryRecordView) => {
    const raw = selected?.raw;
    if (!raw) return;
    const result = await updateMemory(raw.id, {
      content: updated.content,
      memory_type: raw.memory_type,
      category: updated.category,
      tags: updated.tags,
      source: raw.source,
      confidence: raw.confidence,
      sensitivity: raw.sensitivity,
      persistence: updated.persistence,
      project_id: raw.project_id,
    });
    if (result) {
      const mapped = mapMemory(result);
      setMemories((prev) => prev.map((m) => (m.id === mapped.id ? mapped : m)));
      setNotice("Memory and Markdown mirror updated.");
    } else {
      setNotice("Could not update memory. A Markdown conflict may need manual resolution.");
    }
  };

  const deleteSelected = async (id: string) => {
    if (!window.confirm("Delete this memory from SQLite, Markdown, and embeddings?")) return;
    const ok = await deleteMemory(id);
    if (ok) {
      setMemories((prev) => prev.filter((m) => m.id !== id));
      if (selectedId === id) setSelectedId(null);
      setNotice("Memory deleted from all local stores.");
    } else {
      setNotice("Could not delete memory.");
    }
  };

  const doSearch = async () => {
    if (!query.trim()) {
      await load();
      return;
    }
    const results = await searchMemories(query, true);
    if (!results) {
      setNotice("Search failed or semantic model unavailable; keyword results may still be available.");
      return;
    }
    setMemories(results.map((r) => mapMemory(r.memory)));
    setNotice(`${results.length} ranked result(s). Score and source references are available from the API.`);
  };

  const handleApprove = async (id: string) => {
    const item = pending.find((p) => p.id === id);
    const content = pendingDrafts[id]?.trim() || item?.content || "";
    const created = await approvePendingMemory(id, {
      content,
      memory_type: item?.memory_type ?? "semantic",
      category: item?.category ?? "notes",
      tags: item?.tags ?? [],
      source: item?.source ?? "inferred",
      confidence: item?.confidence ?? 0.8,
      sensitivity: item?.sensitivity ?? "personal",
      persistence: item?.persistence ?? "persistent",
    });
    if (created) {
      setNotice("Proposed memory approved and stored.");
      await load();
    } else {
      setNotice("Could not approve proposal. Sensitive content is never retained.");
    }
  };

  const handleReject = async (id: string) => {
    if (await rejectPendingMemory(id)) {
      setNotice("Proposal rejected; nothing was stored.");
      await load();
    }
  };

  const handleReindex = async () => {
    const count = await reindexMemories();
    setNotice(count === null ? "Reindex failed. Install an embedding model in Ollama first." : `Reindexed ${count} memory embeddings.`);
    await load();
  };

  const handleBackup = async () => {
    const path = await backupMemories();
    setBackups((await listBackups()) ?? []);
    setNotice(path ? `Backup created: ${path}` : "Backup failed.");
  };

  const handleRestore = async (path: string) => {
    if (!window.confirm("Restore this local backup? Current memory database will be replaced.")) return;
    const ok = await restoreBackup(path);
    setNotice(ok ? "Backup restored." : "Restore failed.");
    await load();
  };

  const handleDeleteBackup = async (name: string) => {
    if (!window.confirm(`Delete backup ${name}?`)) return;
    if (await deleteBackup(name)) setBackups((prev) => prev.filter((b) => b.name !== name));
  };

  const statusText = !connected
    ? "Agent unavailable"
    : status
      ? `${status.database_ok ? "SQLite OK" : "SQLite unavailable"} · ${status.markdown_ok ? "Markdown OK" : "Markdown unavailable"} · ${status.embedding_available ? `${status.embedding_model} ready` : "semantic search unavailable"}${status.conflicts ? ` · ${status.conflicts} conflict(s)` : ""}${status.error ? ` · ${status.error}` : ""}`
      : "Checking…";

  return (
    <div className="memory-page">
      <MemoryList
        memories={filtered}
        allCount={memories.length}
        categories={CATEGORIES}
        category={category}
        onCategoryChange={setCategory}
        query={query}
        onQueryChange={setQuery}
        onSearch={doSearch}
        selectedId={selectedId}
        onSelect={(id) => { setSelectedId(id); setEditing(false); }}
        onCreate={createNew}
        memoryDir={status?.directory ?? (connected ? "Loading…" : "Agent unavailable")}
        statusText={statusText}
        pending={pending}
        pendingDrafts={pendingDrafts}
        onPendingDraftChange={(id, value) => setPendingDrafts((prev) => ({ ...prev, [id]: value }))}
        onApprove={handleApprove}
        onReject={handleReject}
        backups={backups}
        onReindex={handleReindex}
        onBackup={handleBackup}
        onRestore={handleRestore}
        onDeleteBackup={handleDeleteBackup}
      />
      <div className="memory-detail-pane">
        {notice && <div className="memory-notice">{notice}</div>}
        <MemoryDetail
          memory={selected}
          editing={editing}
          onEditToggle={() => setEditing((v) => !v)}
          onUpdate={updateSelected}
          onDelete={deleteSelected}
        />
      </div>
    </div>
  );
}
