/**
 * File access in chat: turns the engine's tool events into the step list
 * shown inside a NOVA reply. Pure, so it can be tested without React.
 */
import type { ToolStep } from "@/types/chat";

const FILE_ACCESS_KEY = "nova.chat.fileAccess";

export function loadFileAccess(): boolean {
  try {
    return localStorage.getItem(FILE_ACCESS_KEY) === "1";
  } catch {
    return false;
  }
}

export function saveFileAccess(on: boolean): void {
  try {
    localStorage.setItem(FILE_ACCESS_KEY, on ? "1" : "0");
  } catch {
    // storage unavailable: the toggle just isn't remembered
  }
}

const TOOL_EVENTS = new Set(["tool_call", "approval_required", "approval_resolved", "tool_result"]);

export function isToolEvent(event: Record<string, unknown>): boolean {
  return TOOL_EVENTS.has(String(event.type));
}

/** Apply one engine event to a reply's steps and return the new list. */
export function applyToolEvent(steps: ToolStep[], event: Record<string, unknown>): ToolStep[] {
  const id = String(event.id ?? "");
  const update = (match: (s: ToolStep) => boolean, change: (s: ToolStep) => ToolStep) =>
    steps.map((s) => (match(s) ? change(s) : s));

  switch (event.type) {
    case "tool_call":
      return [
        ...steps,
        {
          id,
          tool: String(event.tool ?? ""),
          summary: String(event.summary ?? event.tool ?? "Working"),
          status: "running",
        },
      ];
    case "approval_required":
      return update(
        (s) => s.id === id,
        (s) => ({
          ...s,
          status: "waiting",
          approval: {
            approvalId: String(event.approval_id ?? ""),
            input: (event.input ?? {}) as Record<string, unknown>,
            paths: Array.isArray(event.paths) ? event.paths.map(String) : [],
            reason: String(event.reason ?? ""),
            reversible: Boolean(event.reversible),
          },
        })
      );
    case "approval_resolved": {
      const approvalId = String(event.approval_id ?? "");
      return update(
        (s) => s.approval?.approvalId === approvalId,
        (s) => ({ ...s, status: event.approved ? "running" : "declined", approval: undefined })
      );
    }
    case "tool_result":
      return update(
        (s) => s.id === id,
        (s) => ({
          ...s,
          status: s.status === "declined" ? "declined" : event.ok ? "done" : "error",
          error: event.ok || s.status === "declined" ? undefined : String(event.error ?? "Failed"),
          approval: undefined,
        })
      );
    default:
      return steps;
  }
}

/** Steps still waiting on the engine become stopped when the reply ends. */
export function settleSteps(steps: ToolStep[]): ToolStep[] {
  return steps.map((s) =>
    s.status === "running" || s.status === "waiting" ? { ...s, status: "stopped", approval: undefined } : s
  );
}

/** Text for the main line of an approval card's details. */
export function approvalDetails(step: ToolStep): { label: string; value: string }[] {
  const input = step.approval?.input ?? {};
  const text = (key: string) => (typeof input[key] === "string" ? (input[key] as string) : "");
  switch (step.tool) {
    case "create_file":
      return [
        { label: "File", value: text("path") },
        { label: "Content", value: text("content") },
      ];
    case "edit_file":
      return [
        { label: "File", value: text("path") },
        { label: "Replace", value: text("find") },
        { label: "With", value: text("replace") },
      ];
    case "move_file":
      return [
        { label: "From", value: text("from") },
        { label: "To", value: text("to") },
      ];
    case "delete_file":
      return [{ label: "File", value: text("path") }];
    default:
      return Object.keys(input).map((key) => ({ label: key, value: JSON.stringify(input[key]) }));
  }
}
