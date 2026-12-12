# NOVA Phase 7 — Runtime & Deployment Architecture

Status: **architecture written before implementation; implementation notes appended at the end**

## 1. Inspection summary

The current project is twelve independent Cargo packages with no root workspace. The feature crates are already UI-independent: `nova-models`, `nova-memory`, `nova-tasks`, `nova-automation`, `nova-scheduler`, `nova-events`, `nova-notifications`, `nova-improvement`, `nova-privacy`, and `nova-intelligence` contain the working Phase 1–6 functionality. `nova-agent` is a library plus two thin binaries that constructs those crates and exposes 103 routed HTTP operations through axum. `src-tauri` is only a webview shell with two commands (`get_agent_token`, `pick_memory_directory`); it does not start, own, or stop the agent.

Important existing facts:

- Both `nova-agent` binaries call the same `nova_agent::run()` (`nova-agent/src/main.rs:1-7`, `nova-agent/src/bin/nova-agent-headless.rs:1-11`).
- `run()` loads config, acquires an exclusive lock at `<automation_dir>/agent.lock`, creates every manager, emits `agent.started`, binds TCP, then serves the axum router (`nova-agent/src/lib.rs:29-325`).
- `AgentConfig` defaults to `127.0.0.1:8765` (`nova-agent/src/config.rs:125-132`).
- The Tauri frontend uses `http://127.0.0.1:8765` and a WebSocket at `/v1/events` (`src/services/agentService.ts:86-98`, `:299-306`, `:889-950`).
- The agent has one shared bearer token in `~/.nova/agent.token`; token comparison is plain string equality. Query-string and body tokens are accepted (`nova-agent/src/auth.rs:7-33`, `nova-agent/src/api/status.rs:41-58`, `nova-agent/src/api/chat.rs:127-134`).
- CORS is wildcard; there is no host/origin validation, rate limit, explicit body limit, TLS, multi-client registry, rotation, or revocation (`nova-agent/src/lib.rs:294-299`).
- `InstanceGuard` prevents two processes using the same automation directory, but does not cover independent configs that share other data directories (`nova-agent/src/service.rs:8-30`).
- Windows autostart is a user-level `schtasks` logon task, not a Windows service; immediate start spawns a detached process and discards the child handle (`nova-agent/src/service.rs:103-187`).
- Graceful shutdown already stops scheduler, monitors, bridges, automation, and tasks and emits `agent.stopping` (`nova-agent/src/lib.rs:343-386`).
- All stores use `busy_timeout = 5000`; memory and tasks also use WAL. Other stores use the default rollback journal (`nova-memory/src/store.rs:14-25`, `nova-tasks/src/store.rs:13-66`).
- Tests currently total 73 Rust tests and 32 frontend tests.

### Localhost dependencies

Production localhost references:

| Location | Purpose |
|---|---|
| `nova-agent/src/config.rs:128` | default bind `127.0.0.1:8765` |
| `src/services/agentService.ts:86-87` | frontend HTTP/WebSocket base URL |
| `nova-models/src/ollama.rs:10` | local Ollama provider at `http://127.0.0.1:11434` |
| `src-tauri/tauri.conf.json:7` and `vite.config.ts:13-15` | Vite dev server on `localhost:1420` (development only) |

The Ollama endpoint is a local model provider, not an inter-process NOVA transport. Phase 7 removes the NOVA HTTP dependency from standalone desktop mode; it does not replace the local model provider.

## 2. Architecture principles

1. **One engine, multiple runtimes.** All product behavior lives in one engine; desktop, HTTP server, and dashboard are transports over that engine.
2. **No business logic in UI or transport adapters.** Tauri commands and axum handlers only authenticate, validate transport input, and call engine/API functions.
3. **No silent background processes.** Standalone desktop owns its engine in-process and shuts it down with the window. A dashboard never owns a separate server.
4. **Local by default.** Server binds to `127.0.0.1`; remote bind requires explicit config and TLS.
5. **Capabilities are additive constraints.** Client permissions gate API access. Task permissions, trusted directories, approvals, privacy consent, and delegation scopes remain independently authoritative. A client or model instruction can never widen them.
6. **Reuse before replacement.** Existing managers, approvals, SQLite stores, event shapes, WebSocket stream, and authenticated API routes are reused.

## 3. Engine boundary

The engine will live in a new, UI-independent module `nova_agent::engine` inside the existing `nova-agent` library. A separate crate was considered, but would force duplication or inversion of the existing config, `AppState`, and API handler types. A module boundary achieves the required separation without rebuilding working Phase 1–6 code.

`nova_agent::engine` owns:

- `EngineConfig` (the existing `AgentConfig`, with new runtime/security sections).
- `EngineHandle` containing:
  - `Arc<AppState>` with all existing manager handles.
  - `Arc<AgentRuntime>` state machine.
  - the existing event broadcast channel.
  - the existing shutdown sender and bridge join handles.
  - the shared `InstanceGuard`/runtime lock.
  - the in-process axum `Router` used by both HTTP and Tauri transports.
- `Engine::start(config)` and `EngineHandle::shutdown()`.
- Lifecycle state: `Starting`, `Initializing`, `Ready`, `Paused`, `Stopping`, `Error`, `Stopped`.
- Readiness/health status and startup recovery.

The engine has no dependency on `src-tauri`, browser APIs, or any webview type. All existing manager construction and bridges move from `run()` into `engine::start()` with behavior preserved.

### Separation of responsibilities

| Component | Owns | Does not own |
|---|---|---|
| `nova_agent::engine` | managers, config, recovery, events, lifecycle, router | sockets, webview, Tauri channels |
| `nova_agent::http` | TCP bind, TLS, request limits, auth middleware, CORS/host/origin checks | task/memory/intelligence logic |
| `src-tauri` desktop runtime | in-process engine, Tauri commands/channels, window lifecycle | HTTP listener, duplicate API logic |
| `nova-server` executable | dedicated headless entry point, structured logging, server config | new engine implementation |
| frontend | deployment settings and transport selection | engine lifecycle for remote servers |

## 4. Standalone desktop mode

Default installation is standalone. At application setup, Tauri constructs an `EngineHandle` in-process using the desktop data directory. No listener socket is bound in normal desktop operation.

### Internal communication

A single Tauri command surface proxies the existing axum router in memory:

- `nova_request(method, path, body, headers)` → `Router::oneshot` → typed JSON response.
- `nova_stream(method, path, body, channel)` → calls streaming handlers such as `/v1/chat` and forwards SSE chunks over a Tauri channel.
- `nova_events(channel)` subscribes to the engine's `broadcast::Receiver<AgentEvent>` and forwards `{kind,message,timestamp}` events over a Tauri channel.

This preserves all existing handlers, request/response shapes, and event shapes. Internal desktop calls use a trusted in-process principal; no client token is required, stored in the frontend, or placed in a URL.

The frontend gains a transport module:

- desktop: Tauri invoke/channel transport;
- browser/remote dashboard: HTTP with `Authorization` header and WebSocket subprotocol-based authentication.

`agentService.ts` remains the single API facade so existing pages do not need per-endpoint changes.

### Lifecycle

- Window created → engine starts → lifecycle becomes `Ready` → frontend connects to Tauri channels.
- Window close → frontend/transport closes channels → Tauri emits shutdown → `EngineHandle::shutdown()` stops bridges, scheduler, monitors, tasks, automation, flushes state, and releases the lock.
- Unexpected termination → OS closes file locks and sockets; SQLite WAL/journal recovery happens on next start. Temporary files are created under the runtime data directory and removed during startup cleanup/shutdown where safe.
- No detached agent process is spawned by desktop mode.

## 5. Headless server mode

A new independent package `nova-server` produces `nova-server.exe`. It depends on `nova-agent` and uses the same `EngineHandle` and router. It does not require the desktop app.

Dedicated config file: `nova-server.toml` (override with `--config`). Documented settings include:

```toml
[server]
host = "127.0.0.1"
port = 8765
allow_remote = false
allowed_hosts = ["127.0.0.1", "localhost"]
allowed_origins = []
tls_cert = ""
tls_key = ""

[security]
client_store = "clients.sqlite3"
request_body_limit_bytes = 1048576
auth_failures_before_lockout = 8
auth_lockout_seconds = 60
legacy_loopback_token = false

[engine]
config = "nova-agent.toml"
```

Security enforcement:

- Default bind is `127.0.0.1`.
- `host` outside loopback requires both `allow_remote = true` and valid TLS certificate/private key; otherwise startup fails with a clear error.
- No firewall changes, router configuration, NAT traversal, or UPnP.
- Plaintext remote listening is never allowed.
- Health/readiness are public and contain no secrets; all other endpoints require client authentication.
- Server logs structured JSON to stdout and an optional log file with path rotation; credentials are never logged.

## 6. Secure communication and client permissions

### Credentials

A new `ClientStore` stores per-client records in SQLite under the server data directory:

- client ID and display name;
- random 32-byte token generated server-side and shown once;
- salted SHA-256 token hash (never plaintext);
- explicit permission set;
- created/updated/expiry/revocation timestamps;
- last used timestamp;
- failed-auth counters/lockout state.

Rotation creates a new token and invalidates the old one atomically. Revocation deletes/invalidates the token immediately; every request revalidates against the store. Comparison uses a constant-time primitive from `subtle`. Token generation uses `rand`. SHA-256 uses `sha2`; no custom cryptography.

The legacy single token remains only for explicit loopback compatibility and is disabled by default for `nova-server`. It is not accepted for remote binds. Desktop in-process traffic does not use it.

### Transport rules

- Authorization header is required for HTTP requests; query/body tokens are rejected by the new server transport.
- WebSocket authentication uses a subprotocol value, keeping credentials out of URLs.
- Origin and Host headers are validated against explicit allowlists.
- CORS is explicit, defaulting to no cross-origin origins.
- Request body size is limited by middleware before handlers run.
- Authentication failures are rate-limited per peer; locked-out requests return `429` with `Retry-After`.
- Invalid TLS certificates or hostname mismatches are client-side connection failures; the server never disables verification.

### Client permissions

`ClientPermission` categories:

- `status.read`, `models.read`
- `chat.use`
- `memory.read`, `memory.write`
- `tasks.create`, `tasks.execute`, `tasks.approve`
- `config.manage`, `clients.manage`
- `dashboard.read`
- `engine.control` (limited to explicitly exposed runtime operations; service control routes are always rejected by the server transport)

A middleware maps route prefixes/methods to required permissions before the existing handler runs. Handlers remain unchanged. Client permissions are separate from:

- task tool permissions and trusted directories;
- per-action approvals and single-use action hashes;
- privacy consent;
- delegation scopes and limits.

## 7. Dashboard mode

The dashboard is the same frontend connected over HTTP/WebSocket to a server. It never calls shutdown or service-control APIs against a server it did not start.

Dashboard features will use existing APIs plus a new aggregate endpoint:

- `GET /v1/runtime/dashboard` — connection status, lifecycle/readiness, active task summary, intelligence status, model availability, memory status, agent/delegation list, and recent diagnostics; fields are filtered by client permissions.
- `GET /v1/runtime/health` and `GET /v1/runtime/ready`.
- `GET|POST /v1/clients` and `DELETE|POST /v1/clients/:id` for authorized client management.
- Existing `/v1/tasks`, `/v1/intelligence/agents`, `/v1/models`, `/v1/memory/status`, and event stream for live updates.

Connection settings are kept in memory by default; no token is persisted by the dashboard. Reconnect uses the existing exponential-backoff pattern. A failed or closed dashboard connection never signals server shutdown.

A settings "Deployment" section will replace the need to hand-edit environment variables:

- choose standalone vs server connection;
- base URL/host/port and TLS verification;
- security summary and explicit remote warning;
- client credential create/rotate/revoke;
- health/diagnostics display;
- clear connection errors.

## 8. Runtime locking and data safety

`InstanceGuard` will be generalized to a data-root lock derived from the effective paths of memory, tasks, automation, and intelligence databases, rather than only `automation_dir`. Two runtimes that would write the same databases fail fast with a clear error.

All stores keep their own SQLite connections. Concurrent cross-process writes are not supported for the same data root; the explicit lock prevents them. WAL remains enabled where already present; adding WAL to remaining stores is deferred because it requires store-level migration testing and is not needed while cross-process writes are forbidden.

Configuration and migration errors are reported during `Engine::start()` before any socket bind. A failed startup leaves no listener and releases the lock.

## 9. Developer integration

Existing versioned endpoints remain the developer API. A manifest endpoint documents them:

- `GET /v1/developers/manifest` — version, endpoint groups, required client permission per route, event kinds, and wire types.
- Task submission uses `POST /v1/tasks` with the existing planner chain; unrestricted tool execution is never exposed.
- Chat uses the existing `/v1/chat` SSE endpoint.
- Events use the existing `/v1/events` stream with authenticated WebSocket subprotocol.
- Uniform error responses use the existing JSON error shape plus structured `error.code` where new security rules reject a request.

A generated SDK is deferred; the typed manifest plus documented TypeScript/Rust shapes are sufficient for this phase.

## 10. Executables and packaging

Targets:

- `nova-desktop.exe` — produced from `src-tauri` with the frontend embedded.
- `nova-server.exe` — produced from the new `nova-server` crate.

Tauri bundling remains host-platform based. The server executable is documented as an independent artifact and can optionally be bundled via Tauri `externalBin` after it is built. No persistent Windows service is installed automatically. Existing logon-task install remains optional and unchanged in behavior; service control remains explicit.

Documentation to add:

- `docs/installation.md` — install, first launch, standalone, server, dashboard, backup/restore, update, uninstall.
- `docs/api.md` — endpoint groups, auth, permissions, errors, streaming, events.
- `docs/security.md` — network defaults, TLS, client lifecycle, data directories, threat boundaries.

## 11. Implementation order and verification gates

1. Extract engine lifecycle without changing behavior; verify all existing tests.
2. Add Tauri in-process transport and desktop shutdown; verify desktop build/typecheck and no listener in standalone mode.
3. Add `nova-server` executable and dedicated config; verify loopback defaults and graceful shutdown.
4. Add data-root lock and runtime readiness/health.
5. Add client store, auth middleware, TLS requirement, request limits, host/origin validation, and rate limits.
6. Add dashboard aggregate/management endpoints and settings UI.
7. Add developer manifest and documentation.
8. Run full Rust/frontend suites, isolated integration smoke tests, and report actual results.

Each gate must pass before the next begins. No milestone will be marked complete on the basis of untested placeholder code.

## 12. Explicit non-goals for Phase 7

- No cloud fallback. (Optional, consent-gated cloud providers were added later for chat only; see `docs/design/cloud-providers.md`.)
- No automatic firewall, router, UPnP, or Windows Service installation.
- No second implementation of intelligence, tasks, memory, permissions, or approvals.
- No persistent dashboard storage of server credentials.
- No cross-process concurrent writes to the same SQLite data root.
- No silent background server launched by desktop mode.

## 13. Implementation notes

The implemented runtime follows this document with these concrete choices:

- `nova_agent::engine` lives in `nova-agent` rather than a new crate, reusing `AppState`, the router, and all managers directly.
- `nova-server` is an independent package producing `nova-server.exe`; `src-tauri` produces `nova-desktop.exe` (Tauri `productName: nova-desktop`).
- WebSocket credentials use subprotocol `nova-auth.<hex-token>` (hex-encoded token bytes) instead of a base64 subprotocol, keeping credentials out of URLs without a new encoding dependency.
- `InstanceGuard` locks every mutable data directory from `AgentConfig`, not only the automation directory.
- `ClientStore` uses SQLite with per-record salts, SHA-256 hashes, `subtle` constant-time comparison, rotation, revocation, expiry, and last-used tracking.
- Legacy shared-token compatibility is implemented but disabled by default and restricted to loopback.
- The dashboard aggregate endpoint is `/v1/runtime/dashboard`; field visibility is filtered by the authenticated client's permissions.
- Structured JSON logging is emitted by `nova-server` through `tracing-subscriber`'s JSON formatter.
- The axum route table itself is unchanged; the server adds only runtime, client, and manifest routes plus transport middleware.

## 14. Phase 8.3 implementation and validation addendum

Phase 8.3 did not change the architecture boundaries above; it hardened and validated the implemented remote path.

### Actual remote path

- `nova-server.exe` runs the shared engine and router with no desktop UI. Its default bind remains loopback; a non-loopback bind requires `allow_remote = true`, TLS cert/key, and exact `allowed_hosts` entries.
- `nova-desktop.exe` in remote mode is a dashboard only. It sends the client token in memory via the `Authorization` header for HTTP and the `nova-auth.<hex-token>` subprotocol for WebSockets. It never starts, stops, or configures the remote server.
- The dashboard's displayed target is the exact configured remote base URL. A failed health/status request changes the state to `disconnected`/`unauthorized`; it never falls back to the embedded engine or another server.
- Host/origin validation accepts both HTTP/1.1 `Host` and HTTP/2 `:authority`, applying the same exact allowlist and port checks. The packaged WebView2 origin (`http://tauri.localhost`) must be listed explicitly in `allowed_origins`.
- The shared event subscription uses one WebSocket with bounded reconnect backoff, suspend/restart controls, cleanup race protection, and authoritative refresh after reconnect. Duplicate subscriptions and endless retry loops were removed.
- Long-lived remote event streams are revalidated against the client store every 2 seconds; rotation, revocation, and expiry close an already-open socket.

### Validation boundary

- A temporary CA/server certificate and isolated configs/data under `%TEMP%\nova-phase8.3` were used to simulate a remote server at `192.0.2.4:18765`. Certificate validation stayed strict; invalid hostname/plaintext probes failed as required.
- API, WebSocket, dashboard/CDP, server-task/approval, and provider A/B/C evidence is recorded in `docs/phase8.3-validation.md`.
- The real two-machine (second laptop) flow remains BLOCKED because that machine was unavailable. No claim is made about real cross-host networking or an second-laptop-issued certificate.

### Known limitations

- Inference is server-host-local through Ollama at `http://127.0.0.1:11434`; there is no distributed inference node and no silent inference redirection or cloud fallback.
- Permissions gate API access, but the engine/task/memory stores are not partitioned into separate databases per client. Full per-client data isolation is not implemented.
- The dashboard holds no credentials or server data at rest; all authoritative state remains on the server host.
- No firewall, router, UPnP, Windows service, or public exposure mechanism is installed or changed.
- Concurrent start requests are guarded against duplicate task execution (`200,409` with one `task_started` event), but a full soak/load test was not performed.
