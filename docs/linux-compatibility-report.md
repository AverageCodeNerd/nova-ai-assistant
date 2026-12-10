# NOVA Linux compatibility report and implementation plan

Status: **L0-L5 implemented, regression-tested, Gate 0 corrected, and closure-checked**. **L6 implementation is complete for all desktop-independent work; native KDE Plasma Wayland, X11, portal, clipboard, and exact WebKitGTK origin checks are NOT TESTED because no native Linux desktop session is available.** L7-L10 are not started. L0/L1 Fedora validation was reported by the user; L2-L5 Linux runtime validation was performed in WSL Debian 13. L6 WSL/Windows evidence is in section 18. The prior L3 audit FAIL and the subsequent Gate 0 restart/shutdown findings were closed by section 15.8; L4 evidence is in section 16, L5 evidence in section 17, and L6 evidence in section 18.

Date: 2026-11-30

Implementation update: 2026-11-30 (Gate 0 lifecycle corrections, L4 native path hardening, L5 shared rustls outbound TLS policy, and L6 Tauri/WebKitGTK desktop integration hardening; see sections 13-18).

## 1. Scope and evidence

This report covers the complete NOVA repository, including:

- 14 Rust manifests and their source/tests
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

**Important limitation for the original audit:** no Linux build or runtime execution had been performed at the time of the initial review. Later L0/L1 Fedora validation was reported by the user, and the L2 permission, database, and startup/shutdown checks in section 14 were executed on WSL Debian 13/ext4. Final post-remediation full suites were rerun on Windows and WSL Debian 13/ext4 after the last code edit (sections 15.4 and 15.8). The exact Linux/WebKitGTK `Origin` header, package installation behavior, KDE Wayland integration, and Fedora L2 behavior have not been validated locally.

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
| Tauri v2 build model | OK (build) | Linux native build/runtime prerequisites are documented in section 18 and `docs/installation.md`; native desktop launch NOT TESTED. |
| Config/data directories | Needs work | `~/.nova` and `USERPROFILE`-first defaults; no XDG resolver. |
| Secret file permissions | **Blocker** | Tokens and credential DB can be world-readable under common umasks. |
| Startup / autostart / lifecycle | **Blocker** | Windows `schtasks`; Linux install/uninstall/status unsupported; start not detached. |
| Inbound server TLS | OK | PEM + rustls on both platforms; keep unchanged. |
| Outbound provider TLS | OK | L5 pins Rust clients to shared rustls policy with explicit roots; see section 17. |
| Host/Origin/CORS/WS auth | Exact checks OK; WebView origin **Unverified** | Middleware rejects wildcard and `null`; exact Linux/WebKitGTK origin still must be observed on a native desktop. |
| Credential storage | Needs work | No OS keyring dependency, but POSIX file permissions must be enforced. |
| Filesystem tools | Needs work | `df` and `ps` external dependencies; soft parsing can misreport. |
| Path safety | Needs work | Core checks portable; fix verbatim-prefix lossy conversion and backslash normalization. |
| Desktop folder picker | Implemented; native NOT TESTED | `rfd` dialog now uses the main window parent and structured outcomes; portal behavior requires a real desktop. |
| Clipboard copy | Implemented; native NOT TESTED | Browser → Tauri command → DOM fallback → manual instruction; WebKitGTK behavior requires a real desktop. |
| Icons / GTK app ID / bundle metadata | Implemented; native NOT TESTED | `icon.png` is bundled and `enableGTKAppId` is set; Plasma identity association requires a real desktop. |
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

**Resolved in L5.** Both Rust clients now use `nova_platform::outbound`; native TLS
features are off, roots are selected explicitly, and local loopback HTTP is
preserved. Evidence and remaining WebView/revocation boundaries are recorded in
section 17.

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

**Resolved in L4 (section 16).** The `df`/`ps` branches were removed, not
retained as a fallback. Unix uses `statvfs` and `/proc` behind an injectable
backend; malformed data and backend failures are explicit errors. The
GNU/BusyBox parser tests are therefore not applicable. Windows keeps
`GetDiskFreeSpaceExW` and the existing `tasklist` CSV shape with deterministic
parser tests.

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

**Resolved in L4 (section 16).** The `nova-server` line references were stale;
that file now uses `nova_platform::paths::to_config_string`, which already
preserves Unix paths and fails explicitly on invalid UTF-8. L4 gated markdown
backslash rewriting to Windows, made verbatim-prefix stripping a Windows-only
operation, added byte-preserving `Path` authorization, and rejected unresolved
symlinks in the missing-final-component fallback.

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

**Status: COMPLETE and validated on 2026-11-30.** Implementation evidence,
test names, host counts and limitations are recorded in section 16.

### L5 — Outbound TLS policy unification

**Goal:** deterministic TLS trust across Windows and Linux.

**Changes:**

- Added `nova_platform::outbound` as the only `reqwest::Client` builder.
- Pinned `reqwest` to `default-features = false` with explicit rustls root features.
- Added explicit native/bundled roots, additive custom CA, proxy modes,
  same-origin-only redirects, typed secret-free errors, and connect/request timeouts.
- Rewired `nova-models` and `nova-memory` to the shared policy and to validated
  provider base URLs.
- Added deterministic generated-certificate TLS tests and an explicit
  `scripts/verify-outbound-policy.mjs` policy checker.

**Exit criteria:**

- All Rust outbound clients use the documented TLS policy: PASS (12/12 policy checks).
- Certificate and hostname validation remain enabled: PASS (no bypass flags; invalid,
  expired, untrusted, handshake-failure and hostname-mismatch tests reject).
- Trust-store behavior is explicit across Windows and Linux: PASS (native/bundled
  selection plus custom CA tested on both hosts).
- Errors are diagnosable without exposing secrets: PASS (typed categories; host only).
- Documentation accurately describes proxy and certificate configuration: PASS (section 17).

**Status: COMPLETE and validated on 2026-11-30.** Full evidence is recorded in section 17.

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

**Status: IMPLEMENTED (desktop-independent portions) with native desktop criteria NOT TESTED.** Exact origin capture, KDE Plasma Wayland launch/IPC/shutdown, authenticated remote traffic on a native Linux WebView, `xdg-desktop-portal-kde` folder picking, portal clipboard, and tray/window identity cannot be validated in WSL. See section 18 for the audit, changes, evidence, and explicit limitations.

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
- Real two-machine (second laptop) validation from Phase 8.3 remains blocked and is separate from Linux work.

---

## 12. Recommended next action

Do not begin implementation until the user confirms this report and plan.

On approval, start with **L0** and **L1** only. These are low-risk, independently testable, and establish the portable command/test/path foundation needed before touching secret handling, services or TLS.

---

## 13. L0/L1 implementation results (2026-11-28)

### 13.1 Scope completed

**L0 — portable test and evidence harness: implemented.**

**L1 — platform path and private-filesystem abstraction: implemented.** The path resolver and private-file helper are in place and wired into the agent/server path generation. At the end of that phase, secret *files* were not yet routed through the private-file helper; that work is recorded in section 14.

At the end of that phase L2-L10 were not started and no Linux runtime execution had been performed. Later Fedora L0/L1 validation was reported by the user.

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

6. **Private-file abstraction was ready but not yet active at the end of L1.** `nova-platform::fs` could create `0700` directories and request `0600` files on Unix; wiring it into token/credential/SQLite writes became L2 (section 14).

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

L0 is complete. L1 implementation is complete; its Linux runtime exit criterion was later satisfied by user-reported Fedora validation and by the WSL Linux suite in section 14. L2 began only after that gate was accepted.

### 13.6 Known limitations and unresolved issues

1. **These were L1-era limitations.** Later Linux runtime evidence is recorded in section 14; do not read this subsection as the current state.
2. **Windows-host cross-compile was incomplete at that time.** The Windows host lacked `x86_64-linux-gnu-gcc` and Linux OpenSSL development files, so only `nova-platform` could be cross-checked. Native WSL validation later replaced this limitation.
3. **Secret file permissions were not yet applied to real secrets at that time.** `agent.token`, `engine.token`, SQLite credential stores and lock files were wired to `nova-platform::fs` in L2 (section 14).
4. **`nova-agent` immediate start is still not detached on Unix.** That remains L3.
5. **`nova-memory` markdown path normalization is unchanged.** It remains a deferred path-safety item for L4.
6. **Outbound `reqwest` TLS was unchanged at the time of the L1 audit.** L5 has since closed this item with a shared rustls policy; see section 17.
7. **Linux docs and packaging are untouched.** They remain as described in sections 5.8 and 5.10.
8. **Phase 8.3 two-machine (second laptop) validation remains blocked** and is unrelated to this L0/L1 work.

### 13.7 Remaining work

These were the remaining items at the end of L1. Fedora L0/L1 validation was subsequently reported by the user, and L2 was completed and validated as recorded in section 14.

1. Repeat the L2 filesystem probe on Fedora when a Fedora host is available; the local evidence is from WSL Debian 13/ext4.
2. Keep L3-L10 out of scope until L2 is accepted.
3. Do not rebuild or rehash the Phase 8.3 Windows release binaries unless shared code changes later require it. L0/L1/L2 changed debug/tested code paths but no release artifacts were produced in this work.

---

## 14. L2 implementation and validation results (2026-11-28)

### 14.1 Scope completed and status

**L2 is implemented, regression-tested, and documented in this section.** This
is the implementation report required by
`NOVA_Phase_8.3_Linux_Compatibility_Prompts_L0-L10.md`; its presence closes the
L2 gate for the next subphase. **L3-L10 were not started.**

Validation was performed on:

| Environment | Details |
|---|---|
| Windows | `x86_64-pc-windows-msvc`, Node `v26.13.1`, rustc `1.100.1` |
| Linux/WSL2 | Debian GNU/Linux 13 (trixie), ext4 filesystem under `~/nova-l2` (not `/mnt/c`), Node `v26.13.1`, rustc `1.100.1` |

Native Fedora L2 runtime validation was **not** performed; see section 14.6.

### 14.2 Files created or modified

#### New files

| File | Purpose |
|---|---|
| `scripts/linux-l2-verify.sh` | Reproducible end-to-end Linux probe: private root creation, DB create/reopen, SIGTERM shutdown, insecure-token rejection, relative-path rejection, and final mode assertion. Token output is suppressed. |
| `nova-server/src/test_support.rs` | Isolated private temporary-root helper so server tests no longer create credential stores under loose system temp modes. |

#### Modified files

| File | L2 change |
|---|---|
| `nova-platform/src/fs.rs` | Central Unix/Windows private filesystem helpers: `0700` dirs, `0600` files, `O_NOFOLLOW`, fail-closed validation, private lock files, DB preparation, WAL/SHM/journal validation, atomic staged writes on Unix, restrictive-umask handling, and 16 fs tests (15 Unix-specific plus 1 cross-platform; 22 total `nova-platform` tests on Linux). |
| `nova-platform/Cargo.toml` | Unix-only `libc` for `O_NOFOLLOW`; `rusqlite` dev dependency for SQLite sidecar tests. |
| `nova-agent/src/auth.rs` | Token reads/writes go through private helpers; insecure existing tokens are rejected with an actionable mode error. |
| `nova-agent/src/config.rs` | Strict config loading, private config reads/writes, and secure default token/config paths. |
| `nova-agent/src/engine.rs` | All runtime/data dirs, SQLite DBs, sidecars, memory settings, and sensitive files are secured at startup; existing insecure files fail startup. |
| `nova-agent/src/service.rs` | Per-data-directory lock files use private creation/validation; Windows task identity and commands are unchanged. |
| `nova-agent/src/auth.rs` tests; `nova-agent/tests/{config,engine,service}` | Linux mode assertions, strict-config coverage, single-instance coverage, and insecure-token rejection. |
| `nova-server/src/client_store.rs` | Credential DB and sidecars prepared through `nova-platform::fs`; insecure existing store is rejected. |
| `nova-server/src/config.rs` | Strict config loading and private validation of TLS key/certificate files; relative TLS paths remain config-relative. |
| `nova-server/src/main.rs` | Generated config and `engine.token` use private writes; Linux rejects relative server config paths; graceful shutdown path remains explicit. |
| `nova-server/src/security.rs`, `nova-server/src/main.rs` tests | Server tests use isolated private roots; remote `/v1/service/*` denial is unchanged. |
| `nova-memory/src/{config,manager,markdown}.rs` | Memory settings, markdown documents, backups, databases, and restore staging use private helpers. |
| `nova-improvement/src/{manager,store}.rs` | Improvement directory, SQLite DB, and override files use private helpers; insecure existing overrides are rejected. |
| `src-tauri/src/lib.rs` | Desktop app-data directory is created privately and explicit config validation remains fail-closed. |
| `nova-tasks/src/tools/builtin.rs` | Linux compile fix for a temporary `Cow<str>` lifetime; no runtime behavior change. |
| Cargo lockfiles | Regenerated where new path/dev dependencies were added. |

### 14.3 Architecture and security decisions

1. **One narrow platform boundary.** Unix mode and symlink behavior lives only
   in `nova-platform::fs`; shared crates call the helpers. No Linux fork of
   application logic was introduced.

2. **Restrictive by creation and by validation.** Unix directories are created
   as `0700` one component at a time and re-checked; files are created as
   `0600` with `O_NOFOLLOW`, then explicitly chmod'ed on the descriptor so a
   restrictive umask cannot leave a broader mode. Existing insecure files or
   directories are rejected; they are not silently repaired.

3. **Atomic replacement on Unix.** `write_private_file` stages content in the
   same private directory under a unique `0600` file and renames it into place.
   A failed write/flush/rename removes the staging file and leaves the previous
   file intact. Windows keeps its existing direct-write path and ACL behavior.

4. **SQLite protection.** Database files are created privately before SQLite
   opens them. `journal`, `-wal`, and `-shm` sidecars are validated when
   present instead of assuming SQLite's derived modes are sufficient.

5. **Symlinks are explicit.** Unix validation uses `symlink_metadata` and
   creation uses `O_NOFOLLOW`. Symlinked private files/directories are
   rejected. This reduces substitution risk but is **not** claimed to be
   race-free against a privileged concurrent attacker.

6. **No secret material in diagnostics.** Errors contain paths, observed and
   expected octal modes, and remediation commands such as
   `chmod 0600 <path>`; they never contain token, credential, key, or database
   contents.

7. **Windows behavior preserved.** No POSIX mode assertions are applied on
   Windows, existing Task Scheduler identity/arguments are untouched, and the
   remote server's `/v1/service/*` denial remains unchanged.

### 14.4 Automated tests executed and exact results

| Command | Environment | Result |
|---|---|---|
| `cargo test --manifest-path nova-platform/Cargo.toml` | Windows | **PASS** — 6 tests passed, 0 failed |
| `cargo test --manifest-path nova-platform/Cargo.toml` | WSL Debian 13 ext4 | **PASS** — 22 tests passed, 0 failed |
| `npm run test:all` | Windows | **PASS** — status 0, 14 Cargo manifests, 123 Rust tests, 41 frontend tests, typecheck PASS, production build PASS |
| `npm run test:all` | WSL Debian 13 ext4 | **PASS** — status 0, 14 Cargo manifests, 141 Rust tests, 41 frontend tests, typecheck PASS, production build PASS |
| `bash scripts/linux-l2-verify.sh /tmp/nova-l2-evidence-final` | WSL Debian 13 ext4 | **PASS** — see section 14.5 |
| `node --test tests/*.test.ts` (frontend count confirmation) | WSL Debian 13 ext4 | **PASS** — `ℹ tests 41` |

The 18-test difference in Rust totals (141 Linux vs 123 Windows) is the Unix
`cfg(unix)` subset: additional `nova-platform` Unix mode/symlink/umask/SQLite
tests plus Unix-only agent, server, and improvement permission assertions.

Linux `nova-platform` tests include:

- private directory and file modes (`0700`/`0600`)
- rewrite/read of an existing private file
- rejection of insecure existing files, directories, and databases
- rejection of symlinked private files and directories
- private lock-file creation and reuse
- SQLite WAL, SHM, and rollback-journal modes
- restrictive umask via a subprocess helper
- concurrent private writes
- atomic replacement with no staging-file residue
- staging cleanup after an induced rename failure
- explicit rejection of an unwritable private directory (skipped when euid is 0)

### 14.5 Live Linux filesystem evidence

`bash scripts/linux-l2-verify.sh /tmp/nova-l2-evidence-final` produced:

```text
== modes after database creation and reopen ==
drwx------ 700 /tmp/nova-l2-evidence-final
-rw------- 600 /tmp/nova-l2-evidence-final/clients.sqlite3
-rw------- 600 /tmp/nova-l2-evidence-final/nova-agent.toml
-rw------- 600 /tmp/nova-l2-evidence-final/nova-server.toml
== graceful startup and shutdown ==
SIGTERM produced a clean shutdown
== insecure existing token is rejected ==
insecure permissions on file /tmp/nova-l2-evidence-final/engine.token: mode 0644, expected 0600; fix with chmod 0600 /tmp/nova-l2-evidence-final/engine.token
== relative config path is rejected on Linux ==
must be an absolute path on Linux; refusing a current-directory fallback
== final assertion: every NOVA-owned path is private ==
L2 Linux filesystem verification PASSED: /tmp/nova-l2-evidence-final
```

No token or credential value was printed. A separate open-connection probe of
the credential database produced:

```text
/tmp/nova-l2-evidence-final/clients.sqlite3 0o600
/tmp/nova-l2-evidence-final/clients.sqlite3-wal 0o600
/tmp/nova-l2-evidence-final/clients.sqlite3-shm 0o600
```

Earlier in the same WSL environment, a broader startup probe observed all
NOVA-owned directories at `0700` and all files at `0600`, including
`engine.token`, `clients.sqlite3`, `nova-agent.toml`, `nova-server.toml`, every
`agent.lock`, every agent SQLite database, `memory.toml`, and `memories.db`.

### 14.6 Known limitations

1. **WSL2 is not native Fedora.** The L2 filesystem and lifecycle evidence is
   from Debian 13 on ext4 under WSL2. It is not proof of Fedora, native
   WebKitGTK, KDE/Wayland, or packaged-install behavior.
2. **No continuous permission monitoring.** Sidecars and sensitive files are
   validated at NOVA's creation/open/replacement paths. An external process
   that widens permissions later is not detected until the next relevant NOVA
   operation.
3. **Not race-free.** `O_NOFOLLOW` and `symlink_metadata` reject obvious
   substitution, but the implementation does not use Linux-specific
   `renameat2`/`openat2` guarantees. Atomic replacement prevents partial writes
   to the destination but does not provide crash-durable `fsync` semantics;
   existing hard links retain the old inode.
4. **Root bypass is expected.** The unwritable-directory test skips when the
   effective UID is 0 because Unix mode bits do not restrict root.
5. **Windows ACL inheritance was preserved, not redesigned.** Windows tests
   confirm existing paths and Task Scheduler behavior; no POSIX mode rules were
   applied there.
6. **Startup/service registration remains L3.** The SIGTERM probe in this
   section verifies server shutdown only; it does not install or modify any
   systemd/user autostart configuration.

### 14.7 L2 exit criteria status

| Exit criterion | Status |
|---|---|
| Sensitive POSIX files and directories are created with restrictive permissions | PASS |
| Permission failures are reported clearly with no insecure fallback | PASS |
| SQLite database, journal, WAL, and SHM handling is safe | PASS on WSL ext4 |
| Symlink handling is explicit and tested | PASS with non-race-free limitation |
| Windows security behavior and regression tests remain intact | PASS |
| No secret contents in logs or errors | PASS by implementation and token-suppressed probe |
| Atomic replacement and cleanup after failures are tested | PASS |
| Security documentation explains protections and limitations | PASS — this section |
| Full Windows and Linux regression suites pass | PASS |
| Native Fedora L2 runtime probe | NOT TESTED — documented limitation |
| L2 implementation report available | PASS — this section |

**L2 completion status: COMPLETE for the implemented and tested scope.** The
prerequisite for L3 is satisfied. L3 implementation was not started in this
work.

### 14.8 Remaining work

1. Repeat `scripts/linux-l2-verify.sh` on a native Fedora host when one is
   available; classify that result separately from WSL evidence.
2. Begin L3 only after an explicit subphase instruction, preserving the L2
   helpers and Windows startup behavior.
3. Do not commit or push these changes unless explicitly requested.

---

## 15. L3 implementation and validation results (2026-11-29; Gate 0 revalidated 2026-11-30)

### 15.1 Scope completed and status

**L3 is implemented, regression-tested, Gate 0 corrected, audit-remediated,
and closure-checked.** The L2 prerequisite was verified from section 14 before
implementation began. An audit performed after the initial L3 implementation
marked L3 FAIL for lifecycle/restart correctness; those findings were
remediated. A Gate 0 pass then corrected the remaining desktop-restart
lifecycle and active-task shutdown-evidence gaps before any L4 work. All
findings are covered by named regression tests and closed by the recheck in
section 15.8. This section is the L3 implementation report required by
`NOVA_Phase_8.3_Linux_Compatibility_Prompts_L0-L10.md`. L4-L10 had not been
started at that point; L4 is now complete and validated in section 16.

Validation was performed on:

| Environment | Details |
|---|---|
| Windows | `x86_64-pc-windows-msvc`, Node `v26.13.1`, rustc `1.100.1` |
| Linux/WSL2 | Debian GNU/Linux 13 (trixie) on a WSL2 ext4 distro root, Node `v26.13.1`, rustc `1.100.1`; the final suite was executed from the shared workspace at `/mnt/c/Users/<user>/Desktop/Projects/Nova AI assistant` |

Native Fedora, native WebKitGTK/KDE/Wayland and packaged-install validation
were **not** performed; see section 15.7. No commit or push was performed.

### 15.2 Files created or modified

#### New files

| File | Purpose |
|---|---|
| `nova-platform/src/startup.rs` | Platform-neutral `StartupManager`, descriptor/status types, typed startup-operation errors, command runner/mock, session inputs, bounded restart policy, detached spawn helper. |
| `nova-platform/src/startup/linux.rs` | systemd-user and XDG autostart backends, explicit start/stop, safe generated-file handling, `$` escaping/parsing, parent-symlink rejection, dual-entry cleanup, status, enable/disable, idempotency and rollback. |
| `nova-platform/src/startup/windows.rs` | Preserved Task Scheduler backend with exact legacy identity/arguments, `/Run` start, typed unsupported stop, and regression tests. |
| `nova-agent/src/restart.rs` | Minimal runtime-owned restart controller, typed restart outcome/error, process/spawner traits, and bounded restart runner. |
| `nova-agent/tests/restart.rs` | Runtime-owned restart, lock handoff, failed restart, and authentication regressions. |
| `nova-agent/tests/runtime.rs` | Verifies serve-error and listener-bind failures stop the engine and release instance locks. |
| `nova-server/src/test_support.rs` | Private temporary-directory helper for server security tests. |

#### Modified files

| File | L3 change |
|---|---|
| `nova-platform/src/lib.rs` | Exports the new `startup` module. |
| `nova-platform/src/startup.rs` | Added `StartupOperation`/`StartupOperationError` and explicit `start`/`stop` facade methods; retained the shared descriptor/status types and bounded restart policy. |
| `nova-platform/src/startup/linux.rs` | Added systemd start/stop, typed XDG unsupported stop, `$` escaping/parsing, parent-symlink rejection, dual-entry unregister, explicit status-query errors and a root-aware Unix permission test. |
| `nova-platform/src/startup/windows.rs` | Added `/Run` start through the registered task identity, typed unsupported stop, and enable/disable regression coverage; `/Create`, `/Query` and `/Delete` arguments are unchanged. |
| `nova-tasks/src/manager.rs` | `shutdown()` cancels, aborts and awaits active executions before releasing claims; added `active_execution_count()` and a test-only `register_tool()` hook. |
| `nova-tasks/src/store.rs` | `decode_task()` hydrates `execution_owner`/`execution_claimed_at` from authoritative columns in `get_task()` and `list_tasks()` so a later save cannot erase a live claim. |
| `nova-tasks/tests/phase4.rs` | Added the real in-flight shutdown regression with start/cancel signals, live-claim checks and abort-before-release ordering markers. |
| `nova-agent/src/service.rs` | Public startup facade delegates to `nova-platform::startup`; Windows task identity and `ServiceStatus` shape are unchanged. Added `enable`, `disable`, `start_process` and `ChildSpawner`; immediate detached `start()` is preserved. |
| `nova-agent/src/api/service.rs` | Added `/v1/service/enable` and `/v1/service/disable`; stop/restart signal failures are explicit; restart only records an authenticated request and signals shutdown. Gate 0 removed dead `RestartPolicy` validation and its duplicate test. |
| `nova-agent/src/api/mod.rs` | Registered the new service routes and added `RestartController` to `AppState`. |
| `nova-agent/src/engine.rs` | Background bridges start only after all fallible initialization succeeds; recovered tasks activate late and are explicitly paused on failed startup; cleanup completes before the instance guard is dropped. Gate 0 made `instance_guard` a mutex-held `Option`, added `release_instance_locks()`, and kept the injected startup-failure hook private to this crate. |
| `nova-agent/src/lib.rs` | Bind address is parsed before engine startup; `finish_engine_run()` explicitly shuts down on serve errors; `finalize_engine_run()` awaits graceful shutdown, explicitly releases instance locks before spawning, and then runs the bounded restart. |
| `nova-agent/src/restart.rs` | Minimal runtime-owned restart controller and bounded runner; Gate 0 makes the final `Failed` outcome report the last real `RestartError`. |
| `nova-agent/tests/engine.rs` | Added failed-start cleanup, failed startup after recovered-task recovery, internal shutdown signal, stopping event, idempotency and lock-release coverage. |
| `nova-agent/tests/restart.rs` | Runtime-owned restart, explicit lock handoff with surviving `Arc` clones, one-request/one-spawn consumption, failed restart and authentication regressions. |
| `nova-agent/tests/service.rs` | Added read-only status assertions and instance-guard regression coverage; the third-acquire assertion now reports the underlying error. |
| `nova-platform/src/startup.rs` | Gate 0 added control-character rejection for executable/config paths before existence checks, with a named regression test. |
| `nova-server/src/main.rs` | TLS-load and listener-bind failures call `shutdown_now()`; every `/v1/service/*` route is denied before authentication. |
| `src-tauri/src/lib.rs` | Desktop installs the shared signal watcher and exits through one lifecycle task; window close signals that task instead of finalizing separately. Gate 0 ensures cleanup, bounded restart and `app.exit(0)` happen once per restart request. |
| `docs/linux-compatibility-report.md` | Sections 15.1-15.8, revised test evidence, Gate 0 lifecycle corrections, audit remediation and closure recheck. |

No new L3 dependency was introduced. The Unix `libc` and `rusqlite` entries in
`nova-platform` belong to L2 and remain in place.

### 15.3 Architecture and design decisions

1. **One narrow cross-platform interface.** `StartupManager` exposes
   `register`, `unregister`, `enable`, `disable`, `start`, `stop` and `status`
   with shared `StartupDescriptor`/`StartupStatus` types. Explicit operations
   that cannot be performed use the typed `StartupOperationError` instead of a
   string-only success claim. OS details stay in `startup/linux.rs` and
   `startup/windows.rs`; application crates do not invoke `systemctl` or
   `schtasks` directly.

2. **Mockable service-manager boundary.** All service-manager commands go
   through `CommandRunner` with argument arrays. `MockCommandRunner` records
   calls and returns scripted results, so automated tests never register
   anything with the host. `StartupRoots` injects isolated temporary roots and
   explicit session inputs instead of mutating process-wide environment state.

3. **Linux primary mechanism: systemd user service.** Availability requires a
   successful `systemctl --user show-environment` and an existing absolute
   `XDG_RUNTIME_DIR`. The generated unit is placed at
   `$XDG_CONFIG_HOME/systemd/user/<safe-unit>.service`, uses `Restart=no`, and
   contains a NOVA marker. Directories are `0700`, generated files are `0600`,
   and existing files without the marker are never overwritten or removed.
   Both `%` specifiers and `$` variables are escaped so paths are literal.
   Symlinked parent components are rejected. Failed `daemon-reload`/`enable`
   rolls back the generated unit and surfaces the underlying error.

4. **Linux fallback: XDG autostart.** When systemd user management is
   unavailable but `DISPLAY` or `WAYLAND_DISPLAY` is present, NOVA writes a
   generated `.desktop` entry under `$XDG_CONFIG_HOME/autostart`. `disable`
   keeps the generated file and marks it `Hidden=true` plus
   `X-GNOME-Autostart-enabled=false`, so `enable` can restore it safely.
   `unregister` removes both NOVA-generated entries (a stale systemd unit and
   a stale XDG entry) while never touching unrelated files. Status reports the
   hidden state explicitly instead of claiming success.

5. **No unsafe shell strings.** Unix `ExecStart`/`Exec` arguments use unit-file
   quoting with `%`/`$` escaping and are parsed back in tests. Windows preserves
   the exact historical `/TR` string shape and argument order. No command is
   built by interpolating into a shell invocation.

6. **Windows behavior preserved.** Task identity remains
   `NOVA Agent {fnv1a64(host|port|tasks_dir_identity):016x}`. Create, query and
   delete commands keep their established `/SC ONLOGON`, `/RL LIMITED`, `/TN`,
   `/TR`, `/F`, `/FO LIST /V` shapes. `start` runs the registered task through
   `/Run /TN <id>`; `stop` is reported as typed unsupported instead of faking
   success. Unregister queries before deleting and never deletes an unrelated
   task. `ServiceManager::start()` remains the immediate detached spawn used by
   the runtime and restart path. The remote server's pre-auth `/v1/service/*`
   denial is unchanged.

7. **Defined lifecycle order.** Startup acquires all data-directory locks
   before token/config/manager initialization; background bridges start only
   after every fallible step succeeds, so recovered task IDs are paused when a
   later startup step fails. Shutdown stops scheduler/monitors, cancels,
   aborts and awaits active task executions, shuts down automation/tasks, then
   sets `Stopping` and publishes `agent.stopping`. Cleanup completion is
   explicitly awaited before instance locks are released; dropping an
   `EngineHandle` is never treated as proof that background work stopped.
   Failed startup, failed bind and failed TLS load all run explicit shutdown
   and release locks. `execution_owner`/`execution_claimed_at` columns are the
   authoritative claim guard: `TaskStore::get_task()` and `list_tasks()`
   overlay them onto deserialized `task_json` before any later save.

8. **Runtime-owned bounded restart.** `/v1/service/restart` first authenticates
   and only records a request in `RestartController` before signaling
   shutdown. The owning runtime finalizer awaits graceful shutdown, then calls
   `EngineHandle::release_instance_locks()` explicitly before spawning: TLS
   watchers and the Tauri-managed `Arc` may outlive the transport future, so
   dropping one handle is not a lock-handoff guarantee. It then runs a bounded
   restart: at most three attempts separated by 1500 ms, each with an 8 x 100
   ms startup-liveness probe. An early exit fails that attempt; the final
   `Failed` outcome carries the last real `RestartError` and is never claimed
   as success. This is not a full API health check or an unbounded supervisor.

9. **Desktop signal handling.** The Tauri shell shares the engine's OS/internal
   signal watcher. One lifecycle task owns finalization: it awaits
   `graceful_shutdown()`, runs the bounded restart finalizer, and only then
   calls `app.exit(0)`. Window close, OS signals and the restart route all feed
   that same task; window close sends `shutdown_sender()` instead of
   finalizing separately. The pending restart request is consumed once, so
   repeated shutdown paths cannot spawn a second restart.

10. **Typed unsupported operations.** XDG autostart has no queryable running
    service, and Windows logon tasks have no safe generic stop operation.
    `StartupManager::stop()` returns `StartupOperationError::Unsupported` for
    both backends with a reason, rather than reporting a false successful stop.

11. **Startup descriptor path validation.** Control characters in executable
    and config paths are rejected before any existence check. This closes a
    path-injection edge in generated unit/`.desktop` content without changing
    the quoting rules or the injected test roots.

### 15.4 Automated tests executed and exact results

| Command | Environment | Result |
|---|---|---|
| `cargo test --manifest-path nova-tasks/Cargo.toml --test phase4 shutdown_aborts_and_awaits_an_in_flight_execution` | Windows / WSL | **PASS** — 1 passed, 0 failed in each |
| `cargo test --manifest-path src-tauri/Cargo.toml tests::desktop_finalization_runs_one_bounded_restart_per_request` | Windows / WSL | **PASS** — 1 passed, 0 failed in each |
| `cargo test --manifest-path nova-agent/Cargo.toml --test restart` | Windows / WSL | **PASS** — 5 passed, 0 failed in each |
| `cargo test --manifest-path nova-agent/Cargo.toml --lib restart::tests` | Windows / WSL | **PASS** — 4 passed, 0 failed in each |
| `cargo test --manifest-path nova-platform/Cargo.toml descriptor_validation_rejects_control_characters_in_paths` | Windows / WSL | **PASS** — 1 passed, 0 failed in each |
| `cargo test --manifest-path nova-agent/Cargo.toml --test engine` | Windows / WSL | **PASS** — 3 passed, 0 failed in each |
| `cargo fmt --manifest-path <each of the 14 Cargo.toml files> -- --check` | Windows | **PASS** — 14 manifests checked, 0 formatting failures |
| `git diff --check` | Windows | **PASS** — exit 0, no whitespace errors (only CRLF conversion notices) |
| `npm run test:all` | Windows | **PASS** — exit status 0, 14 Cargo manifests, 166 Rust tests, 41 frontend tests, typecheck PASS, production build PASS |
| `npm run test:all` | WSL Debian 13 from `/mnt/c/Users/<user>/Desktop/Projects/Nova AI assistant` | **PASS** — exit status 0, 14 Cargo manifests, 190 Rust tests, 41 frontend tests, typecheck PASS, production build PASS |

Both final full-suite logs end with `All 14 Rust manifests and frontend checks
passed.` After the last code edit, both suites report zero Rust warnings; the
only remaining build diagnostic is the pre-existing large-chunk Vite warning.
The Windows/WSL Rust total difference (166 vs 190) is the expected `cfg(unix)`
coverage set, including L2 permission tests and Linux startup tests.

Intermediate validation note: two redirected WSL full-suite reruns before the
final pass failed only at the pre-existing third `InstanceGuard::acquire`
assertion in `nova-agent/tests/service.rs`, without reporting the underlying
error. The assertion was given an explicit error message (no criteria relaxed),
and the final redirected WSL suite plus targeted reruns passed. This was not
reproduced by the lock-handoff regressions.

L3-specific test coverage includes:

- platform-neutral status/enable/disable/start/stop interface with typed unsupported errors and bounded restart policy
- exact Windows Task Scheduler create/query/delete arguments, `/Run` start through the registered identity, enable/disable semantics and idempotency
- systemd install/status/start/stop/uninstall lifecycle with a temporary unit and cleanup
- `%`/`$` escaping round-trip, parent-symlink rejection, dual-entry cleanup and explicit status-query errors
- missing systemd/unavailable-session errors and root-aware Unix permission-denied behavior
- XDG enable/disable hidden-state round trip and typed unsupported stop
- generated files confined to injected temporary roots; no host startup calls
- active task executions aborted and awaited before claims are released, with a real in-flight tool, live-claim checks and abort-before-release ordering markers
- authoritative claim columns hydrated into `get_task()`/`list_tasks()` so saves cannot erase a live claim
- one desktop lifecycle task performing shutdown, bounded restart and exit once per request, with a retained managed `EngineHandle`
- explicit instance-lock handoff with other `EngineHandle` clones alive, and one spawn per restart request across repeated finalization calls
- control characters in startup executable/config paths rejected before existence checks
- recovered tasks paused on failed startup; explicit cleanup before lock drop
- failed serve shutdown, failed listener bind cleanup and failed TLS-load cleanup
- request-only authenticated restart, lock handoff, bounded retry, last-real-error failure reporting and no success claim on failure
- all `/v1/service/*` routes denied before authentication, even with `engine_control`
- single-instance behavior, stopped state, `agent.stopping`, idempotency and lock release
- internal shutdown signal driving `graceful_shutdown`

### 15.5 Host-safety evidence

No automated test registered, disabled or removed a real systemd user unit,
XDG autostart entry or Windows scheduled task. Linux tests use temporary roots
under the WSL ext4 filesystem and a `MockCommandRunner`. Windows tests also
use `MockCommandRunner` and temporary executable placeholders. The listener
bind test holds a transient loopback port in the test process and uses an
isolated temporary data root; it does not bind NOVA's configured port.

A read-only check after the final WSL full suite found
`/home/<user>/.config/systemd/user` and `/home/<user>/.config/autostart` absent.
`/etc/systemd/user` and `/etc/xdg/autostart` exist but contain no NOVA-named
files. A Windows `schtasks /Query /FO CSV /NH` scan found zero `NOVA Agent`
tasks. These checks confirm that the suites created no host startup
configuration on either host.

No token, credential or secret value is printed by the new tests. Failure
messages contain command labels, paths and status details only.

### 15.6 L3 exit criteria status

The original L3 exit criteria in section 4 remain the baseline. Remediation
added stricter lifecycle/restart conditions; no original criterion was removed
or weakened.

| Exit criterion | Status |
|---|---|
| One coherent cross-platform startup interface | PASS — `StartupManager` now also exposes start/stop with typed errors |
| Linux and Windows implementations isolated in `nova-platform` | PASS |
| Windows startup behavior and identity preserved | PASS by exact `/Create`, `/Query`, `/Delete` argument tests and `/Run` identity test |
| Repeated register/unregister operations safe and predictable | PASS with mocks and isolated roots; dual stale entries are cleaned up |
| Failures surfaced accurately | PASS — explicit shutdown on serve errors, typed start/stop and restart failures |
| Supported Linux mechanisms and limitations documented | PASS — this section, including typed unsupported operations |
| Lifecycle sequencing, shutdown, failure and cleanup tests | PASS in Windows and WSL suites; cleanup is awaited before lock release |
| Automated tests do not alter host startup configuration | PASS by mock/root design and post-run host check |
| Full Windows and Linux regression suites pass | PASS — final rerun after the last code edit |
| Native Fedora/systemd desktop validation | NOT TESTED — documented limitation |
| L3 implementation report available | PASS — this section |
| Original: Windows service tests pass | PASS — exact-argument, enable/disable, service-status and server route tests |
| Original: Linux install/uninstall/status/start/stop with a temporary unit, then cleanup | PASS — `systemd_install_status_start_stop_and_uninstall_use_a_temporary_unit` |
| Original: remote `/v1/service/*` denied before auth | PASS — `every_service_control_route_is_denied_before_auth` |
| Original: no automatic installation or privilege escalation | PASS — opt-in facade, mocked commands, isolated roots and host-safety evidence |

**L3 completion status: COMPLETE for the implemented and tested scope.** The
prior audit FAIL and the Gate 0 restart/shutdown findings were closed by the
recheck in section 15.8. The prerequisite for L4 is satisfied, but L4 was not
started in this work.

### 15.7 Known limitations

1. **WSL2 is not native Fedora.** All Linux test evidence in this section is
   from Debian 13 on ext4 under WSL2. It does not prove Fedora, native
   systemd-user behavior on a desktop host, WebKitGTK, KDE/Wayland or
   packaged-install behavior.

2. **No real service-manager registration was exercised.** `systemctl` and
   `schtasks` interactions are mocked; no host unit, autostart entry or task
   was created, enabled, disabled or deleted by tests.

3. **XDG fallback was not exercised in a real desktop session.** The fallback
   is selected from injected `DISPLAY`/`WAYLAND_DISPLAY` inputs in tests. Actual
   GNOME/KDE autostart timing was not observed.

4. **Unix detachment is process-group based.** `spawn_detached` uses
   `process_group(0)` on Unix; it does not perform a full `setsid` daemonization.
   The returned child handle is used for the bounded restart probe and then
   dropped; NOVA does not continuously supervise or reap that child. Windows
   keeps `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP`.

5. **Restart liveness is deliberately shallow.** Surviving 800 ms does not
   prove that the restarted agent bound its API port or acquired all locks.
   The policy is bounded and reports failure rather than retrying forever.

6. **OS signal delivery and live Tauri exit were not automated.** The shared
   `graceful_shutdown` path is tested through the internal shutdown channel,
   and the single desktop lifecycle task is verified by
   `desktop_finalization_runs_one_bounded_restart_per_request`. Actual
   SIGTERM/Ctrl+C delivery and `app.exit(0)` against a live Tauri window were
   not exercised.

7. **Desktop IPC streams are not individually lifecycle-managed.** Tauri event
   subscriptions and streaming responses terminate with process exit; they are
   not separately cancelled by `EngineHandle::shutdown_now`.

8. **Packaging integration remains out of scope.** Generating or installing
   Linux packages that use this startup integration belongs to L7.

### 15.8 L3 audit remediation and closure

**Audit status before closure: FAIL; after closure: PASS.** A
post-implementation audit found lifecycle/restart correctness defects even
though the initial L3 suite passed. Gate 0 then found the remaining desktop
restart lifecycle and active-task shutdown-evidence gaps; those were corrected
before any L4 work. The status was held at FAIL until the closure recheck at
the end of this section passed. No original acceptance criterion was replaced
or weakened; section 15.6 reconciles the original section 4 exit criteria
explicitly.

| Audit finding | Remediation | Regression test | Result |
|---|---|---|---|
| H2: task shutdown could return while active executions were still running | `nova-tasks::manager::shutdown()` cancels, aborts and awaits active executions before releasing claims; `active_execution_count()` and a test-only `register_tool()` hook support real in-flight verification; `TaskStore::decode_task()` hydrates authoritative claim columns before saves | `nova-tasks/tests/phase4.rs::shutdown_aborts_and_awaits_an_in_flight_execution` | PASS |
| H2: failed startup could activate recovered tasks after rollback, and locks could be released before cleanup finished | Recovered task IDs activate only after every fallible startup step succeeds and are explicitly paused on failure; `drop(instance_guard)` happens after cleanup | `nova-agent/tests/engine.rs::failed_startup_after_recovered_tasks_stops_recovered_work` | PASS |
| M1: serve errors returned while background work was still running; `Drop` was treated as lifecycle proof | `finish_engine_run()` calls explicit `shutdown_now()` on serve error; `nova-server` serve paths use the finalizer | `nova-agent/tests/runtime.rs::serve_error_calls_explicit_shutdown_before_handle_drop` | PASS |
| H1: the HTTP restart handler performed restart inside the request, so shutdown could cancel it | `RestartController` is a minimal request flag in `AppState`; `finalize_engine_run()` runs the bounded restart after shutdown, explicit `release_instance_locks()` and engine drop | `nova-agent/tests/restart.rs::restart_endpoint_requests_runtime_owned_restart_after_lock_handoff`, `finalizer_hands_off_locks_with_other_engine_clones_alive`, `finalizer_consumes_one_restart_request_across_repeated_calls`; `nova-agent/src/restart.rs::restart_controller_records_one_pending_request`, `runner_retries_within_bounded_policy`, `runner_reports_failure_after_last_attempt` | PASS |
| H1: restart failure could be reported as success, and unauthenticated requests could record a restart | Typed `RestartOutcome`/`RestartError`; final `Failed` carries the last real spawn/startup error; `agent.restart_failed` event; authentication precedes `request()` | `nova-agent/tests/restart.rs::failed_restart_is_reported_without_success_claim`, `restart_endpoint_requires_authentication_before_recording_a_request`; `nova-agent/src/restart.rs::runner_reports_spawn_failure_classification`, `runner_reports_failure_after_last_attempt` | PASS |
| H1: desktop restart could be finalized by two paths or lost on window close | One Tauri lifecycle task owns `graceful_shutdown()` → bounded restart finalization → `app.exit(0)`; window close sends `shutdown_sender()` instead of finalizing separately; the request is consumed once | `src-tauri/src/lib.rs::tests::desktop_finalization_runs_one_bounded_restart_per_request` | PASS |
| Gate 0: startup descriptors could contain control characters in executable/config paths | `validate_no_control_path()` rejects them before existence checks | `nova-platform/src/startup.rs::descriptor_validation_rejects_control_characters_in_paths` | PASS |
| Linux start/stop was missing or could fake success; unsupported operations were not typed | `StartupOperation`/`StartupOperationError`; systemd `systemctl --user start/stop`; XDG and Windows stop return typed `Unsupported`; Windows start uses `/Run /TN <id>` on the registered task identity | `startup::linux::tests::systemd_install_status_start_stop_and_uninstall_use_a_temporary_unit`, `xdg_stop_is_typed_unsupported`; `startup::windows::tests::start_runs_the_registered_task_identity`, `start_requires_a_registered_task`, `stop_is_typed_unsupported` | PASS |
| M2-M5: generated unit could expand `%`/`$`, follow a symlinked parent, leave stale dual entries, or hide status-query failures | `%`/`$` escaping with parse round-trip, parent-symlink rejection, dual-entry unregister, explicit query errors and a root-aware permission test | `startup::linux::tests::generated_unit_round_trips_quoted_paths`, `symlinked_startup_parent_is_rejected`, `unregister_removes_both_generated_entries`, `systemd_status_query_errors_are_surfaced`, `permission_denied_parent_is_reported_explicitly` | PASS |
| Windows identity/enable-disable behavior could regress while adding start/stop | Exact `/Create`, `/Query` and `/Delete` arguments preserved; `/Run` added without changing registration; enable/disable semantics covered | `startup::windows::tests::register_uses_exact_schtasks_create_arguments`, `unregister_is_idempotent_and_never_deletes_unrelated_tasks`, `task_command_preserves_historical_quoting`, `enable_is_an_idempotent_registered_task_check`, `enable_requires_a_registered_task`, `disable_unregisters_only_the_named_task` | PASS |
| New service routes could weaken the pre-auth service boundary | Every `/v1/service/*` route is denied before authentication by the server middleware, even with `engine_control` | `nova-server/src/main.rs::tests::every_service_control_route_is_denied_before_auth` | PASS |
| Service status could mutate host configuration; singleton guarantee could regress | Status remains a read-only query; `InstanceGuard` retains exclusive directory locks | `nova-agent/tests/service.rs::service_status_is_reportable_without_installing`, `instance_guard_prevents_duplicate_agents` | PASS |

**Original L3 exit-criteria reconciliation.** Windows service tests pass
(exact-argument, enable/disable, service-status and server route tests). The
Linux temporary-unit lifecycle test proves install/status/start/stop/uninstall
and cleanup. Remote `/v1/service/*` remains denied before auth. No automatic
installation or privilege escalation was introduced: all service-manager calls
are opt-in and mocked in tests, generated paths are confined to isolated roots,
and post-run WSL/Windows scans found no host startup configuration.

**Final validation evidence.** The last code edit added explicit error context
to the third-instance assertion in `nova-agent/tests/service.rs`. After that
edit, `npm run test:all` passed on Windows (14 Cargo manifests, 166 Rust tests,
41 frontend tests, typecheck and production build) and on WSL Debian 13 from
`/mnt/c/Users/<user>/Desktop/Projects/Nova AI assistant` (14 manifests, 190 Rust
tests, 41 frontend tests, typecheck and production build). Both logs ended with
`All 14 Rust manifests and frontend checks passed.`; both reported zero Rust
warnings, with only the pre-existing large-chunk Vite warning. Targeted Gate 0
checks were green on both hosts: H2 in-flight shutdown 1/1, desktop restart
finalization 1/1, agent restart integration 5/5, restart unit 4/4, startup
control-character validation 1/1, and engine lifecycle 3/3. Per-crate
`cargo fmt --check` passed for all 14 manifests and `git diff --check` was
clean. No new manifest dependency, commit or push was made, and L4 was not
started.

**Closure recheck: PASS (2026-11-30).** Performed after both final full suites
and this documentation update. The recheck confirmed that all original section
4 exit criteria in section 15.6 remain PASS; every audit and Gate 0 finding
above maps to a named regression test that exists in the source and passed in
the final suites; final Windows and WSL suites passed after the last code edit
with zero Rust warnings; per-crate formatting and whitespace checks passed; and
post-run WSL/Windows scans found no startup configuration created by tests. No
new manifest dependency, commit, push or L4 work was introduced. The prior L3
audit FAIL and the Gate 0 restart/shutdown findings are closed. L3 completion
status is COMPLETE for the implemented and tested scope.

## 16. L4 — System information and path-safety hardening

**Status: COMPLETE and validated on 2026-11-30.** This section records the
implementation, deterministic tests, full-suite evidence and residual limits
for the L4 scope in section 11. No L5 work was started.

### 16.1 Native system-information backend

A new `nova-tasks/src/system_info.rs` introduces `DiskSpace`, `ProcessInfo`,
`ProcessSnapshot`, `SystemInfoBackend` and `NativeSystemInfo`. The
`system.disk_space` and `system.processes` tools now hold an
`Arc<dyn SystemInfoBackend>` and propagate backend errors directly; failures no
longer become synthetic zero values or an empty success snapshot.

| Platform | Disk space | Process list |
|---|---|---|
| Windows | Existing `GetDiskFreeSpaceExW` call through the already-present `windows-sys` target dependency | Existing `tasklist /FO CSV /NH` behavior retained, invoked with an argument array and parsed strictly (quoted fields, numeric PID required, malformed rows rejected) |
| Unix | Direct `statvfs` FFI using raw `Path` bytes, with NUL rejection, zero-block-size rejection and checked multiplication for total/free/available bytes | Linux `/proc` enumeration behind an injectable proc root; non-PID directories ignored; `comm` is read as bytes and must be non-empty, single-line, control-free and UTF-8; missing `comm` is tolerated only as a process-exit race |
| Other Unix | `statvfs` still applies | Explicit `Unavailable` error instead of pretending a desktop/process model exists |

There is no `df -PB1` or `ps -eo pid=,comm=` branch and no fallback to either
utility. A source-level test (`unix_system_info_has_no_df_or_ps_invocations`)
guards both `system_info.rs` and `tools/builtin.rs`. No Cargo manifest was
changed for L4; `windows-sys` was already declared as a Windows-only dependency
of `nova-tasks`.

### 16.2 Unix path-safety hardening

`nova-tasks/src/paths.rs` now keeps Unix paths byte-preserving:

- `strip_verbatim_prefix` is Windows-only. On Unix it is the identity function,
  so literal backslashes and non-UTF-8 bytes are never rewritten.
- `normalize_trusted_dir_path` and `authorize_path_buf` accept `&Path` directly;
  string APIs delegate to them for compatibility.
- `resolve_existing_prefix` resolves symlink components before its
  missing-final-component fallback. Dangling or otherwise unresolved symlinks
  fail closed; resolvable symlinks are canonicalized and then checked for
  containment, so internal links remain usable while outside links are denied.
- Unix containment uses case-sensitive component-wise `starts_with`; Windows
  containment normalizes verbatim prefixes, separators and case.
- `path_label` is display-only and emits an explicit `<non-utf8:...>` label
  instead of collapsing distinct names to the same replacement character.
- Unix approval hashes use length-prefixed `path_identity` values, preventing
  collisions between comma-containing names, `0x1f`-containing names and
  distinct non-UTF-8 names. Windows keeps the historic hash shape.
- `fs.search_files` authorizes and recurses using the returned `PathBuf`
  rather than a lossy string.

`nova-tasks/src/permissions.rs` uses the path-based trusted-directory
normalizer and the byte-preserving Unix hash. `nova-memory/src/markdown.rs`
gates backslash-to-slash rewriting to Windows, adds `read_memory_path(&Path)`,
and uses it from `write_memory` and `nova-memory/src/manager.rs` so canonical
`PathBuf`s are no longer round-tripped through `to_string_lossy()`.

### 16.3 Deterministic L4 tests

| Test | Covers |
|---|---|
| `system_info::tests::unix_system_info_has_no_df_or_ps_invocations` | No `df`/`ps` command construction in system-info sources |
| `system_info::tests::linux_system_info_works_without_df_or_ps` | Synthetic `/proc` with limit/truncation plus real `statvfs` disk data |
| `system_info::tests::linux_process_enumeration_fails_closed_on_malformed_comm` | Malformed `comm` is an explicit error |
| `system_info::tests::malformed_process_information_is_rejected` | Empty, multi-line, NUL, control-byte and non-UTF-8 process names |
| `system_info::tests::backend_failures_are_not_replaced_with_zero_values` | Injected backend failure propagation |
| `system_info::tests::windows_tasklist_parsing_preserves_existing_behavior` / `windows_tasklist_parsing_rejects_malformed_rows` | Windows regression and strict parsing |
| `tools::builtin::tests::system_disk_tool_propagates_backend_failure_without_zero_values` / `system_processes_tool_propagates_backend_failure_without_empty_success` | Tool-level failure propagation |
| `phase4.rs::unix_authorize_path_blocks_symlink_escape_and_keeps_internal_links` | Outside symlink, dangling symlink and allowed internal symlink |
| `phase4.rs::unix_case_variant_siblings_are_distinct` / `windows_case_variant_paths_resolve_and_siblings_are_denied` | Unix case sensitivity and Windows case-insensitive containment |
| `phase4.rs::unix_non_utf8_paths_are_preserved_and_hashed_distinctly` | Byte preservation, labels, identities and hash separation including comma paths |
| `markdown.rs::unix_stored_markdown_path_preserves_backslash` / `windows_stored_markdown_path_keeps_forward_slash_shape` | Platform-specific stored path behavior |
| Existing `permissions_enforce_defaults_boundaries_and_allowlist`, `approval_is_exact_and_single_use` and traversal tests | L0-L3 behavior remains intact |

### 16.4 Validation evidence

Targeted suites were run before the full suites:

- Windows: `nova-tasks --lib` 8/8, `nova-tasks --test phase4` 16/16,
  `nova-memory` 9/9.
- WSL Debian 13: `nova-tasks --lib` 8/8, `nova-tasks --test phase4` 18/18,
  `nova-memory` 9/9. Windows adds one case-variant integration regression;
  WSL adds three Unix-only path cases.

Full `npm run test:all` passed on both hosts after the final code edits:

| Host | Rust tests | Frontend | Typecheck/build | Warnings |
|---|---:|---|---|---|
| Windows | 176 across 14 manifests (up from 166: `nova-tasks` +9, `nova-memory` +1) | 41/41 | PASS | 0 Rust warnings; pre-existing Vite chunk-size notice only |
| WSL Debian 13/ext4 from `/mnt/c/Users/<user>/Desktop/Projects/Nova AI assistant` | 202 across 14 manifests (up from 190: `nova-tasks` +11, `nova-memory` +1) | 41/41 | PASS | 0 Rust warnings; pre-existing Vite chunk-size notice only |

Both logs ended with `All 14 Rust manifests and frontend checks passed.` The
logs are `%TEMP%\nova-windows-test-all-l4.log` and
`C:\Users\<user>\AppData\Local\Temp\nova-wsl-test-all-l4.log`. Per-crate
`cargo fmt --manifest-path <Cargo.toml> -- --check` passed for all 14 manifests,
and `git diff --check` was clean.

**Explicit no-`df`/`ps` verification.** Under WSL, failing stub `df` and `ps`
scripts were placed at the front of `PATH` (`resolved_df` and `resolved_ps`
both pointed to the stubs). The exact
`linux_system_info_works_without_df_or_ps` test passed and neither stub marker
file was created (`no_df_ps_markers=absent`). A repository-wide Rust source
search for `Command::new("df")`, `Command::new("ps")`, `df -PB1` and `ps -eo`
found no matches.

**Host safety.** After the suites, WSL had no
`/home/<user>/.config/systemd/user` or `/home/<user>/.config/autostart`, and
neither `/etc/systemd/user` nor `/etc/xdg/autostart` contained NOVA files.
Windows `schtasks /Query /FO CSV /NH` reported zero `NOVA Agent` tasks. Both
Windows and Linux native Rollup/esbuild binaries remain present in
`node_modules`; `package.json` and `package-lock.json` were not changed.

### 16.5 Limitations retained

- Path authorization remains check-time rather than descriptor-relative. A
  privileged local actor with write access to a trusted ancestor could still
  swap a path between authorization and the later filesystem call. Fully
  closing that TOCTOU class would require an `openat`/`cap-std` style redesign,
  which would change the L3 task architecture and is outside this phase.
- Hard links inside a trusted directory are not distinguishable from ordinary
  files and remain a residual containment limitation.
- Process enumeration on non-Linux Unix returns an explicit unsupported error;
  WSL is validated as WSL, not misreported as native Fedora/KDE Wayland.
- Windows process listing still uses `tasklist` to preserve prior behavior, but
  with argument arrays and strict parsing rather than shell interpolation.
- L2 private-file symlink checks, XDG fallback limitations, mocked service
  managers and the shallow live-restart checks documented in earlier sections
  are unchanged.

### 16.6 Completion recommendation

All section 11 exit criteria are satisfied: Windows and Linux system tools
pass, Linux works without `df`/`ps`, malformed system information fails with a
meaningful error, traversal/symlink/case/non-UTF-8 path tests are green, and
Windows behavior is preserved. **Recommendation: mark L4 COMPLETE.** Do not
begin L5 without explicit approval.

---

## 17. L5 implementation and validation results (2026-11-30)

### 17.1 Audit result

The outbound audit found four network-capable surfaces:

| Surface | Transport | L5 disposition |
|---|---|---|
| `nova-models::OllamaProvider` | `reqwest` 0.12 | Now uses the shared rustls policy. |
| `nova-memory::EmbeddingClient` | `reqwest` 0.12 | Now uses the shared rustls policy. |
| Frontend `fetch`/`WebSocket` dashboard transport | Browser/WebView stack | Unchanged; documented boundary below. |
| `nova-server` inbound PEM listener | `axum-server` + rustls | Inbound only; unchanged. |

No outbound HTTP client exists in `nova-agent`, `nova-intelligence`,
`nova-automation`, `nova-improvement`, `nova-notifications`, `nova-privacy`,
`nova-scheduler`, `nova-platform`, `nova-events`, `nova-tasks`, or `src-tauri`.
The desktop shell dispatches to the in-process axum router and opens no socket.
The two Rust clients are the production paths that can reach Ollama or a future
remote model provider, so both are now centralized.

### 17.2 Documented outbound TLS policy

`nova-platform/src/outbound.rs` is the only place that calls
`reqwest::Client::builder()`. The policy is:

- **Backend:** `reqwest` with `default-features = false` and explicit rustls
  root features. No `default-tls`, `native-tls`, or `danger_accept_invalid_*`
  option is enabled anywhere in the repository.
- **Roots:** `RootPolicy::Native` reads the platform trust store through
  `rustls-native-certs` (Windows certificate store, macOS Security Framework,
  Linux system CA files). `RootPolicy::Bundled` reads `webpki-roots`. The
  default is `Native`; `OutboundPolicy::with_roots(...)` selects the other.
- **Custom CA:** `OutboundPolicy::with_ca_pem(...)` or `with_ca_pem_file(...)`
  adds one PEM CA certificate to the selected roots. The custom CA is additive;
  it never replaces validation and never disables hostname checking. A malformed
  PEM is rejected as `Configuration` before a client is built.
- **Proxy:** `ProxyPolicy::System` (default) preserves the previous implicit
  system-proxy behavior and honors `NO_PROXY`; `Direct` calls `no_proxy()`;
  `Fixed` uses `Proxy::all(...)`. Proxy URLs are never logged.
- **Redirects:** `redirect::Policy::custom` follows only same-origin redirects
  (same scheme, host, and effective port), up to 10 hops by default. A
  cross-origin redirect is stopped, so `Authorization` and other headers are
  never forwarded to an unintended origin.
- **Timeouts:** 10 s connect timeout; 300 s request timeout for model calls and
  120 s for embedding calls. Streaming bodies inherit the request timeout.
- **URL separation:** loopback hosts (`127.0.0.1`, other loopback IPs, and
  `localhost`) may use HTTP. Every remote target must use HTTPS. Embedded
  credentials, non-root paths, queries, and fragments are rejected. The default
  remains `http://127.0.0.1:11434`.
- **Errors:** `NetworkError` exposes typed categories `Configuration`,
  `InvalidTarget`, `Dns`, `Tls`, `Certificate`, `Proxy`, `Connect`, `Timeout`,
  `Redirect`, `HttpStatus`, `Body`, and `Other`. Text contains only a category,
  reason, host, or HTTP status; it never contains URLs with credentials,
  headers, tokens, PEM contents, or raw OS/TLS error strings. The clients map
  these into their existing `ProviderError`/`MemoryError` variants, preserving
  L0-L4 APIs.
- **Revocation:** rustls/webpki performs signature, chain, hostname, and
  validity-period checks. NOVA does **not** perform online OCSP/CRL lookups.
  Revoked certificates must be removed from the selected trust store or
  custom CA bundle by the operator; this matches the previous absence of
  Schannel-specific revocation behavior and is unchanged on Linux.

### 17.3 Manifest and dependency changes

- `nova-platform/Cargo.toml`: added `reqwest` with rustls native-roots,
  webpki-roots, and system-proxy features; added `rcgen`, `rustls`, `tokio`,
  and `tokio-rustls` as dev-dependencies for generated-certificate tests. No
  production TLS dependency was added beyond `reqwest`'s rustls stack.
- `nova-models/Cargo.toml`: added the existing local `nova-platform` path
  dependency, set `reqwest` to `default-features = false`, and kept only
  `json`/`stream`.
- `nova-memory/Cargo.toml`: set `reqwest` to `default-features = false` and
  kept only `json`; it already depended on `nova-platform`.
- Cargo locks for the three crates were regenerated by `cargo test`. The
  outbound manifests no longer resolve `native-tls`, `hyper-tls`, `openssl`,
  or `openssl-sys`. `schannel` and `security-framework` remain only because
  `rustls-native-certs` uses those OS APIs to read system roots; they are not
  TLS backends. `aws-lc-rs`/`rcgen` appear only in dev/test resolution.
- No package scripts, package-lock entries, inbound TLS code, or L0-L4 runtime
  behavior were changed.

### 17.4 Test evidence

Targeted TLS tests on both hosts:

| Host | Unit tests | Generated-certificate/network tests |
|---|---:|---:|
| Windows | `nova-platform --lib` 35/35 | `nova-platform --test outbound` 14/14 |
| WSL Debian 13/ext4 | `nova-platform --lib` 55/55 | `nova-platform --test outbound` 14/14 |

The integration suite uses local listeners and `rcgen`-generated CA/leaf
certificates. It covers valid certificate/hostname, expired certificate,
untrusted CA, hostname mismatch, malformed custom CA, custom CA file, TLS
handshake failure, same-origin redirect, cross-origin redirect with an
`Authorization` header, fixed-proxy failure, request timeout, connection
failure, and DNS failure. The DNS test uses an oversized hostname label because
ordinary `.invalid` lookup can time out on Windows; the oversized label yields
a deterministic `dns error` on both platforms. No certificate bypass is used
and no PEM, key, or token value is printed.

`node scripts/verify-outbound-policy.mjs` passed 12/12 checks: only the three
policy-owned manifests declare `reqwest`, only `nova-platform` builds clients,
no verification bypass exists, both clients use the shared module and URL
validation, and the local Ollama default is unchanged.

Full `npm run test:all` passed after the final code edit:

| Host | Rust tests | Frontend | Typecheck/build | Rust warnings |
|---|---:|---|---|---:|
| Windows | 193 across 14 manifests (176 baseline + 17 L5) | 41/41 | PASS | 0 |
| WSL Debian 13/ext4 from `/mnt/c/Users/<user>/Desktop/Projects/Nova AI assistant` | 219 across 14 manifests (202 baseline + 17 L5) | 41/41 | PASS | 0 |

Logs: `%TEMP%\nova-windows-test-all-l5-final.log` and
`C:\Users\<user>\AppData\Local\Temp\nova-wsl-test-all-l5-final.log`. Both ended
with `All 14 Rust manifests and frontend checks passed.` `cargo fmt --check`
passed for all 14 manifests and `git diff --check` was clean (Git emitted only
its pre-existing LF/CRLF normalization notices).

### 17.5 Boundaries retained

- The frontend dashboard still uses the browser/WebView TLS stack. Replacing
  WebView `fetch`/`WebSocket` with a rustls transport would be an architectural
  change outside L5. Product code does not disable WebView certificate
  validation; `connectionValidation.ts` still requires HTTPS for non-loopback
  URLs, rejects embedded URL credentials, and tokens remain in memory.
  Browser redirects strip `Authorization` across origins by default; the
  explicit same-origin redirect guarantee applies to the Rust clients.
- Frontend remote requests still have no application-level request timeout;
  caller-supplied `AbortSignal` is used for chat streaming only.
- Custom CA configuration is an API-level policy at client construction. No
  new environment variable or operator config file was introduced, because no
  existing L0-L4 config surface exposes outbound provider settings.
- The WebView `Origin` behavior, Fedora-native validation, KDE/Wayland
  integration, and packaging remain outside L5 and unchanged.

### 17.6 Completion recommendation

All L5 exit criteria are satisfied: relevant Rust clients use one documented
rustls policy, validation and hostname verification remain enabled, roots and
proxies are explicit, generated-certificate tests pass on Windows and Linux,
errors are typed and secret-free, and the local Ollama default is preserved.
**Recommendation: mark L5 COMPLETE.** Do not begin L6 without explicit
approval.

---

## 18. L6 implementation and validation results (2026-11-30)

### 18.1 Audit result and environment

The read-only audit confirmed the four network-capable surfaces described in
section 17. Embedded desktop mode already dispatches all API, streaming, event
and folder-picker actions through Tauri commands into an in-process axum
router; the frontend never receives the Rust-only `x-nova-internal` secret and
the desktop shell opens no HTTP listener. Remote dashboard mode intentionally
uses WebView `fetch`/`WebSocket` against an operator-configured server, and
`nova-server` performs exact normalized origin/host checks with no wildcard or
implicit `null` acceptance.

Moving remote traffic behind new Tauri commands would be a broad frontend
networking rewrite and is outside L6. No security boundary was weakened for
compatibility; the embedded path remains the preferred Tauri-command path and
the remote path remains exact-origin gated.

Available host evidence:

| Host | Observed environment | What it can prove |
|---|---|---|
| Windows | No `DISPLAY`, `WAYLAND_DISPLAY`, Xorg, Xwayland, Plasma, GNOME or Wayland compositor processes | Windows desktop compile/tests/regressions only. |
| WSL Debian 13/ext4 | `DISPLAY=:0`, `WAYLAND_DISPLAY=wayland-0` (WSLg); WebKitGTK 2.54.3, libayatana-appindicator 0.5.94, xdg-desktop-portal 1.20.3; no `XDG_CURRENT_DESKTOP`, no `plasmashell`, `kwin_*`, `Xorg`, `Xwayland`, `weston`, `gnome-shell`, or `xdg-desktop-portal-kde` | Linux compilation, frontend checks, headless server build/run, portable tests. **Not native KDE Plasma Wayland or X11.** |

Native KDE Plasma Wayland, X11, real WebKitGTK `Origin`, XDG portal dialogs,
clipboard, tray/window identity, and packaged desktop launch are **NOT TESTED**.

### 18.2 Changes made

- `src-tauri/tauri.conf.json`: set `app.enableGTKAppId` to `true` and added
  `icons/icon.png` to the bundle icon list. The application identifier remains
  `com.nova.app`; `csp` remains `null` rather than being weakened or replaced.
  GTK application-ID registration can register the app on the session bus; the
  existing engine instance lock already permits one live instance, but native
  taskbar/single-instance behavior remains NOT TESTED.
- `src-tauri/src/lib.rs`: `pick_memory_directory` now takes the Tauri main
  window and calls `rfd::FileDialog::set_parent(&window)` so KDE/Wayland can
  associate the dialog when the backend supports parent handles. Outcomes are
  structured as `selected`, `cancelled`, or `failed { kind, message }`;
  non-UTF-8 paths fail explicitly instead of being silently lossy. Added a
  `copy_text_to_clipboard` command returning `copied` or `failed { kind,
  message }` with fixed messages only. Clipboard contents are never logged or
  returned in errors.
- `src/services/desktopIntegration.ts` (new): normalizes the structured folder
  outcome into `DesktopIntegrationError` for real failures, preserves the old
  `pickMemoryDirectory(): string | null` API for cancellation, and implements
  the clipboard chain browser API → Tauri native command → DOM legacy copy →
  explicit manual-copy instruction. Strategies are injectable for deterministic
  tests.
- `src/services/agentService.ts` and `src/pages/Settings/SettingsPage.tsx`:
  folder-picker failures are surfaced in the memory-directory error area
  instead of being swallowed as `null`; manual path input remains available.
- `src/pages/Settings/DeploymentSection.tsx`: one-time token copy now uses the
  clipboard fallback chain and reports failure without echoing the token.
- `src/styles/base.css` and `src/styles/tokens.css`: removed the Google Fonts
  `@import`; the system stack now includes Noto Sans and DejaVu Sans Mono for
  Linux. No CSP or remote-network change was made to support fonts.
- `nova-server/src/security.rs`: added a regression test proving `*`, `null`,
  wildcard-pattern hosts, and non-matching exact origins are rejected.
- `nova-agent/tests/service.rs`: isolated all mutable directories in the
  instance-lock test so it no longer collides with a developer's default
  `~/.local/share/nova` lock or another test binary. This hardens an existing
  test; it does not change product behavior or acceptance criteria.
- `scripts/linux-l2-verify.sh`: updated the clean-shutdown assertion from the
  old L2 log text to the L3 shared-finalizer log (`NOVA engine stopped`) and
  added an explicit `server error` rejection.
- `scripts/verify-l6-policy.mjs` (new): static policy checker for GTK app ID,
  icon assets, no external fonts, exact origin tests, native dialog/clipboard
  structure, headless dependency isolation, and honest NOT TESTED reporting.
- `docs/installation.md` and `docs/security.md`: documented Debian/Fedora
  WebKitGTK/GTK/portal prerequisites, runtime libraries, and the requirement to
  capture the literal Linux WebKitGTK origin rather than adding `*` or `null`.

L3 lifecycle code was not modified. The existing single desktop lifecycle task,
window-close signaling, restart finalization and lock handoff tests remain
green.

### 18.3 Dependency changes

- `src-tauri/Cargo.toml`: added `arboard = "3"` for the native clipboard
  fallback. Cargo resolved `arboard 3.7.0` plus 18 transitive packages
  (`clipboard-win`, `x11rb`, `image`, `gethostname`, and related crates) in
  `src-tauri/Cargo.lock`.
- No new frontend package was added. No inbound TLS, outbound TLS policy,
  server security middleware, or L0-L5 behavior was changed.

### 18.4 Test evidence

Targeted checks before the full suites:

| Check | Result |
|---|---|
| `cargo test --manifest-path src-tauri/Cargo.toml --lib` | 5/5 PASS (3 new L6 tests plus 2 preserved L3 tests) |
| `cargo test --manifest-path nova-server/Cargo.toml wildcard_and_null_origins_are_never_accepted` | 1/1 PASS |
| `npm run typecheck` | PASS |
| `npm run test:frontend` | 47/47 PASS (41 preserved + 6 new L6 tests) |
| `node scripts/verify-l6-policy.mjs` | 16/16 PASS |
| WSL `cargo check --manifest-path src-tauri/Cargo.toml` | PASS against WebKitGTK 2.54.3 |
| WSL `bash scripts/linux-l2-verify.sh` | PASS: private modes, insecure-token rejection, relative-path rejection, SIGTERM clean shutdown |

Full `npm run test:all` after the final code edits:

| Host | Rust tests | Frontend | Typecheck/build | Rust warnings |
|---|---:|---|---|---:|
| Windows | 197 across 14 manifests (193 L5 baseline + 3 new desktop tests + 1 origin test) | 47/47 | PASS | 0 |
| WSL Debian 13/ext4 from `/mnt/c/Users/<user>/Desktop/Projects/Nova AI assistant` | 223 across 14 manifests (219 L5 baseline + 3 new desktop tests + 1 origin test) | 47/47 | PASS | 0 |

Logs: `%TEMP%\nova-windows-test-all-l6-final.log` and
`C:\Users\<user>\AppData\Local\Temp\nova-wsl-test-all-l6-final.log`. Both ended
with `All 14 Rust manifests and frontend checks passed.` The pre-existing Vite
chunk-size notice is the only build warning. `cargo fmt --check` passed for all
14 manifests and `git diff --check` was clean apart from Git's pre-existing
LF/CRLF normalization notices.

### 18.5 Acceptance criteria status

| Authoritative criterion | Status | Evidence / limitation |
|---|---|---|
| Linux desktop build instructions are reproducible | PASS for documented source build; native `tauri build` NOT TESTED | `docs/installation.md` lists Debian/Fedora dependencies; WSL `cargo check src-tauri` and full test suites pass. Native packaging is L7. |
| Required runtime dependencies are documented | PASS | WebKitGTK 4.1, GTK 3, AppIndicator, portal backends, fonts and versions documented in `docs/installation.md` and section 18.1. |
| Webview origin restrictions are narrow and tested | Server side PASS; actual Linux WebKitGTK origin NOT TESTED | Exact normalized matching plus wildcard/`null` regression test. No wildcard was added. The literal origin must be captured on a real desktop. |
| Desktop features work or fail gracefully with documented limitations | IMPLEMENTED; native behavior NOT TESTED | Parented `rfd` dialog with structured failures, clipboard fallback chain, typed UI errors, icon/app-ID configuration, remote fonts removed. KDE portal/clipboard/window identity not observed. |
| Headless mode remains independent from the desktop stack | PASS | `nova-server`, `nova-agent`, `nova-platform` manifests contain no Tauri/GTK/WebKit dependency; WSL headless build/run and SIGTERM shutdown passed; verifier passed. |
| Validation claims distinguish WSLg, native Linux, Wayland, X11 | PASS | Section 18.1 separates Windows, WSLg, native Wayland and X11; native desktop items are explicitly NOT TESTED. |

### 18.6 Limitations and completion recommendation

Not tested in this environment: native KDE Plasma Wayland launch/render/IPC/
shutdown, authenticated remote API/WS from a native Linux WebView, exact
WebKitGTK `Origin`, `xdg-desktop-portal-kde` folder picker, portal-backed
clipboard, tray/appindicator behavior, GTK application-ID taskbar association,
X11 session behavior, native Fedora package install, and Linux `tauri build`
bundle creation (L7). WSLg supplies display variables but is not equivalent to
a native desktop session.

**Recommendation: do not mark L6 COMPLETE yet.** All desktop-independent L6
work is implemented and regression-tested, but the native desktop acceptance
criteria remain NOT TESTED. Do not begin L7 without explicit approval.

## 19. Native Hyprland launch findings (2026-12-10)

First run of the release desktop build in a native Linux desktop session
(Arch Linux, Hyprland Wayland, AMD GPU, WebKitGTK 2.54). This is not the KDE
Plasma target in section 18, so the L6 KDE criteria stay NOT TESTED; it does
cover a real Wayland compositor and launcher.

| Finding | Before | Change | Evidence |
|---|---|---|---|
| First launch failed | WebKitGTK created `~/.local/share/com.nova.app` as 0755 before the engine started; `ensure_private_dir` rejected it and setup aborted with no window | `tighten_webview_data_dir()` sets that folder (real directory only, never a symlink) to 0700 before the check; chmod fails for a folder owned by another user, so the check still rejects it | Unit test `webview_data_dir_is_tightened_but_symlinks_are_not_followed`; launch through the desktop entry reached the privacy setup with the folder at 0700 |
| Engine start failure was invisible | `setup` returned the error, so Tauri aborted before any window opened | Setup never aborts on an engine error; `nova_engine_startup` / `nova_retry_engine_startup` report it to a startup screen with Retry | Observed: the window showed the 0755 error above instead of exiting; unit test `engine_startup_serializes_for_the_startup_screen` |
| `enableGTKAppId` single-instance crash | A second launch sent GTK `activate` to the running copy; Tauri recreated window `main` and panicked ("a webview with label `main` already exists"), closing the running copy | Added `tauri-plugin-single-instance` (2.5.5), registered first; a repeat launch exits and the running copy focuses its window | Observed: two repeat launches via `gtk-launch com.nova.app` left the original process and one window |
| Window identity | Entry expected `nova-desktop` | Wayland app ID is the binary name; installer installs `nova` with `StartupWMClass=nova` | `hyprctl clients` reports class `nova` |

Remaining limitations: Hyprland does not honour the focus request from the
running copy unless `misc:focus_on_activate` is enabled (the XDG activation
token goes to the repeat launch, which exits). Closing via the window's close
button was not exercised automatically; SIGTERM shutdown completed in under
0.5 s with `NOVA engine stopped` logged. The per-user install script is not
L7 packaging.
