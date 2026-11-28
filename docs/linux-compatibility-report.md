# NOVA Linux compatibility report and implementation plan

Status: **L0 and L1 implemented and Windows-regression tested**. L2-L10 are not started. No Linux build or runtime validation has been performed.

Date: 2026-11-28

Implementation update: 2026-11-28 (see section 13).

## 1. Scope and evidence

This report covers the complete NOVA repository, including:

- 13 Rust manifests and their source/tests
- Tauri desktop shell and frontend transport code
- installation, security, architecture, API, branding and Phase 8.x validation docs
- packaging configuration and release artifacts
- process, filesystem, credential, TLS, service and logging behavior

Four static audits were performed in parallel: Rust/platform coupling, Tauri/desktop/Wayland, packaging/docs/tests, and security/network/services. Their findings were cross-checked against the relevant source files.

A fresh Windows regression baseline was also run before any changes:

| Check | Result |
|---|---:|
| Rust tests, 13 manifests | 112 passed, 0 failed |
| Frontend tests | 41 passed, 0 failed |
| TypeScript typecheck | PASS |
| Production frontend build | PASS |

The frontend build emitted only the existing large-chunk warning. That is not a Linux blocker.

**Important limitation:** no Linux build or runtime execution has been performed yet. Statements about Linux behavior below are static-analysis conclusions or design requirements, not validation claims. The exact Linux/WebKitGTK `Origin` header, package installation behavior, KDE Wayland integration, and permission bits must be verified on a real Linux system during the validation phase.

Authoritative references used for the Linux design:

- Tauri v2 prerequisites: <https://v2.tauri.app/start/prerequisites/>
- Tauri v2 distribution overview: <https://v2.tauri.app/distribute/>
- Tauri v2 Debian packaging: <https://v2.tauri.app/distribute/debian/>
- Tauri v2 RPM packaging: <https://v2.tauri.app/distribute/rpm/>
- Tauri v2 AppImage packaging: <https://v2.tauri.app/distribute/appimage/>
- Tauri v2 Linux signing: <https://v2.tauri.app/distribute/sign/linux/>
- XDG Base Directory Specification 0.8: <https://specifications.freedesktop.org/basedir-spec/latest/>
- Desktop Application Autostart Specification 0.5: <https://specifications.freedesktop.org/autostart-spec/latest/>
- Desktop Entry Specification 1.5: <https://specifications.freedesktop.org/desktop-entry-spec/latest/>
- systemd.service(5): <https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html>
- Secret Service API Draft: <https://specifications.freedesktop.org/secret-service-spec/latest/>

---

## 2. Executive verdict

Linux support is **achievable without rewriting the shared application core**.

No unconditional Linux compilation blocker was found. The Windows-specific code is mostly target-gated with `cfg(windows)` or `cfg(not(windows))`, and `windows-sys` is a target-scoped dependency. The portable core includes SQLite stores, task planning, path authorization, config resolution, graceful shutdown, logging, Tauri IPC, and the hardened server security middleware.

The real work is behavioral, operational and packaging-related:

1. **Secret file permissions are not safe by default on POSIX.** Tokens and credential stores are written with ordinary `fs::write`/SQLite creation, so a common Linux `umask` can leave them world-readable.
2. **Startup/lifecycle integration is Windows-only.** `schtasks` has no Linux equivalent in the current code, and immediate start is not detached on Unix.
3. **Default paths are Windows-shaped and not XDG-aware.** Data and token defaults use `USERPROFILE` first, then `HOME`, then `"."`, and construct paths with formatted strings.
4. **Remote desktop mode depends on WebView origin behavior that is undocumented for Linux.** The Windows WebView2 origin is documented; the Linux/WebKitGTK origin must be observed and explicitly configured, never wildcarded.
5. **Outbound `reqwest` TLS is platform-dependent by default.** Windows uses Schannel; Linux currently pulls native-tls/OpenSSL. Both should be pinned to an explicit rustls configuration with documented trust roots.
6. **Linux tools are assumed to exist.** The disk and process tools shell out to `df` and `ps`, with soft-fallback parsing that can return misleading values.
7. **Packaging, CI, license metadata and Linux docs are effectively absent.** `.deb`, `.rpm` and AppImage support requires explicit configuration and validation.
8. **Test coverage for the full repository is not exposed through npm.** `npm run test:rust` covers only `nova-agent` and `nova-server`, not all 13 manifests.

The recommended approach is a small platform abstraction layer, not a Linux fork of the application logic. Windows behavior must remain unchanged unless a change is explicitly security-hardening and validated.

---

## 3. Current portable core — do not rewrite

The following areas are already cross-platform and should remain intact except for narrow, tested changes:

- **Graceful shutdown:** `nova-agent/src/engine.rs:70-145` handles Ctrl+C, Unix SIGTERM, Windows Ctrl+Break and internal shutdown, then runs idempotent cleanup.
- **Instance locking:** `nova-agent/src/service.rs:8-51` uses `fs2::FileExt`, which works on both platforms.
- **Config-relative server paths:** `nova-server/src/config.rs:165-234` resolves cert/key, engine config and client-store paths relative to the config file.
- **Server inbound TLS:** `nova-server/src/main.rs:152-171` uses `axum-server` with `tls-rustls` and PEM files. No Schannel or OS certificate-store dependency exists in product code.
- **Server security middleware:** `nova-server/src/security.rs` contains exact Host/`:authority` and Origin checks, Bearer-only credentials, WebSocket subprotocol auth, no token in URL/body, lockout, body limits, least-privilege route mapping, and service-control denial. It is OS-independent and should be reused unchanged.
- **Client credential model:** `nova-server/src/client_store.rs` uses salted hashes, one-time display, rotation and revocation. Keep this model.
- **Desktop IPC boundary:** `src-tauri/src/lib.rs:79-121` constructs the internal-secret marker inside Rust; the frontend never sees the secret and no localhost HTTP listener is opened in embedded mode.
- **Frontend URL validation:** `src/services/connectionValidation.ts` already rejects embedded credentials, remote plaintext HTTP, paths, queries and fragments.
- **Path authorization:** `nova-tasks/src/paths.rs:5-56` canonicalizes trusted roots, rejects traversal, and requires containment. `builtin.rs` skips symlink entries and executes programs with argument arrays, not shell strings.
- **SQLite stores:** all crates use `rusqlite` with `bundled`; no system SQLite dependency exists.
- **Logging:** stdout/env-filter tracing in the agent and JSON stdout tracing in the server. No Windows Event Log dependency exists.
- **SQLite WAL/busy timeouts, scheduler, monitors, bridges, notifications, privacy, improvement, intelligence and memory logic:** portable.
- **Tauri IPC detection and embedded transport:** `src/services/novaTransport.ts:27-35,90-168` is platform-neutral.

Do not introduce platform branching into these shared paths. Put platform decisions behind the abstractions in section 5.

---

## 4. Compatibility matrix

Legend:

- **OK** — portable or already target-gated; no implementation change expected.
- **Needs work** — compiles/runs today but behavior, security or operability is insufficient for first-class Linux support.
- **Blocker** — must be resolved before declaring Linux support.
- **Docs only** — code is usable; documentation/examples must change.
- **Unverified** — requires a real Linux run before any claim is made.

| Area | Status | Summary |
|---|---|---|
| Rust toolchain / crate compilation | OK | No unconditional Linux compile blocker found. |
| Tauri v2 build model | Needs work | Standard Tauri, but Linux native prerequisites are undocumented. |
| Config/data directories | Needs work | `~/.nova` and `USERPROFILE`-first defaults; no XDG resolver. |
| Secret file permissions | **Blocker** | Tokens and credential DB can be world-readable under common umasks. |
| Startup / autostart / lifecycle | **Blocker** | Windows `schtasks`; Linux install/uninstall/status unsupported; start not detached. |
| Inbound server TLS | OK | PEM + rustls on both platforms; keep unchanged. |
| Outbound provider TLS | Needs work | `reqwest` default features differ by OS; pin rustls trust policy. |
| Host/Origin/CORS/WS auth | **Unverified** | Middleware is portable; Linux WebView origin must be observed and configured. |
| Credential storage | Needs work | No OS keyring dependency, but POSIX file permissions must be enforced. |
| Filesystem tools | Needs work | `df` and `ps` external dependencies; soft parsing can misreport. |
| Path safety | Needs work | Core checks portable; fix verbatim-prefix lossy conversion and backslash normalization. |
| Desktop folder picker | Needs work | `rfd` uses XDG portal on Linux; parent window and error reporting missing. |
| Clipboard copy | Needs work | `navigator.clipboard` may be unavailable in WebKitGTK custom origin. |
| Icons / GTK app ID / bundle metadata | Needs work | PNG source exists but is not in Tauri bundle icon list; no Linux metadata. |
| Logging / diagnostics | OK | stdout/stderr; journald is an operator concern. |
| Packaging RPM / deb / AppImage | Needs work | No explicit targets, metadata, license, external server binary or CI. |
| Tests / CI | Needs work | No Linux matrix; `test:rust` covers only 2 of 13 manifests. |
| Docs / examples | Needs work | Windows `.exe`, `C:\certs`, `C:/Users/...` throughout. |
| Firewall/router/UPnP | OK | No product code changes anything; keep operator-controlled. |

---

## 5. Detailed findings

### 5.1 High: POSIX secret permissions are not enforced

Evidence:

- `nova-agent/src/auth.rs:23-33`: token generated with `Uuid::new_v4()` and persisted using `fs::write` after `create_dir_all`.
- `nova-agent/src/config.rs:308-317`: default token path is `~/.nova/agent.token`, with `"."` fallback.
- `nova-server/src/main.rs:88-100`: server generates `engine.token` beside the config file; the write itself still follows the ordinary token path.
- `nova-server/src/client_store.rs:41-47`: credential-store directory and SQLite file are created without explicit mode.
- `nova-agent/src/service.rs:32-40`: data directories and lock files are created without explicit mode.

On Windows, default profile ACLs provide some implicit protection. On Linux, a typical `umask` of `022` creates directories as `0755` and files as `0644`, allowing other local users to read tokens and credential hashes.

Required fix:

- Add a shared POSIX permission helper.
- Create secret/data directories as `0700`.
- Create token, key, credential-store and lock files as `0600`.
- Use `std::os::unix::fs::OpenOptionsExt::mode(0o600)` on Unix; leave Windows behavior unchanged.
- Remove the `"."` fallback for secret paths; fail startup with a clear error if no safe home/config location can be resolved.
- Do not add a mandatory GNOME/KWallet dependency. An optional Secret Service backend can be evaluated later; the restrictive file backend remains the baseline.

Security properties to preserve: server-side salted hashes, one-time token display, rotation/revocation, constant-time comparison, and zero token logging.

### 5.2 High: startup and process lifecycle are Windows-only

Evidence:

- `nova-agent/src/service.rs:96-122`: status derived from Windows task query.
- `nova-agent/src/service.rs:124-165`: install uses `schtasks /Create`; non-Windows returns `"startup integration is currently Windows-only"`.
- `nova-agent/src/service.rs:167-184`: uninstall uses `schtasks /Delete`.
- `nova-agent/src/service.rs:186-207`: immediate start uses `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP` only on Windows.
- `nova-agent/src/service.rs:210-224`: non-Windows `query_task()` always returns `None`.
- `nova-agent/src/api/service.rs:56-124`: status/install/uninstall/start/stop/restart endpoints are exposed.
- `nova-server/src/security.rs:122-130`: `/v1/service/*` is denied before authentication and lockout.

Required fix:

- Introduce a `StartupIntegration` trait with `install`, `uninstall`, `status` and `start`.
- Windows implementation: keep existing `schtasks` behavior unchanged.
- Linux implementation: explicit opt-in **systemd user unit** (`systemctl --user`) or XDG autostart `.desktop`. Prefer systemd user for headless server lifecycle; use XDG autostart only for desktop-session convenience.
- No automatic installation, no administrator privileges, and no changing firewall/router state.
- Use `Command::arg("--config").arg(path)` instead of a Windows-quoted command string.
- Unix immediate start must create a new session/process group and discard stdio, or delegate to `systemctl --user start`.
- Keep remote service-control denied. Local UI may expose status/install controls only where the local implementation exists.
- Status strings must be accurate: do not report “logon task installed” on Linux.

### 5.3 High: paths are Windows-first and not XDG-aware

Evidence:

- `nova-agent/src/config.rs:188-217`: memory/tasks/automation dirs use `USERPROFILE`, then `HOME`, then `"."`, via formatted strings.
- `nova-agent/src/config.rs:221-267`: remaining directories derive from `automation_dir()` via string formatting.
- `nova-agent/src/config.rs:308-317`: token path follows the same pattern.
- `src-tauri/src/lib.rs:32-45`: desktop uses `NOVA_AGENT_CONFIG` or Tauri `app_data_dir()`.
- `nova-server/src/main.rs:198-219`: headless server intentionally keeps generated config/data beside `nova-server.toml`.

Required fix:

- Add one platform path resolver used by all crates.
- Explicit config values remain authoritative.
- Windows: preserve existing `USERPROFILE`/`HOME`/profile behavior so nothing breaks.
- Linux: use XDG variables and defaults:
  - config: `$XDG_CONFIG_HOME/nova` or `~/.config/nova`
  - data: `$XDG_DATA_HOME/nova` or `~/.local/share/nova`
  - state: `$XDG_STATE_HOME/nova` or `~/.local/state/nova`
  - runtime: `$XDG_RUNTIME_DIR/nova` where appropriate
  - secrets: restricted config/state location, not a shared data directory
- Ignore `USERPROFILE` on Linux to avoid WSL/mixed-CI surprises.
- No `"."` fallback for persistent or secret paths.
- Return `PathBuf`, not formatted strings.
- Preserve the headless server’s “beside config” default; do not silently redirect server data to XDG.

### 5.4 High: Linux WebView origin is unverified

Evidence:

- `src/services/novaTransport.ts:24-35,110-125` uses WebView `fetch()` in remote mode.
- `src/services/agentService.ts:186-200,977-984` uses WebView `fetch()` and `WebSocket` in remote mode.
- `nova-server/src/security.rs:135-148,452-478` validates Origin exactly.
- `nova-server/src/config.rs:61-71` defaults `allowed_origins` to empty.
- Windows docs name WebView2 `http://tauri.localhost` at `docs/installation.md:82`, `docs/security.md:65` and `docs/phase7-architecture.md:288`.

Tauri v2 uses `http://tauri.localhost` on Windows/Android and a custom-protocol origin such as `tauri://localhost` on other platforms. The exact `Origin` header emitted by WebKitGTK under KDE Wayland must be captured on Linux. It may be a custom scheme or `null`; this report does not assume which.

Risks:

- Remote HTTP requests with `Authorization` and WebSocket upgrades can be rejected if Origin is not allowlisted.
- Allowing wildcard origins or bare `null` would weaken the hardened CORS model.

Required fix:

- Prefer moving remote HTTP/WebSocket traffic behind Tauri Rust commands, so WebView Origin/CORS is not involved. This is the strongest abstraction but is larger work.
- If the browser transport remains, capture the exact Linux origin with a local probe and document/configure that exact value.
- Keep exact Origin allowlisting. Do not add wildcards.
- Keep `x-nova-internal` construction inside Rust for embedded mode.
- Document both Windows and Linux origins separately and mark Linux values as verified only after a real run.

### 5.5 High: outbound `reqwest` TLS backend is platform-dependent

Evidence:

- `nova-models/Cargo.toml:9`: `reqwest = { version = "0.12", features = ["json", "stream"] }`.
- `nova-memory/Cargo.toml:14`: `reqwest = { version = "0.12", features = ["json"] }`.
- `nova-models/src/ollama.rs:18-27` and `nova-memory/src/embeddings.rs:27-35` build clients with only timeouts.
- Lockfiles include native-tls/OpenSSL packages on Linux.
- Inbound server TLS already uses rustls at `nova-server/Cargo.toml:15`.

Current production calls only local `http://127.0.0.1:11434`, but the constructors accept arbitrary base URLs. Future HTTPS providers would silently inherit OS-specific trust behavior.

Required fix:

- Pin all outbound clients to one backend, preferably `default-features = false` plus `rustls-tls-native-roots` or `rustls-tls-webpki-roots` with an explicit CA path option.
- Never add `danger_accept_invalid_certs` or hostname-validation bypasses.
- Define and document revocation policy; do not assume Schannel behavior on Linux.
- Keep local-only Ollama default. If a non-loopback provider is ever configured, require HTTPS and explicit trust.

### 5.6 Medium: external `df`/`ps` dependencies and soft parsing

Evidence:

- `nova-tasks/src/tools/builtin.rs:517-553`: Windows uses `GetDiskFreeSpaceExW`; non-Windows runs `df -PB1`.
- `nova-tasks/src/tools/builtin.rs:605-638`: Windows uses `tasklist`; non-Windows runs `ps -eo pid=,comm=`.
- Missing parsed values silently default to `0`.

Required fix:

- Use a cross-platform crate such as `sysinfo`, or a small trait with a Linux `statvfs`/`/proc` backend.
- If an external CLI is retained, document the dependency, pin the invocation format and fail closed on unexpected output.
- Add tests for GNU and BusyBox output variants.
- Keep the existing Windows implementations to avoid regressions.

### 5.7 Medium: Tauri desktop integration needs KDE/Wayland-specific work

Evidence:

- `src-tauri/src/lib.rs:220-226`: `rfd::FileDialog::new().pick_folder()` with no parent.
- `src/services/agentService.ts:518-524`: invoke failures are converted to `null`.
- `src-tauri/tauri.conf.json:26-35`: `targets: "all"`; icon list omits the 512px `icons/icon.png`.
- `src-tauri/tauri.conf.json:11-25`: no `enableGTKAppId`.

Required fix:

- Depend on/document `xdg-desktop-portal-kde` for KDE Plasma Wayland.
- Pass the main window as parent to `rfd` on Linux.
- Return structured errors from `pick_memory_directory()`; keep manual directory input as a fallback.
- Add `icons/icon.png` to the bundle icon list.
- Test `enableGTKAppId` for correct Plasma taskbar/window association; verify it does not introduce unwanted single-instance behavior.
- Add a clipboard fallback for `DeploymentSection.tsx:360-370` (`navigator.clipboard` → Tauri command → manual copy).
- Preserve `productName`, `identifier`, logo and branding; do not recolor or rename as part of Linux support.

### 5.8 Medium: packaging and release metadata are incomplete

Evidence:

- `src-tauri/tauri.conf.json:26-35`: generic `targets: "all"`, no `bundle.linux` metadata.
- `package.json:11`: generic `tauri build`.
- No `LICENSE` file or `license` fields in manifests.
- `src-tauri/target/release/bundle` contains only Windows MSI/NSIS artifacts.
- No `.github/` or other CI workflow exists.
- `nova-server` is not bundled as an external binary with the desktop app.
- No `.gitignore`; Windows `target/` artifacts are present in the workspace.

Required fix:

- Add explicit Linux targets and metadata for `.rpm`, `.deb` and AppImage.
- Bundle `nova-server` via `externalBin` or ship it in the same native package.
- Add a `LICENSE` file and `license`/maintainer metadata.
- Add checksums and GPG/RPM signing plan.
- Build native packages on an appropriate baseline system; glibc compatibility is a real constraint.
- Add CI matrix for Windows, Fedora and Debian/Ubuntu, including both debug tests and release bundles.

### 5.9 Medium: test scripts and portable probes are incomplete

Evidence:

- `package.json:15`: `test:rust` runs only `nova-agent` and `nova-server`.
- Docs reference 13 manifests/112 tests, but no portable one-command runner exists.
- `package.json:14` uses Node TypeScript type stripping; no `engines` field.
- Phase 8.2/8.3 probe scripts live in `%TEMP%` and are not committed.

Required fix:

- Add `npm run test:all` with a portable runner that enumerates all `*/Cargo.toml`, runs each manifest, then runs frontend typecheck/tests/build.
- Add `"engines": { "node": ">=22.6" }` or add `tsx` and use `tsx --test`.
- Commit cross-platform API/auth/WebSocket/provider/CDP probe scripts parameterized by base URL, token and CA path.
- Keep Windows evidence scripts portable enough to rerun after any code change.

### 5.10 Medium: docs and example configuration are Windows-centric

Evidence includes:

- `docs/installation.md:7-8,14,26,30,40,50-53,83,105-106,136-137`: `.exe` names and outputs.
- `docs/installation.md:69-70`: `C:\certs\nova.pem`.
- `docs/installation.md:84,120,131`: Windows service/logon-task wording.
- `docs/api.md:27`: `nova-server.exe clients add`.
- `docs/security.md:6,65`: `.exe` and WebView2-only origin.
- `docs/phase7-architecture.md:18,270,285-288,294,303`: `schtasks`, `%TEMP%`, WebView2, Windows service language.
- `docs/phase8.2-validation.md` and `docs/phase8.3-validation.md`: Windows-only evidence paths and certificate-store steps.
- `nova-agent/nova-agent.example.toml:7,10,17,26,41,46,51,57,62,67`: `C:/Users/...` examples.

Required fix:

- Use `nova-desktop`, `nova-server` and `nova-agent-headless` names in addition to `.exe`.
- Add Fedora and Debian build prerequisites.
- Add Linux systemd-user setup and cleanup commands.
- Use `/etc/nova/tls/...` or config-relative PEM examples.
- Document Linux CA trust flows (`update-ca-trust` on Fedora, `update-ca-certificates` on Debian) as operator actions only.
- Mark Phase 8.2/8.3 evidence explicitly Windows-only.
- Add Linux equivalents for temp/runtime paths (`$XDG_RUNTIME_DIR`, `/tmp`).
- Keep the statement that NOVA never changes firewall, router, NAT or UPnP state.

### 5.11 Low: path-string normalization and lossy conversion

Evidence:

- `nova-server/src/main.rs:93-100` and `:203-207`: `.replace('\\', "/")`.
- `nova-memory/src/markdown.rs:63-67`: stored markdown path backslashes converted to `/`.
- `nova-tasks/src/paths.rs:86-99`: verbatim-prefix stripping uses `to_string_lossy()`.

On Linux, backslash is a legal filename character and non-UTF-8 paths are possible. Required fix: use `PathBuf`/`Path::join`, serialize TOML paths through serde, gate separator normalization to Windows, and return Unix paths unchanged without lossy conversion.

### 5.12 Low: offline/privacy behavior

`src/styles/base.css:1` imports Google Fonts. On offline or privacy-sensitive Linux systems this creates an external request. Self-host the fonts or use a system font stack before packaging. Tauri CSP is currently `null` (`src-tauri/tauri.conf.json:22-24`); do not use CSP weakening as a font workaround.

### 5.13 Low: allowlist policy

`nova-tasks/src/permissions.rs:14` includes `pwsh` in the safe-program allowlist. This is not a Linux blocker and `Command::new` does not invoke a shell. Do not add `sh`/`bash` to the allowlist. Keep argument-array execution, trusted `cwd`, approval gating, timeout and cancellation.

---

## 6. Required platform abstractions

Introduce one small shared crate, provisionally `nova-platform`, with narrow modules. The goal is one implementation per OS and no platform branching in shared application logic.

| Module | Responsibility | Windows implementation | Linux implementation |
|---|---|---|---|
| `paths` | Resolve config/data/state/runtime/secret dirs; explicit overrides win | Existing profile-based paths | XDG env with `HOME` fallback; no `"."` fallback |
| `fs` | Private dirs/files, atomic writes, lock files | Preserve existing behavior / ACL assumptions | `0700` dirs, `0600` files, fail closed on permission errors |
| `startup` | `StartupIntegration` trait | Existing `schtasks` path | systemd user unit or XDG autostart, explicit opt-in only |
| `process` | Detached launch and binary naming | Existing creation flags, `.exe` naming | New session/process group or `systemctl --user start`, extension-less naming |
| `system_info` | Disk space and process enumeration | Existing Win32/`tasklist` | `statvfs`/`/proc` or vetted crate; no required `df`/`ps` |
| `tls` | Outbound client builder and trust policy | rustls, explicit roots | rustls, explicit roots; no native-tls ambiguity |
| `desktop` | Tauri parent window, portal checks, clipboard fallback | Existing dialogs/clipboard | XDG portal parent, structured errors, clipboard fallback |

Constraints:

- Keep server inbound TLS, Host/Origin/auth middleware, permission mapping and client credential logic in the existing shared crates.
- Keep Tauri IPC inside Rust; do not expose an internal HTTP listener.
- Use `cfg` only inside platform modules.
- Every abstraction must have tests that run on both platforms or are explicitly `#[cfg]`-scoped with equivalent fixtures.

---

## 7. Packaging format evaluation

### Fedora RPM — recommended primary Linux package

- Best fit for Fedora Workstation/KDE Plasma users.
- Native dependency declarations for WebKitGTK, GTK, AppIndicator, OpenSSL/rustls tooling and portal packages.
- Can install the systemd user unit and `/usr/share/applications` desktop entry cleanly.
- Requires GPG signing and RPM metadata validation.
- Build on the oldest Fedora release the project intends to support, or constrain dependencies accordingly.

### Debian `.deb` — recommended primary Debian/Ubuntu package

- Best fit for Debian and Ubuntu users.
- Tauri generates desktop entries, icons and runtime dependencies.
- Needs maintainer/copyright/license metadata and dependency checks.
- Build on Debian 12 or Ubuntu 22.04 baseline to avoid glibc surprises, as recommended by Tauri.

### AppImage — recommended portable fallback

- Single executable artifact for many distributions.
- Larger bundle and more difficult dependency auditing.
- Still subject to glibc baseline constraints.
- AppImage signatures are embedded but **not automatically verified by the runtime**; users must verify manually using a published key.
- Useful for users whose distro is not covered by RPM/deb, but not a substitute for native package validation.

### Not included in the first Linux release

- Flatpak and Snap: sandboxing, portals, confinement and data-path semantics require separate design and validation.
- AUR: downstream packaging, not a first-party support target.
- Automatic persistent service installation: explicitly out of scope.

---

## 8. Phased implementation plan

Each phase is independently buildable and testable. After each phase: run the phase-specific tests, run the full Windows regression suite, and update the Linux compatibility/validation documentation with the observed result.

### L0 — Portable test and evidence harness

**Goal:** make verification reproducible before changing behavior.

**Changes:**

- Add `npm run test:all` using a portable Node runner that enumerates `*/Cargo.toml`, runs all 13 manifests, then runs typecheck, frontend tests and frontend build.
- Add Node `engines` metadata or `tsx` fallback.
- Add `.gitignore` for `target/`, `node_modules/`, `dist/` and `*.tsbuildinfo`.
- Add a validation document template with placeholders for Windows and Linux artifacts.

**Exit criteria:**

- Windows reproduces 112 Rust/41 frontend tests, typecheck and build.
- Linux debug tests can be invoked with one command once a Linux host is available.
- No implementation behavior changed.

### L1 — Platform path and private-filesystem abstraction

**Goal:** one resolver for paths and file modes; no Windows behavior change.

**Changes:**

- Add `nova-platform` with `paths` and `fs` modules.
- Migrate agent data dirs and token path first; then server-generated config paths.
- Use `PathBuf` end to end; remove string formatting and Linux-unsafe backslash replacements.
- Remove `"."` fallback for secrets.

**Exit criteria:**

- Windows tests pass unchanged.
- Linux unit tests prove XDG overrides, HOME fallback, explicit override precedence and absence of `"."` fallback.
- Config-relative server paths remain config-relative on both platforms.

### L2 — Secret and credential file hardening

**Goal:** make local secret storage safe on POSIX.

**Changes:**

- Route token, `engine.token`, client-store DB and lock files through the private-file helpers.
- Unix: `0700` directories, `0600` files; fail closed on errors.
- Windows: unchanged behavior.

**Exit criteria:**

- Linux test asserts modes with `stat`.
- Second local-user isolation test proves unreadable secrets.
- Token rotation/revocation tests still pass.
- No token appears in logs.

### L3 — Startup and lifecycle abstraction

**Goal:** accurate, opt-in Linux lifecycle without weakening the service boundary.

**Changes:**

- Add `StartupIntegration`.
- Windows: move existing `schtasks` code behind the trait unchanged.
- Linux: ship a systemd user unit template and implement install/uninstall/status/start via `systemctl --user`.
- Unix immediate start uses a new session/process group if not delegated to systemd.
- Update status strings and local UI labels.

**Exit criteria:**

- Windows service tests pass.
- Linux test proves install/uninstall/status/start/stop with a temporary unit, then cleans up.
- Remote `/v1/service/*` remains denied before auth.
- No automatic installation or privilege escalation.

### L4 — System information and path-safety hardening

**Goal:** remove undeclared `df`/`ps` runtime dependencies and close Unix path edge cases.

**Changes:**

- Replace `df`/`ps` with a portable backend or `statvfs`/`/proc`.
- Fix `strip_verbatim_prefix` to return Unix paths unchanged without lossy conversion.
- Add Linux path tests for symlink escape, case-variant siblings and non-UTF-8 names.

**Exit criteria:**

- Windows disk/process tool tests pass.
- Linux tool tests pass without `df` or `ps` installed.
- Traversal and symlink tests remain green.

### L5 — Outbound TLS policy unification

**Goal:** deterministic TLS trust across Windows and Linux.

**Changes:**

- Switch `nova-models` and `nova-memory` `reqwest` features to rustls with explicit roots.
- Add a shared client builder with documented trust source.
- Add HTTPS-provider tests with a strict temporary CA/certificate; no insecure flag.
- Document revocation behavior.

**Exit criteria:**

- Provider A/B/C tests pass on Windows and Linux.
- Invalid hostname and untrusted CA are rejected.
- No OpenSSL development dependency is required solely for outbound TLS.
- Local Ollama default remains `http://127.0.0.1:11434`.

### L6 — Desktop/WebKit/KDE Wayland integration

**Goal:** make the desktop app first-class on Plasma Wayland.

**Changes:**

- Verify exact Linux WebView origin with a probe.
- Configure/document that exact origin; never wildcard.
- Prefer Tauri commands for remote traffic if origin handling proves fragile.
- Add `rfd` parent window, portal dependency docs and structured folder-picker errors.
- Add clipboard fallback.
- Add `icons/icon.png`, evaluate `enableGTKAppId`, and verify window/app identity.
- Self-host fonts or use a system stack.

**Exit criteria:**

- Embedded desktop mode launches, renders, uses IPC and shuts down on KDE Wayland.
- Remote mode passes authenticated API/WS checks with the documented Linux origin.
- Folder picker works with `xdg-desktop-portal-kde`.
- Branding assets unchanged.

### L7 — Linux packaging

**Goal:** produce installable, auditable Linux artifacts.

**Changes:**

- Add `bundle.linux`, explicit RPM/deb/AppImage targets, metadata, license and maintainer fields.
- Add `nova-server` to packages via `externalBin` or native package files.
- Add systemd user unit and desktop entry.
- Add checksums and signing configuration.
- Build on appropriate baseline systems.

**Exit criteria:**

- Fedora RPM installs/launches/uninstalls on Fedora Workstation KDE Wayland.
- Debian package installs/launches/uninstalls on Debian.
- AppImage launches on a second mainstream distro/Wayland session.
- Dependencies and file lists are inspectable with native package tools.

### L8 — Documentation and example configuration

**Goal:** make the docs truthful for both OS families.

**Changes:**

- Update installation, security, API, architecture and validation docs.
- Add Linux build prerequisites, package commands, service commands, TLS trust steps and Ollama notes.
- Replace Windows-only paths/examples.
- Add explicit “unsupported/not validated” section.
- Label Phase 8.2/8.3 evidence as Windows-only and add Linux evidence sections.

**Exit criteria:**

- A Linux operator can follow the docs without translating `.exe` or `C:\` paths.
- Docs do not claim untested Linux behavior.
- Security invariants remain unchanged.

### L9 — Full Linux validation

**Goal:** execute the Linux acceptance matrix in section 9.

**Changes:**

- No new product changes except fixes found by validation.
- Commit evidence artifacts and hashes.

**Exit criteria:**

- Every applicable Linux test in section 9 passes or is explicitly listed as unsupported with rationale.
- Windows regression suite passes after all code changes.
- Both final Windows release binaries are rebuilt and new hashes recorded if any shared code changed.

### L10 — CI and release automation

**Goal:** prevent Linux regressions.

**Changes:**

- Add CI matrix: Windows, Fedora, Debian/Ubuntu.
- Each job runs `npm ci`, full test suite, typecheck, frontend build, `build:server`, desktop build, and package build where applicable.
- Publish `.rpm`, `.deb`, AppImage, checksums and signatures.
- Add manual runtime smoke tests for KDE Wayland and Windows dashboard/provider paths.

**Exit criteria:**

- CI is green on all platforms.
- Release artifacts are reproducible enough to audit and verify.
- No platform job silently skips security tests.

---

## 9. Linux test matrix

These tests are specified before implementation. They must not be reported as passing until executed on Linux.

| ID | Test | Acceptance criteria |
|---|---|---|
| L-T01 | Debug build, all crates | Every manifest builds on Linux; warnings reviewed. |
| L-T02 | Release build, all crates + desktop | Release build and desktop `tauri build --no-bundle` succeed. |
| L-T03 | Desktop startup/shutdown, KDE Wayland | NOVA starts, renders, uses embedded IPC, closes cleanly, releases locks. |
| L-T04 | Headless server startup/shutdown | `nova-server` starts with explicit config, responds to health, stops on SIGTERM with graceful cleanup. |
| L-T05 | API/auth | Full portable API probe suite passes: protected routes, permissions, lockout, CORS, body limits, host/port checks. |
| L-T06 | WebSocket events | Subprotocol auth, stream events, reconnect identity and credential revalidation pass. |
| L-T07 | Credential lifecycle | Client create/rotate/revoke; one-time display; old tokens rejected; hash DB persisted. |
| L-T08 | File permissions/isolation | `0700` dirs and `0600` secrets; second local user cannot read; no secret in CWD. |
| L-T09 | TLS controls | Remote plaintext rejected; remote HTTPS accepted with trusted cert; invalid host/untrusted CA rejected; no insecure mode. |
| L-T10 | Path security | Symlink escape, traversal, case-variant sibling and non-UTF-8 path tests pass. |
| L-T11 | System tools | Disk/process tools work without `df`/`ps`; malformed output fails closed. |
| L-T12 | Database integrity | SQLite state survives restart; WAL recovery; interrupted tasks/schedules recover as failed/paused. |
| L-T13 | Runtime independence | No required shell interpreters or Windows binaries; local Ollama default still loopback-only. |
| L-T14 | Failure recovery | Crash leaves lock released; systemd user restart works; no stale PID dependency. |
| L-T15 | Package install/uninstall | RPM, deb and AppImage install/launch/uninstall/clean up correctly. |
| L-T16 | Windows regression | 112 Rust tests, 41 frontend tests, typecheck, build and Phase 8.3 targeted probes pass after shared-code changes. |

---

## 10. Security invariants for the Linux work

These must not be weakened:

1. Loopback bind default; remote bind requires explicit opt-in.
2. Remote bind requires TLS; cert/key pair required and config-relative.
3. Exact Host/`:authority` and Origin allowlists; no wildcard origins.
4. Bearer-only HTTP credentials; WebSocket credential only in subprotocol.
5. No token in URL, query string or body.
6. Salted token hashes, one-time display, rotation, revocation, expiry and lockout.
7. Service-control routes denied before auth on the server.
8. Strict certificate and hostname validation; no `--insecure` equivalent.
9. Tauri embedded mode keeps the internal secret in Rust and opens no HTTP listener.
10. Trusted-directory containment, traversal rejection, symlink caution, no shell interpolation, timeout and cancellation.
11. No automatic firewall, router, NAT, UPnP or public-exposure changes.
12. No automatic persistent service installation.
13. No cloud fallback or hidden telemetry.
14. No token logging.
15. No per-platform reimplementation of the server security middleware.

---

## 11. Explicitly unsupported or not yet claimed

Until the validation phase completes, do not claim:

- Linux builds pass.
- Linux desktop start/shutdown works.
- KDE Plasma Wayland folder picker, clipboard, tray/window identity or GNOME-compatible behavior works.
- Remote HTTP/WebSocket mode works with a specific Linux WebView origin.
- Fedora RPM, Debian package or AppImage installs successfully.
- Linux TLS, credential isolation or service lifecycle is validated.
- Linux two-machine remote access works.

Known limitations that remain by design or are out of scope for the first Linux phase:

- No full per-client data isolation in the engine/task stores.
- No OS keyring integration; secrets remain plaintext files with restrictive permissions.
- No SIGHUP reload protocol unless explicitly designed later.
- No Flatpak/Snap/AUR first-party packages.
- No automatic Ollama installation or service management.
- Real two-machine EliteBook validation from Phase 8.3 remains blocked and is separate from Linux work.

---

## 12. Recommended next action

Do not begin implementation until the user confirms this report and plan.

On approval, start with **L0** and **L1** only. These are low-risk, independently testable, and establish the portable command/test/path foundation needed before touching secret handling, services or TLS.

---

## 13. L0/L1 implementation results (2026-11-28)

### 13.1 Scope completed

**L0 — portable test and evidence harness: implemented.**

**L1 — platform path and private-filesystem abstraction: implemented.** The path resolver and private-file helper are in place and wired into the agent/server path generation. Secret *files* are not yet routed through the private-file helper; that is L2.

L2-L10 were not started. No Linux runtime execution was performed.

### 13.2 Changed files

#### New files

| File | Purpose |
|---|---|
| `scripts/test-all.mjs` | Portable one-command runner: discovers every `Cargo.toml`, runs all Rust manifests, then frontend typecheck/tests/build. |
| `.gitignore` | Ignores `target/`, `node_modules/`, `dist/`, `*.tsbuildinfo`, generated `vite.config.js`/`.d.ts`, and local secret/credential file patterns. |
| `docs/linux-validation-template.md` | Reusable evidence template for future Linux runs; all checks remain blank until actually executed. |
| `nova-platform/Cargo.toml` | New platform abstraction crate manifest. |
| `nova-platform/src/lib.rs` | Exposes `paths` and `fs` modules. |
| `nova-platform/src/paths.rs` | XDG/Windows path resolution, TOML path serialization, and pure tests for both platform branches. |
| `nova-platform/src/fs.rs` | Private directory/file helpers with Unix `0700`/`0600` mode requests and Windows behavior unchanged. |

#### Modified files

| File | Change |
|---|---|
| `package.json` | Added `engines.node >=22.6` and `npm run test:all`. Existing scripts unchanged. |
| `nova-agent/Cargo.toml` | Added `nova-platform` path dependency. |
| `nova-agent/src/config.rs` | All directory getters now return `Result<PathBuf, String>` through `nova-platform`; token default uses the secrets/config root; config path uses platform resolver; added `tasks_dir_identity()` for Windows compatibility. |
| `nova-agent/src/auth.rs` | `ensure_token()` propagates path resolution errors; token generation/persistence behavior otherwise unchanged. |
| `nova-agent/src/engine.rs` | Uses resolved `PathBuf` values; non-UTF-8 memory directories fail explicitly instead of being lossily rewritten. |
| `nova-agent/src/service.rs` | Instance locking and service identity use resolved paths; Windows task identity string preserved exactly. |
| `nova-agent/tests/config.rs` | Added explicit-path precedence, derived-directory, and Windows task-identity compatibility tests. |
| `nova-server/Cargo.toml` | Added `nova-platform` path dependency. |
| `nova-server/src/main.rs` | Generated token path and `init` config directories use platform-specific TOML path serialization; Unix paths are no longer separator-rewritten. |
| `docs/linux-compatibility-report.md` | This status update. |

Cargo lockfiles were regenerated by Cargo where the new path dependency was added: `nova-agent`, `nova-server`, `src-tauri`, and `nova-platform`.

### 13.3 Architectural decisions

1. **One narrow platform crate.** `nova-platform` contains all target-specific path and private-file decisions. Shared application logic calls it; no new `cfg` branches were added to engine/task/security logic.

2. **Windows behavior is explicitly preserved.**
   - Data/secret root remains `%USERPROFILE%/.nova`, then `%HOME%/.nova`, then `./.nova`.
   - Default config path remains `./nova-agent.toml`.
   - Generated config strings keep forward-slash normalization.
   - Windows scheduled-task identity uses the exact legacy string shape via `windows_legacy_home_string()`.

3. **Linux uses XDG without CWD fallback.**
   - Config/secrets: `$XDG_CONFIG_HOME/nova` or `~/.config/nova`.
   - Data: `$XDG_DATA_HOME/nova` or `~/.local/share/nova`.
   - State/runtime: `$XDG_STATE_HOME/nova` or `~/.local/state/nova`; `$XDG_RUNTIME_DIR/nova` wins when absolute.
   - `USERPROFILE` is ignored on Linux.
   - If no home/XDG root can be resolved, path resolution returns an error; it never falls back to `"."`.

4. **Explicit configuration remains authoritative.** All configured directory/token paths override platform defaults exactly as before.

5. **`PathBuf` end to end in the new code.** No lossy `to_string_lossy()` is used for Linux config serialization. Non-UTF-8 paths fail with a clear error rather than being silently corrupted.

6. **Private-file abstraction is ready but not yet active.** `nova-platform::fs` can create `0700` directories and request `0600` files on Unix, but wiring it into token/credential/SQLite writes is L2.

### 13.4 Test evidence

All commands were run on Windows (`x86_64-pc-windows-msvc`).

| Command | Result |
|---|---|
| `npm run test:all` after L0 | PASS — 13 manifests, 112 Rust tests, 41 frontend tests, typecheck PASS, build PASS. |
| `cargo test --manifest-path nova-platform/Cargo.toml` during L1 | PASS — 6 tests. |
| `npm run test:all` after full L1 integration | PASS — 14 manifests, 121 Rust tests, 41 frontend tests, typecheck PASS, build PASS. |
| Final `npm run test:all` after the last code edit | PASS — 14 manifests, 121 Rust tests, 41 frontend tests, typecheck PASS, build PASS. |
| `cargo check --manifest-path nova-platform/Cargo.toml --target x86_64-unknown-linux-gnu --tests` | PASS — Linux `cfg(unix)` path/test code compiles. |
| `cargo check --manifest-path nova-agent/Cargo.toml --target x86_64-unknown-linux-gnu` | BLOCKED by missing Linux cross toolchain/OpenSSL headers: `openssl-sys` and `libsqlite3-sys` build scripts cannot run on this Windows host. This is not a Linux runtime result. |

Notes:

- The final full suite found **14** Cargo manifests because `nova-platform` was added.
- The Rust total increased from 112 to 121: 6 `nova-platform` tests plus 3 new agent config tests.
- The frontend build still emits only the pre-existing large-chunk warning.
- `rustup target add x86_64-unknown-linux-gnu` was performed in the environment to enable the `nova-platform` cross-target check. No repository file depends on that target being installed.

### 13.5 Exit criteria status

| Phase | Exit criterion | Status |
|---|---|---|
| L0 | Windows reproduces 112 Rust/41 frontend tests, typecheck and build | PASS |
| L0 | Linux debug tests can be invoked with one command once a Linux host is available | PASS by design — `npm run test:all` is platform-neutral |
| L0 | No implementation behavior changed | PASS |
| L1 | Windows tests pass unchanged | PASS |
| L1 | Linux unit tests prove XDG overrides, HOME fallback, explicit override precedence and no `"."` fallback | IMPLEMENTED, NOT EXECUTED ON LINUX — compiled via Linux-target `cargo check`, but the tests were not run |
| L1 | Config-relative server paths remain config-relative | PASS on Windows; Linux behavior designed but not runtime-verified |

Therefore L0 is complete. L1 implementation is complete on Windows, but its Linux runtime exit criterion remains open until a Linux host executes the suite. Do not start L2 until that criterion is satisfied or explicitly waived.

### 13.6 Known limitations and unresolved issues

1. **No Linux runtime validation.** No Linux build, startup, shutdown, API, TLS, permission, desktop, or package test has been run. Nothing in this section should be read as a Linux runtime claim.
2. **Full Linux cross-compile is blocked locally.** The Windows host lacks `x86_64-linux-gnu-gcc` and Linux OpenSSL development files, so only `nova-platform` could be cross-checked.
3. **Secret file permissions are not yet applied to real secrets.** `agent.token`, `engine.token`, SQLite credential stores and lock files still use their existing write paths. `nova-platform::fs` is prepared for L2.
4. **`nova-agent` immediate start is still not detached on Unix.** That remains L3.
5. **`nova-memory` markdown path normalization is unchanged.** It remains a deferred path-safety item for L4.
6. **Outbound `reqwest` TLS is unchanged.** Platform-dependent native TLS behavior remains as documented in section 5.5 and is scheduled for L5.
7. **Linux docs and packaging are untouched.** They remain as described in sections 5.8 and 5.10.
8. **Phase 8.3 two-machine EliteBook validation remains blocked** and is unrelated to this L0/L1 work.

### 13.7 Remaining work

Per the approved scope, stop here. The next work items, in order, are:

1. Execute `npm run test:all` on a Fedora/KDE Wayland host and record results in `docs/linux-validation-template.md`; this closes the L1 Linux exit criterion.
2. If Linux failures are found, fix only L0/L1 path behavior and rerun Windows regression.
3. Only after L1 is accepted, begin L2 secret/credential file hardening by routing token, engine token, credential-store and lock files through `nova-platform::fs`.
4. Do not rebuild or rehash the Phase 8.3 Windows release binaries unless shared code changes later require it. L0/L1 changed debug/tested code paths but no release artifacts were produced in this work.
