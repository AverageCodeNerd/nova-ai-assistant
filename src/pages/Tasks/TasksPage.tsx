import { useCallback, useEffect, useRef, useState } from "react";
import {
  approveTaskAction,
  cancelTask,
  connectEvents,
  connectionBaseUrl,
  connectionMode,
  createTask,
  getTask,
  listTasks,
  pauseTask,
  planTask,
  rejectTaskAction,
  resumeTask,
  startTask,
} from "@/services/agentService";
import {
  isTaskEventKind,
  mapTaskWire,
  parseTaskEventMessage,
  replaceTask,
  type Task,
} from "@/types/tasks";
import { Button } from "@/components/ui/Button";
import { TaskList } from "./TaskList";
import { TaskDetail } from "./TaskDetail";
import "./TasksPage.css";

export function TasksPage() {
  const [tasks, setTasks] = useState<Task[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [objective, setObjective] = useState("");
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [connected, setConnected] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const selectedRef = useRef<string | null>(null);

  useEffect(() => {
    selectedRef.current = selectedId;
  }, [selectedId]);

  const loadTasks = useCallback(async () => {
    const wires = await listTasks();
    if (!wires) {
      setLoading(false);
      setError(
        connectionMode() === "remote"
          ? `Remote server unavailable at ${connectionBaseUrl()}. Check the connection and client token.`
          : "Local agent is unavailable. Start the NOVA agent to manage tasks."
      );
      return;
    }
    const mapped = wires.map(mapTaskWire);
    setTasks(mapped);
    setError(null);
    setLoading(false);
    setSelectedId((current) =>
      current && mapped.some((task) => task.id === current)
        ? current
        : (mapped[0]?.id ?? null)
    );
  }, []);

  const refreshTask = useCallback(async (id: string) => {
    const wire = await getTask(id);
    if (!wire) return;
    const updated = mapTaskWire(wire);
    setTasks((previous) => replaceTask(previous, id, updated));
  }, []);

  useEffect(() => {
    void loadTasks();
    const connection = connectEvents((event) => {
      if (!isTaskEventKind(event.kind)) return;
      // Validate the structured payload while keeping this client tolerant of
      // older event shapes.
      parseTaskEventMessage(event as Parameters<typeof parseTaskEventMessage>[0]);
      void loadTasks();
      if (selectedRef.current) void refreshTask(selectedRef.current);
    }, setConnected, () => {
      void loadTasks();
      if (selectedRef.current) void refreshTask(selectedRef.current);
    });
    return () => connection.close();
  }, [loadTasks, refreshTask]);

  const selected = tasks.find((task) => task.id === selectedId) ?? null;

  const runAction = async (label: string, action: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await action();
      await loadTasks();
      if (selectedRef.current) await refreshTask(selectedRef.current);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : `${label} failed`);
    } finally {
      setBusy(false);
    }
  };

  const create = (start: boolean) => {
    const text = objective.trim();
    if (text.length < 3) {
      setError("Describe an objective in at least three characters.");
      return;
    }
    void runAction(start ? "Create and start task" : "Plan task", async () => {
      const created = await createTask(text, undefined, undefined, start);
      setObjective("");
      setSelectedId(created.id);
      selectedRef.current = created.id;
      await refreshTask(created.id);
    });
  };

  return (
    <div className="tasks-page">
      <TaskList tasks={tasks} selectedId={selectedId} onSelect={setSelectedId} />
      <div className="tasks-main">
        <div className="tasks-compose">
          <div className="tasks-compose-copy">
            <div className="tasks-compose-title">Autonomous task planner</div>
            <div className="tasks-compose-subtitle">
              Local model · registered tools only · sensitive actions require exact approval
            </div>
          </div>
          <textarea
            className="tasks-objective"
            value={objective}
            onChange={(event) => setObjective(event.target.value)}
            placeholder="Describe an objective, e.g. Inspect this project and summarize its local architecture."
            rows={2}
            aria-label="Task objective"
          />
          <div className="tasks-compose-actions">
            <Button size="sm" disabled={busy} onClick={() => create(false)}>
              Plan only
            </Button>
            <Button size="sm" variant="primary" disabled={busy} onClick={() => create(true)}>
              Plan &amp; run
            </Button>
            <span className={`tasks-connection ${connected ? "online" : "offline"}`}>
              {connected ? "Live events" : "Events offline"}
            </span>
          </div>
          {error && <div className="tasks-error">{error}</div>}
          {loading && !error && <div className="tasks-loading">Loading tasks…</div>}
        </div>
        <TaskDetail
          task={selected}
          busy={busy}
          onPlan={(id) =>
            void runAction("Regenerate plan", async () => {
              await planTask(id);
            })
          }
          onApprove={(id) =>
            void runAction("Approve action", async () => {
              await approveTaskAction(id);
            })
          }
          onReject={(id) =>
            void runAction("Reject action", async () => {
              await rejectTaskAction(id);
            })
          }
          onStart={(id) =>
            void runAction("Start task", async () => {
              await startTask(id);
            })
          }
          onPause={(id) =>
            void runAction("Pause task", async () => {
              await pauseTask(id);
            })
          }
          onResume={(id) =>
            void runAction("Resume task", async () => {
              await resumeTask(id);
            })
          }
          onCancel={(id) =>
            void runAction("Cancel task", async () => {
              await cancelTask(id);
            })
          }
        />
      </div>
    </div>
  );
}
