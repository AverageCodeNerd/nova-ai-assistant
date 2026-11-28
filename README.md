# NOVA — public test snapshot

This repository is a public test snapshot of the NOVA AI assistant workspace.

Status at snapshot time:

- Windows baseline: passing.
- Linux compatibility work: L0 (test harness) and L1 (platform path abstraction) implemented.
- L2–L10 are not started.
- No Linux build or runtime validation has been performed yet.

## Important

- This is a test snapshot, not a released product build.
- No certificates, tokens, credential stores, or personal secrets are included.
- Historical validation documents contain Windows-specific paths and machine details; they are evidence records, not setup instructions for Linux.

## Entry points

- `docs/linux-compatibility-report.md` — compatibility audit, implementation plan, current status, and known limitations.
- `docs/installation.md` — existing installation guide (currently Windows-oriented).
- `docs/security.md` — security model.
- `package.json` — build/test scripts.

## Verify the snapshot on Windows

```powershell
npm ci
npm run test:all
```

`npm run test:all` discovers every Rust manifest, runs all Rust tests, then runs the frontend typecheck, tests, and production build.

## Verify on Linux

The same command is intended to work on Linux once the native Tauri/WebKit and Rust prerequisites are installed. Linux execution has **not** been validated in this snapshot. See `docs/linux-validation-template.md` before recording results.

## Local secrets

Do not commit tokens, certificates, private keys, `.env` files, credential databases, or generated `target/` output. `.gitignore` contains patterns for the known cases.
