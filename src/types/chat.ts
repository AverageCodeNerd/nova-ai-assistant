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

/** One file step NOVA took while answering (file access in chat). */
export interface ToolStep {
  id: string;
  /** Tool name as the model used it, e.g. "edit_file". */
  tool: string;
  summary: string;
  status: "running" | "waiting" | "done" | "error" | "declined" | "stopped";
  error?: string;
  /** Present while the step waits for the user's approval. */
  approval?: {
    approvalId: string;
    input: Record<string, unknown>;
    paths: string[];
    reason: string;
    reversible: boolean;
  };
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
  /** File steps taken while answering, in order. */
  toolSteps?: ToolStep[];
}

export interface Conversation {
  id: string;
  title: string;
  updatedAt: number;
  messages: ChatMessage[];
  /** Cloud providers the user already confirmed sending this chat to. */
  cloudConfirmed?: string[];
  /** Listed but not opened yet: `messages` is empty until it is fetched. */
  unloaded?: boolean;
}

/** One entry of `GET /v1/conversations`. */
export interface ConversationSummaryWire {
  id: string;
  title: string;
  updated_at: number;
}

/** A saved chat as the engine stores it. */
export interface SavedConversationWire {
  title: string;
  updated_at: number;
  messages: ChatMessage[];
  cloud_confirmed: string[];
}
