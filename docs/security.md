# NOVA security model (Phase 8.3 validated)

## Network defaults

- Standalone desktop has **no NOVA HTTP listener**. The frontend calls the in-process engine through Tauri IPC. The only local network dependency is the local model provider (Ollama on `127.0.0.1:11434`), which is not a NOVA transport.
- `nova-server.exe` binds to `127.0.0.1:8765` by default.
- Non-loopback binds require `server.allow_remote = true` plus a valid TLS certificate and private key. Startup fails otherwise. Plaintext remote servers are not possible.
- Relative TLS certificate/key, credential-store, and engine-config paths resolve from the directory containing `nova-server.toml`, not the process working directory. Explicit `--config` paths are required for CLI credential commands.
- NOVA makes no firewall changes, no router/UPnP configuration, and installs no persistent Windows service automatically.

## Credentials

- Each client has a random 32-byte token generated server-side. Only a salted SHA-256 hash is stored in `clients.sqlite3`; the plaintext token is shown exactly once at creation or rotation.
- Every request revalidates the credential. Rotation atomically replaces the hash; revocation clears it and marks the record revoked.
- Comparison uses `subtle` constant-time equality. Generation uses `rand::rngs::OsRng`. SHA-256 uses `sha2`. No custom cryptography.
- Tokens are accepted only in the `Authorization: Bearer` header. WebSocket clients use the `nova-auth.<hex-token>` subprotocol because browsers cannot set handshake headers. Tokens in URLs or JSON bodies are rejected.
- Logs are structured JSON and never include tokens. The legacy shared token is loopback-only and disabled by default.

## Request controls

Applied before handlers run for every server request:

- exact `Host` allowlist (`server.allowed_hosts`), accepting only the configured port and bracketed IPv6 forms;
- exact `Origin` allowlist plus implicit same-origin (`server.allowed_origins` is empty by default, so cross-origin browser clients are denied until configured); CORS response headers are emitted only for accepted origins;
- request body size limit (default 1 MiB);
- rejection of `token` keys in query strings and JSON bodies, case-insensitively and at any nesting depth;
- per-peer authentication failure counter with lockout and `Retry-After`; expired lockouts clear their failure count;
- route-to-permission mapping before dispatch; unmapped routes fail closed;
- service-control routes rejected unconditionally, so a dashboard cannot stop an independent server.

The desktop in-process path injects a random per-process secret only after the Tauri command is invoked. That secret never reaches the frontend or a network listener.

## Authorization boundaries

Client permissions gate API access. They are not a substitute for the engine's existing controls:

| Control | Authoritative source |
|---|---|
| Tool execution | `nova-tasks` tool registry, schemas, timeouts, cancellation |
| Filesystem/command access | `nova-tasks` permission manager and trusted directories |
| Side effects | Per-action task approvals |
| Memory storage | Pending-memory approvals and secret detection |
| Local memory/analysis | `nova-privacy` consent and setup state |
| Sub-agents | `nova-intelligence` allowed permissions, depth/count/duration/model-call limits |
| Improvement targets | Protected prefixes and bounded values |

Intelligence never grants a permission it did not receive, and a model instruction cannot widen any of the above.

## Data safety

- A data-root lock is acquired on every mutable directory before startup. A second instance sharing any directory fails fast; the OS releases locks on crash.
- All stores use `busy_timeout`; memory and tasks use WAL. Other stores keep their existing journal mode because concurrent cross-process writes are forbidden.
- Config and migration failures are reported before bind; a failed startup leaves no listener and releases the lock.
- No hidden telemetry, external bug reports, or cloud fallback exists. External privacy categories are off until explicitly enabled, even then NOVA has no built-in transmission endpoint.

## Known boundaries

- TLS certificates must be provisioned by the operator; NOVA does not obtain or renew certificates.
- Rate limiting is per observed peer address. Deployments behind a reverse proxy should terminate TLS and pass an explicit trusted-address configuration in a later phase; today the server uses the direct socket peer.
- The browser dashboard holds the token in memory only, but a page script with access to that session can use it. Use a dedicated least-privilege client credential for dashboards.

## Phase 8.3 validation notes

- Host validation now accepts the HTTP/2 `:authority` value as well as the HTTP/1.1 `Host` header. Both are checked against the exact `allowed_hosts` allowlist and port; no wildcard matching was added.
- The packaged desktop dashboard sends `Origin: http://tauri.localhost`. This origin must be listed explicitly in `allowed_origins` for a remote server. Invalid origins remain `403`.
- Long-lived WebSocket event streams are revalidated every 2 seconds. Rotation, revocation, or expiry closes an already-open socket; old HTTP tokens return `401`, new tokens return `200`, and unrelated clients are unaffected.
- A dashboard disconnect is explicit: the configured remote target stays visible and the state becomes `Server disconnected` or `unauthorized`. There is no silent fallback to the embedded engine or another server.
- Strict TLS was validated with a temporary local CA whose trust was removed after testing. Invalid hostnames and plaintext HTTP to the TLS port failed as required. No certificate-validation weakening or `--insecure` mode was used.
- Full per-client data isolation inside the engine/task stores is not implemented. Client permissions gate API access; they do not create separate databases per client.
- Real two-machine EliteBook TLS/network validation was BLOCKED because that machine was unavailable. See `docs/phase8.3-validation.md` for the complete evidence and status matrix.
