import { useState, useEffect } from "react";
import { useAgent } from "@/state/AgentContext";
import { useAutomation } from "@/state/AutomationContext";
import {
  CAPABILITY_KEYS,
  MODE_LABELS,
  type CapabilityKey,
  type OperatingMode,
} from "@/types/automation";
import {
  getOllamaStatus,
  listModels,
  getMemoryConfig,
  getMemoryStatus,
  updateMemoryConfig,
  pickMemoryDirectory,
  type MemorySettings,
  type MemoryStatus,
  type OllamaModel,
  type OllamaStatus,
} from "@/services/agentService";
import { selectDefaultModel } from "@/services/modelSelection";
import { DesktopIntegrationError } from "@/services/desktopIntegration";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import { Select } from "@/components/ui/Select";
import { Badge } from "@/components/ui/Badge";
import { Toggle } from "@/components/ui/Toggle";
import { Activity, CalendarClock, Cloud, Cpu, Download, FolderOpen, MessageSquare, Network, Radar, Shield, ShieldCheck, Sparkles, Palette, Sliders } from "lucide-react";
import { SchedulerSection } from "@/pages/Settings/SchedulerSection";
import { MonitorSection } from "@/pages/Settings/MonitorSection";
import { PrivacySection } from "@/pages/Settings/PrivacySection";
import { ProvidersSection } from "@/pages/Settings/ProvidersSection";
import { ChatsSection } from "@/pages/Settings/ChatsSection";
import { FilesSection } from "@/pages/Settings/FilesSection";
import { UpdatesSection } from "@/pages/Settings/UpdatesSection";
import { ImprovementSection } from "@/pages/Settings/ImprovementSection";
import { IntelligenceSection } from "@/pages/Settings/IntelligenceSection";
import { DeploymentSection } from "@/pages/Settings/DeploymentSection";
import { AppearanceSection } from "@/pages/Settings/AppearanceSection";
import "./SettingsPage.css";

const CAPABILITY_LABELS: Record<CapabilityKey, { label: string; desc: string }> = {
  background_operation: {
    label: "Background operation",
    desc: "Keep the agent running independently of the desktop window.",
  },
  scheduled_tasks: {
    label: "Scheduled tasks",
    desc: "Allow persistent schedules to enter the task executor.",
  },
  file_monitoring: {
    label: "File monitoring",
    desc: "React only in explicitly configured directories.",
  },
  git_monitoring: {
    label: "Git monitoring",
    desc: "Watch explicitly configured repositories for changes.",
  },
  autonomous_suggestions: {
    label: "Autonomous suggestions",
    desc: "Propose tasks from observed opportunities; never execute without policy checks.",
  },
  automatic_workflow_execution: {
    label: "Automatic workflow execution",
    desc: "Run only previously authorized workflows inside configured boundaries.",
  },
  improvement_analysis: {
    label: "Improvement analysis",
    desc: "Analyze local operational metrics and propose safe improvements.",
  },
  notifications: {
    label: "Notifications",
    desc: "Show local notifications for task and automation events.",
  },
};

export function SettingsPage() {
  const { connected } = useAgent();
  const {
    status: automation,
    setMode: setAutomationModeSetting,
    setCapability: setAutomationCapabilitySetting,
    pause: pauseAutomation,
    resume: resumeAutomation,
  } = useAutomation();
  const [primaryModel, setPrimaryModel] = useState("");
  const [autoRouting, setAutoRouting] = useState(true);
  const [ollamaStatus, setOllamaStatus] = useState<OllamaStatus | null>(null);
  const [models, setModels] = useState<OllamaModel[]>([]);
  const [memoryConfig, setMemoryConfig] = useState<MemorySettings | null>(null);
  const [memoryStatus, setMemoryStatus] = useState<MemoryStatus | null>(null);
  const [memoryDir, setMemoryDir] = useState("~/.nova/memory");
  const [embeddingModel, setEmbeddingModel] = useState("nomic-embed-text");
  const [autoMemory, setAutoMemory] = useState(true);
  const [shortTermHours, setShortTermHours] = useState("24");
  const [backupRetention, setBackupRetention] = useState("10");
  const [memorySaving, setMemorySaving] = useState(false);
  const [memoryError, setMemoryError] = useState("");
  const [permissions, setPermissions] = useState({
    fileWrite: true,
    network: false,
    shell: false,
  });
  const [agentName, setAgentName] = useState("NOVA");
  const [maxTokens, setMaxTokens] = useState("4096");
  const [activeNav, setActiveNav] = useState("Models");

  useEffect(() => {
    if (!connected) {
      setOllamaStatus(null);
      setModels([]);
      setMemoryStatus(null);
      return;
    }
    let cancelled = false;
    const load = async () => {
      const [status, installed, config, memory] = await Promise.all([
        getOllamaStatus(),
        listModels(),
        getMemoryConfig(),
        getMemoryStatus(),
      ]);
      if (cancelled) return;
      setOllamaStatus(status);
      const list = installed ?? [];
      setModels(list);
      setPrimaryModel((current) => selectDefaultModel(list, current) ?? "");
      if (config) {
        setMemoryConfig(config);
        setMemoryDir(config.directory);
        setEmbeddingModel(config.embedding_model);
        setAutoMemory(config.auto_memory);
        setShortTermHours(String(config.short_term_hours));
        setBackupRetention(String(config.backup_retention));
      }
      setMemoryStatus(memory);
    };
    void load();
    const interval = setInterval(() => void load(), 10000);
    return () => { cancelled = true; clearInterval(interval); };
  }, [connected]);

  const scrollTo = (id: string, label: string) => {
    setActiveNav(label);
    document.getElementById(id)?.scrollIntoView({ behavior: "smooth", block: "start" });
  };

  const browseMemoryDir = async () => {
    try {
      const picked = await pickMemoryDirectory();
      if (picked) setMemoryDir(picked);
    } catch (error) {
      if (error instanceof DesktopIntegrationError) {
        setMemoryError(`${error.kind}: ${error.message}`);
      } else {
        setMemoryError(
          error instanceof Error ? error.message : "The native folder picker failed.",
        );
      }
    }
  };

  const saveMemory = async () => {
    const directory = memoryDir.trim();
    if (!directory) {
      setMemoryError("Choose a memory directory.");
      return;
    }
    if (directory.includes("..")) {
      setMemoryError("Parent traversal ('..') is not allowed in the memory directory.");
      return;
    }
    const hours = Number(shortTermHours);
    const retention = Number(backupRetention);
    if (!Number.isInteger(hours) || hours < 1 || !Number.isInteger(retention) || retention < 1) {
      setMemoryError("Short-term hours and backup retention must be positive whole numbers.");
      return;
    }
    if (!window.confirm(`NOVA will create and initialize this local directory if needed:\n\n${directory}\n\nContinue?`)) {
      return;
    }
    setMemorySaving(true);
    setMemoryError("");
    const result = await updateMemoryConfig({
      directory,
      embedding_model: embeddingModel.trim() || "nomic-embed-text",
      auto_memory: autoMemory,
      short_term_hours: hours,
      backup_retention: retention,
    });
    setMemorySaving(false);
    if (result.error || !result.settings) {
      setMemoryError(result.error ?? "Could not update memory settings.");
      return;
    }
    setMemoryConfig(result.settings);
    setMemoryStatus(await getMemoryStatus());
  };

  const storageText = !connected
    ? "Agent unavailable"
    : memoryStatus
      ? `${memoryStatus.database_ok ? "SQLite ready" : "SQLite unavailable"} · ${memoryStatus.markdown_ok ? "Markdown ready" : "Markdown unavailable"} · ${memoryStatus.memory_count} stored · ${memoryStatus.pending_count} pending`
      : "Checking…";

  return (
    <div className="settings-page">
      <div className="settings-nav">
        <SettingsNavItem icon={<Network size={14} />} label="Deployment" active={activeNav === "Deployment"} onClick={() => scrollTo("sec-deployment", "Deployment")} />
        <SettingsNavItem icon={<Cpu size={14} />} label="Models" active={activeNav === "Models"} onClick={() => scrollTo("sec-models", "Models")} />
        <SettingsNavItem icon={<Cloud size={14} />} label="Cloud providers" active={activeNav === "Cloud providers"} onClick={() => scrollTo("sec-providers", "Cloud providers")} />
        <SettingsNavItem icon={<MessageSquare size={14} />} label="Chats" active={activeNav === "Chats"} onClick={() => scrollTo("sec-chats", "Chats")} />
        <SettingsNavItem icon={<FolderOpen size={14} />} label="Files" active={activeNav === "Files"} onClick={() => scrollTo("sec-files", "Files")} />
        <SettingsNavItem icon={<FolderOpen size={14} />} label="Memory" active={activeNav === "Memory"} onClick={() => scrollTo("sec-memory", "Memory")} />
        <SettingsNavItem icon={<Activity size={14} />} label="Automation" active={activeNav === "Automation"} onClick={() => scrollTo("sec-automation", "Automation")} />
        <SettingsNavItem icon={<CalendarClock size={14} />} label="Schedules" active={activeNav === "Schedules"} onClick={() => scrollTo("sec-scheduler", "Schedules")} />
        <SettingsNavItem icon={<Radar size={14} />} label="Monitors" active={activeNav === "Monitors"} onClick={() => scrollTo("sec-monitors", "Monitors")} />
        <SettingsNavItem icon={<ShieldCheck size={14} />} label="Privacy" active={activeNav === "Privacy"} onClick={() => scrollTo("sec-privacy", "Privacy")} />
        <SettingsNavItem icon={<Sparkles size={14} />} label="Improvement" active={activeNav === "Improvement"} onClick={() => scrollTo("sec-improvement", "Improvement")} />
        <SettingsNavItem icon={<Network size={14} />} label="Intelligence" active={activeNav === "Intelligence"} onClick={() => scrollTo("sec-intelligence", "Intelligence")} />
        <SettingsNavItem icon={<Shield size={14} />} label="Permissions" active={activeNav === "Permissions"} onClick={() => scrollTo("sec-permissions", "Permissions")} />
        <SettingsNavItem icon={<Palette size={14} />} label="Appearance" active={activeNav === "Appearance"} onClick={() => scrollTo("sec-appearance", "Appearance")} />
        <SettingsNavItem icon={<Download size={14} />} label="Updates" active={activeNav === "Updates"} onClick={() => scrollTo("sec-updates", "Updates")} />
        <SettingsNavItem icon={<Sliders size={14} />} label="Agent" active={activeNav === "Agent"} onClick={() => scrollTo("sec-agent", "Agent")} />
      </div>

      <div className="settings-content">
        <DeploymentSection />
        <section className="settings-section" id="sec-models">
          <h2 className="settings-section-title">Model management</h2>
          <p className="settings-section-desc">Installed and available models.</p>
          <div className="settings-row">
            <div>
              <div className="settings-row-label">Ollama status</div>
              <div className="settings-row-desc">
                {ollamaStatus
                  ? ollamaStatus.available
                    ? `Connected · ${ollamaStatus.base_url}`
                    : `Unavailable · ${ollamaStatus.error ?? "unknown"}`
                  : connected
                  ? "Checking…"
                  : "Agent unavailable"}
              </div>
            </div>
            <Badge tone={ollamaStatus?.available ? "success" : "error"}>
              {ollamaStatus?.available ? "Online" : "Offline"}
            </Badge>
          </div>
          <div className="model-list">
            {models.length === 0 && (
              <div className="settings-hint">No models installed.</div>
            )}
            {models.map((m) => (
              <div key={m.name} className="model-row">
                <div className="model-info">
                  <div className="model-name">{m.name}</div>
                  <div className="model-provider">
                    {m.details?.parameter_size ?? ""} {m.details?.quantization_level ?? ""}
                    {m.size ? ` · ${(m.size / 1e9).toFixed(1)} GB` : ""}
                  </div>
                </div>
                {m.name === primaryModel && <Badge tone="accent">Primary</Badge>}
                <Button variant="ghost" size="sm" onClick={() => setPrimaryModel(m.name)}>
                  Set primary
                </Button>
              </div>
            ))}
          </div>
        </section>

        <ProvidersSection />
        <ChatsSection />
        <FilesSection />

        <section className="settings-section">
          <h2 className="settings-section-title">Model routing</h2>
          <div className="settings-row">
            <div>
              <div className="settings-row-label">Automatic routing</div>
              <div className="settings-row-desc">Route tasks to the best model automatically.</div>
            </div>
            <Toggle checked={autoRouting} onChange={setAutoRouting} />
          </div>
          <Select label="Primary model" value={primaryModel} onChange={(e) => setPrimaryModel(e.target.value)}>
            {models.map((m) => (
              <option key={m.name} value={m.name}>{m.name}</option>
            ))}
          </Select>
        </section>

        <section className="settings-section" id="sec-memory">
          <h2 className="settings-section-title">Memory</h2>
          <p className="settings-section-desc">All memory data stays in the directory you choose. Nothing leaves this machine.</p>
          <div className="settings-row">
            <div>
              <div className="settings-row-label">Local storage</div>
              <div className="settings-row-desc">
                {storageText}
                {memoryStatus?.error ? ` · ${memoryStatus.error}` : ""}
              </div>
            </div>
            <Badge tone={memoryStatus?.database_ok && memoryStatus?.markdown_ok ? "success" : "error"}>
              {memoryStatus?.database_ok && memoryStatus?.markdown_ok ? "Ready" : "Unavailable"}
            </Badge>
          </div>
          <div className="settings-row">
            <div>
              <div className="settings-row-label">Embedding model</div>
              <div className="settings-row-desc">
                {memoryStatus
                  ? memoryStatus.embedding_available
                    ? `${memoryStatus.embedding_model} is installed in Ollama.`
                    : `${memoryStatus.embedding_model} is not installed. Keyword search still works. NOVA never downloads models.`
                  : "Checking…"}
              </div>
            </div>
            <Badge tone={memoryStatus?.embedding_available ? "success" : "warning"}>
              {memoryStatus?.embedding_available ? "Semantic ready" : "Keyword only"}
            </Badge>
          </div>
          <div className="settings-memory-dir">
            <Input label="Memory directory" value={memoryDir} onChange={(e) => setMemoryDir(e.target.value)} />
            <Button variant="secondary" size="sm" onClick={browseMemoryDir}>Browse…</Button>
          </div>
          <Input label="Embedding model name" value={embeddingModel} onChange={(e) => setEmbeddingModel(e.target.value)} />
          <ToggleRow
            label="Automatic memory"
            desc="Remember explicit durable preferences and project decisions; propose personal or inferred memories for approval."
            checked={autoMemory}
            onChange={setAutoMemory}
          />
          <div className="settings-memory-grid">
            <Input label="Short-term retention (hours)" value={shortTermHours} onChange={(e) => setShortTermHours(e.target.value)} />
            <Input label="Backup retention" value={backupRetention} onChange={(e) => setBackupRetention(e.target.value)} />
          </div>
          {memoryError && <div className="settings-error">{memoryError}</div>}
          <div className="settings-actions">
            <Button variant="primary" size="sm" disabled={memorySaving} onClick={saveMemory}>
              {memorySaving ? "Applying…" : "Apply memory settings"}
            </Button>
            <span className="settings-hint">Creates and initializes the directory only after you confirm.</span>
          </div>
          {memoryConfig && (
            <div className="mono settings-config-path">memory.toml · {memoryConfig.directory}</div>
          )}
        </section>

        <section className="settings-section" id="sec-automation">
          <h2 className="settings-section-title">Automation</h2>
          <p className="settings-section-desc">
            Operating mode and capabilities are independent. Mode gates what may run; capability flags let you
            disable each component without changing task permissions or approvals.
          </p>
          <div className="settings-row">
            <div>
              <div className="settings-row-label">Operating mode</div>
              <div className="settings-row-desc">
                {automation
                  ? `Runtime: ${automation.statusLabel} · ${automation.activeComponents.length} active component(s)`
                  : "Agent unavailable"}
              </div>
            </div>
            <Badge tone={automation?.paused ? "warning" : "accent"}>
              {automation ? automation.modeLabel : "Unknown"}
            </Badge>
          </div>
          <Select
            label="Mode"
            value={automation?.mode ?? "on_demand"}
            onChange={(e) => {
              const mode = e.target.value as OperatingMode;
              if (automation && mode in MODE_LABELS) void setAutomationModeSetting(mode);
            }}
          >
            {Object.entries(MODE_LABELS).map(([value, label]) => (
              <option key={value} value={value}>{label}</option>
            ))}
          </Select>
          <div className="settings-row">
            <div>
              <div className="settings-row-label">Global activity</div>
              <div className="settings-row-desc">
                Pause suspends automation without deleting queued tasks. Manual start/resume stays available.
              </div>
            </div>
            <Button
              variant="secondary"
              size="sm"
              disabled={!connected || !automation}
              onClick={() => void (automation?.paused ? resumeAutomation() : pauseAutomation())}
            >
              {automation?.paused ? "Resume all activity" : "Pause all activity"}
            </Button>
          </div>
          <div className="settings-capability-grid">
            {CAPABILITY_KEYS.map((key) => {
              const meta = CAPABILITY_LABELS[key];
              const enabled = automation?.capabilities[key] ?? false;
              const effective = automation?.effectiveCapabilities[key] ?? false;
              return (
                <div key={key} className="settings-capability-row">
                  <div>
                    <div className="settings-row-label">
                      {meta.label} <span className="settings-hint">{effective ? "active" : "inactive"}</span>
                    </div>
                    <div className="settings-row-desc">{meta.desc}</div>
                  </div>
                  <Toggle
                    checked={enabled}
                    label={meta.label}
                    onChange={(v) => {
                      if (automation) void setAutomationCapabilitySetting(key, v);
                    }}
                  />
                </div>
              );
            })}
          </div>
        </section>

        <SchedulerSection />

        <MonitorSection />

        <PrivacySection />

        <ImprovementSection />

        <IntelligenceSection />

        <section className="settings-section" id="sec-permissions">
          <h2 className="settings-section-title">Permissions</h2>
          <ToggleRow label="File write" desc="Allow agent to write files." checked={permissions.fileWrite} onChange={(v) => setPermissions((p) => ({ ...p, fileWrite: v }))} />
          <ToggleRow label="Network access" desc="Allow agent to make network requests." checked={permissions.network} onChange={(v) => setPermissions((p) => ({ ...p, network: v }))} />
          <ToggleRow label="Shell execution" desc="Allow agent to run shell commands." checked={permissions.shell} onChange={(v) => setPermissions((p) => ({ ...p, shell: v }))} />
        </section>

        <AppearanceSection />

        <UpdatesSection />

        <section className="settings-section" id="sec-agent">
          <h2 className="settings-section-title">Agent configuration</h2>
          <Input label="Agent name" value={agentName} onChange={(e) => setAgentName(e.target.value)} />
          <Input label="Max tokens" value={maxTokens} onChange={(e) => setMaxTokens(e.target.value)} />
          <Button variant="primary" size="sm">Save changes</Button>
        </section>
      </div>
    </div>
  );
}

function SettingsNavItem({ icon, label, active, onClick }: { icon: React.ReactNode; label: string; active?: boolean; onClick?: () => void }) {
  return (
    <button className={`settings-nav-item ${active ? "settings-nav-item-active" : ""}`} onClick={onClick}>
      {icon}
      <span>{label}</span>
    </button>
  );
}

function ToggleRow({ label, desc, checked, onChange }: { label: string; desc: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <div className="settings-row">
      <div>
        <div className="settings-row-label">{label}</div>
        <div className="settings-row-desc">{desc}</div>
      </div>
      <Toggle checked={checked} onChange={onChange} />
    </div>
  );
}
