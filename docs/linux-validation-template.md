# Linux validation evidence template

Use one copy of this file per Linux validation run. Do not mark a check as passed until it has actually been executed on the stated host.

## Environment

- Date/time:
- Host and OS:
- Kernel:
- Desktop environment/session type (for example KDE Plasma/Wayland):
- Rust version:
- Node version:
- Build system packages:
- Commit/state identifier (workspace is not a Git repository; record changed-file list):

## Artifacts

| Artifact | Path | SHA-256 |
|---|---|---|
| nova-server |  |  |
| nova-desktop |  |  |
| RPM package |  |  |
| DEB package |  |  |
| AppImage |  |  |

## Automated checks

| Check | Command | Result | Evidence |
|---|---|---|---|
| Full Rust suite | `npm run test:all` |  |  |
| Debug builds |  |  |  |
| Release builds |  |  |  |
| Typecheck |  |  |  |
| Frontend tests |  |  |  |
| Frontend build |  |  |  |

## Runtime checks

| ID | Check | Result | Evidence | Notes |
|---|---|---|---|---|
| L-T01 | Debug build, all crates |  |  |  |
| L-T02 | Release build, all crates + desktop |  |  |  |
| L-T03 | Desktop startup/shutdown, KDE Wayland |  |  |  |
| L-T04 | Headless server startup/shutdown |  |  |  |
| L-T05 | API/auth |  |  |  |
| L-T06 | WebSocket events |  |  |  |
| L-T07 | Credential lifecycle |  |  |  |
| L-T08 | File permissions/isolation |  |  |  |
| L-T09 | TLS controls |  |  |  |
| L-T10 | Path security |  |  |  |
| L-T11 | System tools |  |  |  |
| L-T12 | Database integrity |  |  |  |
| L-T13 | Runtime independence |  |  |  |
| L-T14 | Failure recovery |  |  |  |
| L-T15 | Package install/uninstall |  |  |  |
| L-T16 | Windows regression |  |  |  |

## Observations and unresolved issues

- Origin observed from Linux WebKitGTK desktop remote mode:
- Portal/desktop integration findings:
- Permission mode findings:
- TLS/trust findings:
- Unsupported or skipped checks and why:

## Cleanup

- Temporary certificates/tokens removed:
- Test processes stopped:
- Temporary packages/artifacts retained or removed:
