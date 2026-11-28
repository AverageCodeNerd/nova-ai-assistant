import { useState } from "react";
import { Badge, type BadgeTone } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import { Select } from "@/components/ui/Select";
import { useAgent } from "@/state/AgentContext";
import { useScheduler } from "@/state/SchedulerContext";
import {
  formatTimestamp,
  missedRunPolicyLabel,
  recurrenceLabel,
  scheduleStatusLabel,
  type MissedRunPolicy,
  type RecurrenceWire,
  type ScheduleRunWire,
  type ScheduleWire,
} from "@/types/scheduler";
import "./SchedulerSection.css";

type RecurrenceKind = RecurrenceWire["type"];

const RECURRENCE_OPTIONS: { value: RecurrenceKind; label: string }[] = [
  { value: "one_time", label: "One time" },
  { value: "delayed", label: "After delay" },
  { value: "interval", label: "Interval" },
  { value: "daily", label: "Daily" },
];

function localToIso(value: string): string | null {
  if (!value) return null;
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? null : date.toISOString();
}

function runTone(status: ScheduleRunWire["status"]): BadgeTone {
  switch (status) {
    case "completed":
      return "success";
    case "failed":
      return "error";
    case "running":
      return "accent";
    case "missed":
      return "warning";
    default:
      return "neutral";
  }
}

function scheduleTone(schedule: ScheduleWire): BadgeTone {
  if (!schedule.enabled) return "neutral";
  if (schedule.claim_owner) return "warning";
  if (schedule.failure_count > 0 && schedule.run_count === 0) return "error";
  return "success";
}

export function SchedulerSection() {
  const { connected } = useAgent();
  const { status, schedules, runs, error, create, remove, setEnabled, runNow } = useScheduler();

  const [name, setName] = useState("");
  const [objective, setObjective] = useState("");
  const [model, setModel] = useState("");
  const [projectId, setProjectId] = useState("");
  const [kind, setKind] = useState<RecurrenceKind>("one_time");
  const [runAt, setRunAt] = useState("");
  const [delaySeconds, setDelaySeconds] = useState("300");
  const [intervalSeconds, setIntervalSeconds] = useState("3600");
  const [hour, setHour] = useState("9");
  const [minute, setMinute] = useState("0");
  const [timezone, setTimezone] = useState("UTC");
  const [policy, setPolicy] = useState<MissedRunPolicy>("run_once");
  const [maxMissedRuns, setMaxMissedRuns] = useState("3");
  const [autoStart, setAutoStart] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);

  const canManage = connected && status?.gate_open === true;

  const submit = async () => {
    setFormError(null);
    if (name.trim().length < 3 || objective.trim().length < 3) {
      setFormError("Name and objective must each be at least 3 characters.");
      return;
    }

    let recurrence: RecurrenceWire;
    if (kind === "one_time") {
      const iso = localToIso(runAt);
      if (!iso) {
        setFormError("Choose a valid one-time date and time.");
        return;
      }
      recurrence = { type: "one_time", run_at: iso };
    } else if (kind === "delayed") {
      recurrence = {
        type: "delayed",
        delay_ms: Math.max(0, Math.round(Number(delaySeconds) || 0) * 1000),
      };
    } else if (kind === "interval") {
      recurrence = {
        type: "interval",
        interval_seconds: Math.max(1, Math.round(Number(intervalSeconds) || 1)),
        start_at: null,
      };
    } else {
      const h = Number(hour);
      const m = Number(minute);
      if (!Number.isInteger(h) || h < 0 || h > 23 || !Number.isInteger(m) || m < 0 || m > 59) {
        setFormError("Enter a valid 24-hour time.");
        return;
      }
      recurrence = { type: "daily", hour: h, minute: m, start_at: null };
    }

    setBusy(true);
    try {
      const created = await create({
        name: name.trim(),
        objective: objective.trim(),
        recurrence,
        project_id: projectId.trim() || null,
        model: model.trim() || null,
        timezone: timezone.trim() || "UTC",
        missed_run_policy: policy,
        max_missed_runs: Math.max(1, Math.round(Number(maxMissedRuns) || 1)),
        auto_start: autoStart,
      });
      setSelectedId(created.id);
      setName("");
      setObjective("");
      setRunAt("");
    } catch (caught) {
      setFormError(caught instanceof Error ? caught.message : "Could not create schedule");
    } finally {
      setBusy(false);
    }
  };

  const act = async (action: () => Promise<void>) => {
    setActionError(null);
    try {
      await action();
    } catch (caught) {
      setActionError(caught instanceof Error ? caught.message : "Scheduler action failed");
    }
  };

  const visibleRuns = selectedId
    ? runs.filter((run) => run.schedule_id === selectedId)
    : runs.slice(0, 20);

  return (
    <section className="settings-section" id="sec-scheduler">
      <h2 className="settings-section-title">Schedules</h2>
      <p className="settings-section-desc">
        Schedules are explicit. Every run enters the task executor and still obeys task permissions,
        boundaries, and approvals. Mode, capability flags, and Pause all activity can stop them.
      </p>
      <div className="settings-row">
        <div>
          <div className="settings-row-label">Runtime</div>
          <div className="settings-row-desc">
            {status
              ? `${status.running ? "Running" : "Stopped"} · ${status.enabled_count}/${status.schedule_count} enabled · ${status.gate_open ? "gate open" : "gate closed"}`
              : "Agent unavailable"}
          </div>
        </div>
        <Badge tone={status?.gate_open ? "success" : "warning"}>
          {status?.gate_open ? "Available" : "Blocked"}
        </Badge>
      </div>

      <div className="scheduler-create">
        <Input label="Name" value={name} onChange={(e) => setName(e.target.value)} placeholder="Weekly review" />
        <Input
          label="Objective"
          value={objective}
          onChange={(e) => setObjective(e.target.value)}
          placeholder="Describe the task precisely"
        />
        <div className="scheduler-grid">
          <Input
            label="Model"
            value={model}
            onChange={(e) => setModel(e.target.value)}
            placeholder="Leave blank to use configured local model"
          />
          <Input
            label="Project ID"
            value={projectId}
            onChange={(e) => setProjectId(e.target.value)}
            placeholder="Optional"
          />
          <Select
            label="Recurrence"
            value={kind}
            onChange={(e) => setKind(e.target.value as RecurrenceKind)}
          >
            {RECURRENCE_OPTIONS.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </Select>
          <Input
            label="Timezone"
            value={timezone}
            onChange={(e) => setTimezone(e.target.value)}
            placeholder="UTC"
          />
        </div>
        <div className="scheduler-grid">
          {kind === "one_time" && (
            <Input
              label="Run at"
              type="datetime-local"
              value={runAt}
              onChange={(e) => setRunAt(e.target.value)}
            />
          )}
          {kind === "delayed" && (
            <Input
              label="Delay (seconds)"
              type="number"
              min="0"
              value={delaySeconds}
              onChange={(e) => setDelaySeconds(e.target.value)}
            />
          )}
          {kind === "interval" && (
            <Input
              label="Interval (seconds)"
              type="number"
              min="1"
              value={intervalSeconds}
              onChange={(e) => setIntervalSeconds(e.target.value)}
            />
          )}
          {kind === "daily" && (
            <>
              <Input
                label="Hour (0-23)"
                type="number"
                min="0"
                max="23"
                value={hour}
                onChange={(e) => setHour(e.target.value)}
              />
              <Input
                label="Minute (0-59)"
                type="number"
                min="0"
                max="59"
                value={minute}
                onChange={(e) => setMinute(e.target.value)}
              />
            </>
          )}
          <Select
            label="Missed runs"
            value={policy}
            onChange={(e) => setPolicy(e.target.value as MissedRunPolicy)}
          >
            <option value="skip">Skip missed runs</option>
            <option value="run_once">Run once after restart</option>
            <option value="run_all_capped">Run missed up to cap</option>
          </Select>
          <Input
            label="Missed run cap"
            type="number"
            min="1"
            value={maxMissedRuns}
            onChange={(e) => setMaxMissedRuns(e.target.value)}
          />
        </div>
        <div className="settings-row scheduler-auto">
          <div>
            <div className="settings-row-label">Start task automatically</div>
            <div className="settings-row-desc">
              Off creates a draft task for manual review. On uses the existing planner and approval flow.
            </div>
          </div>
          <Button
            variant={autoStart ? "primary" : "secondary"}
            size="sm"
            onClick={() => setAutoStart(!autoStart)}
          >
            {autoStart ? "Auto-start on" : "Auto-start off"}
          </Button>
        </div>
        {formError && <div className="scheduler-error">{formError}</div>}
        <Button variant="primary" size="sm" disabled={busy || !connected} onClick={() => void submit()}>
          {busy ? "Creating…" : "Create schedule"}
        </Button>
      </div>

      {actionError && <div className="scheduler-error">{actionError}</div>}
      {error && !actionError && <div className="scheduler-error">{error}</div>}

      <div className="scheduler-list">
        {schedules.length === 0 ? (
          <p className="scheduler-empty">No schedules configured. NOVA does not scan for implicit work.</p>
        ) : (
          schedules.map((schedule) => (
            <div
              key={schedule.id}
              className={`scheduler-item ${selectedId === schedule.id ? "scheduler-item-selected" : ""}`}
              onClick={() => setSelectedId(schedule.id)}
            >
              <div className="scheduler-item-main">
                <div className="settings-row-label">{schedule.name}</div>
                <div className="settings-row-desc">{schedule.objective}</div>
                <div className="scheduler-meta">
                  {recurrenceLabel(schedule.recurrence, schedule.timezone)} · Next {formatTimestamp(schedule.next_run_at)} · {missedRunPolicyLabel(schedule.missed_run_policy)}
                </div>
              </div>
              <div className="scheduler-item-actions">
                <Badge tone={scheduleTone(schedule)}>{scheduleStatusLabel(schedule)}</Badge>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!connected}
                  onClick={(event) => {
                    event.stopPropagation();
                    void act(() => setEnabled(schedule.id, !schedule.enabled));
                  }}
                >
                  {schedule.enabled ? "Disable" : "Enable"}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!canManage}
                  onClick={(event) => {
                    event.stopPropagation();
                    void act(() => runNow(schedule.id));
                  }}
                >
                  Run now
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!connected}
                  onClick={(event) => {
                    event.stopPropagation();
                    void act(() => remove(schedule.id));
                  }}
                >
                  Delete
                </Button>
              </div>
            </div>
          ))
        )}
      </div>

      <div className="scheduler-runs">
        <h3 className="settings-subtitle">Run history {selectedId ? "(selected schedule)" : "(all schedules)"}</h3>
        {visibleRuns.length === 0 ? (
          <p className="scheduler-empty">No runs recorded yet.</p>
        ) : (
          visibleRuns.slice(0, 20).map((run) => (
            <div key={run.id} className="scheduler-run">
              <Badge tone={runTone(run.status)}>{run.status}</Badge>
              <span>{formatTimestamp(run.scheduled_for)}</span>
              <span>{run.task_id ? `Task ${run.task_id.slice(0, 8)}` : "No task"}</span>
              {run.error && <span className="scheduler-error-inline">{run.error}</span>}
            </div>
          ))
        )}
      </div>
    </section>
  );
}
