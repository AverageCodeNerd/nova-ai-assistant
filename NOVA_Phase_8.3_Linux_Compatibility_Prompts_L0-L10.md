# NOVA Phase 8.3 --- Linux Compatibility Work Plan (L0--L10)

**Purpose:** This document is the authoritative implementation brief for
NOVA's Linux-compatibility work. OpenCode should read this file before
starting any L-subphase and follow only the instructions for the
explicitly requested subphase.

**Current project context** - NOVA is a local-first AI assistant with
Windows support and a Rust-based architecture. - Linux is intended to be
a first-class platform, not an experimental afterthought. -
`nova-platform` is the shared location for platform-specific
abstractions where appropriate. - Windows behaviour is the compatibility
baseline and must not regress. - The developer currently uses WSL2 for
Linux-side development and testing rather than repeatedly booting a
separate Fedora laptop. - WSL2 test results are useful Linux evidence,
but must not be described as proof of native Fedora desktop, WebKitGTK,
KDE/Wayland, or packaged-installation behaviour unless those scenarios
were actually tested. - L0 and L1 were previously reported complete. L2
is currently being implemented. Do not assume L2 is complete until its
implementation and validation report are available.

## Global instructions for every subphase

1.  **Respect the phase boundary.** Implement only the subphase
    explicitly requested by the user. Do not start later subphases,
    opportunistically refactor unrelated code, or silently expand scope.
2.  **Audit before editing.** Inspect the current repository, existing
    architecture, relevant documentation, tests, and previous subphase
    reports. Treat this document as the intended scope, not proof that
    the repository currently matches it.
3.  **Preserve Windows.** Existing Windows functionality, paths, startup
    behaviour, permissions/ACLs, TLS behaviour, packaging, and user data
    must not regress. Add regression tests for affected behaviour.
4.  **Preserve user data.** Never delete, reset, migrate destructively,
    or overwrite user configuration, credentials, memory, databases, or
    runtime data without an explicit migration design and safe recovery
    path.
5.  **Security first.** Do not weaken permissions, authentication, TLS
    validation, origin restrictions, or isolation to make tests pass. Do
    not log secrets, tokens, private keys, credentials, or sensitive
    configuration.
6.  **No false validation claims.** Report exactly which commands ran,
    on which OS/environment, and their actual results. Distinguish unit
    tests, cross-compilation, WSL2 tests, native Linux desktop tests,
    and packaged-app tests. A successful test suite is not proof that
    every runtime scenario works.
7.  **Use reproducible tests.** Prefer automated tests and isolated
    temporary directories. Do not alter the developer's actual startup
    configuration, system services, credentials, or personal files
    during tests.
8.  **Handle failure explicitly.** Propagate meaningful errors. Do not
    silently swallow failures or report success when an operation did
    not succeed.
9.  **Keep dependencies justified.** Avoid unnecessary dependencies and
    explain any new dependency.
10. **Update documentation with implementation.** Documentation must
    describe actual current behaviour, prerequisites, limitations, and
    tested platforms.
11. **Do not commit generated build output, secrets, credentials, local
    databases, or machine-specific files.**
12. **Finish with a report.** Include summary, files changed, design
    decisions, tests run and results, limitations, and what remains.
    State whether the subphase is complete, partially complete, or
    blocked.

## Required workflow

For each requested subphase: 1. Confirm the previous required subphase
is complete by inspecting its report and tests. If it is not complete,
stop and report the blocker instead of proceeding. 2. Audit the relevant
code and produce a concise implementation plan. 3. Implement only the
requested subphase. 4. Add or update tests. 5. Run the relevant tests
and the broad project test harness where practical. 6. Review the diff
for scope creep, security regressions, Windows regressions, and
accidental user-data changes. 7. Update relevant documentation. 8.
Produce the final report.

------------------------------------------------------------------------

# L0 --- Portable test and evidence harness

**Status recorded at planning time:** Previously reported complete.
Re-audit before relying on it.

## Objective

Provide a repeatable, platform-neutral way to run NOVA's existing Rust
and frontend checks and record validation evidence.

## Scope

-   Inspect the repository's Rust workspace/crate manifests and frontend
    scripts.
-   Maintain or improve a portable test runner that discovers the
    relevant Cargo manifests without hardcoding machine-specific paths.
-   Run Rust tests and frontend checks in a predictable order.
-   Include frontend type checking, unit tests, and production build
    checks where configured.
-   Produce clear command output and non-zero exit status when a
    required check fails.
-   Add or maintain a validation template documenting environment,
    commands, results, and limitations.
-   Ensure generated files and local environment data are excluded from
    version control where appropriate.

## Acceptance criteria

-   A developer can run the documented harness from a clean checkout
    after installing documented prerequisites.
-   All intended test targets are discovered and executed.
-   Failures are visible and cause a failing process exit code.
-   The harness works on Windows and Linux shells without assuming
    PowerShell-only or Bash-only behaviour.
-   Documentation explains prerequisites and what the harness does not
    validate.

## Tests and evidence

-   Run the harness on Windows.
-   Run the harness on a Linux environment when available.
-   Report the exact number of manifests/crates and tests only when the
    command output confirms them.
-   Do not claim desktop runtime or packaging validation from unit tests
    alone.

## Out of scope

-   Platform path changes (L1).
-   Security filesystem changes (L2).
-   Startup integration or packaging.

------------------------------------------------------------------------

# L1 --- Platform path abstraction

**Status recorded at planning time:** Previously reported complete.
Re-audit before relying on it.

## Objective

Centralize platform-aware configuration, data, state, and runtime path
resolution so Linux follows XDG conventions while Windows behaviour
remains compatible.

## Scope

-   Inspect all path construction and environment-variable precedence
    across NOVA crates.
-   Use a shared `nova-platform` abstraction for paths that genuinely
    need platform-specific behaviour.
-   Linux should respect XDG base directory variables for config, data,
    state, and runtime locations, with safe documented defaults.
-   Windows should preserve established path resolution and existing
    installation compatibility.
-   Avoid unsafe current-directory fallbacks for sensitive files.
-   Keep path serialization and configuration-file resolution consistent
    across crates.
-   Ensure path errors are propagated rather than silently replaced with
    unsafe defaults.
-   Add unit tests for environment-variable precedence, defaults,
    normalization, and platform-specific behaviour.

## Acceptance criteria

-   Linux path resolution follows the XDG specification where
    applicable.
-   Windows path resolution preserves the established behaviour unless a
    separately documented compatibility migration is required.
-   Sensitive paths do not silently fall back to the current working
    directory.
-   Multiple crates use the shared abstraction rather than duplicating
    platform path logic.
-   Tests cover missing, empty, and overridden environment variables.

## Tests and evidence

-   Run `nova-platform` tests on Windows and Linux/WSL2.
-   Run affected crate tests and the broad project harness.
-   If cross-compilation is attempted, report missing toolchain/system
    dependencies separately from code failures.

## Out of scope

-   POSIX secret permissions and credential database hardening (L2).
-   Startup registration (L3).
-   General system-information collection (L4).

------------------------------------------------------------------------

# L2 --- POSIX secret and credential filesystem hardening

**Status recorded at planning time:** Currently being implemented. Do
not start L3 until L2 has been completed and validated.

## Objective

Ensure NOVA's secrets and credential-related files are private on POSIX
systems while preserving Windows security behaviour.

## Scope

Audit and harden every relevant creation, read, write, replacement,
migration, and cleanup path for: - Authentication tokens and token
files. - Engine/service tokens and related lock files. - Credential
databases and credential stores. - SQLite database files and associated
`-wal`, `-shm`, and journal files. - Temporary files, atomic-write
staging files, and lock files containing or protecting sensitive
state. - Parent directories that contain sensitive files.

Use the shared filesystem helpers in `nova-platform` where appropriate.
Ensure secure permissions are applied at creation time, not merely
corrected after sensitive content has already been written. On Unix-like
systems, use appropriately restrictive directory and file permissions
(typically directories `0700`, files `0600`) while accounting for umask
and safe atomic-write patterns.

Review symlink and path-substitution risks. Avoid following
attacker-controlled symlinks when creating or replacing sensitive files
where the platform APIs allow safe handling. Do not claim race-free
protection unless the implementation actually provides it.

Preserve Windows ACL semantics and existing Windows behaviour. Do not
apply POSIX permission assumptions to Windows.

## Required tests

-   Verify effective permissions for sensitive directories and files on
    Unix.
-   Verify newly created files are not briefly exposed with permissive
    modes.
-   Verify SQLite database, WAL, SHM, and journal handling.
-   Verify temporary and lock files.
-   Test symlink and path-substitution cases that are relevant to the
    implementation.
-   Test permission-denied and unwritable-directory errors.
-   Test atomic replacement and cleanup after failures.
-   Confirm Windows ACL-related code paths and Windows regression tests
    remain intact.
-   Ensure logs and error messages do not reveal secret values.

## Acceptance criteria

-   Sensitive POSIX files and directories are created with restrictive
    permissions.
-   Permission failures are reported clearly and do not cause insecure
    fallback behaviour.
-   SQLite sidecar files are handled safely, including files created by
    SQLite itself.
-   Symlink handling is explicit and tested to the extent supported by
    the platform.
-   Windows security behaviour is preserved.
-   Security documentation explains the protections and their
    limitations.

## Validation notes

-   Run Linux-specific tests in WSL2 on the Linux filesystem, not under
    `/mnt/c` or another Windows-mounted path, because permission
    semantics may differ.
-   WSL2 evidence is not equivalent to native Fedora validation.
-   Do not mark L2 complete until the implementation report and required
    tests are available.

## Out of scope

-   Startup/service registration (L3).
-   General system-information and path-safety work not directly
    required for secrets (L4).
-   TLS changes (L5).

------------------------------------------------------------------------

# L3 --- Startup and lifecycle abstraction

**Prerequisite:** L2 must be complete, validated, and integrated.

## Objective

Provide a cross-platform startup-management abstraction and reliable
lifecycle handling for NOVA components.

## Scope

### Platform-independent interface

Design a clear API for: - Registering automatic startup. - Unregistering
automatic startup. - Enabling/disabling automatic startup. - Querying
registration status. - Returning explicit unsupported-operation and
failure results.

Keep OS-specific implementation behind platform-specific modules in
`nova-platform` or the existing appropriate crate. Avoid leaking
service-manager details throughout the application.

### Linux

-   Use systemd user services as the primary integration where available
    and appropriate.
-   Consider XDG autostart as a fallback for desktop-session startup
    where it is genuinely needed.
-   Do not require root privileges for user-level startup.
-   Use correct XDG paths and safe service-file creation/removal.
-   Correctly quote executable paths and arguments; do not build unsafe
    shell command strings.
-   Detect missing systemd or unavailable user sessions and report
    limitations accurately.
-   Do not overwrite unrelated user configuration.
-   Do not silently report successful registration if the service file
    or registration step failed.

### Windows

-   Preserve the existing Task Scheduler implementation and its
    established task identity/behaviour.
-   Avoid creating duplicate tasks or deleting unrelated tasks.
-   Handle registration, update, query, and removal failures explicitly.

### Lifecycle

-   Review startup sequencing and shutdown sequencing.
-   Ensure background components are started and stopped in a defined
    order.
-   Prevent duplicate instances where the architecture requires
    single-instance behaviour.
-   Handle unexpected termination safely.
-   Clean up temporary runtime resources and stale state without
    deleting user data.
-   Do not introduce automatic restart loops without an explicit design,
    bounded policy, and tests.

## Required tests

-   Unit tests for the platform-independent interface.
-   Linux service-file generation and parsing tests.
-   Registration/unregistration idempotency tests.
-   Missing systemd and unavailable-session tests.
-   Permission-denied and invalid-path tests.
-   Tests proving automated tests do not alter the host's actual startup
    configuration.
-   Windows regression tests for Task Scheduler behaviour.
-   Lifecycle sequencing, shutdown, failure, and cleanup tests.

Use mocks or isolated temporary directories for service-manager
interactions. Real registration against the developer's machine must not
be part of automated tests.

## Acceptance criteria

-   Startup management has one coherent cross-platform interface.
-   Linux and Windows implementations are isolated.
-   Existing Windows behaviour is preserved.
-   Repeated register/unregister operations are safe and predictable.
-   Failures are surfaced accurately.
-   Documentation explains supported Linux startup mechanisms and
    limitations.

## Out of scope

-   System-wide service installation requiring root.
-   A general-purpose service manager.
-   Packaging integration (L7).
-   CI/release automation (L10).

------------------------------------------------------------------------

# L4 --- System information and path-safety hardening

**Prerequisite:** L3 must be complete and validated.

## Objective

Make system and environment detection reliable across Windows and Linux,
and harden remaining path handling that is not already covered by L1/L2.

## Scope

-   Audit OS, architecture, CPU, memory, GPU, runtime, shell, and
    desktop-environment detection used by NOVA.
-   Separate detection from assumptions: missing tools, inaccessible
    files, containers, WSL, and headless environments must be
    represented explicitly.
-   Detect WSL where useful, but do not misidentify WSL as native
    desktop Linux.
-   Avoid shelling out where a stable library or OS API is appropriate.
-   When subprocesses are required, use argument arrays rather than
    interpolated shell commands.
-   Validate external paths and executable locations before use.
-   Handle spaces, Unicode, symlinks, missing paths, permission errors,
    and unusual mount points.
-   Ensure temporary files are created safely and cleaned up.
-   Keep environment-variable handling consistent with L1.
-   Avoid collecting or transmitting system information beyond what NOVA
    needs and what the user has authorized.

## Required tests

-   Unit tests for OS/environment detection and fallback behaviour.
-   Tests for WSL, headless, and missing-tool scenarios where feasible.
-   Tests for Unicode and whitespace-containing paths.
-   Tests for missing, inaccessible, and malformed paths.
-   Windows regression tests.
-   Tests that ensure command arguments are passed safely without shell
    interpolation.

## Acceptance criteria

-   Detection failures are explicit and non-fatal where appropriate.
-   WSL, native Linux, and Windows are distinguished accurately.
-   Paths are handled safely across supported filesystems.
-   No unnecessary system data is collected.
-   Documentation lists supported and partially supported environments.

## Out of scope

-   Secrets-specific hardening already covered by L2.
-   Desktop WebKit integration (L6).
-   Model hardware recommendation algorithms unrelated to platform
    detection.

------------------------------------------------------------------------

# L5 --- Outbound TLS and network security unification

**Prerequisite:** L4 must be complete and validated.

## Objective

Make NOVA's outbound HTTPS behaviour consistent, secure, and predictable
across Windows and Linux.

## Scope

-   Audit all outbound HTTP clients and TLS configuration, including
    `reqwest` and any other networking libraries.
-   Choose and document a consistent TLS backend and trust policy. If
    using rustls, configure it explicitly and verify supported
    certificate roots on each target platform.
-   Do not disable certificate validation or hostname verification.
-   Define how system trust stores, bundled roots, and custom CA
    configuration are handled.
-   Ensure proxy behaviour is explicit and documented.
-   Set appropriate connection and request timeouts.
-   Handle DNS, TLS, certificate, proxy, and connection failures
    distinctly.
-   Ensure credentials and authorization headers are not logged.
-   Keep local service communication and remote outbound communication
    policies clearly separated.
-   Review redirect handling so credentials are not forwarded to
    unintended origins.

## Required tests

-   Valid certificate and hostname test.
-   Invalid, expired, and untrusted certificate tests.
-   Hostname mismatch test.
-   Redirect and credential-forwarding tests.
-   Proxy configuration tests where feasible.
-   Timeout and connection-failure tests.
-   Windows and Linux regression tests.
-   Tests for custom CA behaviour if supported.

Use local test servers and controlled certificates. Do not weaken TLS
verification to make tests pass.

## Acceptance criteria

-   All relevant clients use the documented TLS policy.
-   Certificate and hostname validation remain enabled.
-   Trust-store behaviour is explicit across Windows and Linux.
-   Errors are diagnosable without exposing secrets.
-   Documentation accurately describes proxy and certificate
    configuration.

## Out of scope

-   Inbound API authentication redesign.
-   New remote service features.
-   Packaging or release automation.

------------------------------------------------------------------------

# L6 --- Tauri, WebKitGTK, KDE, and Wayland integration

**Prerequisite:** L5 must be complete and validated.

## Objective

Make NOVA's desktop application build and behave correctly on supported
Linux desktop environments, with special attention to Tauri's Linux
webview dependencies and KDE/Wayland.

## Scope

-   Audit the current Tauri version, plugins, frontend integration, and
    platform-specific configuration.
-   Identify required Linux build dependencies and runtime libraries for
    the actual Tauri version in use.
-   Validate WebKitGTK availability and supported versions.
-   Establish and test the exact allowed webview origins/protocols
    needed by NOVA. Do not broaden origin allowlists as a workaround.
-   Review file dialogs, notifications, tray behaviour, deep links,
    window management, and other plugins for Linux support.
-   Check Wayland and X11 behaviour, especially KDE Plasma.
-   Handle unavailable optional desktop integrations gracefully.
-   Verify startup and shutdown integration with L3.
-   Keep headless/server mode independent of desktop libraries.
-   Do not assume WSLg is equivalent to native KDE/Wayland.

## Required tests and validation

-   Linux compile/build checks using documented dependencies.
-   Frontend tests, type checking, and production build.
-   Tauri desktop launch and smoke tests on a real supported Linux
    desktop when available.
-   Webview navigation/origin restriction tests.
-   File dialog and notification checks where implemented.
-   KDE Plasma Wayland validation where available.
-   X11 or another supported desktop session validation where available.
-   Headless server build/run to confirm no desktop dependency leakage.
-   Windows desktop regression tests.

## Acceptance criteria

-   Linux desktop build instructions are reproducible.
-   Required runtime dependencies are documented.
-   Webview origin restrictions are narrow and tested.
-   Desktop features either work or fail gracefully with documented
    limitations.
-   Headless mode remains independent from the desktop stack.
-   Validation claims distinguish WSLg, native Linux, Wayland, and X11.

## Out of scope

-   Native package creation (L7).
-   Changing the overall visual design.
-   Replacing Tauri without a documented technical case.

------------------------------------------------------------------------

# L7 --- Linux packaging

**Prerequisite:** L6 must be complete and validated.

## Objective

Provide reliable Linux distribution packages and a portable distribution
option.

## Target formats

-   Fedora RPM.
-   Debian/Ubuntu-compatible DEB.
-   AppImage as a portable fallback, if compatible with the project's
    runtime dependencies.

Do not add Flatpak, Snap, or AUR packaging in this subphase unless the
user explicitly changes scope.

## Scope

-   Audit current Tauri bundling and application metadata.
-   Define package names, versioning, architecture support, icons,
    desktop entries, MIME types, and application identifiers.
-   Ensure packages install files into appropriate filesystem locations.
-   Integrate with L3 user-level startup only where appropriate; do not
    silently enable startup by default.
-   Define clean upgrade and uninstall behaviour.
-   Preserve user data and configuration on uninstall unless the user
    explicitly selects a separate data-removal action.
-   Declare runtime dependencies accurately.
-   Ensure package scripts do not run unsafe commands or require
    unnecessary root access beyond package-manager installation.
-   Produce checksums and package metadata.
-   Document signing status accurately; do not imply packages are signed
    if they are not.

## Required tests

-   Build each target package in a clean, documented environment.
-   Inspect package contents and dependency metadata.
-   Install, launch, upgrade, and uninstall in disposable virtual
    machines or containers where appropriate.
-   Verify user data survives upgrades and normal uninstall.
-   Verify desktop entries and icons.
-   Test headless/server components if they are separately packaged.
-   Confirm package architecture and version metadata.

## Acceptance criteria

-   RPM and DEB artifacts build reproducibly.
-   AppImage is provided only if its runtime behaviour is verified.
-   Package install/uninstall scripts are safe and predictable.
-   User data is preserved.
-   Installation requirements and limitations are documented.

## Out of scope

-   Windows installer work.
-   Automatic update infrastructure.
-   Flatpak/Snap/AUR unless separately approved.

------------------------------------------------------------------------

# L8 --- Linux documentation and examples

**Prerequisite:** L7 must be complete and validated.

## Objective

Make Linux setup, installation, configuration, troubleshooting, and
development understandable without requiring users to reverse-engineer
the project.

## Scope

-   Add Linux installation guides for supported distributions and
    package formats.
-   Document dependencies for building from source.
-   Document first launch and configuration paths.
-   Document XDG path behaviour.
-   Document startup management and how to enable/disable it.
-   Document credential and filesystem protections at a
    user-understandable level.
-   Document TLS, proxy, and custom CA behaviour where supported.
-   Document desktop requirements, WebKitGTK, KDE/Wayland, and known
    limitations.
-   Document headless/server operation separately from desktop
    operation.
-   Add troubleshooting for common dependency, permission, webview,
    service, and network failures.
-   Keep Windows documentation intact and clearly separated.
-   Add examples that are safe to copy and do not contain real secrets
    or machine-specific paths.

## Acceptance criteria

-   A new Linux user can follow the installation guide from a clean
    supported system.
-   Developers can reproduce the documented build and test workflow.
-   All claims match tested behaviour.
-   Known limitations are visible rather than hidden.
-   No examples include real credentials, tokens, private keys, or
    personal data.

## Validation

-   Follow the documentation on a clean environment where possible.
-   Check commands, filenames, package names, and links.
-   Ask a reviewer unfamiliar with the implementation to follow the
    steps if feasible.

## Out of scope

-   New product features.
-   Changing implementation to match outdated documentation without
    first reviewing the design.

------------------------------------------------------------------------

# L9 --- Full Linux validation matrix

**Prerequisite:** L8 must be complete and validated.

## Objective

Run a structured validation pass across supported Linux environments and
distinguish confirmed support from partial or untested compatibility.

## Scope

Create a validation matrix based on actual project support goals. At
minimum consider: - Fedora (RPM path). - Debian stable or the project's
selected Debian baseline (DEB path). - Ubuntu LTS if officially
supported. - WSL2 for development/test evidence, clearly labelled as
WSL2. - KDE Plasma on Wayland. - X11 where supported. - Desktop
application mode. - Headless/server mode. - Fresh install, upgrade, and
uninstall. - Ollama available, unavailable, and recovering from
interruption. - Network online/offline and TLS failure conditions. -
Standard user permissions and denied-permission conditions.

Do not claim every combination is required if it is not relevant;
explain the selected matrix and exclusions.

## Validation categories

-   Clean build.
-   Unit and integration tests.
-   Frontend checks.
-   Desktop launch and smoke tests.
-   Headless/server operation.
-   Startup registration and lifecycle.
-   File permissions and credential handling.
-   TLS and network behaviour.
-   Package installation, upgrade, and uninstall.
-   Recovery and error handling.

## Required evidence

For every matrix entry, record: - OS/distribution and version. -
Environment (native, VM, WSL2, container). - Desktop/session (KDE/GNOME,
Wayland/X11/headless) where applicable. - NOVA version/commit. -
Commands and steps performed. - Pass/fail/not tested. - Logs or
artifacts with secrets removed. - Known issues.

## Acceptance criteria

-   Every claimed supported environment has evidence for the relevant
    scenarios.
-   Untested combinations are explicitly marked untested.
-   Blocking defects are fixed or documented with a release decision.
-   No broad claim such as "Linux fully supported" is made solely from
    WSL2 tests.

## Out of scope

-   Adding new distribution support without approval.
-   CI/release automation (L10).

------------------------------------------------------------------------

# L10 --- Linux CI and release automation

**Prerequisite:** L9 must be complete and validated.

## Objective

Automate Linux checks and artifact production so regressions are
detected and release outputs are reproducible.

## Scope

-   Audit the existing CI provider and workflows before adding new
    pipelines.
-   Add Linux CI jobs for the portable test harness and relevant
    Rust/frontend checks.
-   Add required build dependencies explicitly and pin or constrain
    versions where appropriate.
-   Add Linux compile/build checks for supported targets.
-   Build RPM/DEB/AppImage artifacts only for formats validated in
    L7/L9.
-   Publish artifacts through the existing release process only when
    explicitly configured.
-   Generate checksums and attach validation metadata.
-   Avoid exposing secrets in CI logs or artifacts.
-   Use least-privilege CI permissions.
-   Cache dependencies safely without making builds depend on stale or
    untrusted artifacts.
-   Keep Windows CI and release workflows working.
-   Document how to reproduce CI steps locally.

## Required tests

-   Run workflows on pull requests and the intended release triggers.
-   Verify failure propagation.
-   Verify artifact names, architecture, version metadata, and
    checksums.
-   Verify no secrets are present in artifacts or logs.
-   Test Windows workflows for regressions.
-   Confirm release publication does not happen from unintended branches
    or events.

## Acceptance criteria

-   Linux CI reliably runs the documented test/build matrix.
-   Validated Linux artifacts are generated reproducibly.
-   Release publication is gated and least-privileged.
-   Windows workflows remain intact.
-   CI status and supported platform claims match actual evidence.

## Out of scope

-   Automatic end-user update service unless separately approved.
-   Publishing unvalidated package formats.
-   Claiming native desktop compatibility based only on CI compilation.

------------------------------------------------------------------------

# Definition of completion for Phase 8.3

Phase 8.3 is complete only when: - L0--L10 are complete in order. -
Every subphase has a recorded implementation and validation report. -
Windows regression checks pass. - Linux test evidence is accurately
classified by environment. - Supported Linux distributions, desktop
environments, and package formats are explicitly identified. - Known
limitations and untested environments are documented. - CI and release
automation reflect only validated support.

**Final rule:** Never skip a prerequisite or mark a subphase complete
based on intention, code presence, or a partial test run. Completion
requires evidence.
