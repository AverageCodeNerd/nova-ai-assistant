import type { StepStatus, Task } from "@/types/tasks";
import { STEP_STATUS_LABEL, TASK_STATUS_LABEL } from "@/types/tasks";
import { Badge } from "@/components/ui/Badge";
import { ProgressBar } from "@/components/ui/ProgressBar";
import { Button } from "@/components/ui/Button";
import { AlertTriangle, CheckCircle2, Clock, Loader2, Ban } from "lucide-react";
import "./TaskDetail.css";

interface Props {
  task: Task | null;
  busy?: boolean;
  onPlan: (id: string) => void;
  onApprove: (approvalId: string) => void;
  onReject: (approvalId: string) => void;
  onStart: (id: string) => void;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onCancel: (id: string) => void;
}

function json(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

function StepIcon({ status }: { status: StepStatus }) {
  switch (status) {
    case "completed":
      return <CheckCircle2 size={13} />;
    case "failed":
    case "cancelled":
      return <Ban size={13} />;
    case "running":
      return <Loader2 size={13} className="spin" />;
    case "awaiting_approval":
      return <AlertTriangle size={13} />;
    default:
      return <Clock size={13} />;
  }
}

export function TaskDetail({
  task,
  busy = false,
  onPlan,
  onApprove,
  onReject,
  onStart,
  onPause,
  onResume,
  onCancel,
}: Props) {
  if (!task) {
    return (
      <div className="task-detail task-detail-empty">
        <div className="empty-hint">Select a task to view details, or create one above.</div>
      </div>
    );
  }

  const canStart = task.status === "draft" && task.steps.length > 0;
  const canPause = task.status === "running" || task.status === "queued";

  return (
    <div className="task-detail">
      <div className="task-detail-header">
        <div>
          <h2 className="task-detail-title">{task.title}</h2>
          <p className="task-detail-desc">{task.description}</p>
        </div>
        <Badge
          tone={
            task.status === "completed"
              ? "success"
              : task.status === "failed"
                ? "error"
                : task.status === "awaiting_approval" || task.status === "paused"
                  ? "warning"
                  : "accent"
          }
        >
          {TASK_STATUS_LABEL[task.status]}
        </Badge>
      </div>

      <div className="task-detail-progress">
        <div className="task-detail-progress-row">
          <span>Progress</span>
          <span className="mono">{task.progress}%</span>
        </div>
        <ProgressBar value={task.progress} />
        <div className="task-detail-stage">{task.stage}</div>
      </div>

      <div className="task-controls">
        {task.status === "draft" && (
          <Button size="sm" disabled={busy} onClick={() => onPlan(task.id)}>
            Regenerate plan
          </Button>
        )}
        {canStart && (
          <Button size="sm" variant="primary" disabled={busy} onClick={() => onStart(task.id)}>
            Start
          </Button>
        )}
        {canPause && (
          <Button size="sm" disabled={busy} onClick={() => onPause(task.id)}>
            Pause
          </Button>
        )}
        {task.status === "paused" && (
          <Button size="sm" variant="primary" disabled={busy} onClick={() => onResume(task.id)}>
            Resume
          </Button>
        )}
        {!["completed", "failed", "cancelled"].includes(task.status) && (
          <Button size="sm" variant="danger" disabled={busy} onClick={() => onCancel(task.id)}>
            Cancel
          </Button>
        )}
      </div>

      {task.approval && (
        <div className="task-approval">
          <div className="task-approval-title">
            <AlertTriangle size={14} /> Approval required for exact action
          </div>
          <div className="task-approval-msg">{task.approval.message}</div>
          <dl className="task-approval-facts">
            <div>
              <dt>Why</dt>
              <dd>{task.approval.reason}</dd>
            </div>
            <div>
              <dt>Affected files / directories</dt>
              <dd className="mono">
                {task.approval.affectedPaths.length
                  ? task.approval.affectedPaths.join("\n")
                  : "None"}
              </dd>
            </div>
            <div>
              <dt>Expected result</dt>
              <dd>{task.approval.expectedResult || "Not stated"}</dd>
            </div>
            <div>
              <dt>Reversible</dt>
              <dd>{task.approval.reversible ? "Yes" : "No"}</dd>
            </div>
            <div>
              <dt>Permissions</dt>
              <dd className="mono">{task.approval.requiredPermissions.join(", ") || "None"}</dd>
            </div>
          </dl>
          <details className="task-approval-input">
            <summary>Exact tool input</summary>
            <pre>{json(task.approval.input)}</pre>
          </details>
          <div className="task-approval-actions">
            <Button
              variant="primary"
              size="sm"
              disabled={busy}
              onClick={() => onApprove(task.approval!.id)}
            >
              Approve
            </Button>
            <Button
              variant="danger"
              size="sm"
              disabled={busy}
              onClick={() => onReject(task.approval!.id)}
            >
              Reject
            </Button>
          </div>
        </div>
      )}

      {task.expectedOutcome && (
        <div className="task-detail-section">
          <div className="task-detail-section-title">Expected outcome</div>
          <div className="task-detail-text">{task.expectedOutcome}</div>
        </div>
      )}

      <div className="task-detail-section">
        <div className="task-detail-section-title">
          Execution steps {task.revisionCount > 0 ? `(revision ${task.revisionCount})` : ""}
        </div>
        {task.steps.length === 0 ? (
          <div className="task-detail-text muted">No plan has been generated for this task.</div>
        ) : (
          <ol className="task-steps">
            {task.steps.map((step) => (
              <li key={step.id} className={`task-step task-step-${step.status}`}>
                <span className="task-step-icon">
                  <StepIcon status={step.status} />
                </span>
                <div className="task-step-body">
                  <div className="task-step-label">
                    {step.label}
                    {step.tool && <span className="task-step-tool">{step.tool}</span>}
                  </div>
                  {step.description && <div className="task-step-description">{step.description}</div>}
                  {step.detail && <div className="task-step-detail">{step.detail}</div>}
                  {step.dependsOn.length > 0 && (
                    <div className="task-step-meta">Depends on: {step.dependsOn.join(", ")}</div>
                  )}
                  {step.expectedResult && (
                    <div className="task-step-meta">Expected: {step.expectedResult}</div>
                  )}
                  {step.failureConditions.length > 0 && (
                    <div className="task-step-meta">
                      Failure conditions: {step.failureConditions.join("; ")}
                    </div>
                  )}
                  {step.attempt > 0 && <div className="task-step-meta">Attempts: {step.attempt}</div>}
                </div>
                <span className="task-step-status">{STEP_STATUS_LABEL[step.status]}</span>
              </li>
            ))}
          </ol>
        )}
      </div>

      {task.errors.length > 0 && (
        <div className="task-detail-section">
          <div className="task-detail-section-title">Errors</div>
          <div className="task-errors">
            {task.errors.map((error) => (
              <div key={error.id} className="task-error">
                <span>{error.message}</span>
                <span className="task-error-meta">
                  {error.stepId ? `Step ${error.stepId} · ` : ""}
                  {new Date(error.timestamp).toLocaleString()}
                  {error.retryable ? " · retryable" : ""}
                </span>
              </div>
            ))}
          </div>
        </div>
      )}

      {task.results.length > 0 && (
        <div className="task-detail-section">
          <div className="task-detail-section-title">Tool results</div>
          <div className="task-results">
            {task.results.map((result, index) => (
              <details key={`${result.tool}-${index}`} className="task-result">
                <summary>
                  {result.tool} · {result.durationMs} ms
                  {result.exitCode !== null && result.exitCode !== undefined
                    ? ` · exit ${result.exitCode}`
                    : ""}
                </summary>
                {result.stdout && <pre>{result.stdout}</pre>}
                {result.stderr && <pre>{result.stderr}</pre>}
                <pre>{json(result.output)}</pre>
              </details>
            ))}
          </div>
        </div>
      )}

      <div className="task-detail-meta">
        <div><span className="meta-key">Created</span> {new Date(task.createdAt).toLocaleString()}</div>
        <div><span className="meta-key">Updated</span> {new Date(task.updatedAt).toLocaleString()}</div>
        {task.startedAt ? (
          <div><span className="meta-key">Started</span> {new Date(task.startedAt).toLocaleString()}</div>
        ) : null}
        {task.completedAt ? (
          <div><span className="meta-key">Completed</span> {new Date(task.completedAt).toLocaleString()}</div>
        ) : null}
        {task.model && <div><span className="meta-key">Model</span> {task.model}</div>}
      </div>
    </div>
  );
}
