# NOVA security model (Phase 8.3 validated)

## Network defaults

- Standalone desktop has **no NOVA HTTP listener**. The frontend calls the in-process engine through Tauri IPC. The only local network dependency is the local model provider (Ollama on `127.0.0.1:11434`), which is not a NOVA transport.
- The desktop webview runs under a Content Security Policy (`src-tauri/tauri.conf.json`): scripts only from the app itself, no plugins or framing, images limited to the app plus `data:`/`blob:`, and network connections limited to Tauri IPC, HTTPS/WSS, and plain HTTP/WS on loopback (matching the dashboard URL rules). `devCsp` is unset so the Vite dev server keeps working.
- `nova-server.exe` binds to `127.0.0.1:8765` by default.
- The legacy `nova-agent` HTTP listener sends CORS headers only for the exact origins in `ALLOWED_CORS_ORIGINS` (`nova-agent/src/lib.rs`: the Tauri webview origins and the Vite dev server on port 1420). It previously allowed any origin.
- Non-loopback binds require `server.allow_remote = true` plus a valid TLS certificate and private key. Startup fails otherwise. Plaintext remote servers are not possible.
- Relative TLS certificate/key, credential-store, and engine-config paths resolve from the directory containing `nova-server.toml`, not the process working directory. Explicit `--config` paths are required for CLI credential commands.
- Optional cloud model providers (Anthropic, OpenAI, OpenRouter, OpenAI-compatible services) are off by default. The **engine**, not the webview, contacts them, over HTTPS with the shared rustls policy (plain HTTP only for a loopback service such as LM Studio). They are used only when the `cloud_models` consent is on, the provider is enabled, and the chosen model id names that provider; there is no fallback in either direction. See `docs/design/cloud-providers.md`.
- The desktop app checks GitHub Releases for a signed `latest.json` at start-up and at most daily (switchable on the first-run screen and in Settings → Updates). Updates are verified against the public key in `tauri.conf.json` before installing and install only after a click. See `docs/releasing.md`.
- NOVA makes no firewall changes, no router/UPnP configuration, and installs no persistent Windows service automatically.

## Credentials

- Each client has a random 32-byte token generated server-side. Only a salted SHA-256 hash is stored in `clients.sqlite3`; the plaintext token is shown exactly once at creation or rotation.
- Every request revalidates the credential. Rotation atomically replaces the hash; revocation clears it and marks the record revoked.
- Comparison uses `subtle` constant-time equality. Generation uses `rand::rngs::OsRng`. SHA-256 uses `sha2`. No custom cryptography.
- Tokens are accepted only in the `Authorization: Bearer` header. WebSocket clients use the `nova-auth.<hex-token>` subprotocol because browsers cannot set handshake headers. Tokens in URLs or JSON bodies are rejected.
- Logs are structured JSON and never include tokens. The legacy shared token is loopback-only and disabled by default.
- Cloud provider API keys are stored in `providers/provider-keys.toml` (owner-only, checked on every load; a loose file stops startup), separate from settings and from `nova-agent.toml`. They are write-only through the API, redacted in `Debug`/`Display`, and never logged. A provider's 401 text is not passed on because some providers echo part of the key. `/v1/providers/*` needs the dedicated `providers` client permission.
- The Models page reads the processor, memory, graphics cards and free disk space locally. NOVA doesn't send them anywhere. **Download** asks the local Ollama to fetch a model, and Ollama then contacts its own library on the internet. The API only accepts models from NOVA's built-in list. In `nova-server` it needs the `config` permission, because it describes the host and fills its disk.
- Saved chats are in `conversations/conversations.sqlite3` inside the automation data folder, owner-only and **not encrypted**. SQLite `secure_delete` overwrites deleted chats in the file; backups and file-system snapshots are outside its reach. Secret detection covers memories, not chats, so a password typed into a chat is saved with it. Settings → Chats turns saving off or deletes every chat. `nova-server` denies `/v1/conversations` to all clients, because permission to chat must not reveal earlier chats.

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
| Filesystem/command access | `nova-tasks` permission manager and trusted directories, for tasks and for chat with files. Chat gets file tools only, never `command.execute`. The root, the home folder itself and system folders cannot be trusted |
| Side effects | Per-action task approvals; in chat with files, every create, edit, move and delete waits for an approval in the chat |
| Memory storage | Pending-memory approvals and secret detection |
| Local memory/analysis | `nova-privacy` consent and setup state |
| Cloud models | `cloud_models` consent (checked per request; withdrawal stops a streaming cloud reply) and `cloud_memory_context` consent for memories; tasks and intelligence stay local |
| Sub-agents | `nova-intelligence` allowed permissions, depth/count/duration/model-call limits |
| Improvement targets | Protected prefixes and bounded values |

Intelligence never grants a permission it did not receive, and a model instruction cannot widen any of the above.

## Data safety

- A data-root lock is acquired on every mutable directory before startup. A second instance sharing any directory fails fast; the OS releases locks on crash.
- All stores use `busy_timeout`; memory and tasks use WAL. Other stores keep their existing journal mode because concurrent cross-process writes are forbidden.
- Config and migration failures are reported before bind; a failed startup leaves no listener and releases the lock.
- No hidden telemetry, external bug reports, or cloud fallback exists. External privacy categories are off until explicitly enabled. The only built-in transmission is chat with a cloud model the user configured and selected; the other external categories still have no transmission endpoint.

## Known boundaries

- TLS certificates must be provisioned by the operator; NOVA does not obtain or renew certificates.
- Rate limiting is per observed peer address. Deployments behind a reverse proxy should terminate TLS and pass an explicit trusted-address configuration in a later phase; today the server uses the direct socket peer.
- The browser dashboard holds the token in memory only, but a page script with access to that session can use it. Use a dedicated least-privilege client credential for dashboards.

## Phase 8.3 validation notes

- Host validation now accepts the HTTP/2 `:authority` value as well as the HTTP/1.1 `Host` header. Both are checked against the exact `allowed_hosts` allowlist and port; no wildcard matching was added.
- The Windows packaged desktop dashboard sends `Origin: http://tauri.localhost`. This origin must be listed explicitly in `allowed_origins` for a remote server. The Linux/WebKitGTK origin has not been captured on a native desktop; capture and add that exact literal value rather than adding `*` or `null`. Invalid origins remain `403`.
- Long-lived WebSocket event streams are revalidated every 2 seconds. Rotation, revocation, or expiry closes an already-open socket; old HTTP tokens return `401`, new tokens return `200`, and unrelated clients are unaffected.
- A dashboard disconnect is explicit: the configured remote target stays visible and the state becomes `Server disconnected` or `unauthorized`. There is no silent fallback to the embedded engine or another server.
- Strict TLS was validated with a temporary local CA whose trust was removed after testing. Invalid hostnames and plaintext HTTP to the TLS port failed as required. No certificate-validation weakening or `--insecure` mode was used.
- Full per-client data isolation inside the engine/task stores is not implemented. Client permissions gate API access; they do not create separate databases per client.
- Real two-machine (second laptop) TLS/network validation was BLOCKED because that machine was unavailable. See `docs/phase8.3-validation.md` for the complete evidence and status matrix.
