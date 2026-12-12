export interface PrivacyCategoryWire {
  id: string;
  label: string;
  description: string;
  external: boolean;
  enabled: boolean;
  effective: boolean;
}

export interface PrivacyStatusWire {
  setup_complete: boolean;
  categories: PrivacyCategoryWire[];
}

export interface ConsentChoicesPayload {
  local_memory: boolean;
  improvement_analysis: boolean;
  external_bug_reports: boolean;
  external_usage_analytics: boolean;
  external_model_feedback: boolean;
  external_improvement_sharing: boolean;
  /** Allow chats with cloud models the user sets up (Settings → Cloud providers). */
  cloud_models: boolean;
  /** Allow relevant memories to be sent along with cloud chats. */
  cloud_memory_context: boolean;
}

export function isPrivacyEventKind(kind: string): boolean {
  return kind === "privacy" || kind.startsWith("privacy.");
}

export function defaultConsentChoices(): ConsentChoicesPayload {
  return {
    local_memory: false,
    improvement_analysis: false,
    external_bug_reports: false,
    external_usage_analytics: false,
    external_model_feedback: false,
    external_improvement_sharing: false,
    cloud_models: false,
    cloud_memory_context: false,
  };
}

export function choicesFromStatus(status: PrivacyStatusWire): ConsentChoicesPayload {
  const choices = defaultConsentChoices();
  for (const category of status.categories) {
    if (category.id in choices) {
      (choices as unknown as Record<string, boolean>)[category.id] = category.enabled;
    }
  }
  return choices;
}

export function enabledConsentCount(status: PrivacyStatusWire | null): number {
  if (!status?.setup_complete) return 0;
  return status.categories.filter((category) => category.effective).length;
}
