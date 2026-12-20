import { useCallback, useEffect, useRef, useState } from "react";
import { CheckCircle2, AlertTriangle, XCircle, Loader2, RotateCw } from "lucide-react";
import { Button } from "@/components/ui/Button";
import {
  connectionMode,
  engineStartup,
  isDesktopRuntime,
  retryEngineStartup,
  transportRequest,
} from "@/services/novaTransport";
import {
  parseStartupReport,
  startupDecision,
  startupHeadline,
  type CheckStatus,
  type EngineStartup,
  type StartupReport,
} from "@/services/startupChecks";
import "./StartupGate.css";
import { AppLogo } from "@/components/ui/AppLogo";

type Phase =
  | { kind: "checking" }
  | { kind: "engine_failed"; message: string; configPath: string | null }
  | { kind: "report"; report: StartupReport }
  | { kind: "check_failed"; message: string }
  | { kind: "done" };

/** How long an all-green checklist stays visible before the app opens. */
const READY_PAUSE_MS = 700;

function StatusIcon({ status }: { status: CheckStatus }) {
  if (status === "ok") return <CheckCircle2 size={18} className="startup-icon ok" aria-label="OK" />;
  if (status === "warning")
    return <AlertTriangle size={18} className="startup-icon warning" aria-label="Warning" />;
  return <XCircle size={18} className="startup-icon error" aria-label="Error" />;
}

function asEngineStartup(value: unknown): EngineStartup {
  if (value && typeof value === "object" && (value as { status?: unknown }).status === "running") {
    return { status: "running" };
  }
  const failed = value as { message?: unknown; config_path?: unknown } | null;
  return {
    status: "failed",
    message: typeof failed?.message === "string" ? failed.message : "Unknown startup error",
    config_path: typeof failed?.config_path === "string" ? failed.config_path : null,
  };
}

/**
 * Desktop launch screen: confirms the embedded engine started and that
 * storage, Ollama and models are working before showing the workspace.
 * Remote dashboards and plain browser dev runs skip it.
 */
export function StartupGate({ children }: { children: React.ReactNode }) {
  const enabled = isDesktopRuntime() && connectionMode() === "embedded";
  const [phase, setPhase] = useState<Phase>(enabled ? { kind: "checking" } : { kind: "done" });
  const [busy, setBusy] = useState(false);
  const run = useRef(0);

  const runChecks = useCallback(async (retryEngine: boolean) => {
    const id = ++run.current;
    setBusy(true);
    setPhase({ kind: "checking" });
    try {
      const engine = asEngineStartup(retryEngine ? await retryEngineStartup() : await engineStartup());
      if (id !== run.current) return;
      if (engine.status === "failed") {
        setPhase({
          kind: "engine_failed",
          message: engine.message,
          configPath: engine.config_path ?? null,
        });
        return;
      }
      const response = await transportRequest("/v1/startup/checks");
      if (id !== run.current) return;
      const report = response.status === 200 ? parseStartupReport(response.body) : null;
      if (!report) {
        setPhase({
          kind: "check_failed",
          message: `The startup check returned an unexpected answer (HTTP ${response.status}).`,
        });
        return;
      }
      setPhase({ kind: "report", report });
      if (startupDecision(report) === "continue") {
        window.setTimeout(() => {
          if (id === run.current) setPhase({ kind: "done" });
        }, READY_PAUSE_MS);
      }
    } catch (error) {
      if (id !== run.current) return;
      setPhase({
        kind: "check_failed",
        message: error instanceof Error ? error.message : String(error),
      });
    } finally {
      if (id === run.current) setBusy(false);
    }
  }, []);

  useEffect(() => {
    if (enabled) void runChecks(false);
  }, [enabled, runChecks]);

  if (phase.kind === "done") return <>{children}</>;

  const enterAnyway = () => {
    run.current += 1;
    setPhase({ kind: "done" });
  };

  return (
    <div className="startup-gate" role="dialog" aria-modal="true" aria-label="Startup check">
      <div className="startup-card">
        <div className="startup-heading">
          <AppLogo className="startup-logo" alt="" />
          <div>
            <h1>
              {phase.kind === "checking" && "Starting NOVA…"}
              {phase.kind === "engine_failed" && "NOVA could not start"}
              {phase.kind === "check_failed" && "Startup check failed"}
              {phase.kind === "report" && startupHeadline(phase.report)}
            </h1>
            <p>
              {phase.kind === "checking" && "Checking that everything NOVA needs is online."}
              {phase.kind === "engine_failed" &&
                "The built-in engine failed to start, so chat and tasks are unavailable."}
              {phase.kind === "check_failed" && "NOVA started, but the readiness check did not finish."}
              {phase.kind === "report" &&
                (phase.report.overall === "ok"
                  ? "Opening your workspace."
                  : "You can fix the items below and retry, or continue anyway.")}
            </p>
          </div>
        </div>

        {phase.kind === "checking" && (
          <div className="startup-loading">
            <Loader2 size={20} className="startup-spin" aria-hidden="true" />
            <span>Running checks</span>
          </div>
        )}

        {phase.kind === "engine_failed" && (
          <div className="startup-problem">
            <code className="startup-message">{phase.message}</code>
            {phase.configPath && (
              <p className="startup-hint">
                Config file: <code>{phase.configPath}</code>
              </p>
            )}
            <p className="startup-hint">
              If another NOVA window or server is already running with the same data, close it
              first. Then retry.
            </p>
          </div>
        )}

        {phase.kind === "check_failed" && (
          <div className="startup-problem">
            <code className="startup-message">{phase.message}</code>
          </div>
        )}

        {phase.kind === "report" && (
          <ul className="startup-list">
            {phase.report.checks.map((check) => (
              <li key={check.id} className={`startup-row ${check.status}`}>
                <StatusIcon status={check.status} />
                <div className="startup-row-text">
                  <div className="startup-row-label">{check.label}</div>
                  <div className="startup-row-detail">{check.detail}</div>
                  {check.hint && <div className="startup-row-hint">{check.hint}</div>}
                </div>
              </li>
            ))}
          </ul>
        )}

        {phase.kind !== "checking" && !(phase.kind === "report" && phase.report.overall === "ok") && (
          <div className="startup-actions">
            {phase.kind !== "engine_failed" && (
              <Button variant="ghost" onClick={enterAnyway} disabled={busy}>
                Continue anyway
              </Button>
            )}
            <Button
              variant="primary"
              icon={<RotateCw size={14} />}
              onClick={() => void runChecks(phase.kind === "engine_failed")}
              disabled={busy}
            >
              Retry
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}
