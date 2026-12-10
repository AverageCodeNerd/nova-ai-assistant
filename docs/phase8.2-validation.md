# Phase 8.2 validation report

Scope: headless Windows server validation with the actual release executable, dashboard connectivity, and supplied-logo integration. Phase 8.3 was not started.

All tests used isolated configuration/data under `C:\Users\<user>\AppData\Local\Temp\nova-phase8.2`. No service, firewall, router, or UPnP changes were made; no public port was exposed; no real production credentials were introduced.

## Final artifacts

| Artifact | Size | UTC modified | SHA-256 |
| --- | ---: | --- | --- |
| `nova-server\target\release\nova-server.exe` | 19,260,416 | `2026-11-28T03:49:27.7552045Z` | `40B1351D236468A316F2A9E15B68437781A8E3925702A3620FE7E0AA3160E863` |
| `src-tauri\target\release\nova-desktop.exe` | 24,916,992 | `2026-11-28T03:58:44.5554762Z` | `FF98A3E5548C5121E3C3E74DB37978A6A7D01400FD9AD58548CC6E02DEB21975` |

The desktop release binary was rebuilt after the final dashboard credential-validation fix. The server binary was not changed after its final release build and validation.

## Build verification — PASS

- All 13 Rust manifests tested; **104 tests passed, 0 failed**.
  - `nova-server`: 25 passed.
  - `nova-agent` (shared engine/API): 7 passed.
  - `src-tauri`: 1 passed.
  - Other crates: 71 passed.
- `npm run test:frontend`: **35 passed, 0 failed**.
- `npm run typecheck`: PASS.
- `npm run build`: PASS. The pre-existing Vite large-chunk warning remains; it is not a Phase 8.2 regression.
- `cargo build --release` for the Tauri crate: PASS.

## Results

| Area | Status | Evidence |
| --- | --- | --- |
| Logo provenance and generation | PASS | Original `logo.png` preserved: PNG 1500×1500, SHA-256 `609FE582EA2F2686D0FF76E202C32367D9C8C0A2BDA173032D83BBD32D9D19FA`. Every derived asset and its derivation is recorded in `docs/branding.md`: `public/nova-logo.png` exact copy, `public/nova-favicon.png` 64×64, Tauri PNG/ICO frames derived uniformly. No substitution or image generation. |
| Logo asset delivery and DOM placement | PASS | CDP reload of the final desktop webview captured no failed or 4xx asset requests. `/nova-logo.png` and `/nova-favicon.png` both returned `200 image/png`. Sidebar image: `src=/nova-logo.png`, `naturalWidth=1500`, `naturalHeight=1500`, computed `24px × 24px`, `object-fit: contain`. Privacy gate uses `<img class="privacy-gate-logo" src="/nova-logo.png">`; CSS is `32px × 32px`, `object-fit: contain`; collapsed sidebar class is `18px × 18px`. No recolor, gradient, animation, or decorative effect was added. |
| Visual logo appearance | NOT TESTED | This model cannot view image pixels. Asset bytes, URLs, dimensions, DOM placement, and CSS geometry were verified; subjective visual appearance was not. |
| Headless server startup and runtime independence | PASS | Release server ran with `MainWindowHandle=0`, bound to default `127.0.0.1:8765`, emitted structured JSON logs, and reported shared engine `IDLE`. Server-only operation worked with no desktop process. Closing the desktop dashboard left the server alive with `/health` still `200`. |
| Public/health/ready/status/dashboard/manifest endpoints | PASS | Public endpoints returned `200`. Authenticated dashboard/status/manifest requests returned expected data. |
| API authentication and token placement | PASS | Missing, invalid, and expired tokens returned `401`. Tokens in query strings (lower/upper/bare names) and JSON bodies (lower/case/nested forms) returned `400`. Missing/lowercase bearer headers returned `401`. Unknown routes returned `403` with `__denied__`. No token appeared in logs or unrelated endpoints. |
| Credential lifecycle | PASS | Created client produced one-time 64-character hex token; authenticate `200`; API rotate `200` changed token; old token `401`, new token `200`; revoke `204`, revoked token `401`; expiry rejected with `401`. Store contains salted hashes, not plaintext. CSPRNG generation, salted hashing, and constant-time comparison were verified in code/tests. |
| Permission isolation | PASS | Independent tokens for `status`, `models`, `chat`, `memory_read`, `memory_write`, `tasks`, `execute`, `approvals`, `config`, `clients`, `dashboard`, and `engine_control` were created and probed. Each target route allowed its own permission and each cross-permission route returned `403`. All `/v1/service/*` routes were rejected `403` even with an admin token; unknown routes fail closed with `DENIED_PERMISSION`. |
| Network controls | PASS | Non-loopback bind without TLS was rejected with an explicit config error. Host exactness/IPv6 checks returned `200` for allowed hosts and `400` for bad hosts/ports; uppercase `localhost` was accepted. CORS preflight from an allowed Origin returned `204` with `Access-Control-Allow-Origin`; an evil Origin returned `403`. Request body of 1,048,642 bytes returned `413`. Auth lockout returned `429` with `Retry-After: 2`, reset after expiry, and re-locked on the next failure. |
| TLS | PASS | Real local TLS handshake with the generated certificate returned `200` (`ssl_verify=0` for the self-signed test cert). Wrong CA failed with curl exit `60`; plaintext request to the TLS port failed with exit `1`. Graceful shutdown worked under `axum-server` 0.7 using its `Handle`. |
| Dashboard/CDP validation | PASS | Final release desktop connected to the running server using token auth; final badge `IDLE`; summary showed `Tasks: 2 total · 0 active · 0 awaiting approval` and `Models: available · Ready: yes`. Client create, rotate (old token `401`, new `200`), and revoke (revoked token `401`) were exercised through the UI. Invalid token produced `unauthorized` and `Credential rejected (HTTP 401): invalid credential`; reconnect with the valid token restored `IDLE` and client management. |
| Dashboard credential persistence | PASS | After the final rebuild, webview `localStorage`, `sessionStorage`, and `document.cookie` were empty. No token value was found in dashboard desktop files or stdout/stderr logs. |
| Lifecycle and SQLite integrity | PASS | Three consecutive graceful Ctrl+Break shared-engine shutdowns exited with code `0` and clean logs. Forced termination was isolated: a subsequent start on the same data directory was healthy and later shut down cleanly. Duplicate data-directory start was rejected with no listener. Separate data directories ran concurrently on ports `8765` and `8771`. All 56 isolated SQLite files passed `PRAGMA integrity_check`; persistence survived restarts. |
| Ollama resilience | PASS | With Ollama unavailable at/before startup: `/v1/models/status` returned `200 available:false`, `/v1/models` `502`, `/v1/chat` `503`, and `/v1/tasks` `503` with a provider-unavailable JSON error, while server `/health` stayed `200`. Ollama was stopped after startup with the same graceful failures. During an active SSE generation, stopping Ollama produced `{"type":"error","error":"stream error: error decoding response body"}`, stream exit `0`, no panic, and server health `200`. Restart/reconnect restored `available:true` and model discovery listed `gpt-oss:20b` and `qwen2.5-coder:14b`. NOVA invoked no model pull/download. |
| Forbidden changes | PASS | No cloud fallback, hidden telemetry, automatic persistent service, firewall/router/port-forwarding/UPnP change, or real production credential was introduced. |

## Defects found and resolved during Phase 8.2

- WebSocket auth subprotocol was not echoed by the handler; browsers would reject the handshake. The handler now preserves and echoes only `nova-auth.*` subprotocols, with a regression test.
- Windows `Ctrl+Break` was not covered by `tokio::signal::ctrl_c()`; the shared engine now handles it explicitly for graceful shutdown.
- TLS relative certificate/key paths were resolved from the process working directory; they now resolve from the config directory.
- Invalid `clients --config` could fall back to another store; it now fails explicitly.
- `axum-server` 0.7 TLS graceful shutdown now uses its `Handle`.
- Host allowlist validation lacked exact port/IPv6 handling; now exact and normalized.
- Token-in-body rejection was case-sensitive/shallow; now case-insensitive and recursive.
- Auth lockout did not reset after expiry; now resets and re-locks on the next failure.
- Service-control routes could be reached before the unconditional denial; now always rejected.
- CORS headers were missing for allowed origins; now emitted, with evil origins rejected.
- Permission mapping was too broad for status/approvals and unmapped routes; status requires `status`, approvals requires `approvals`, and unmapped routes use `DENIED_PERMISSION`.
- The desktop Deployment UI treated public `/health` as proof of authentication, so an invalid token could appear ready. It now requires an authenticated `/v1/status` response and shows an explicit credential-rejection error. The desktop release binary was rebuilt after this fix.
- Build-time `VITE_AGENT_TOKEN` fallback was removed from `novaTransport.ts`.

## Notes

- An existing CSS import in `src/styles/base.css` loads Google Fonts; CDP observed an outbound `fonts.gstatic.com` asset request. This is pre-existing, not telemetry or a cloud fallback, and was not introduced by Phase 8.2. No server-side public exposure was created.

## Evidence

Primary evidence under `C:\Users\<user>\AppData\Local\Temp\nova-phase8.2`:

- `final-http-probes.txt`
- `final-network-probes.txt`
- `final-permission-probes.txt`
- `final-ollama-probes.txt`
- `ollama-midstream.txt`
- `stdout-1.log`, `stdout-2.log`, `stdout-3.log`, `crash-1.out`, `crash-2.out`, `after-crash-clean.out`
- `dashboard-desktop\stdout.log`, `dashboard-desktop\stderr.log`
- CDP network capture via `nova82-cdp-network.mjs`
- Workspace documentation: `docs/branding.md`, `docs/security.md`, `docs/installation.md`, `docs/phase7-architecture.md`

## Final status

- **PASS**: build, headless server, API/auth, credentials, permissions, network/TLS, dashboard, lifecycle, runtime independence, Ollama resilience, branding provenance and asset/DOM integration.
- **FAIL**: none.
- **BLOCKED**: none.
- **NOT TESTED**: subjective visual appearance of the logo image.

All Phase 8.2 test listeners were stopped. The unrelated debug process PID `20792` (`nova-agent.exe`, port `18766`) was left running.
