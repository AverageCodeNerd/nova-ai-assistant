import type { GuideModelWire, HardwareWire, ModelUse } from "../types/modelGuide.ts";

// How well a model fits this computer. These are estimates from the model's
// size; docs/design/model-guide.md has the measurements behind the numbers.

const GIB = 1024 ** 3;
/** Memory left for the system and other apps when a model uses normal RAM. */
const RAM_RESERVE = 4 * GIB;

export type Fit = "great" | "tight" | "slow" | "too_big" | "unknown";

export const FIT_LABELS: Record<Fit, string> = {
  great: "Runs great",
  tight: "Tight fit",
  slow: "Slow",
  too_big: "Too big",
  unknown: "Not rated",
};

export const USE_LABELS: Record<ModelUse, string> = {
  chat: "Chat",
  coding: "Coding",
  reasoning: "Reasoning",
  images: "Reads images",
  files: "Works with files",
};

const FIT_ORDER: Record<Fit, number> = { great: 0, tight: 1, slow: 2, too_big: 3, unknown: 4 };

export interface MemoryBudget {
  /** Memory the graphics card can use, 0 without a usable card. */
  gpu: number;
  /** Normal RAM a model could use on top of that. */
  ram: number | null;
}

/** Estimated memory in use during a normal-length chat. */
export function memoryNeeded(sizeBytes: number): number {
  return sizeBytes * 1.05 + 0.5e9;
}

/** Cards of one brand can share a model; built-in graphics are not counted. */
export function detectedGpuBytes(hardware: HardwareWire): number {
  if (hardware.unified_memory) {
    // macOS lets the graphics chip use about 2/3 of memory, 3/4 on larger Macs.
    const ram = hardware.ram_bytes ?? 0;
    return ram * (ram > 36 * GIB ? 0.75 : 0.66);
  }
  const byVendor = new Map<string, number>();
  for (const gpu of hardware.gpus) {
    if (gpu.integrated || !gpu.memory_bytes) continue;
    byVendor.set(gpu.vendor, (byVendor.get(gpu.vendor) ?? 0) + gpu.memory_bytes);
  }
  return Math.max(0, ...byVendor.values());
}

/** A real graphics card is present, but its memory size could not be read. */
export function gpuMemoryUnknown(hardware: HardwareWire): boolean {
  return detectedGpuBytes(hardware) === 0 && hardware.gpus.some((g) => !g.integrated && !g.memory_bytes);
}

export function memoryBudget(hardware: HardwareWire, gpuOverrideGb: number | null): MemoryBudget {
  const gpu = gpuOverrideGb === null ? detectedGpuBytes(hardware) : gpuOverrideGb * GIB;
  if (hardware.ram_bytes === null) return { gpu, ram: null };
  const free = Math.max(0, hardware.ram_bytes - RAM_RESERVE);
  // On Apple silicon both numbers describe the same memory.
  return { gpu, ram: hardware.unified_memory ? Math.max(0, free - gpu) : free };
}

export function rateFit(sizeBytes: number, budget: MemoryBudget): Fit {
  const needed = memoryNeeded(sizeBytes);
  if (needed <= budget.gpu * 0.8) return "great";
  if (needed <= budget.gpu * 0.97) return "tight";
  if (budget.ram === null) return "unknown";
  return needed <= budget.gpu + budget.ram ? "slow" : "too_big";
}

export function fitReason(fit: Fit, moe: boolean, budget: MemoryBudget): string {
  switch (fit) {
    case "great":
      return "Fits on your graphics card with room to spare.";
    case "tight":
      return "Just fits on your graphics card. Long chats may slow it down.";
    case "slow":
      if (budget.gpu === 0) return "Runs on your processor, so replies come slowly.";
      return moe
        ? "Partly runs from normal RAM, but this type copes better with that than most."
        : "Partly runs from normal RAM, so replies come slowly.";
    case "too_big":
      return "Needs more memory than this computer has.";
    case "unknown":
      return "NOVA couldn't read how much memory this computer has.";
  }
}

export interface RatedModel {
  model: GuideModelWire;
  fit: Fit;
}

/** Best fit first. Within a rating, the list's own order (most capable first) is kept. */
export function rateModels(models: GuideModelWire[], budget: MemoryBudget, use: ModelUse | null): RatedModel[] {
  return models
    .filter((model) => use === null || model.uses.includes(use))
    .map((model) => ({ model, fit: rateFit(model.size_bytes, budget) }))
    .sort((a, b) => FIT_ORDER[a.fit] - FIT_ORDER[b.fit]);
}

/**
 * The most capable hand-picked model that runs well. If everything would be slow, the
 * smallest one, because it is the least slow.
 */
export function suggestedModel(rated: RatedModel[]): string | null {
  const usable = rated.filter((r) => r.model.pick && !r.model.needs_ollama_update);
  const good = usable.find((r) => r.fit === "great") ?? usable.find((r) => r.fit === "tight");
  if (good) return good.model.id;
  const slow = usable.filter((r) => r.fit === "slow");
  if (slow.length === 0) return null;
  return slow.reduce((a, b) => (b.model.size_bytes < a.model.size_bytes ? b : a)).model.id;
}

export type Shelf = "all" | "picks" | "fits" | "installed";

export const SHELF_LABELS: Record<Shelf, string> = {
  all: "All models",
  picks: "NOVA's picks",
  fits: "Runs well here",
  installed: "Installed",
};

/** Every word has to appear somewhere in the model's name, maker or description. */
export function filterModels(rated: RatedModel[], shelf: Shelf, search: string): RatedModel[] {
  const words = search.toLowerCase().split(/\s+/).filter(Boolean);
  return rated.filter(({ model, fit }) => {
    if (shelf === "picks" && !model.pick) return false;
    if (shelf === "fits" && fit !== "great" && fit !== "tight") return false;
    if (shelf === "installed" && !model.installed_as) return false;
    const text = `${model.name} ${model.family_name} ${model.id} ${model.maker} ${model.about}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
}

export interface ModelFamily {
  id: string;
  /** Smallest first. */
  sizes: RatedModel[];
  /** The size to show until the user picks one. */
  best: RatedModel;
}

/**
 * One entry per family, keeping the order of the rated list. The best size is
 * the largest that runs well, or the smallest when none does.
 */
export function groupFamilies(rated: RatedModel[]): ModelFamily[] {
  const families = new Map<string, RatedModel[]>();
  for (const entry of rated) {
    const sizes = families.get(entry.model.family);
    if (sizes) sizes.push(entry);
    else families.set(entry.model.family, [entry]);
  }
  return [...families].map(([id, entries]) => {
    const sizes = [...entries].sort((a, b) => a.model.size_bytes - b.model.size_bytes);
    // The rated list is sorted, so the first entry has the best rating.
    const top = sizes.filter((s) => s.fit === entries[0].fit);
    const runsWell = entries[0].fit === "great" || entries[0].fit === "tight";
    return { id, sizes, best: runsWell ? top[top.length - 1] : top[0] };
  });
}

/** "2026-12" as "Dec 2026". */
export function formatMonth(month: string): string {
  return new Date(`${month}-01T00:00:00Z`).toLocaleDateString("en", {
    month: "short",
    year: "numeric",
    timeZone: "UTC",
  });
}

/** Download sizes use decimal GB, as Ollama and disks do. */
export function formatDiskGb(bytes: number): string {
  const gb = bytes / 1e9;
  return `${gb < 10 ? gb.toFixed(1) : Math.round(gb)} GB`;
}

/** Memory uses binary GB, the way graphics cards and RAM are sold. */
export function formatMemoryGb(bytes: number): string {
  const gb = bytes / GIB;
  return `${gb < 10 ? gb.toFixed(1).replace(/\.0$/, "") : Math.round(gb)} GB`;
}

/** Parse the "my card has … GB" box. Null when it isn't a sensible number. */
export function parseGpuGb(text: string): number | null {
  const value = Number(text.trim().replace(",", "."));
  return text.trim() !== "" && Number.isFinite(value) && value >= 0 && value <= 1024 ? value : null;
}
