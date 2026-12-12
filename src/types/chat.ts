export type MessageRole = "user" | "assistant" | "system" | "tool";

export interface MemoryReference {
  id: string;
  memory_type: string;
  source: string;
  score: number;
  matched_by: string;
  excerpt: string;
  source_reference: string;
}

export interface MemoryProposalResult {
  stored: number;
  pending: number;
  rejected: number;
  blocked_sensitive: number;
}

export interface ChatMessage {
  id: string;
  role: MessageRole;
  content: string;
  createdAt: number;
  streaming?: boolean;
  toolCall?: { name: string; status: "running" | "done" | "error"; result?: string };
  memoryRefs?: MemoryReference[];
  memoryProposals?: MemoryProposalResult;
  /** Which model answered and where it ran (set when the reply starts). */
  source?: { model: string; location: "local" | "cloud"; provider: string };
  /** Notices from the engine, e.g. memories withheld from a cloud model. */
  notices?: string[];
}

export interface Conversation {
  id: string;
  title: string;
  updatedAt: number;
  messages: ChatMessage[];
  /** Cloud providers the user already confirmed sending this chat to. */
  cloudConfirmed?: string[];
}
