export type MemoryCategory = "facts" | "preferences" | "projects" | "people" | "notes";
export type MemoryPersistence = "persistent" | "temporary";
export type MemoryType =
  | "profile"
  | "episodic"
  | "semantic"
  | "project"
  | "procedural"
  | "short_term";

export type Sensitivity = "ordinary" | "personal" | "sensitive";

export interface MemoryRecordView {
  id: string;
  title: string;
  content: string;
  category: MemoryCategory;
  persistence: MemoryPersistence;
  memoryType: MemoryType | string;
  source: "user" | "inferred" | "system" | string;
  sensitivity: Sensitivity | string;
  confidence: number;
  embeddingStatus: string;
  tags: string[];
  createdAt: number;
  updatedAt: number;
}
