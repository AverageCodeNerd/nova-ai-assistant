/** Wire types for the Models page (`/v1/model-guide`). */

export type ModelUse = "chat" | "coding" | "reasoning" | "images" | "files";

export interface GpuWire {
  name: string;
  vendor: "nvidia" | "amd" | "intel" | "other";
  /** Null when the driver doesn't report it. */
  memory_bytes: number | null;
  integrated: boolean;
}

export interface HardwareWire {
  cpu: string | null;
  ram_bytes: number | null;
  unified_memory: boolean;
  gpus: GpuWire[];
}

export interface GuideModelWire {
  id: string;
  name: string;
  maker: string;
  about: string;
  uses: ModelUse[];
  size_bytes: number;
  moe: boolean;
  requires: string | null;
  /** Groups the sizes of one model. */
  family: string;
  family_name: string;
  /** Chosen by hand; only these are suggested. */
  pick: boolean;
  /** Last change in Ollama's library, as "2026-12". */
  updated: string | null;
  installed_as: string | null;
  needs_ollama_update: boolean;
}

export interface ModelDownloadWire {
  model: string;
  status: "downloading" | "finishing" | "done" | "failed" | "cancelled";
  completed_bytes: number;
  total_bytes: number;
  error: string | null;
}

export interface ModelGuideWire {
  hardware: HardwareWire;
  disk_free_bytes: number | null;
  ollama: { available: boolean; version: string | null };
  models: GuideModelWire[];
  downloads: ModelDownloadWire[];
}
