import type { Conversation, ChatMessage } from "@/types/chat";
import type { Project } from "@/types/projects";

const now = Date.now();

export const MOCK_CONVERSATIONS: Conversation[] = [
  {
    id: "c1",
    title: "Refactor auth module",
    updatedAt: now - 1000 * 60 * 5,
    messages: [
      { id: "m1", role: "user", content: "Can you outline the auth refactor?", createdAt: now - 1000 * 60 * 10 },
      { id: "m2", role: "assistant", content: "Here's a proposed plan:\n\n1. Extract token validation into `auth/validate.ts`.\n2. Move session storage behind an interface.\n3. Add refresh-token rotation.\n\n```ts\nexport function validateToken(t: string): boolean {\n  return t.length > 0;\n}\n```\n\nWant me to start with step 1?", createdAt: now - 1000 * 60 * 9 },
    ],
  },
  {
    id: "c2",
    title: "Memory directory setup",
    updatedAt: now - 1000 * 60 * 60,
    messages: [
      { id: "m3", role: "user", content: "Where should persistent memory live?", createdAt: now - 1000 * 60 * 61 },
      { id: "m4", role: "assistant", content: "By default `~/.nova/memory`. You can change it in Settings → Memory.", createdAt: now - 1000 * 60 * 60 },
    ],
  },
  {
    id: "c3",
    title: "Project kickoff notes",
    updatedAt: now - 1000 * 60 * 60 * 24,
    messages: [],
  },
];

export const MOCK_PROJECTS: Project[] = [
  {
    id: "p1",
    name: "Nova",
    description: "Local-first autonomous AI assistant desktop app.",
    status: "active",
    memoryCount: 12,
    lastActivity: now - 1000 * 60 * 10,
    activity: ["Updated memory dir", "Indexed 664 chunks", "Started release notes task"],
  },
  {
    id: "p2",
    name: "Docs site",
    description: "Documentation and marketing site.",
    status: "paused",
    memoryCount: 4,
    lastActivity: now - 1000 * 60 * 60 * 24 * 2,
    activity: ["Drafted landing copy"],
  },
  {
    id: "p3",
    name: "CLI tools",
    description: "Command-line helpers for Nova.",
    status: "archived",
    memoryCount: 2,
    lastActivity: now - 1000 * 60 * 60 * 24 * 30,
    activity: ["Initial scaffold"],
  },
];

export const AVAILABLE_MODELS = [
  { id: "gpt-4o-mini", name: "GPT-4o mini", provider: "OpenAI" },
  { id: "gpt-4o", name: "GPT-4o", provider: "OpenAI" },
  { id: "claude-3-5-sonnet", name: "Claude 3.5 Sonnet", provider: "Anthropic" },
  { id: "llama-3.1-70b", name: "Llama 3.1 70B", provider: "Local" },
];

export const MEMORY_DIR = "~/.nova/memory";

export const MOCK_MESSAGES: ChatMessage[] = [];