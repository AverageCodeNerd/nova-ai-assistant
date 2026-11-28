export const CAPABILITY_KEYS = [
  "background_operation",
  "scheduled_tasks",
  "file_monitoring",
  "git_monitoring",
  "autonomous_suggestions",
  "automatic_workflow_execution",
  "improvement_analysis",
  "notifications",
] as const;

export type CapabilityKey = (typeof CAPABILITY_KEYS)[number];
export type CapabilityMap = Record<CapabilityKey, boolean>;
export type OperatingMode = "on_demand" | "background" | "autonomous";

export const MODE_LABELS: Record<OperatingMode, string> = {
  on_demand: "On-demand",
  background: "Background",
  autonomous: "Autonomous",
};

export interface AutomationWire {
  mode: OperatingMode;
  mode_label: string;
  capabilities: Partial<CapabilityMap>;
  effective_capabilities: Partial<CapabilityMap>;
  paused: boolean;
  active_components: string[];
}

export interface AutomationView {
  mode: OperatingMode;
  modeLabel: string;
  capabilities: CapabilityMap;
  effectiveCapabilities: CapabilityMap;
  paused: boolean;
  activeComponents: string[];
  statusLabel: string;
}

export interface AutomationCapabilitiesWire {
  capabilities: Partial<CapabilityMap>;
  effective: Partial<CapabilityMap>;
}

export function normalizeCapabilityMap(value: Partial<CapabilityMap> | null | undefined): CapabilityMap {
  const result = {} as CapabilityMap;
  for (const key of CAPABILITY_KEYS) {
    result[key] = value?.[key] === true;
  }
  return result;
}

export function isOperatingMode(value: unknown): value is OperatingMode {
  return value === "on_demand" || value === "background" || value === "autonomous";
}

export function mapAutomationWire(value: AutomationWire): AutomationView {
  const mode = isOperatingMode(value.mode) ? value.mode : "on_demand";
  const paused = value.paused === true;
  const activeComponents = Array.isArray(value.active_components) ? value.active_components : [];
  return {
    mode,
    modeLabel: value.mode_label || MODE_LABELS[mode],
    capabilities: normalizeCapabilityMap(value.capabilities),
    effectiveCapabilities: normalizeCapabilityMap(value.effective_capabilities),
    paused,
    activeComponents,
    statusLabel: paused
      ? "Paused"
      : activeComponents.length === 0
        ? "Idle"
        : `${activeComponents.length} active`,
  };
}

export function isAutomationEventKind(kind: string): boolean {
  return kind === "automation" || kind.startsWith("automation.");
}

export function applyAutomationStatus(
  current: AutomationView | null,
  update: AutomationView
): AutomationView {
  if (!current) return update;
  return update;
}
