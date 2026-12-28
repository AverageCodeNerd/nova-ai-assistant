import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Cloud, Cpu, Download, HardDrive, MemoryStick, MessageSquare, Microchip, X } from "lucide-react";
import { useAgent } from "@/state/AgentContext";
import { useApp } from "@/state/AppContext";
import { Badge, type BadgeTone } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import { Card } from "@/components/ui/Card";
import { ProgressBar } from "@/components/ui/ProgressBar";
import {
  cancelModelDownload,
  getModelDownloads,
  getModelGuide,
  startModelDownload,
} from "@/services/agentService";
import {
  detectedGpuBytes,
  FIT_LABELS,
  fitReason,
  formatDiskGb,
  formatMemoryGb,
  gpuMemoryUnknown,
  memoryBudget,
  memoryNeeded,
  parseGpuGb,
  rateModels,
  suggestedModel,
  USE_LABELS,
  type Fit,
} from "@/services/modelGuide";
import type { GuideModelWire, ModelDownloadWire, ModelGuideWire, ModelUse } from "@/types/modelGuide";
import "./ModelsPage.css";

const GPU_KEY = "nova.modelGuide.gpuGb";
const USES = Object.keys(USE_LABELS) as ModelUse[];
const FIT_TONES: Record<Fit, BadgeTone> = {
  great: "success",
  tight: "accent",
  slow: "warning",
  too_big: "error",
  unknown: "neutral",
};

function loadGpuOverride(): number | null {
  try {
    return parseGpuGb(localStorage.getItem(GPU_KEY) ?? "");
  } catch {
    return null;
  }
}

function saveGpuOverride(value: number | null) {
  try {
    if (value === null) localStorage.removeItem(GPU_KEY);
    else localStorage.setItem(GPU_KEY, String(value));
  } catch {
    // Storage is unavailable: the value lasts until the page closes.
  }
}

const isRunning = (d?: ModelDownloadWire) => d?.status === "downloading" || d?.status === "finishing";
const message = (e: unknown) => (e instanceof Error ? e.message : "The engine did not answer.");

export function ModelsPage() {
  const { connected } = useAgent();
  const { setSection, setChatModel } = useApp();
  const [guide, setGuide] = useState<ModelGuideWire | null>(null);
  const [downloads, setDownloads] = useState<ModelDownloadWire[]>([]);
  const [loadError, setLoadError] = useState("");
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [use, setUse] = useState<ModelUse | null>(null);
  const [gpuOverride, setGpuOverride] = useState(loadGpuOverride);
  const mounted = useRef(true);

  const load = useCallback(async () => {
    try {
      const next = await getModelGuide();
      if (!mounted.current) return;
      setGuide(next);
      setDownloads(next.downloads);
      setLoadError("");
    } catch (e) {
      if (mounted.current) setLoadError(message(e));
    }
  }, []);

  useEffect(() => {
    mounted.current = true;
    if (connected) void load();
    return () => {
      mounted.current = false;
    };
  }, [connected, load]);

  // The engine does the downloading; this only follows along.
  const running = downloads.some(isRunning);
  useEffect(() => {
    if (!running || !connected) return;
    const timer = setInterval(async () => {
      try {
        const next = await getModelDownloads();
        if (!mounted.current) return;
        setDownloads(next);
        // Something ended: refresh what is installed and the free disk space.
        if (next.filter(isRunning).length < downloads.filter(isRunning).length) void load();
      } catch {
        // Try again at the next tick.
      }
    }, 1000);
    return () => clearInterval(timer);
  }, [running, connected, downloads, load]);

  const budget = useMemo(() => (guide ? memoryBudget(guide.hardware, gpuOverride) : null), [guide, gpuOverride]);
  const rated = useMemo(() => (guide && budget ? rateModels(guide.models, budget, use) : []), [guide, budget, use]);
  const suggested = useMemo(() => suggestedModel(rated), [rated]);

  const act = async (id: string, action: () => Promise<void>) => {
    setErrors(({ [id]: _, ...rest }) => rest);
    try {
      await action();
      const next = await getModelDownloads();
      if (mounted.current) setDownloads(next);
    } catch (e) {
      if (mounted.current) setErrors((prev) => ({ ...prev, [id]: message(e) }));
    }
  };

  if (!guide || !budget) {
    return (
      <div className="models-page">
        <p className="models-empty" role="status">
          {!connected
            ? "Start the NOVA engine to see which models your computer can run."
            : loadError
              ? `The model list could not be loaded: ${loadError}`
              : "Checking your computer…"}
        </p>
        {connected && loadError && (
          <Button size="sm" onClick={() => void load()}>
            Try again
          </Button>
        )}
      </div>
    );
  }

  return (
    <div className="models-page">
      <ComputerSummary
        guide={guide}
        gpuOverride={gpuOverride}
        onGpuOverride={(value) => {
          setGpuOverride(value);
          saveGpuOverride(value);
        }}
      />

      {!guide.ollama.available && (
        <p className="models-notice" role="status">
          Ollama isn't running, so NOVA can't download models or see which ones you have. Start Ollama, then{" "}
          <button className="models-link" onClick={() => void load()}>
            check again
          </button>
          .
        </p>
      )}

      <div className="models-filters" role="group" aria-label="Filter by use">
        <button className="models-filter" aria-pressed={use === null} onClick={() => setUse(null)}>
          All
        </button>
        {USES.map((u) => (
          <button key={u} className="models-filter" aria-pressed={use === u} onClick={() => setUse(u)}>
            {USE_LABELS[u]}
          </button>
        ))}
      </div>

      <div className="models-grid">
        {rated.map(({ model, fit }) => (
          <ModelCard
            key={model.id}
            model={model}
            fit={fit}
            reason={fitReason(fit, model.moe, budget)}
            suggested={model.id === suggested}
            download={downloads.find((d) => d.model === model.id)}
            error={errors[model.id]}
            ollamaAvailable={guide.ollama.available}
            onDownload={() => void act(model.id, () => startModelDownload(model.id))}
            onCancel={() => void act(model.id, () => cancelModelDownload(model.id))}
            onChat={(name) => {
              setChatModel(name);
              setSection("chat");
            }}
          />
        ))}
      </div>

      <section className="models-cloud">
        <Cloud size={16} aria-hidden />
        <div>
          <h2 className="models-cloud-title">Cloud models</h2>
          <p>
            Claude, ChatGPT and the models on OpenRouter run on any computer because the work happens on the provider's
            servers. You need your own API key, the provider charges for use, and your messages are sent to them.
          </p>
        </div>
        <Button size="sm" onClick={() => setSection("settings")}>
          Open Settings
        </Button>
      </section>

      <p className="models-footnote">
        Ratings are estimates based on each model's size and a normal-length chat. Other open apps and long chats use
        memory too. The list comes with NOVA and is updated in new versions.
      </p>
    </div>
  );
}

function ComputerSummary({
  guide,
  gpuOverride,
  onGpuOverride,
}: {
  guide: ModelGuideWire;
  gpuOverride: number | null;
  onGpuOverride: (value: number | null) => void;
}) {
  const { hardware, disk_free_bytes } = guide;
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState("");
  const parsed = parseGpuGb(text);
  const gpuBytes = detectedGpuBytes(hardware);
  const cards = hardware.gpus.filter((g) => !g.integrated);

  let gpuValue: string;
  if (gpuOverride !== null) gpuValue = `${gpuOverride} GB (set by you)`;
  else if (hardware.unified_memory) gpuValue = "Built in, shares your memory";
  else if (gpuBytes > 0) gpuValue = `${formatMemoryGb(gpuBytes)} graphics memory`;
  else if (gpuMemoryUnknown(hardware)) gpuValue = "Memory size unknown";
  else gpuValue = "No separate graphics card found";

  return (
    <section className="models-computer" aria-label="Your computer">
      <div className="models-spec">
        <Microchip size={16} aria-hidden />
        <div>
          <div className="models-spec-label">{cards.map((g) => g.name).join(" + ") || "Graphics"}</div>
          <div className="models-spec-value">
            {gpuValue}{" "}
            {!editing && (
              <button
                className="models-link"
                onClick={() => {
                  setText(gpuOverride === null ? "" : String(gpuOverride));
                  setEditing(true);
                }}
              >
                Change
              </button>
            )}
          </div>
          {editing && (
            <form
              className="models-gpu-form"
              onSubmit={(e) => {
                e.preventDefault();
                if (parsed === null) return;
                onGpuOverride(parsed);
                setEditing(false);
              }}
            >
              <input
                autoFocus
                className="models-gpu-input"
                inputMode="decimal"
                aria-label="Graphics memory in GB"
                placeholder="GB"
                value={text}
                onChange={(e) => setText(e.target.value)}
              />
              <Button size="sm" type="submit" disabled={parsed === null}>
                Save
              </Button>
              <Button
                size="sm"
                variant="ghost"
                type="button"
                onClick={() => {
                  onGpuOverride(null);
                  setEditing(false);
                }}
              >
                Detect
              </Button>
            </form>
          )}
        </div>
      </div>
      <Spec icon={<MemoryStick size={16} aria-hidden />} label="Memory">
        {hardware.ram_bytes === null ? "Unknown" : `${formatMemoryGb(hardware.ram_bytes)} RAM`}
      </Spec>
      <Spec icon={<Cpu size={16} aria-hidden />} label="Processor">
        {hardware.cpu ?? "Unknown"}
      </Spec>
      <Spec icon={<HardDrive size={16} aria-hidden />} label="Disk">
        {disk_free_bytes === null ? "Unknown" : `${formatDiskGb(disk_free_bytes)} free`}
      </Spec>
    </section>
  );
}

function Spec({ icon, label, children }: { icon: React.ReactNode; label: string; children: React.ReactNode }) {
  return (
    <div className="models-spec">
      {icon}
      <div>
        <div className="models-spec-label">{label}</div>
        <div className="models-spec-value">{children}</div>
      </div>
    </div>
  );
}

function ModelCard({
  model,
  fit,
  reason,
  suggested,
  download,
  error,
  ollamaAvailable,
  onDownload,
  onCancel,
  onChat,
}: {
  model: GuideModelWire;
  fit: Fit;
  reason: string;
  suggested: boolean;
  download?: ModelDownloadWire;
  error?: string;
  ollamaAvailable: boolean;
  onDownload: () => void;
  onCancel: () => void;
  onChat: (name: string) => void;
}) {
  const running = isRunning(download);
  const problem = error ?? (download?.status === "failed" ? download.error : null);
  const percent = download && download.total_bytes > 0 ? (download.completed_bytes / download.total_bytes) * 100 : 0;

  return (
    <Card selected={suggested} className="model-card">
      <div className="model-card-head">
        <h2 className="model-card-name">{model.name}</h2>
        <Badge tone={FIT_TONES[fit]}>{FIT_LABELS[fit]}</Badge>
      </div>
      <div className="model-card-maker">
        {model.maker}
        {suggested && <Badge tone="accent">Suggested for your PC</Badge>}
        {model.installed_as && <Badge>Installed</Badge>}
      </div>
      <p className="model-card-about">{model.about}</p>
      <ul className="model-card-uses" aria-label="Good for">
        {model.uses.map((u) => (
          <li key={u}>{USE_LABELS[u]}</li>
        ))}
      </ul>
      <dl className="model-card-facts">
        <div>
          <dt>Download</dt>
          <dd>{formatDiskGb(model.size_bytes)}</dd>
        </div>
        <div>
          <dt>Memory needed</dt>
          <dd>about {formatMemoryGb(memoryNeeded(model.size_bytes))}</dd>
        </div>
      </dl>
      <p className="model-card-reason">{reason}</p>

      <div className="model-card-actions">
        {running && download ? (
          <>
            <div className="model-card-progress">
              <ProgressBar value={percent} />
              <span>
                {download.status === "finishing"
                  ? "Checking the files…"
                  : `${formatDiskGb(download.completed_bytes)} of ${formatDiskGb(download.total_bytes)}`}
              </span>
            </div>
            <Button size="sm" variant="ghost" icon={<X />} onClick={onCancel} aria-label={`Cancel ${model.name}`}>
              Cancel
            </Button>
          </>
        ) : model.installed_as ? (
          <Button
            size="sm"
            icon={<MessageSquare />}
            onClick={() => onChat(model.installed_as!)}
            aria-label={`Chat with ${model.name}`}
          >
            Chat
          </Button>
        ) : fit === "too_big" ? null : model.needs_ollama_update ? (
          <span className="model-card-note">Update Ollama to {model.requires} or newer to use this model.</span>
        ) : (
          <Button
            size="sm"
            variant={suggested ? "primary" : "secondary"}
            icon={<Download />}
            disabled={!ollamaAvailable}
            onClick={onDownload}
            aria-label={`Download ${model.name}`}
          >
            {download?.status === "cancelled" || download?.status === "failed" ? "Continue download" : "Download"}
          </Button>
        )}
      </div>
      {problem && (
        <p className="model-card-error" role="alert">
          {problem}
        </p>
      )}
    </Card>
  );
}
