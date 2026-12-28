/** Wire types for optional cloud model providers (`/v1/providers`). */

export type ProviderKind = "anthropic" | "openai" | "openrouter" | "openai_compatible";

export interface ProviderWire {
  id: string;
  kind: ProviderKind;
  label: string;
  enabled: boolean;
  built_in: boolean;
  base_url: string;
  max_tokens: number | null;
  /** True when an API key is stored. The key itself is never returned. */
  key_set: boolean;
  /** Last characters of the stored key, e.g. "…a1b2". */
  key_hint: string | null;
  /** False when a key is required but missing. */
  ready: boolean;
  /** Enabled and usable for chats right now. */
  active: boolean;
  error: string | null;
}

export interface ProvidersStatusWire {
  cloud_models_allowed: boolean;
  cloud_memory_allowed: boolean;
  providers: ProviderWire[];
}

export interface ProviderUpdatePayload {
  enabled?: boolean;
  label?: string;
  base_url?: string;
  max_tokens?: number;
  /** Write-only. */
  api_key?: string;
}

export interface ProviderTestWire {
  ok: boolean;
  model_count: number;
  error: string | null;
}

/** `GET /v1/models?scope=all` entry. Cloud model names carry a provider prefix. */
export interface ListedModelWire {
  name: string;
  size?: number;
  details?: { family?: string; parameter_size?: string; quantization_level?: string } | null;
  capabilities?: string[];
  provider: string;
  location: "local" | "cloud";
}
