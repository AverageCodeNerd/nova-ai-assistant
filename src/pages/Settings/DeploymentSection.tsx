import { useEffect, useState } from "react";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Input";
import { Badge } from "@/components/ui/Badge";
import {
  AgentRequestError,
  checkHealth,
  configureAgentConnection,
  connectionBaseUrl,
  connectionMode,
  restartEvents,
  serverRequest,
} from "@/services/agentService";
import { validateServerUrl } from "@/services/connectionValidation";
import { copyTextToClipboard } from "@/services/desktopIntegration";
import { isDesktopRuntime, transportRequest, type RuntimeMode } from "@/services/novaTransport";
import { useAgent } from "@/state/AgentContext";

interface ClientRecord {
  id: string;
  name: string;
  permissions: Record<string, boolean>;
  revoked: boolean;
  expires_at: number | null;
  last_used_at: number | null;
}

interface CreatedClient {
  record: ClientRecord;
  token: string;
}

interface DashboardSummary {
  connection?: { state?: string; version?: string; uptime_seconds?: number };
  tasks?: { total?: number; active?: number; pending_approvals?: number };
  models?: { available?: boolean };
  memory?: { auto_memory_baseline?: boolean };
  intelligence?: { enabled?: boolean } | null;
  health?: { ready?: boolean };
}

const PERMISSION_NAMES = [
  "status",
  "models",
  "chat",
  "memory_read",
  "memory_write",
  "tasks",
  "execute",
  "approvals",
  "config",
  "clients",
  "dashboard",
  "engine_control",
  "providers",
];

export function DeploymentSection() {
  const { connected: agentConnected, status: agentStatus } = useAgent();
  const [mode, setMode] = useState<RuntimeMode>(connectionMode());
  const [baseUrl, setBaseUrl] = useState(connectionBaseUrl());
  const [token, setToken] = useState("");
  const [connected, setConnected] = useState(false);
  const [state, setState] = useState("unknown");
  const [error, setError] = useState("");
  const [summary, setSummary] = useState<DashboardSummary | null>(null);
  const [clients, setClients] = useState<ClientRecord[]>([]);
  const [clientsAllowed, setClientsAllowed] = useState(false);
  const [clientName, setClientName] = useState("");
  const [selectedPermissions, setSelectedPermissions] = useState<string[]>([
    "status",
    "models",
    "chat",
    "tasks",
    "dashboard",
  ]);
  const [newToken, setNewToken] = useState("");

  const failConnection = (message: string) => {
    setConnected(false);
    setState("unauthorized");
    setSummary(null);
    setClients([]);
    setClientsAllowed(false);
    setError(message);
  };

  const copyNewToken = async () => {
    const result = await copyTextToClipboard(newToken);
    if (!result.ok) setError(result.message);
  };

  const refresh = async (): Promise<boolean> => {
    setError("");
    const healthy = await checkHealth();
    if (!healthy) {
      setConnected(false);
      setState("disconnected");
      setSummary(null);
      setClients([]);
      setClientsAllowed(false);
      return false;
    }

    // /health is public, so a healthy response alone does not prove the token
    // is valid. Require an authenticated status response before showing the
    // connection as ready.
    const statusResponse = await transportRequest("/v1/status");
    if (statusResponse.status !== 200) {
      let detail = statusResponse.body.trim();
      try {
        const parsed = JSON.parse(detail) as { error?: string; message?: string };
        detail = parsed.error ?? parsed.message ?? detail;
      } catch {
        // Plain-text middleware errors are already usable.
      }
      failConnection(
        `Credential rejected (HTTP ${statusResponse.status})${detail ? `: ${detail}` : ""}`
      );
      return false;
    }

    let status: { state?: string } | null = null;
    try {
      status = JSON.parse(statusResponse.body) as { state?: string };
    } catch {
      // A 200 with an unreadable body still proves the credential was accepted.
    }
    setConnected(true);
    setState(status?.state ?? "ready");

    try {
      setSummary(await serverRequest<DashboardSummary>("/v1/runtime/dashboard"));
    } catch (cause) {
      failConnection(cause instanceof Error ? cause.message : "Dashboard summary unavailable");
      return false;
    }
    try {
      setClients(await serverRequest<ClientRecord[]>("/v1/clients"));
      setClientsAllowed(true);
    } catch (cause) {
      if (cause instanceof AgentRequestError && cause.status === 403) {
        // Least-privilege dashboards do not need client management.
        setClients([]);
        setClientsAllowed(false);
      } else {
        failConnection(cause instanceof Error ? cause.message : "Client list unavailable");
        return false;
      }
    }
    return true;
  };

  useEffect(() => {
    void refresh();
    // Refresh when the transport is reconfigured by this section.
  }, [mode]);

  const connect = async () => {
    setError("");
    let validatedUrl = "";
    if (mode === "remote") {
      const validation = validateServerUrl(baseUrl);
      if (!validation.ok) {
        setError(validation.error);
        return;
      }
      validatedUrl = validation.url;
      setBaseUrl(validatedUrl);
    }
    configureAgentConnection({
      mode,
      baseUrl: mode === "remote" ? validatedUrl : undefined,
      token: mode === "remote" ? token.trim() || null : null,
    });
    restartEvents();
    await refresh();
  };

  const togglePermission = (name: string) => {
    setSelectedPermissions((current) =>
      current.includes(name)
        ? current.filter((value) => value !== name)
        : [...current, name]
    );
  };

  const addClient = async () => {
    setError("");
    setNewToken("");
    try {
      const created = await serverRequest<CreatedClient>("/v1/clients", {
        method: "POST",
        body: JSON.stringify({ name: clientName, permissions: selectedPermissions }),
      });
      setNewToken(created.token);
      setClientName("");
      await refresh();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Could not create client");
    }
  };

  const rotateClient = async (id: string) => {
    setError("");
    try {
      const result = await serverRequest<{ token: string }>(`/v1/clients/${encodeURIComponent(id)}/rotate`, {
        method: "POST",
        body: "{}",
      });
      setNewToken(result.token);
      await refresh();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Could not rotate credential");
    }
  };

  const revokeClient = async (id: string) => {
    setError("");
    try {
      await serverRequest<void>(`/v1/clients/${encodeURIComponent(id)}/revoke`, {
        method: "POST",
        body: "{}",
      });
      await refresh();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Could not revoke client");
    }
  };

  const standaloneAvailable = isDesktopRuntime();

  return (
    <section className="settings-section" id="sec-deployment">
      <h2 className="settings-section-title">Deployment</h2>
      <p className="settings-section-desc">
        Standalone is the default: the embedded engine runs inside NOVA Desktop with no
        localhost listener. Connect to a server only when you intentionally run one.
      </p>

      <div className="settings-row">
        <div>
          <div className="settings-row-label">Runtime mode</div>
          <div className="settings-row-desc">
            {standaloneAvailable
              ? "Desktop mode keeps all data and inference on this machine."
              : "Browser builds act as a dashboard and must connect to a server."}
          </div>
        </div>
        <Badge tone={connected && agentConnected ? "success" : "error"}>
          {connected && agentConnected
            ? agentStatus?.state ?? state
            : state === "unauthorized"
              ? "unauthorized"
              : "disconnected"}
        </Badge>
      </div>

      {mode === "remote" && (
        <div className="settings-hint">
          Connection target: <code>{connectionBaseUrl()}</code>
          {connected && agentConnected ? " · authenticated" : " · not authenticated"}
        </div>
      )}

      <div className="settings-memory-dir">
        <label className="settings-row-label" htmlFor="nova-mode">Mode</label>
        <select
          id="nova-mode"
          className="settings-select"
          value={mode}
          onChange={(event) => setMode(event.target.value as RuntimeMode)}
        >
          <option value="embedded">Standalone (embedded engine)</option>
          <option value="remote">Connect to server</option>
        </select>
      </div>

      {mode === "remote" && (
        <>
          <div className="settings-memory-grid">
            <Input label="Server address" value={baseUrl} onChange={(event) => setBaseUrl(event.target.value)} />
            <Input
              label="Client token (not saved)"
              type="password"
              value={token}
              onChange={(event) => setToken(event.target.value)}
              autoComplete="off"
            />
          </div>
          <p className="settings-hint">
            Credentials are held in memory for this session only and are sent in the Authorization
            header. Remote connections must use HTTPS; NOVA never changes firewalls or opens ports.
          </p>
          <Button variant="secondary" size="sm" onClick={() => void connect()}>
            Connect
          </Button>
        </>
      )}

      {mode === "embedded" && !standaloneAvailable && (
        <p className="settings-hint">
          The embedded engine is available in NOVA Desktop. In a browser, switch to “Connect to server”.
        </p>
      )}

      {summary && (
        <div className="settings-memory-grid">
          <div className="settings-hint">
            Tasks: {summary.tasks?.total ?? 0} total · {summary.tasks?.active ?? 0} active ·{" "}
            {summary.tasks?.pending_approvals ?? 0} awaiting approval
          </div>
          <div className="settings-hint">
            Models: {summary.models?.available ? "available" : "unavailable"} · Ready:{" "}
            {summary.health?.ready ? "yes" : "no"}
          </div>
        </div>
      )}

      {!clientsAllowed && connected && mode === "remote" && (
        <div className="settings-hint">
          Client management is hidden because this credential does not have the{" "}
          <code>clients</code> permission. The server connection is still healthy.
        </div>
      )}

      {clients.length > 0 && (
        <>
          <h3 className="settings-row-label">Client management</h3>
          {clients.map((client) => (
            <div className="settings-row" key={client.id}>
              <div>
                <div className="settings-row-label">{client.name}</div>
                <div className="settings-row-desc">
                  {Object.entries(client.permissions)
                    .filter(([, enabled]) => enabled)
                    .map(([name]) => name)
                    .join(", ") || "no permissions"}
                  {client.revoked ? " · revoked" : ""}
                </div>
              </div>
              <div className="settings-memory-dir">
                <Button variant="ghost" size="sm" onClick={() => void rotateClient(client.id)}>Rotate</Button>
                <Button variant="ghost" size="sm" onClick={() => void revokeClient(client.id)}>Revoke</Button>
              </div>
            </div>
          ))}
          <div className="settings-memory-grid">
            <Input label="New client name" value={clientName} onChange={(event) => setClientName(event.target.value)} />
            <div className="settings-hint">
              Permissions: {PERMISSION_NAMES.map((name) => (
                <label key={name} style={{ marginRight: 10 }}>
                  <input
                    type="checkbox"
                    checked={selectedPermissions.includes(name)}
                    onChange={() => togglePermission(name)}
                  />{" "}
                  {name}
                </label>
              ))}
            </div>
          </div>
          <Button variant="secondary" size="sm" onClick={() => void addClient()}>Create client</Button>
        </>
      )}

      {newToken && (
        <div className="settings-hint">
          <strong>Copy this token now — it is shown once:</strong> <code>{newToken}</code>
          <Button
            variant="ghost"
            size="sm"
            onClick={() => void copyNewToken()}
          >
            Copy
          </Button>
        </div>
      )}

      <div className="settings-hint">
        Security review: per-client credentials, no tokens in URLs or bodies, explicit host/origin
        allowlists, request-size and auth-rate limits, and TLS for non-loopback binds. Task
        permissions, approvals, privacy consent, and delegation limits are never widened by API access.
      </div>
      {error && <div className="settings-hint" style={{ color: "var(--danger, #ef4444)" }}>{error}</div>}
    </section>
  );
}
