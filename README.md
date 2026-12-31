# NOVA

**All your AI models in one private desktop app.** Public beta · experimental.

Stop switching between AI apps. NOVA brings your local [Ollama](https://ollama.com) models, Claude and ChatGPT together, with searchable chats and memory you control.

Local models work by default. Claude, ChatGPT and other OpenAI-compatible services are optional and need your own API key. There's no telemetry.

**Trying the beta?** [Tell me what worked and what didn't](https://github.com/AverageCodeNerd/nova-ai-assistant/issues).

- Website: <https://averagecodenerd.github.io/nova-ai-assistant/>
- Downloads: [the website](https://averagecodenerd.github.io/nova-ai-assistant/#download) or [Releases](https://github.com/AverageCodeNerd/nova-ai-assistant/releases) (Windows installer, Linux `.deb` / `.rpm` / Arch package / AppImage)

![NOVA chat answering with a local model](site/img/chat.webp)

## Features

- **Local chat** with any model you have installed in Ollama; Markdown and code highlighting.
- **Model guide** (from 0.4.0): the **Models** page reads your graphics card, memory and disk, rates local models for your computer, and downloads them for you. From 0.7.0 it covers more than 400 models, with search, filters and a size picker. See [docs/design/model-guide.md](docs/design/model-guide.md).
- **Optional cloud models**: connect Claude (Anthropic), ChatGPT (OpenAI), OpenRouter, or an OpenAI-compatible service such as Groq or LM Studio with your own API key. Off by default, used only in chats where you pick a cloud model, clearly labelled, and memories stay local unless you allow them. See [docs/design/cloud-providers.md](docs/design/cloud-providers.md).
- **Saved chats** (from 0.3.0): conversations are kept in a local database on your computer. Reopen, search, rename or delete them, or turn saving off in Settings → Chats. They are not encrypted.
- **Memory you control**: optional, stored locally, with an approval queue and secret detection.
- **Files from chat**: turn on **Files** in the chat box and NOVA can read, create, edit, move and delete files in folders you share in Settings → Files. Every change waits for you to allow it, and deleted files go to the trash. See [docs/design/chat-agent.md](docs/design/chat-agent.md).
- **Tasks with approvals**: plans run only registered tools inside trusted folders; sensitive actions need your exact approval.
- **Intelligence core**: model routing, decisions, bounded delegation, and verification.
- **Opt-in automation**: schedules, file/Git monitors, notifications, and a one-click pause.
- **Terminal version** (from 0.6.0): `nova-cli` is a full-screen chat for your terminal with the same models, memories and saved chats. It is a separate download for Linux and Windows. See [docs/installation.md](docs/installation.md#nova-in-the-terminal).
- **Desktop or server**: embedded engine by default; optional headless server with TLS and per-client tokens.
- **Startup check**: on launch, NOVA confirms the engine, data folders, Ollama, and models are ready.
- **Colour themes**: 20 light and dark themes (including high-contrast ones) in Settings → Appearance, or **Match system** to follow your computer's light/dark setting. See [docs/design/themes.md](docs/design/themes.md). The same page lets you pick the app icon: Spark (the default), Glow, Split, Badge or Classic. See [docs/branding.md](docs/branding.md).

## Getting started

1. Install [Ollama](https://ollama.com/download). You can download a model on NOVA's **Models** page later, or with `ollama pull qwen2.5:7b`.
2. Download NOVA from [Releases](https://github.com/AverageCodeNerd/nova-ai-assistant/releases), or build it on Linux:

   ```sh
   npm ci
   scripts/install-linux-user.sh   # builds, then adds NOVA to your app launcher
   ```

   Building needs Node.js 22.6+, Rust, and the WebKitGTK libraries listed in `docs/installation.md`.
3. Open NOVA from your app launcher.
4. Optional: to use a cloud model, turn on **Cloud AI providers** in the privacy screen (or Settings → Privacy) and add an API key in **Settings → Cloud providers**. API use is billed by that provider; a ChatGPT Plus or Claude Pro subscription does not cover it.

## Beta status

This is an early, experimental release. Expect rough edges and keep backups of anything important.

- Installers are not code-signed yet; Windows SmartScreen will warn.
- From 0.2.0, NOVA updates itself from inside the app (signed updates from GitHub Releases); Arch packages and source builds are updated by hand. See `docs/releasing.md`.
- Linux has run natively on Arch Linux with Hyprland. KDE Plasma, GNOME, X11, portal and clipboard behaviour are **not fully tested**.
- Windows builds come from CI and have had less hands-on testing in this beta.
- Linux compatibility work L0–L6 is implemented (see `docs/linux-compatibility-report.md` for evidence and open items); distribution packaging beyond the CI installers and full Linux validation (L7–L10) are not finished.

## Documentation

- `docs/installation.md`: install, first launch, headless server, remote access, Linux per-user install.
- `docs/security.md`: security model.
- `docs/releasing.md`: releases, the update signing key, and how in-app updates work.
- `docs/api.md`: developer API.
- `docs/linux-compatibility-report.md`: Linux audit, changes, test evidence, and limitations.

Historical validation documents under `docs/` are evidence records from development; paths in them are placeholders.

## Development

```sh
npm ci
npm run test:all   # every Rust crate, then frontend typecheck, tests, and production build
npm run test:rust  # Rust only
npm run dev        # frontend dev server (browser dashboard mode)
```

Releases are built by `.github/workflows/release.yml` when a `v*` tag is pushed; the site in `site/` is deployed by `.github/workflows/pages.yml`.

Do not commit tokens, certificates, private keys, `.env` files, credential databases, or generated `target/` output. `.gitignore` covers the known cases.

## License

[MIT](LICENSE)
