import type { Task, TaskStatus } from "@/types/tasks";
import { TASK_STATUS_LABEL } from "@/types/tasks";
import { Badge, type BadgeTone } from "@/components/ui/Badge";
import { ProgressBar } from "@/components/ui/ProgressBar";
import { CheckCircle2, Clock, AlertTriangle, Loader2, Ban, PauseCircle } from "lucide-react";
import "./TaskList.css";

interface Props {
  tasks: Task[];
  selectedId: string | null;
  onSelect: (id: string) => void;
}

const STATUS_TONE: Record<TaskStatus, BadgeTone> = {
  draft: "neutral",
  awaiting_approval: "warning",
  queued: "accent",
  running: "accent",
  paused: "warning",
  completed: "success",
  failed: "error",
  cancelled: "neutral",
};

function StatusIcon({ status }: { status: TaskStatus }) {
  switch (status) {
    case "completed":
      return <CheckCircle2 size={14} />;
    case "failed":
    case "cancelled":
      return <Ban size={14} />;
    case "awaiting_approval":
      return <AlertTriangle size={14} />;
    case "running":
    case "queued":
      return <Loader2 size={14} className={status === "running" ? "spin" : ""} />;
    case "paused":
      return <PauseCircle size={14} />;
    default:
      return <Clock size={14} />;
  }
}

function TaskRow({
  task,
  selectedId,
  onSelect,
}: {
  task: Task;
  selectedId: string | null;
  onSelect: (id: string) => void;
}) {
  return (
    <button
      key={task.id}
      className={`task-row ${task.id === selectedId ? "task-row-active" : ""}`}
      onClick={() => onSelect(task.id)}
    >
      <div className="task-row-top">
        <span className={`task-status-icon status-${task.status}`}>
          <StatusIcon status={task.status} />
        </span>
        <span className="task-row-title">{task.title}</span>
        <Badge tone={STATUS_TONE[task.status]}>{TASK_STATUS_LABEL[task.status]}</Badge>
      </div>
      <ProgressBar value={task.progress} />
      <div className="task-row-meta">
        <span>{task.stage}</span>
        <span>{task.progress}%</span>
      </div>
    </button>
  );
}

export function TaskList({ tasks, selectedId, onSelect }: Props) {
  const active = tasks.filter(
    (t) => !["completed", "failed", "cancelled"].includes(t.status)
  );
  const finished = tasks.filter((t) =>
    ["completed", "failed", "cancelled"].includes(t.status)
  );

  return (
    <aside className="task-list">
      <div className="task-list-header">Tasks</div>
      <div className="task-list-section">
        <div className="task-list-section-title">Active</div>
        {active.length === 0 && <div className="task-list-empty">No active tasks.</div>}
        {active.map((task) => (
          <TaskRow
            key={task.id}
            task={task}
            selectedId={selectedId}
            onSelect={onSelect}
          />
        ))}
      </div>

      {finished.length > 0 && (
        <div className="task-list-section">
          <div className="task-list-section-title">Finished</div>
          {finished.map((task) => (
            <TaskRow
              key={task.id}
              task={task}
              selectedId={selectedId}
              onSelect={onSelect}
            />
          ))}
        </div>
      )}
    </aside>
  );
}
