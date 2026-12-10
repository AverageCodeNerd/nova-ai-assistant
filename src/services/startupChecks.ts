// Types and decisions for the desktop launch checklist. Kept free of React
// and Tauri imports so it can be unit-tested under plain Node.

export type CheckStatus = "ok" | "warning" | "error";

export interface StartupCheck {
  id: string;
  label: string;
  status: CheckStatus;
  detail: string;
  hint?: string;
}

export interface StartupReport {
  overall: CheckStatus;
  checks: StartupCheck[];
}

/** Result of the native engine start (Tauri `nova_engine_startup`). */
export type EngineStartup =
  | { status: "running" }
  | { status: "failed"; message: string; config_path?: string | null };

const STATUSES: readonly CheckStatus[] = ["ok", "warning", "error"];

function isStatus(value: unknown): value is CheckStatus {
  return typeof value === "string" && (STATUSES as readonly string[]).includes(value);
}

/** Parse `/v1/startup/checks`; returns null for anything malformed. */
export function parseStartupReport(body: string): StartupReport | null {
  let raw: unknown;
  try {
    raw = JSON.parse(body);
  } catch {
    return null;
  }
  if (!raw || typeof raw !== "object") return null;
  const record = raw as Record<string, unknown>;
  if (!isStatus(record.overall) || !Array.isArray(record.checks)) return null;
  const checks: StartupCheck[] = [];
  for (const item of record.checks) {
    if (!item || typeof item !== "object") return null;
    const check = item as Record<string, unknown>;
    if (
      typeof check.id !== "string" ||
      typeof check.label !== "string" ||
      !isStatus(check.status) ||
      typeof check.detail !== "string"
    ) {
      return null;
    }
    checks.push({
      id: check.id,
      label: check.label,
      status: check.status,
      detail: check.detail,
      ...(typeof check.hint === "string" ? { hint: check.hint } : {}),
    });
  }
  return { overall: record.overall, checks };
}

/**
 * What the launch screen should do with a report: go straight into the app
 * when everything is fine, otherwise stay and let the user review.
 */
export function startupDecision(report: StartupReport): "continue" | "review" {
  return report.overall === "ok" ? "continue" : "review";
}

/** Short headline for the checklist screen. */
export function startupHeadline(report: StartupReport): string {
  const problems = report.checks.filter((check) => check.status !== "ok").length;
  if (report.overall === "ok") return "Everything is ready";
  if (report.overall === "error") {
    return problems === 1 ? "1 problem needs attention" : `${problems} problems need attention`;
  }
  return problems === 1 ? "Ready, with 1 warning" : `Ready, with ${problems} warnings`;
}
