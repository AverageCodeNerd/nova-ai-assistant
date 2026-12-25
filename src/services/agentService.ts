// Frontend service for communicating with the NOVA agent (local HTTP + WebSocket).
// The desktop remains usable when the agent is unavailable.

import type {
  MissedRunPolicy,
  RecurrenceWire,
  ScheduleRunWire,
  ScheduleWire,
  SchedulerStatusWire,
} from "@/types/scheduler";
import type {
  MonitorKind,
  MonitorRuleWire,
  MonitorStatusWire,
  MonitorTriggerWire,
} from "@/types/monitors";
import type {
  NotificationSeverity,
  NotificationStatusWire,
  NotificationWire,
} from "@/types/notifications";
import type {
  ConsentChoicesPayload,
  PrivacyStatusWire,
} from "@/types/privacy";
import type {
  ImprovementMetricWire,
  ImprovementProposalWire,
  ImprovementStatusWire,
} from "@/types/improvement";
import type {
  AutomationCapabilitiesWire,
  AutomationWire,
  CapabilityKey,
  CapabilityMap,
  OperatingMode,
} from "@/types/automation";
import type {
  PermissionDecision,
  TaskApprovalWire,
  TaskEventWire,
  TaskPlanWire,
  TaskResultWire,
  TaskWire,
} from "@/types/tasks";
import type {
  ContextAssembly,
  ContextAssemblyRequest,
  DecisionInput,
  DecisionRequest,
  Delegation,
  DelegationRequest,
  ExperienceRecord,
  FeedbackRequest,
  FeedbackResponse,
  IntelligenceConfig,
  IntelligenceSettingsPatch,
  IntelligenceStatus,
  ModelRoute,
  ModelSelectionRequest,
  PlanAssessment,
  PlanValidationRequest,
  RecordVerificationRequest,
  ResolveDecisionRequest,
  RoutingPreferences,
  VerificationRecord,
} from "@/types/intelligence";

export interface TaskPermissions {
  trusted_directories: string[];
  overrides: Record<string, PermissionDecision>;
}

export interface AgentStatus {
  state: string;
  uptime_seconds: number;
  version: string;
}

export interface AgentEvent {
  kind: string;
  message: string;
  timestamp: number;
}

import type {
  ListedModelWire,
  ProvidersStatusWire,
  ProviderTestWire,
  ProviderUpdatePayload,
  ProviderWire,
} from "@/types/providers";
import type { ModelDownloadWire, ModelGuideWire } from "@/types/modelGuide";
import type { ConversationSummaryWire, SavedConversationWire } from "@/types/chat";
import { chatErrorMessage } from "./cloudModels";
import { pickMemoryDirectoryPath as nativePickMemoryDirectory } from "./desktopIntegration";
import {
  configureAgentConnection,
  connectionBaseUrl,
  connectionConfigVersion,
  connectionMode,
  connectionToken,
  isDesktopRuntime,
  transportRequest,
  transportStream,
  transportSubscribeEvents,
} from "./novaTransport";

export { configureAgentConnection };
export { connectionMode, connectionBaseUrl };

/** Typed request helper for server-only endpoints (client/dashboard API). */
export function serverRequest<T>(path: string, init: RequestInit = {}): Promise<T> {
  return request<T>(path, init);
}

export async function checkHealth(): Promise<boolean> {
  try {
    const response = await transportRequest("/health", { method: "GET" });
    return response.status >= 200 && response.status < 300;
  } catch {
    return false;
  }
}

export interface OllamaModel {
  name: string;
  size?: number;
  details?: { family?: string; parameter_size?: string; quantization_level?: string };
  capabilities?: string[];
}

export interface OllamaStatus {
  available: boolean;
  provider: string;
  base_url: string;
  error?: string;
}

export async function getOllamaStatus(): Promise<OllamaStatus | null> {
  return quiet(async () => {
    const response = await transportRequest("/v1/models/status");
    if (response.status !== 200) return null;
    return JSON.parse(response.body) as OllamaStatus;
  });
}

export async function listModels(): Promise<OllamaModel[] | null> {
  return quiet(async () => {
    const response = await transportRequest("/v1/models");
    if (response.status !== 200) return null;
    return JSON.parse(response.body) as OllamaModel[];
  });
}

/** Local models plus, when cloud consent is on, the active cloud providers' models. */
export async function listAllModels(): Promise<ListedModelWire[] | null> {
  return quiet(async () => {
    const response = await transportRequest("/v1/models?scope=all");
    if (response.status !== 200) return null;
    return JSON.parse(response.body) as ListedModelWire[];
  });
}

export function getModelGuide(): Promise<ModelGuideWire> {
  return request<ModelGuideWire>("/v1/model-guide");
}

export async function getModelDownloads(): Promise<ModelDownloadWire[]> {
  return (await request<{ downloads: ModelDownloadWire[] }>("/v1/model-guide/downloads")).downloads;
}

export function startModelDownload(model: string): Promise<void> {
  return request<void>("/v1/model-guide/downloads", { method: "POST", body: JSON.stringify({ model }) });
}

export function cancelModelDownload(model: string): Promise<void> {
  return request<void>("/v1/model-guide/downloads/cancel", { method: "POST", body: JSON.stringify({ model }) });
}

export function getProviders(): Promise<ProvidersStatusWire | null> {
  return quiet(() => request<ProvidersStatusWire>("/v1/providers"));
}

export function updateProvider(id: string, payload: ProviderUpdatePayload): Promise<ProviderWire> {
  return request<ProviderWire>(`/v1/providers/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: JSON.stringify(payload),
  });
}

export function forgetProviderKey(id: string): Promise<ProviderWire> {
  return request<ProviderWire>(`/v1/providers/${encodeURIComponent(id)}/key`, {
    method: "DELETE",
    body: JSON.stringify({}),
  });
}

export function removeProvider(id: string): Promise<void> {
  return request<void>(`/v1/providers/${encodeURIComponent(id)}`, {
    method: "DELETE",
    body: JSON.stringify({}),
  });
}

export function testProvider(id: string): Promise<ProviderTestWire> {
  return request<ProviderTestWire>(`/v1/providers/${encodeURIComponent(id)}/test`, {
    method: "POST",
    body: JSON.stringify({}),
  });
}

export async function sendChat(
  model: string,
  messages: { role: string; content: string }[],
  onChunk: (content: string, done: boolean) => void,
  onError: (err: string) => void,
  signal?: AbortSignal,
  onEvent?: (event: Record<string, unknown>) => void,
  projectId?: string,
  fileAccess = false
): Promise<void> {
  let buffer = "";
  let failed = false;
  const consume = (text: string) => {
    buffer += text;
    const lines = buffer.split("\n");
    buffer = lines.pop() ?? "";
    for (const line of lines) {
      const trimmed = line.trim();
      if (!trimmed.startsWith("data:")) continue;
      try {
        const json = JSON.parse(trimmed.slice(5).trim()) as Record<string, unknown>;
        if (json.type && json.type !== "chunk") {
          onEvent?.(json);
          if (json.type === "error") {
            failed = true;
            onError(String(json.error ?? "Generation failed"));
          }
          continue;
        }
        if (json.error) {
          failed = true;
          onError(String(json.error));
          return;
        }
        onChunk(String(json.content ?? ""), Boolean(json.done));
      } catch {
        // Ignore malformed stream frames.
      }
    }
  };
  const payload = JSON.stringify({ model, messages, project_id: projectId });
  // File access has its own route so remote servers can require the
  // "execute" client permission for it.
  const path = fileAccess ? "/v1/chat/files" : "/v1/chat";

  try {
    if (connectionMode() === "embedded" && isDesktopRuntime()) {
      await transportStream(path, payload, consume);
      return;
    }
    if (signal?.aborted) return;
    const headers: Record<string, string> = { "Content-Type": "application/json" };
    const token = connectionToken();
    if (token) headers["Authorization"] = `Bearer ${token}`;
    const res = await fetch(`${connectionBaseUrl()}${path}`, {
      method: "POST",
      headers,
      body: payload,
      signal,
    });
    if (!res.ok) {
      let detail = "";
      try {
        const body = (await res.json()) as { error?: string };
        detail = body?.error ?? "";
      } catch {
        // ignore invalid error body
      }
      onError(detail || `Request failed (${res.status})`);
      return;
    }
    const reader = res.body?.getReader();
    if (!reader) {
      onError("No response body");
      return;
    }
    const decoder = new TextDecoder();
    while (!failed) {
      const { done, value } = await reader.read();
      if (done) break;
      consume(decoder.decode(value, { stream: true }));
    }
  } catch (e: any) {
    if (e?.name !== "AbortError" && !failed) {
      // Desktop transport errors arrive as plain strings carrying the
      // engine's JSON error; show its message instead of "Connection failed".
      onError(chatErrorMessage(e));
    }
  }
}

export interface MemoryRecord {
  id: string;
  content: string;
  memory_type: string;
  category: string;
  tags: string[];
  source: string;
  confidence: number;
  sensitivity: string;
  persistence: string;
  project_id?: string | null;
  markdown_path?: string | null;
  embedding_status: string;
  content_hash: string;
  markdown_hash: string;
  created_at: number;
  updated_at: number;
  last_accessed_at: number;
  expires_at?: number | null;
}

export interface PendingMemoryItem {
  id: string;
  content: string;
  memory_type: string;
  category: string;
  tags: string[];
  source: string;
  confidence: number;
  sensitivity: string;
  persistence: string;
  project_id?: string | null;
  created_at: number;
}

export interface MemoryStatus {
  directory: string;
  database_ok: boolean;
  markdown_ok: boolean;
  embedding_available: boolean;
  embedding_model: string;
  memory_count: number;
  pending_count: number;
  conflicts: number;
  auto_memory: boolean;
  short_term_hours: number;
  backup_retention: number;
  error?: string | null;
}

export interface MemorySearchResult {
  memory: MemoryRecord;
  score: number;
  matched_by: string;
  source_reference: string;
  origin: string;
}

export interface MemorySettings {
  directory: string;
  embedding_model: string;
  auto_memory: boolean;
  short_term_hours: number;
  backup_retention: number;
}

export interface BackupInfo {
  name: string;
  path: string;
  created_at: number;
  size_bytes: number;
}

export class AgentRequestError extends Error {
  constructor(public readonly status: number, message: string) {
    super(message);
    this.name = "AgentRequestError";
  }
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await transportRequest(path, init);
  if (response.status < 200 || response.status >= 300) {
    let message = `Request failed (${response.status})`;
    try {
      const body = JSON.parse(response.body) as { error?: string };
      if (body?.error) message = body.error;
    } catch {
      // keep status text
    }
    throw new AgentRequestError(response.status, message);
  }
  if (response.status === 204 || !response.body) return undefined as T;
  return JSON.parse(response.body) as T;
}

async function quiet<T>(fn: () => Promise<T>): Promise<T | null> {
  try {
    return await fn();
  } catch {
    return null;
  }
}

export function getMemoryStatus(): Promise<MemoryStatus | null> {
  return quiet(() => request<MemoryStatus>("/v1/memory/status"));
}

export function listMemories(projectId?: string, memoryType?: string): Promise<MemoryRecord[] | null> {
  const params = new URLSearchParams();
  if (projectId) params.set("project_id", projectId);
  if (memoryType) params.set("memory_type", memoryType);
  const query = params.toString();
  const suffix = query ? `?${query}` : "";
  return quiet(() => request<MemoryRecord[]>(`/v1/memory${suffix}`));
}

export function createMemory(input: {
  content: string;
  memory_type: string;
  category?: string;
  tags?: string[];
  source?: string;
  confidence?: number;
  sensitivity?: string;
  persistence?: string;
  project_id?: string | null;
}): Promise<MemoryRecord | null> {
  return quiet(async () => {
    return request<MemoryRecord>("/v1/memory", {
      method: "POST",
      body: JSON.stringify({ memory: input }),
    });
  });
}

export function updateMemory(
  id: string,
  input: {
    content: string;
    memory_type: string;
    category?: string;
    tags?: string[];
    source?: string;
    confidence?: number;
    sensitivity?: string;
    persistence?: string;
    project_id?: string | null;
  }
): Promise<MemoryRecord | null> {
  return quiet(async () => {
    return request<MemoryRecord>(`/v1/memory/${encodeURIComponent(id)}`, {
      method: "PUT",
      body: JSON.stringify({ memory: input }),
    });
  });
}

export function deleteMemory(id: string): Promise<boolean> {
  return quiet(async () => request<void>(`/v1/memory/${encodeURIComponent(id)}`, { method: "DELETE" }).then(() => true))
    .then((value) => value ?? false);
}

export function searchMemories(
  query: string,
  semantic = true,
  projectId?: string
): Promise<MemorySearchResult[] | null> {
  return quiet(async () => {
    return request<MemorySearchResult[]>("/v1/memory/search", {
      method: "POST",
      body: JSON.stringify({ query, semantic, project_id: projectId, limit: 20 }),
    });
  });
}

export function proposePendingMemory(input: {
  content: string;
  memory_type: string;
  category?: string;
  tags?: string[];
  source?: string;
  confidence?: number;
  sensitivity?: string;
  persistence?: string;
  project_id?: string | null;
}): Promise<PendingMemoryItem | null> {
  return quiet(async () => {
    return request<PendingMemoryItem>("/v1/memory/pending", {
      method: "POST",
      body: JSON.stringify({ memory: input }),
    });
  });
}

export function listPendingMemories(): Promise<PendingMemoryItem[] | null> {
  return quiet(() => request<PendingMemoryItem[]>("/v1/memory/pending"));
}

export function approvePendingMemory(
  id: string,
  input?: {
    content: string;
    memory_type: string;
    category?: string;
    tags?: string[];
    source?: string;
    confidence?: number;
    sensitivity?: string;
    persistence?: string;
  }
): Promise<MemoryRecord | null> {
  return quiet(async () => {
    return request<MemoryRecord>(`/v1/memory/pending/${encodeURIComponent(id)}/approve`, {
      method: "POST",
      body: JSON.stringify({ memory: input }),
    });
  });
}

export function rejectPendingMemory(id: string): Promise<boolean> {
  return quiet(async () => {
    await request<void>(`/v1/memory/pending/${encodeURIComponent(id)}/reject`, {
      method: "POST",
      body: JSON.stringify({}),
    });
    return true;
  }).then((value) => value ?? false);
}

export function reindexMemories(): Promise<number | null> {
  return quiet(async () => {
    const data = await request<{ reindexed: number }>("/v1/memory/reindex", {
      method: "POST",
      body: JSON.stringify({}),
    });
    return data.reindexed;
  });
}

export function backupMemories(): Promise<string | null> {
  return quiet(async () => {
    const data = await request<{ path: string }>("/v1/memory/backup", {
      method: "POST",
      body: JSON.stringify({}),
    });
    return data.path;
  });
}

export function listBackups(): Promise<BackupInfo[] | null> {
  return quiet(() => request<BackupInfo[]>("/v1/memory/backups"));
}

export function restoreBackup(path: string): Promise<boolean> {
  return quiet(async () => {
    await request<void>("/v1/memory/restore", {
      method: "POST",
      body: JSON.stringify({ path }),
    });
    return true;
  }).then((value) => value ?? false);
}

export function deleteBackup(name: string): Promise<boolean> {
  return quiet(async () => request<void>(`/v1/memory/backups/${encodeURIComponent(name)}`, { method: "DELETE" }).then(() => true))
    .then((value) => value ?? false);
}

export function getMemoryConfig(): Promise<MemorySettings | null> {
  return quiet(() => request<MemorySettings>("/v1/memory/config"));
}

export async function updateMemoryConfig(
  settings: MemorySettings
): Promise<{ settings: MemorySettings | null; error?: string }> {
  try {
    const updated = await request<MemorySettings>("/v1/memory/config", {
      method: "PUT",
      body: JSON.stringify(settings),
    });
    return { settings: updated };
  } catch (error) {
    const message = error instanceof Error ? error.message : "Could not update memory settings";
    return { settings: null, error: message };
  }
}

export async function pickMemoryDirectory(): Promise<string | null> {
  return nativePickMemoryDirectory();
}

/** Answer a file-change approval card in chat. */
export async function answerChatApproval(approvalId: string, approve: boolean): Promise<void> {
  await request<void>("/v1/chat/approve", {
    method: "POST",
    body: JSON.stringify({ approval_id: approvalId, approve }),
  });
}

export async function cancelChat(): Promise<void> {
  try {
    await transportRequest("/v1/chat/cancel", { method: "POST", body: "{}" });
  } catch {
    // ignore
  }
}

export function listConversations(): Promise<{ saving: boolean; conversations: ConversationSummaryWire[] }> {
  return request("/v1/conversations");
}

export function getConversation(id: string): Promise<SavedConversationWire> {
  return request(`/v1/conversations/${encodeURIComponent(id)}`);
}

export function saveConversation(id: string, conversation: SavedConversationWire): Promise<void> {
  return request(`/v1/conversations/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: JSON.stringify(conversation),
  });
}

export function deleteConversation(id: string): Promise<void> {
  return request(`/v1/conversations/${encodeURIComponent(id)}`, { method: "DELETE" });
}

export function deleteAllConversations(): Promise<{ deleted: number }> {
  return request("/v1/conversations", { method: "DELETE" });
}

/** Ids of saved chats containing `query`, or null if the search failed. */
export function searchConversations(query: string): Promise<string[] | null> {
  return quiet(async () => {
    const result = await request<{ ids: string[] }>("/v1/conversations/search", {
      method: "POST",
      body: JSON.stringify({ query }),
    });
    return result.ids;
  });
}

export function updateConversationSettings(saving: boolean): Promise<{ saving: boolean }> {
  return request("/v1/conversations/settings", { method: "PUT", body: JSON.stringify({ saving }) });
}

export async function getStatus(): Promise<AgentStatus | null> {
  return quiet(async () => {
    const response = await transportRequest("/v1/status");
    if (response.status !== 200) return null;
    return JSON.parse(response.body) as AgentStatus;
  });
}

export function getAutomationStatus(): Promise<AutomationWire | null> {
  return quiet(() => request<AutomationWire>("/v1/automation/status"));
}

export function getAutomationMode(): Promise<{ mode: OperatingMode; label: string } | null> {
  return quiet(() => request<{ mode: OperatingMode; label: string }>("/v1/automation/mode"));
}

export function setAutomationMode(mode: OperatingMode): Promise<AutomationWire | null> {
  return quiet(() =>
    request<AutomationWire>("/v1/automation/mode", {
      method: "POST",
      body: JSON.stringify({ mode }),
    })
  );
}

export function getAutomationCapabilities(): Promise<AutomationCapabilitiesWire | null> {
  return quiet(() => request<AutomationCapabilitiesWire>("/v1/automation/capabilities"));
}

export function setAutomationCapabilities(capabilities: CapabilityMap): Promise<AutomationWire | null> {
  return quiet(() =>
    request<AutomationWire>("/v1/automation/capabilities", {
      method: "PUT",
      body: JSON.stringify({ capabilities }),
    })
  );
}

export function setAutomationCapability(capability: CapabilityKey, enabled: boolean): Promise<AutomationWire | null> {
  return quiet(() =>
    request<AutomationWire>(`/v1/automation/capabilities/${capability}`, {
      method: "POST",
      body: JSON.stringify({ enabled }),
    })
  );
}

export function pauseAllActivity(): Promise<AutomationWire | null> {
  return quiet(() =>
    request<AutomationWire>("/v1/automation/pause", {
      method: "POST",
      body: JSON.stringify({}),
    })
  );
}

export function resumeAllActivity(): Promise<AutomationWire | null> {
  return quiet(() =>
    request<AutomationWire>("/v1/automation/resume", {
      method: "POST",
      body: JSON.stringify({}),
    })
  );
}

export interface CreateSchedulePayload {
  name: string;
  objective: string;
  recurrence: RecurrenceWire;
  project_id?: string | null;
  model?: string | null;
  timezone?: string;
  enabled?: boolean;
  missed_run_policy?: MissedRunPolicy;
  max_missed_runs?: number;
  max_retries?: number;
  retry_delay_seconds?: number;
  auto_start?: boolean;
}

export type UpdateSchedulePayload = Partial<CreateSchedulePayload>;

export function getSchedulerStatus(): Promise<SchedulerStatusWire | null> {
  return quiet(() => request<SchedulerStatusWire>("/v1/scheduler/status"));
}

export function listSchedules(): Promise<ScheduleWire[] | null> {
  return quiet(() => request<ScheduleWire[]>("/v1/scheduler/schedules"));
}

export function createSchedule(payload: CreateSchedulePayload): Promise<ScheduleWire> {
  return request<ScheduleWire>("/v1/scheduler/schedules", {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function updateSchedule(
  id: string,
  payload: UpdateSchedulePayload
): Promise<ScheduleWire> {
  return request<ScheduleWire>(`/v1/scheduler/schedules/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: JSON.stringify(payload),
  });
}

export function deleteSchedule(id: string): Promise<{ deleted: boolean; id: string }> {
  return request(`/v1/scheduler/schedules/${encodeURIComponent(id)}`, { method: "DELETE" });
}

export function setScheduleEnabled(id: string, enabled: boolean): Promise<ScheduleWire> {
  return request<ScheduleWire>(
    `/v1/scheduler/schedules/${encodeURIComponent(id)}/${enabled ? "enable" : "disable"}`,
    { method: "POST", body: JSON.stringify({}) }
  );
}

export function runScheduleNow(id: string): Promise<ScheduleRunWire> {
  return request<ScheduleRunWire>(
    `/v1/scheduler/schedules/${encodeURIComponent(id)}/run_now`,
    { method: "POST", body: JSON.stringify({}) }
  );
}

export function listScheduleRuns(scheduleId?: string, limit = 100): Promise<ScheduleRunWire[] | null> {
  const params = new URLSearchParams();
  if (scheduleId) params.set("schedule_id", scheduleId);
  params.set("limit", String(limit));
  return quiet(() => request<ScheduleRunWire[]>(`/v1/scheduler/runs?${params.toString()}`));
}

export interface CreateMonitorPayload {
  name: string;
  kind: MonitorKind;
  paths: string[];
  objective: string;
  model?: string | null;
  auto_start?: boolean;
  enabled?: boolean;
  debounce_ms?: number;
  cooldown_ms?: number;
  dedupe_window_ms?: number;
  max_triggers_per_hour?: number;
  loop_prevention?: boolean;
  max_scan_depth?: number;
}

export type UpdateMonitorPayload = Partial<CreateMonitorPayload>;

export function getMonitorStatus(): Promise<MonitorStatusWire | null> {
  return quiet(() => request<MonitorStatusWire>("/v1/events/monitors/status"));
}

export function listMonitorRules(): Promise<MonitorRuleWire[] | null> {
  return quiet(() => request<MonitorRuleWire[]>("/v1/events/monitors/rules"));
}

export function createMonitorRule(payload: CreateMonitorPayload): Promise<MonitorRuleWire> {
  return request<MonitorRuleWire>("/v1/events/monitors/rules", {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function updateMonitorRule(
  id: string,
  payload: UpdateMonitorPayload
): Promise<MonitorRuleWire> {
  return request<MonitorRuleWire>(`/v1/events/monitors/rules/${encodeURIComponent(id)}`, {
    method: "PUT",
    body: JSON.stringify(payload),
  });
}

export function deleteMonitorRule(id: string): Promise<{ deleted: boolean; id: string }> {
  return request(`/v1/events/monitors/rules/${encodeURIComponent(id)}`, { method: "DELETE" });
}

export function setMonitorRuleEnabled(id: string, enabled: boolean): Promise<MonitorRuleWire> {
  return request<MonitorRuleWire>(
    `/v1/events/monitors/rules/${encodeURIComponent(id)}/${enabled ? "enable" : "disable"}`,
    { method: "POST", body: JSON.stringify({}) }
  );
}

export function scanMonitors(): Promise<MonitorTriggerWire[]> {
  return request<MonitorTriggerWire[]>("/v1/events/monitors/scan", {
    method: "POST",
    body: JSON.stringify({}),
  });
}

export function listMonitorTriggers(
  ruleId?: string,
  limit = 100
): Promise<MonitorTriggerWire[] | null> {
  const params = new URLSearchParams();
  if (ruleId) params.set("rule_id", ruleId);
  params.set("limit", String(limit));
  return quiet(() => request<MonitorTriggerWire[]>(`/v1/events/monitors/triggers?${params.toString()}`));
}

export function getNotificationStatus(): Promise<NotificationStatusWire | null> {
  return quiet(() => request<NotificationStatusWire>("/v1/notifications/status"));
}

export function listNotifications(limit = 100): Promise<NotificationWire[] | null> {
  return quiet(() => request<NotificationWire[]>(`/v1/notifications?limit=${limit}`));
}

export function createLocalNotification(
  title: string,
  message: string,
  severity: NotificationSeverity = "info"
): Promise<NotificationWire> {
  return request<NotificationWire>("/v1/notifications", {
    method: "POST",
    body: JSON.stringify({ title, message, severity }),
  });
}

export function markNotificationRead(id: string): Promise<{ updated: boolean; id: string }> {
  return request(`/v1/notifications/${encodeURIComponent(id)}/read`, {
    method: "POST",
    body: JSON.stringify({}),
  });
}

export function markAllNotificationsRead(): Promise<{ updated: number }> {
  return request("/v1/notifications/read_all", { method: "POST", body: JSON.stringify({}) });
}

export function dismissNotification(id: string): Promise<{ dismissed: boolean; id: string }> {
  return request(`/v1/notifications/${encodeURIComponent(id)}/dismiss`, {
    method: "POST",
    body: JSON.stringify({}),
  });
}

export function clearNotifications(): Promise<{ cleared: number }> {
  return request("/v1/notifications/clear", { method: "POST", body: JSON.stringify({}) });
}

export function getPrivacyStatus(): Promise<PrivacyStatusWire | null> {
  return quiet(() => request<PrivacyStatusWire>("/v1/privacy/status"));
}

export function completePrivacySetup(
  choices: ConsentChoicesPayload
): Promise<PrivacyStatusWire> {
  return request<PrivacyStatusWire>("/v1/privacy/setup", {
    method: "POST",
    body: JSON.stringify(choices),
  });
}

export function setConsent(
  category: string,
  enabled: boolean
): Promise<PrivacyStatusWire> {
  return request<PrivacyStatusWire>(`/v1/privacy/${encodeURIComponent(category)}`, {
    method: "POST",
    body: JSON.stringify({ enabled }),
  });
}

export function withdrawAllConsent(): Promise<PrivacyStatusWire> {
  return request<PrivacyStatusWire>("/v1/privacy/withdraw_all", {
    method: "POST",
    body: JSON.stringify({}),
  });
}

export function getImprovementStatus(): Promise<ImprovementStatusWire | null> {
  return quiet(() => request<ImprovementStatusWire>("/v1/improvement/status"));
}

export function getImprovementTargets(): Promise<string[] | null> {
  return quiet(() => request<string[]>("/v1/improvement/targets"));
}

export function listImprovementMetrics(): Promise<ImprovementMetricWire[] | null> {
  return quiet(() => request<ImprovementMetricWire[]>("/v1/improvement/metrics"));
}

export function listImprovementProposals(
  limit = 100
): Promise<ImprovementProposalWire[] | null> {
  return quiet(() =>
    request<ImprovementProposalWire[]>(`/v1/improvement/proposals?limit=${limit}`)
  );
}

export function analyzeImprovements(): Promise<ImprovementProposalWire[]> {
  return request<ImprovementProposalWire[]>("/v1/improvement/analyze", {
    method: "POST",
    body: JSON.stringify({}),
  });
}

export function createImprovementProposal(payload: {
  title: string;
  rationale: string;
  target: string;
  proposed_value: number;
}): Promise<ImprovementProposalWire> {
  return request<ImprovementProposalWire>("/v1/improvement/proposals", {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export function reviewImprovementProposal(
  id: string,
  approved: boolean
): Promise<ImprovementProposalWire> {
  return request<ImprovementProposalWire>(
    `/v1/improvement/proposals/${encodeURIComponent(id)}/review`,
    { method: "POST", body: JSON.stringify({ approved }) }
  );
}

export function applyImprovementProposal(
  id: string
): Promise<ImprovementProposalWire> {
  return request<ImprovementProposalWire>(
    `/v1/improvement/proposals/${encodeURIComponent(id)}/apply`,
    { method: "POST", body: JSON.stringify({}) }
  );
}

export function rollbackImprovementProposal(
  id: string
): Promise<ImprovementProposalWire> {
  return request<ImprovementProposalWire>(
    `/v1/improvement/proposals/${encodeURIComponent(id)}/rollback`,
    { method: "POST", body: JSON.stringify({}) }
  );
}

export interface EventConnection {
  close: () => void;
}

interface EventSubscriber {
  onEvent: (event: AgentEvent) => void;
  onState: (connected: boolean) => void;
  onReconnect?: () => void;
}

// All dashboard consumers share one event stream. This prevents duplicate
// subscriptions and gives every consumer the same reconnect signal.
const eventSubscribers = new Set<EventSubscriber>();
let activeEventConnection: { close: () => void; version: number } | null = null;
let eventsSuspended = false;

function notifyEvent(event: AgentEvent): void {
  for (const subscriber of [...eventSubscribers]) subscriber.onEvent(event);
}

function notifyState(connected: boolean): void {
  for (const subscriber of [...eventSubscribers]) subscriber.onState(connected);
}

function notifyReconnect(): void {
  for (const subscriber of [...eventSubscribers]) subscriber.onReconnect?.();
}

function closeActiveEvents(): void {
  const active = activeEventConnection;
  activeEventConnection = null;
  active?.close();
}

/** Stop event retries after an explicit authentication failure. */
export function suspendEvents(): void {
  eventsSuspended = true;
  closeActiveEvents();
  notifyState(false);
}

/** Apply the current connection settings immediately, bypassing backoff. */
export function restartEvents(): void {
  eventsSuspended = false;
  closeActiveEvents();
  ensureEventConnection();
}

function createEventConnection(version: number): { close: () => void } {
  let closed = false;
  let socket: WebSocket | null = null;
  let subscription: { close: () => void } | null = null;
  let reconnectAttempt = 0;
  let reconnectTimer: ReturnType<typeof setTimeout> | null = null;

  const isCurrent = () =>
    !closed &&
    !eventsSuspended &&
    eventSubscribers.size > 0 &&
    connectionConfigVersion() === version;

  const scheduleReconnect = () => {
    if (!isCurrent() || reconnectTimer) return;
    const delay = Math.min(1000 * Math.pow(2, reconnectAttempt), 30000);
    reconnectAttempt += 1;
    reconnectTimer = setTimeout(() => {
      reconnectTimer = null;
      void connect();
    }, delay);
  };

  const connect = async () => {
    if (!isCurrent()) return;

    if (connectionMode() === "embedded" && isDesktopRuntime()) {
      try {
        const created = await transportSubscribeEvents(
          (event) => {
            if (isCurrent()) notifyEvent(event);
          },
          (connected) => {
            if (isCurrent()) notifyState(connected);
          }
        );
        if (!isCurrent()) {
          created.close();
          return;
        }
        subscription = created;
        reconnectAttempt = 0;
        notifyState(true);
        notifyReconnect();
      } catch {
        if (isCurrent()) {
          notifyState(false);
          scheduleReconnect();
        }
      }
      return;
    }

    const wsBase = connectionBaseUrl().replace(/^http/, "ws");
    const token = connectionToken();
    // Credentials travel in a WebSocket subprotocol, never in the URL.
    const protocols = token
      ? [`nova-auth.${Array.from(new TextEncoder().encode(token)).map((byte) => byte.toString(16).padStart(2, "0")).join("")}`]
      : [];
    try {
      socket = new WebSocket(`${wsBase}/v1/events`, protocols);
      socket.onopen = () => {
        if (!isCurrent()) {
          socket?.close();
          return;
        }
        reconnectAttempt = 0;
        notifyState(true);
        notifyReconnect();
      };
      socket.onmessage = (ev) => {
        if (!isCurrent()) return;
        try {
          notifyEvent(JSON.parse(String(ev.data)) as AgentEvent);
        } catch {
          // ignore malformed
        }
      };
      socket.onclose = () => {
        if (!isCurrent()) return;
        notifyState(false);
        scheduleReconnect();
      };
      socket.onerror = () => {
        if (!isCurrent()) return;
        notifyState(false);
      };
    } catch {
      if (isCurrent()) {
        notifyState(false);
        scheduleReconnect();
      }
    }
  };

  void connect();

  return {
    close: () => {
      closed = true;
      if (reconnectTimer) clearTimeout(reconnectTimer);
      subscription?.close();
      socket?.close();
    },
  };
}

function ensureEventConnection(): void {
  if (eventsSuspended || eventSubscribers.size === 0) return;
  const version = connectionConfigVersion();
  if (activeEventConnection?.version === version) return;
  closeActiveEvents();
  activeEventConnection = { close: createEventConnection(version).close, version };
}

export function connectEvents(
  onEvent: (e: AgentEvent) => void,
  onState: (connected: boolean) => void,
  onReconnect?: () => void
): EventConnection {
  const subscriber: EventSubscriber = { onEvent, onState, onReconnect };
  eventSubscribers.add(subscriber);
  ensureEventConnection();

  return {
    close: () => {
      eventSubscribers.delete(subscriber);
      if (eventSubscribers.size === 0) closeActiveEvents();
      onState(false);
    },
  };
}

// ---------------------------------------------------------------------------
// Autonomous task API

export interface TaskHistory {
  results: TaskResultWire[];
  errors: Array<{
    id: string;
    task_id: string;
    step_id?: string | null;
    message: string;
    timestamp: number;
    retryable?: boolean;
  }>;
}

export async function createTask(
  objective: string,
  model?: string,
  projectId?: string,
  start = true
): Promise<TaskWire> {
  return request<TaskWire>("/v1/tasks", {
    method: "POST",
    body: JSON.stringify({ objective, model, project_id: projectId, start }),
  });
}

export function listTasks(projectId?: string): Promise<TaskWire[] | null> {
  const query = projectId ? `?project_id=${encodeURIComponent(projectId)}` : "";
  return quiet(() => request<TaskWire[]>(`/v1/tasks${query}`));
}

export function getTask(id: string): Promise<TaskWire | null> {
  return quiet(() => request<TaskWire>(`/v1/tasks/${encodeURIComponent(id)}`));
}

export function getTaskPlan(id: string): Promise<TaskPlanWire | null> {
  return quiet(() => request<TaskPlanWire>(`/v1/tasks/${encodeURIComponent(id)}/plan`));
}

export function planTask(id: string): Promise<TaskWire> {
  return request<TaskWire>(`/v1/tasks/${encodeURIComponent(id)}/plan`, {
    method: "POST",
    body: JSON.stringify({}),
  });
}

export function getTaskEvents(id: string, limit = 200): Promise<TaskEventWire[] | null> {
  return quiet(() =>
    request<TaskEventWire[]>(`/v1/tasks/${encodeURIComponent(id)}/events?limit=${limit}`)
  );
}

export function getTaskHistory(id: string): Promise<TaskHistory | null> {
  return quiet(() => request<TaskHistory>(`/v1/tasks/${encodeURIComponent(id)}/history`));
}

async function taskAction(id: string, action: string): Promise<TaskWire> {
  return request<TaskWire>(`/v1/tasks/${encodeURIComponent(id)}/${action}`, {
    method: "POST",
    body: JSON.stringify({}),
  });
}

export function startTask(id: string): Promise<TaskWire> {
  return taskAction(id, "start");
}

export function pauseTask(id: string): Promise<TaskWire> {
  return taskAction(id, "pause");
}

export function resumeTask(id: string): Promise<TaskWire> {
  return taskAction(id, "resume");
}

export function cancelTask(id: string): Promise<TaskWire> {
  return taskAction(id, "cancel");
}

async function approvalAction(
  id: string,
  action: "approve" | "reject",
  note?: string
): Promise<TaskWire> {
  return request<TaskWire>(`/v1/tasks/approvals/${encodeURIComponent(id)}/${action}`, {
    method: "POST",
    body: JSON.stringify({ note }),
  });
}

export function approveTaskAction(id: string, note?: string): Promise<TaskWire> {
  return approvalAction(id, "approve", note);
}

export function rejectTaskAction(id: string, note?: string): Promise<TaskWire> {
  return approvalAction(id, "reject", note);
}

export function listPendingApprovals(): Promise<TaskApprovalWire[] | null> {
  return quiet(() => request<TaskApprovalWire[]>("/v1/tasks/approvals"));
}

export function getTaskPermissions(): Promise<TaskPermissions | null> {
  return quiet(() => request<TaskPermissions>("/v1/tasks/permissions"));
}

export async function updateTaskPermissions(
  decisions: Record<string, PermissionDecision>
): Promise<TaskPermissions> {
  return request<TaskPermissions>("/v1/tasks/permissions", {
    method: "PUT",
    body: JSON.stringify({ decisions }),
  });
}

export async function addTrustedDirectory(
  path: string
): Promise<{ path: string; settings: TaskPermissions }> {
  return request("/v1/tasks/permissions/trusted", {
    method: "POST",
    body: JSON.stringify({ path }),
  });
}

export async function removeTrustedDirectory(
  path: string
): Promise<{ removed: boolean; settings: TaskPermissions }> {
  return request("/v1/tasks/permissions/trusted", {
    method: "DELETE",
    body: JSON.stringify({ path }),
  });
}

// ---------------------------------------------------------------------------
// Intelligence core API (Phase 6)

export function getIntelligenceStatus(): Promise<IntelligenceStatus | null> {
  return quiet(() => request<IntelligenceStatus>("/v1/intelligence/status"));
}

export function getIntelligenceSettings(): Promise<IntelligenceConfig | null> {
  return quiet(() => request<IntelligenceConfig>("/v1/intelligence/settings"));
}

export function updateIntelligenceSettings(
  patch: IntelligenceSettingsPatch
): Promise<IntelligenceConfig> {
  return request<IntelligenceConfig>("/v1/intelligence/settings", {
    method: "PUT",
    body: JSON.stringify(patch),
  });
}

export function listDecisionRequests(outstanding = false, limit = 100): Promise<DecisionRequest[] | null> {
  const params = new URLSearchParams();
  if (outstanding) params.set("outstanding", "true");
  params.set("limit", String(limit));
  return quiet(() => request<DecisionRequest[]>(`/v1/intelligence/decisions?${params.toString()}`));
}

export function createDecisionRequest(input: DecisionInput): Promise<DecisionRequest> {
  return request<DecisionRequest>("/v1/intelligence/decisions", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function getDecisionRequest(id: string): Promise<DecisionRequest | null> {
  return quiet(() => request<DecisionRequest>(`/v1/intelligence/decisions/${encodeURIComponent(id)}`));
}

export function resolveDecisionRequest(
  id: string,
  resolution: ResolveDecisionRequest
): Promise<DecisionRequest> {
  return request<DecisionRequest>(`/v1/intelligence/decisions/${encodeURIComponent(id)}/resolve`, {
    method: "POST",
    body: JSON.stringify(resolution),
  });
}

export function listModelRoutes(): Promise<ModelRoute[] | null> {
  return quiet(() => request<ModelRoute[]>("/v1/intelligence/routing"));
}

export function getRoutingPreferences(): Promise<RoutingPreferences | null> {
  return quiet(() => request<RoutingPreferences>("/v1/intelligence/routing/preferences"));
}

export function updateRoutingPreferences(
  preferences: RoutingPreferences
): Promise<RoutingPreferences> {
  return request<RoutingPreferences>("/v1/intelligence/routing/preferences", {
    method: "PUT",
    body: JSON.stringify(preferences),
  });
}

export function selectModel(input: ModelSelectionRequest): Promise<ModelRoute> {
  return request<ModelRoute>("/v1/intelligence/routing/select", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function assembleContext(input: ContextAssemblyRequest): Promise<ContextAssembly> {
  return request<ContextAssembly>("/v1/intelligence/context", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function listDelegations(): Promise<Delegation[] | null> {
  return quiet(() => request<Delegation[]>("/v1/intelligence/agents"));
}

export function getDelegation(id: string): Promise<Delegation | null> {
  return quiet(() => request<Delegation>(`/v1/intelligence/agents/${encodeURIComponent(id)}`));
}

export function delegateAgent(input: DelegationRequest): Promise<Delegation> {
  return request<Delegation>("/v1/intelligence/agents/delegate", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function refreshDelegations(): Promise<Delegation[]> {
  return request<Delegation[]>("/v1/intelligence/agents/refresh", {
    method: "POST",
    body: JSON.stringify({}),
  });
}

export function listVerifications(taskId?: string, limit = 100): Promise<VerificationRecord[] | null> {
  const params = new URLSearchParams();
  if (taskId) params.set("task_id", taskId);
  params.set("limit", String(limit));
  return quiet(() => request<VerificationRecord[]>(`/v1/intelligence/verification?${params.toString()}`));
}

export function validateIntelligencePlan(input: PlanValidationRequest): Promise<PlanAssessment> {
  return request<PlanAssessment>("/v1/intelligence/verification/plan", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function recordVerification(input: RecordVerificationRequest): Promise<VerificationRecord> {
  return request<VerificationRecord>("/v1/intelligence/verification/record", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function listExperience(): Promise<ExperienceRecord[] | null> {
  return quiet(() => request<ExperienceRecord[]>("/v1/intelligence/experience"));
}

export function recordFeedback(input: FeedbackRequest): Promise<FeedbackResponse> {
  return request<FeedbackResponse>("/v1/intelligence/experience/feedback", {
    method: "POST",
    body: JSON.stringify(input),
  });
}