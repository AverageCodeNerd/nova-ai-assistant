import { useState } from "react";
import { Badge, type BadgeTone } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import { Select } from "@/components/ui/Select";
import { useAgent } from "@/state/AgentContext";
import { useMonitor } from "@/state/MonitorContext";
import {
  formatDurationMs,
  monitorSummary,
  triggerStatusLabel,
  type MonitorKind,
  type MonitorTriggerWire,
} from "@/types/monitors";
import "./MonitorSection.css";

function triggerTone(status: MonitorTriggerWire["status"]): BadgeTone {
  switch (status) {
    case "triggered":
      return "success";
    case "failed":
      return "error";
    default:
      return "warning";
  }
}

function parsePaths(value: string): string[] {
  return value
    .split(/[\n,]/)
    .map((item) => item.trim())
    .filter(Boolean);
}

export function MonitorSection() {
  const { connected } = useAgent();
  const { status, rules, triggers, error, create, remove, setEnabled, scan } = useMonitor();

  const [name, setName] = useState("");
  const [paths, setPaths] = useState("");
  const [objective, setObjective] = useState("");
  const [model, setModel] = useState("");
  const [kind, setKind] = useState<MonitorKind>("file_changed");
  const [debounceMs, setDebounceMs] = useState("1500");
  const [cooldownMs, setCooldownMs] = useState("60000");
  const [dedupeMs, setDedupeMs] = useState("300000");
  const [maxTriggers, setMaxTriggers] = useState("12");
  const [loopPrevention, setLoopPrevention] = useState(true);
  const [autoStart, setAutoStart] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);

  const submit = async () => {
    setFormError(null);
    const targetPaths = parsePaths(paths);
    if (name.trim().length < 3 || objective.trim().length < 3) {
      setFormError("Name and objective must each be at least 3 characters.");
      return;
    }
    if (targetPaths.length === 0) {
      setFormError("Add at least one explicit absolute path.");
      return;
    }
    setBusy(true);
    try {
      await create({
        name: name.trim(),
        kind,
        paths: targetPaths,
        objective: objective.trim(),
        model: model.trim() || null,
        auto_start: autoStart,
        debounce_ms: Math.max(0, Math.round(Number(debounceMs) || 0)),
        cooldown_ms: Math.max(0, Math.round(Number(cooldownMs) || 0)),
        dedupe_window_ms: Math.max(0, Math.round(Number(dedupeMs) || 0)),
        max_triggers_per_hour: Math.max(1, Math.round(Number(maxTriggers) || 1)),
        loop_prevention: loopPrevention,
        max_scan_depth: 3,
      });
      setName("");
      setPaths("");
      setObjective("");
    } catch (caught) {
      setFormError(caught instanceof Error ? caught.message : "Could not create monitor");
    } finally {
      setBusy(false);
    }
  };

  const act = async (action: () => Promise<unknown>) => {
    setActionError(null);
    try {
      await action();
    } catch (caught) {
      setActionError(caught instanceof Error ? caught.message : "Monitor action failed");
    }
  };

  const visibleTriggers = selectedId
    ? triggers.filter((trigger) => trigger.rule_id === selectedId)
    : triggers.slice(0, 20);

  return (
    <section className="settings-section" id="sec-monitors">
      <h2 className="settings-section-title">Monitors</h2>
      <p className="settings-section-desc">
        Monitors watch only the absolute paths you list. Each trigger creates a draft task through the
        same executor; nothing runs without the matching mode, capability, task permissions, and approvals.
      </p>
      <div className="settings-row">
        <div>
          <div className="settings-row-label">Runtime</div>
          <div className="settings-row-desc">
            {status
              ? `${status.running ? "Running" : "Stopped"} · ${status.enabled_count}/${status.rule_count} enabled · ${status.gate_open ? "gate open" : "gate closed"}`
              : "Agent unavailable"}
          </div>
        </div>
        <Badge tone={status?.gate_open ? "success" : "warning"}>
          {status?.gate_open ? "Available" : "Blocked"}
        </Badge>
      </div>

      <div className="monitor-create">
        <Input label="Name" value={name} onChange={(e) => setName(e.target.value)} placeholder="Project changes" />
        <Input
          label="Objective"
          value={objective}
          onChange={(e) => setObjective(e.target.value)}
          placeholder="Describe what NOVA should review"
        />
        <Input
          label="Absolute paths"
          value={paths}
          onChange={(e) => setPaths(e.target.value)}
          placeholder="C:/Projects/example or /home/you/project"
        />
        <div className="monitor-grid">
          <Select label="Monitor kind" value={kind} onChange={(e) => setKind(e.target.value as MonitorKind)}>
            <option value="file_changed">File changes</option>
            <option value="git_changed">Git changes</option>
          </Select>
          <Input label="Model" value={model} onChange={(e) => setModel(e.target.value)} placeholder="Optional local model" />
          <Input label="Debounce (ms)" type="number" min="0" value={debounceMs} onChange={(e) => setDebounceMs(e.target.value)} />
          <Input label="Cooldown (ms)" type="number" min="0" value={cooldownMs} onChange={(e) => setCooldownMs(e.target.value)} />
          <Input label="Dedupe window (ms)" type="number" min="0" value={dedupeMs} onChange={(e) => setDedupeMs(e.target.value)} />
          <Input label="Max triggers/hour" type="number" min="1" value={maxTriggers} onChange={(e) => setMaxTriggers(e.target.value)} />
        </div>
        <div className="monitor-toggles">
          <Button
            variant={loopPrevention ? "primary" : "secondary"}
            size="sm"
            onClick={() => setLoopPrevention(!loopPrevention)}
          >
            Loop prevention {loopPrevention ? "on" : "off"}
          </Button>
          <Button
            variant={autoStart ? "primary" : "secondary"}
            size="sm"
            onClick={() => setAutoStart(!autoStart)}
          >
            Auto-start {autoStart ? "on" : "off"}
          </Button>
          <Button variant="secondary" size="sm" disabled={!connected || !status?.gate_open} onClick={() => void act(() => scan())}>
            Scan now
          </Button>
        </div>
        {formError && <div className="monitor-error">{formError}</div>}
        <Button variant="primary" size="sm" disabled={busy || !connected} onClick={() => void submit()}>
          {busy ? "Creating…" : "Create monitor"}
        </Button>
      </div>

      {actionError && <div className="monitor-error">{actionError}</div>}
      {error && !actionError && <div className="monitor-error">{error}</div>}

      <div className="monitor-list">
        {rules.length === 0 ? (
          <p className="monitor-empty">No monitors configured. NOVA does not watch paths implicitly.</p>
        ) : (
          rules.map((rule) => (
            <div
              key={rule.id}
              className={`monitor-item ${selectedId === rule.id ? "monitor-item-selected" : ""}`}
              onClick={() => setSelectedId(rule.id)}
            >
              <div className="monitor-item-main">
                <div className="settings-row-label">{rule.name}</div>
                <div className="settings-row-desc">{monitorSummary(rule)}</div>
                <div className="monitor-meta">
                  {rule.trigger_count} triggers · {rule.loop_prevention ? "loop-safe" : "loop check off"}
                </div>
              </div>
              <div className="monitor-item-actions">
                <Badge tone={rule.enabled ? "success" : "neutral"}>{rule.enabled ? "Enabled" : "Disabled"}</Badge>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!connected}
                  onClick={(event) => {
                    event.stopPropagation();
                    void act(() => setEnabled(rule.id, !rule.enabled));
                  }}
                >
                  {rule.enabled ? "Disable" : "Enable"}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!connected}
                  onClick={(event) => {
                    event.stopPropagation();
                    void act(() => remove(rule.id));
                  }}
                >
                  Delete
                </Button>
              </div>
            </div>
          ))
        )}
      </div>

      <div className="monitor-triggers">
        <h3 className="settings-subtitle">Trigger history {selectedId ? "(selected monitor)" : "(all monitors)"}</h3>
        {visibleTriggers.length === 0 ? (
          <p className="monitor-empty">No triggers recorded yet.</p>
        ) : (
          visibleTriggers.slice(0, 20).map((trigger) => (
            <div key={trigger.id} className="monitor-trigger">
              <Badge tone={triggerTone(trigger.status)}>{triggerStatusLabel(trigger.status)}</Badge>
              <span>{new Date(trigger.detected_at).toISOString().slice(0, 16).replace("T", " ")} UTC</span>
              <span>{trigger.task_id ? `Task ${trigger.task_id.slice(0, 8)}` : "No task"}</span>
              {trigger.reason && <span className="monitor-error-inline">{trigger.reason}</span>}
            </div>
          ))
        )}
      </div>
      <p className="monitor-note">
        Timing: debounce {formatDurationMs(Number(debounceMs) || 0)} · cooldown {formatDurationMs(Number(cooldownMs) || 0)} · dedupe {formatDurationMs(Number(dedupeMs) || 0)}
      </p>
    </section>
  );
}
