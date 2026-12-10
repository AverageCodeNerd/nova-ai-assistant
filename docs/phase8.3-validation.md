# Phase 8.3 validation report

Scope: dashboard/remote-server validation, multi-client reliability, server-side task execution, provider configurations, and targeted bug fixes. Phase 8.3 did **not** add a redesign, distributed inference, or unrelated AI features. The full Phase 8.2 suite was not repeated; the affected areas and the final regression suite were rerun.

The second laptop was not available during this phase. All validation was performed on this Windows machine using an isolated simulated remote server at `192.0.2.4:18765` with a temporary, strictly validated CA/certificate. No real two-machine result is claimed.

All test configuration, data, tokens, scripts, and evidence were kept under `C:\Users\<user>\AppData\Local\Temp\nova-phase8.3`. No service, firewall, router, port-forwarding, UPnP, or unrelated network setting was changed. No production credential was introduced.

## Final artifacts

| Artifact | Size | UTC modified | SHA-256 |
| --- | ---: | --- | --- |
| `nova-server\target\release\nova-server.exe` | 19,272,192 | `2026-11-28T04:49:38.7366159Z` | `72F5D5CAD5AE4622B41F72EF0712B3E3D9A833EED364903AA96D24D4AACC4A8E` |
| `src-tauri\target\release\nova-desktop.exe` | 24,910,336 | `2026-11-28T04:55:30.7567643Z` | `17F9D7DE170918B856A1E0DB47151EE9B51CF98F8CE1F30A8423BD8C90651C95` |

Both release binaries were rebuilt because Phase 8.3 required code changes. `npm run build:desktop` also produced MSI and NSIS bundles. The pre-existing Vite large-chunk warning remains and is not a Phase 8.3 regression.

## Build verification — PASS

- All 13 Rust manifests tested: **112 tests passed, 0 failed**.
  - `nova-server`: 32 passed (two new Host/origin authority regression tests).
  - `nova-agent`: 8 passed.
  - `src-tauri`: 1 passed.
  - Other crates: 71 passed.
- `npm run test:frontend`: **41 passed, 0 failed**.
- `npm run typecheck`: PASS.
- `npm run build`: PASS, with the pre-existing Vite large-chunk warning.
- `cargo build --release` for server and desktop: PASS.

## Results

| Area | Status | Evidence |
| --- | --- | --- |
| Architecture review and targeted fixes | PASS | Three reviews covered dashboard identity/fallback, server transport/permission boundaries, and provider topology. Fixes are listed below and verified by the release build, unit tests, API/CDP probes, and report evidence. No redesign was performed. |
| Temporary TLS trust | PASS | Generated a temporary CA (`421159BF088EF6D1A688AF4D9AB600B56A418743`) and server certificate (`308F1F4103BEB0E936E81C38453D3AAF49AEF905`, SANs: `localhost`, `nova.local.test`, `127.0.0.1`, `192.0.2.4`). CA was installed only in `CurrentUser\Root`; server cert in `CurrentUser\My`. `--insecure` and certificate-validation disabling were never used. `curl --ssl-no-revoke` was needed only because Schannel could not check revocation for the temporary CA; chain and hostname validation remained strict. |
| TLS transport | PASS | Valid host: `200`. Wrong hostname: curl exit `60`. Plaintext HTTP against the TLS port: curl exit `1`. Non-loopback bind without TLS/allowlist is rejected by config validation. Relative cert/key paths resolve from the config directory, and cert/key pairing is validated. |
| Auth and credential placement | PASS | Missing/invalid/expired credentials: `401`. Token in URL or JSON body: `400`. No credential appeared in URLs, logs, or error messages. Server logs contained zero token/Bearer matches across all evidence logs. |
| Host/origin controls | PASS | Exact host/port allowlist enforced for HTTP/1.1 `Host` and HTTP/2 `:authority`. Unexpected Host: `400`; unexpected Origin: `403`; allowed preflight: `204`. `http://tauri.localhost` was added explicitly for WebView2 origin checks; validation was not weakened. |
| Request limits and lockout | PASS | Body over 1 MiB: `413`. Auth failures lock out with `429` and `Retry-After`; restart/success clears the state. This was exercised incidentally during CDP/auth probes and covered by the existing server tests. |
| Permission isolation | PASS | Dedicated tokens for admin, dashboard, status, execute, approvals, config, manager, rotate, expiry, and WebSocket clients. Cross-permission routes returned `403`; manager self-escalation returned `403`; unknown routes fail closed. |
| Concurrent requests and credential lifecycle | PASS | 8 concurrent authenticated requests returned `200`. Rotation changed the token, old token `401`, new token `200`; revocation returned `204`, revoked token `401`, and an unrelated client stayed `200`. Expired token `401`. |
| WebSocket auth and lifecycle | PASS | 9/9 probes passed: valid handshake, invalid/missing token rejection, task event delivery, rotation closes an open socket, old HTTP token `401`, new HTTP token `200`, revocation closes an open socket, revoked HTTP token `401`. |
| WebSocket/API streams | PASS | 12/12 probes passed: one welcome event, intelligence decision stream event, one `task_created` per task, chat SSE `memory_context` and `chunk`, cancel endpoint and ended stream, socket cleanup, and authoritative `/v1/status` refresh after missed events. |
| Multi-client isolation and approval boundary | PASS | Task tool permissions and trusted directories remained separate from client permissions. `execute-cannot-change-tool-boundary` and `approvals-cannot-execute-task` returned `403`. No approval bypass was observed. |
| Server-side task execution | PASS | 20/20 probes passed. A task with the exact isolated fixture path completed and its history contained `Phase 8.3 isolated fixture`. Approval-gated `fs.create_file` stayed pending and wrote no file until approval; after approval the task completed and the file existed. Two concurrent start requests produced statuses `200,409` and exactly one `task_started` event. Task files persisted under the server host data directory, and no phase83 task file appeared in the workspace. |
| Provider configuration A | PASS | Ollama running on the server host with `gpt-oss:20b` and `qwen2.5-coder:14b`: model status `200`, model list `200`, chat SSE `200` with streamed chunks. |
| Provider configuration B | PASS | Ollama stopped: server `/health` `200`, `/v1/models/status` `200 available:false`, `/v1/models` `502`, `/v1/chat` `503`, `/v1/tasks` `503`. Failure was explicit and local; no fallback provider was used. |
| Provider configuration C | PASS | Ollama restored: status `200`, unknown model chat `404`, known model chat `200`; no new model was pulled or downloaded. Inference remained bound to `http://127.0.0.1:11434` on the server host. |
| No distributed inference or silent redirection | PASS | Code review confirmed `ModelManager::new(None)` in `nova-agent/src/engine.rs` with default local Ollama base URL. No remote inference node, cloud fallback, or hidden routing was added. |
| Dashboard authenticated remote identity | PASS | Final release desktop with admin token showed top bar `Server IDLE`, target `https://192.0.2.4:18765`, `Connection target: https://192.0.2.4:18765 · authenticated`, badge `IDLE`, and client-management controls. |
| Dashboard least-privilege behavior | PASS | Dashboard token showed `Server IDLE` and authenticated target, hid client records, and hid client-management controls. Invalid token showed `Server disconnected`, `unauthorized`, and `Credential rejected (HTTP 401): invalid credential`. |
| Dashboard disconnected vs idle and reconnect | PASS | With the server stopped, the dashboard showed `Server disconnected` while keeping the remote target `https://192.0.2.4:18765`. After restart, it recovered to `Server IDLE`. No silent fallback to local/embedded or another server was observed. |
| Dashboard credential persistence and URL hygiene | PASS | WebView2 `localStorage`, `sessionStorage`, and cookie counts were all `0` for admin, least-privilege, and invalid states. CDP captured 43 Authorization-header requests and no credential in any request URL. |
| Forbidden changes | PASS | No cloud fallback, hidden telemetry, automatic persistent service, firewall/router/port-forwarding/UPnP change, or real production credential was introduced. No public internet exposure was created. |

## Defects found and resolved during Phase 8.3

1. **HTTP/2 Host validation rejected WebView2 requests.** The server read only the HTTP/1.1 `Host` header, while WebView2/Chromium sent `:authority`; dashboard requests returned `400 unaccepted Host header`. Server-side authority extraction now accepts either form and applies the same exact allowlist/port checks. Two regression tests were added (`nova-server/src/security.rs`).
2. **WebView2 origin was not allowed.** Desktop requests used `Origin: http://tauri.localhost`. The simulated-server config now explicitly allows `http://tauri.localhost` and `https://tauri.localhost`; validation remains exact and no wildcard was added.
3. **Deployment badge could remain stale after disconnect.** The dashboard used only the deployment request result for its badge. It now also requires the shared agent connection state, so a stopped server shows `disconnected` instead of a stale `IDLE`.
4. **Remote event stream cleanup/reconnect hazards.** Frontend changes added shared WebSocket subscription, `restartEvents()`/`suspendEvents()`, async-cleanup race protection, reconnect refresh signals, and bounded reconnect backoff. Duplicate subscriptions and endless retry loops were removed.
5. **Strict remote URL validation.** `src/services/connectionValidation.ts` rejects plaintext HTTP for non-loopback, credentials in URLs, paths/queries/fragments, and malformed schemes.
6. **Server/engine boundary fixes.** TLS cert/key pairing, IPv6/`localhost` bind handling, non-loopback allowlist requirement, task config route permissions, unknown client delete errors, `is_credential_current()`, `EventAuthGuard` revalidation every 2 seconds, client-management grant restriction, strict CLI `--ttl`/`--permissions`, and isolated absolute data directories from `nova-server init`.
7. **Legacy engine token path.** `nova-server` now writes `engine.token` beside the server config instead of `C:\Users\<user>\.nova\agent.token`; the server release binary was rebuilt after this fix.
8. **Remote task error text.** The dashboard now reports a remote-server-specific task error instead of implying the local engine failed.

Transient harness issues during validation (stale rotated test credentials in `tokens.json`, a probe expecting `200` from the cancel endpoint which correctly returns `204`, and Node's built-in WebSocket lacking a custom CA option) were corrected in the local probe scripts. They were not product failures.

## Blocked

- **Real two-machine (second laptop) validation — BLOCKED.** The second laptop was not available, so no actual second-machine TLS hostname, LAN path, dashboard-to-remote-server flow, or cross-host persistence test was possible. All remote results above are simulated on one machine.
- **Actual second-laptop-issued certificate/hostname validation — BLOCKED.** Only a temporary local CA/certificate was validated under strict trust.

## Not tested

- Long-duration soak/load beyond the 8-request concurrency probe and short event streams.
- Subjective visual appearance of dashboard pixels; CDP verified DOM text, URLs, request headers, storage, and status only.
- Windows Service installation, firewall rules, router configuration, UPnP, and public internet exposure: intentionally not attempted or changed.
- Any remote inference node or cloud provider: intentionally not implemented or configured.

## Evidence

Primary evidence under `C:\Users\<user>\AppData\Local\Temp\nova-phase8.3`:

- `evidence\api-probes.json` — 41/41 API/TLS/auth/permission/concurrency probes.
- `evidence\ws-probes.json` — 9/9 WebSocket auth/event/rotation/revocation probes.
- `evidence\ws-stream-probes.json` — 12/12 stream, interruption, cleanup, and refresh probes.
- `evidence\provider-probes.json` — 13/13 provider A/B/C probes.
- `evidence\task-probes.json` — 20/20 server task, approval, duplicate-execution, and persistence probes.
- `evidence\dashboard-cdp.json` — final release desktop remote identity, least privilege, invalid credential, URLs, headers, and storage.
- `evidence\dashboard-reconnect-status.json` and `evidence\dashboard-reconnect-connected.json` — disconnected then reconnected states.
- `evidence\tokens.json` — one-time test credentials used only by the probe scripts; the file and the test clients were revoked/removed during cleanup.
- `logs\server-stdout-*.log`, `logs\server-stderr-*.log`, `logs\ollama-*.log` — structured runtime logs.
- `run-api-probes.ps1`, `ws-probes.mjs`, `ws-stream-probes.mjs`, `run-provider-probes.ps1`, `run-task-probes.ps1`, `cdp-dashboard.mjs`, `cdp-reconnect.mjs`, `launch-dashboard.py` — reproducible probe runners.
- Workspace documentation: `docs/installation.md`, `docs/security.md`, `docs/phase7-architecture.md`.

## Final status

- **PASS**: build verification, targeted reliability/security fixes, simulated remote TLS transport, auth/token placement, host/origin controls, permission isolation, concurrent requests, credential rotation/revocation/expiry, WebSocket auth/events/streams/interruption/cleanup, server-side task execution, approval gating, no duplicate execution, server-host persistence, provider configurations A/B/C, dashboard identity/least privilege/reconnect, and forbidden-change checks.
- **FAIL**: none unresolved.
- **BLOCKED**: real two-machine (second laptop) validation; real second-laptop certificate/hostname validation.
- **NOT TESTED**: long-duration soak, visual pixel appearance, service/firewall/router/UPnP/public exposure, and distributed/cloud inference.

All Phase 8.3 test listeners and the temporary CA/certificate trust were removed after evidence capture. The unrelated debug process PID `20792` (`nova-agent.exe`, port `18766`) was left running. Phase 8.4 was not started.
