# NOVA Phase 8.3 — installation and operation

NOVA ships as two independent executables:

| Executable | Purpose | Network listener |
|---|---|---|
| `nova-desktop.exe` | Default standalone experience; engine runs inside the app | None in normal operation |
| `nova-server.exe` | Headless authenticated engine API for dashboards/integrations | Loopback by default |

No development tools are required to run either executable.

## First launch (standalone, default)

1. Start `nova-desktop.exe`.
2. The app starts its own engine in-process and stores data under the platform app-data directory.
3. Open **Settings → Deployment** to see the runtime mode. It reads “Standalone (embedded engine)” and shows engine state.
4. Choose a local model in **Settings → Models**. Inference uses the local Ollama provider by default. Cloud models (Claude, ChatGPT, OpenAI-compatible services) are optional: turn on **Cloud AI providers** in Privacy and add an API key in **Settings → Cloud providers**. NOVA never falls back to a cloud model on its own.

The desktop app does not start a background agent, does not bind an HTTP port, and does not store or display an API token for its own traffic. Closing the window shuts the engine down, stops schedulers/monitors/bridges, and releases data-directory locks.

If a standalone instance and a server instance are pointed at the same data directories, the second one exits with a clear lock error. No cross-process concurrent SQLite writes are supported.

## Headless server

1. Copy `nova-server/nova-server.example.toml` to a writable directory and rename it `nova-server.toml`.
2. Run `nova-server.exe --config <path-to-nova-server.toml> init` once to create a minimal config and engine config if you do not want to copy the example.
3. Create a client credential:

   ```text
   nova-server.exe --config nova-server.toml clients add --name dashboard --permissions status,models,chat,tasks,dashboard,clients
   ```

   The token is printed once. Store it in the dashboard's **Settings → Deployment** form; it is never written in plaintext.

   Always pass `--config` to client commands. A missing or unreadable config is an error; NOVA does not silently fall back to default paths.

4. Start the server:

   ```text
   nova-server.exe --config nova-server.toml
   ```

   Logs are structured JSON on stdout. Health is `GET /health` and readiness is `GET /v1/runtime/ready`.

5. Stop with Ctrl+C or Ctrl+Break. Shutdown is graceful: bridges, scheduler, monitors, tasks, and automation stop before the process exits.

### Client commands

```text
nova-server.exe --config nova-server.toml clients list
nova-server.exe --config nova-server.toml clients rotate <id>
nova-server.exe --config nova-server.toml clients revoke <id>
nova-server.exe --config nova-server.toml clients delete <id>
```

Rotation issues a new token and invalidates the old one immediately. Revocation takes effect on the next request.

### Remote access (server on another computer)

Remote binds are opt-in and require TLS. A typical `nova-server.toml` looks like this:

```toml
[server]
host = "0.0.0.0"              # or the server machine's LAN address
port = 8765
allow_remote = true
allowed_hosts = ["nova.internal", "nova.internal:8765"]
allowed_origins = ["https://dashboard.internal"]
tls_cert = "C:\\certs\\nova.pem"
tls_key = "C:\\certs\\nova-key.pem"

[engine]
config = "nova-agent.toml"    # keep this beside nova-server.toml
```

Startup fails if `allow_remote` is false for a non-loopback host, if certificate/key are missing or do not match, or if the bind host is not in `allowed_hosts`. Relative certificate/key paths are resolved from the directory containing `nova-server.toml`, not the current command prompt folder.

For a beginner-friendly LAN setup:

1. Put a real certificate and private key on the **server computer**. The certificate must match the name or IP address the dashboard will type into **Server address**. Self-signed certificates work only if the dashboard computer trusts the issuing CA.
2. Add both the bare name and the name with port to `allowed_hosts`, for example `nova.internal` and `nova.internal:8765`. Host checking is exact; a wrong name or port is rejected.
3. Add the dashboard's exact browser origin to `allowed_origins`. The Windows packaged desktop app normally uses `http://tauri.localhost`; a browser dashboard uses its actual `https://...` origin. On Linux/WebKitGTK the exact origin has not been captured yet: observe it on the target desktop and add only that literal value. Do not use wildcards or `null` as a workaround.
4. Start `nova-server.exe --config nova-server.toml`. Watch the JSON log for `nova-server listening` and confirm `/health` returns `200` from the server machine.
5. Open firewall/router access yourself if you want other machines to reach it. NOVA never opens firewall ports, configures a router, uses UPnP, or starts a Windows service for you.

Never use `http://` for a non-loopback server address. The dashboard rejects it. Invalid certificates, wrong hostnames, and untrusted CAs must fail; do not disable certificate validation to work around them. Phase 8.3 validated strict TLS with a temporary local CA, not a real second-laptop-issued certificate.

## Dashboard mode

Open NOVA in a browser or connect a second desktop instance to a server:

1. **Settings → Deployment → Mode**: choose “Connect to server”.
2. Enter the full HTTPS URL (plain HTTP is accepted only for loopback) and the client token. The dashboard rejects URLs with embedded credentials, paths, queries, or fragments.
3. Select **Connect**. The section displays the exact target URL, connection state, readiness, task/approval counts, model availability, and client-management controls only when the credential allows them.
4. The top bar shows the remote URL and state. `Server IDLE` means authenticated and idle. `Server disconnected` means the connection is down. `unauthorized` means the credential was rejected. These are different states and are never silently confused.

The dashboard never starts, stops, installs, or controls a server it did not launch. It never silently falls back to the embedded engine or another server: if the remote server stops, the target URL remains the same and the state becomes disconnected. Credentials are kept in memory for the session and are not persisted to local/session storage or cookies. Reconnects use bounded exponential backoff and refresh authoritative status after a successful reconnect.

If the credential lacks the `clients` permission, client records and management controls are hidden. If it lacks model or memory permissions, those dashboard cards are unavailable rather than showing another server's data.

## Remote troubleshooting

| Symptom | Likely cause | What to check |
| --- | --- | --- |
| Dashboard shows `unauthorized` / `Credential rejected (HTTP 401)` | Token wrong, expired, rotated, or revoked | Create or rotate a client with `nova-server.exe --config nova-server.toml clients rotate <id>` and paste the new one-time token. Old tokens stop working immediately. |
| Dashboard shows `Server disconnected` | Server stopped, address wrong, or network path blocked | Confirm `nova-server.exe` is running, `/health` returns `200` on the server host, and the dashboard URL matches `allowed_hosts` exactly. NOVA does not open firewall/router ports for you. |
| Browser TLS warning or handshake failure | Certificate name/IP mismatch or CA not trusted | Use the same name/IP in the URL and certificate SANs, and trust the issuing CA on the dashboard machine. Do not disable validation. |
| `400 unaccepted Host header` | URL host/port does not match `allowed_hosts` | Add the exact host and host:port entries used by the dashboard. Chromium/WebView2 may use HTTP/2 `:authority`; NOVA validates it the same way as `Host`. |
| `403 unaccepted Origin header` | Dashboard origin not in `allowed_origins` | Add the exact origin shown by the browser. Windows desktop uses `http://tauri.localhost`; capture the literal Linux/WebKitGTK origin on the target desktop before adding it. Never add `*` or `null`. |
| `403 client permission ... required` | Token lacks that permission | Use a token with the needed permission, or create a separate least-privilege client. Do not reuse an admin token for routine dashboards. |
| `429 authentication temporarily locked` | Too many failed credentials from the same peer | Wait for `Retry-After`, then use the correct token. Avoid repeated guessing. |
| Models unavailable or tasks fail `503` | Ollama is not running on the server host | Start Ollama on the **server computer** and confirm a local model is installed. NOVA does not call another inference machine. |

## Architecture limitations

- Inference is local to the server host only. NOVA uses Ollama at `http://127.0.0.1:11434` by default; there is no remote inference node and no silent cloud fallback. Cloud providers configured on the server are contacted by the server host, only with the `cloud_models` consent and only for chats that name a cloud model; remote clients need the `providers` permission to change them.
- All task, memory, automation, intelligence, and client data remain under the server host's configured data directories. A dashboard does not hold a second copy of that data.
- Client credentials are per dashboard/integration. There is no full per-client data isolation inside the engine/task stores; permissions control API access, not separate databases.
- Only one runtime may write a given data root at a time. A second instance using the same directories exits with a lock error.
- NOVA does not install a Windows service, change firewall rules, configure routers, or use UPnP. Those are explicit operator responsibilities.
- Real two-machine (second laptop) validation was BLOCKED in Phase 8.3; only a strictly validated simulated remote server on one machine was tested.

## Backup, restore, and update

- Use **Settings → Memory → Backup** to create a backup and **Restore** to recover. Memory uses SQLite with WAL and a transactional schema migration.
- Stop NOVA before copying data directories manually. The lock file in each directory is released only when the process exits.
- Desktop 0.2.0 and newer update themselves: when a new version is published, NOVA shows "NOVA x.y.z is available" with **Install and restart**, and **Settings → Updates** has **Check now** and the automatic-check switch. `.deb`/`.rpm` installs ask for an administrator password. Arch packages and source builds are updated by hand (NOVA still tells you about new versions). See `docs/releasing.md`.
- Older desktop versions and the headless server update by replacing the executable or installing the new package. Config files and data directories are independent of the binary.

## Uninstall

Close the application, then remove the executable and, if you no longer need local data, the data directory (`~/.nova` by default for the agent, the app-data directory for standalone desktop, or the directories configured in `nova-agent.toml`). Optional logon tasks created by the older `/v1/service/*` API are not installed automatically and must be removed explicitly if present.

### Linux desktop build prerequisites (source build)

Tauri v2 builds against WebKitGTK 4.1 and GTK 3. On Debian 13/Ubuntu, install
the native toolchain and runtime libraries before `npm run build:desktop`:

```sh
sudo apt update
sudo apt install -y build-essential pkg-config curl wget file \
  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
  librsvg2-dev libxdo-dev xdg-desktop-portal \
  xdg-desktop-portal-kde fonts-noto-core fonts-noto-mono
```

For a GNOME/GTK session use `xdg-desktop-portal-gtk` instead of (or in addition
to) `xdg-desktop-portal-kde`. NOVA's outbound TLS uses rustls and does not
require OpenSSL development headers solely for HTTP clients. Runtime hosts
need `libwebkit2gtk-4.1-0`, `libgtk-3-0`, `libayatana-appindicator3-1`,
`xdg-desktop-portal`, and the matching portal backend. Package names on Fedora
are `webkit2gtk4.1-devel`, `gtk3-devel`, `libappindicator-gtk3-devel`,
`librsvg2-devel`, `xdg-desktop-portal-kde`, and the Noto font packages. Native
Fedora/KDE Plasma validation was not performed in this snapshot.

WSLg can compile and run Linux binaries but is not a native KDE Plasma Wayland
session. It does not prove portal dialog, clipboard, tray/window-identity, or
exact WebKitGTK `Origin` behavior.

### Linux per-user install (app launcher)

To use NOVA like a normal app, build and install it for your user (no root):

```sh
scripts/install-linux-user.sh            # builds, then installs
scripts/install-linux-user.sh --skip-build   # reinstall the last build
scripts/uninstall-linux-user.sh          # removes it; keeps your data
```

This installs `~/.local/bin/nova`, icons under
`~/.local/share/icons/hicolor/*/apps/com.nova.app.png`, and the launcher entry
`~/.local/share/applications/com.nova.app.desktop` (`StartupWMClass=nova`,
because the window's Wayland app ID is the binary name). It is not a
distribution package; RPM/DEB packaging is roadmap item L7 and not started.

On every launch the desktop app shows a short **startup check**: the embedded
engine, the data folders (write probe), Ollama reachability, and installed
models (plus the configured `tasks.default_model`, if any). When everything
passes it opens the workspace automatically; otherwise it lists each problem
with a fix hint, **Retry**, and **Continue anyway**. If the engine itself
fails to start (for example a data-directory lock held by another NOVA), the
window still opens and shows the error with **Retry** instead of exiting.

Launching NOVA again while it is open does not start a second copy
(single-instance plugin). The running copy asks the compositor to focus its
window; Hyprland ignores such requests unless `misc:focus_on_activate` is
enabled, so on Hyprland switch to the existing window yourself.

## NOVA in the terminal

`nova-cli` is a chat for your terminal. It uses the same settings, models,
memories and saved chats as the desktop app. From 0.6.0 it is a
separate download for Linux and Windows on the
[website](https://averagecodenerd.github.io/nova-ai-assistant/#download), and it
works without the desktop app too.

On Linux, from the folder you saved it to:

```sh
mkdir -p ~/.local/bin
tar -xzf nova-cli_*_linux_x86_64.tar.gz -C ~/.local/bin nova-cli
~/.local/bin/nova-cli
```

On Windows, extract the `.zip` and run `.\nova-cli.exe` in Windows Terminal.

To build it yourself, from inside the project folder:

```sh
cargo install --path nova-cli --locked   # usually installs ~/.cargo/bin/nova-cli
nova-cli                                 # start it
cargo uninstall nova-cli                 # remove it; keeps your data
```

It does not update itself: replace the file with the new version, or build it
again.

- **Close the desktop app first.** Only one NOVA can use your data at a time.
- **Set up NOVA in the desktop app first** if you want memory or cloud models.
  Both stay off until you make your privacy choices there. API keys are also
  added there.
- Type `/` for the list of commands. Esc stops a reply.

  | Command | What it does |
  |---|---|
  | `/model` | Switch model |
  | `/new` | Start a new chat |
  | `/private` | Start a chat that isn't saved and doesn't use or make memories. Cloud models still receive what you send them |
  | `/chats` | Open a saved chat |
  | `/search words` | Search inside saved chats |
  | `/retry` | Replace the last answer with a new one |
  | `/edit` | Change your last message and send it again |
  | `/copy` | Copy the last answer, if your terminal allows it |
  | `/export [name]` | Save the chat as a Markdown file in the current folder. Never replaces a file |
  | `/rename name` | Rename this chat |
  | `/delete` | Delete this chat |
  | `/remember text` | Save a memory. Text that looks like a password or key is refused |
  | `/memories` | See and delete saved memories |
  | `/review` | Keep or drop memories NOVA suggested |
  | `/help`, `/quit` | Show keys, close NOVA |

- **Usage** counts tokens since you opened it; replies you stop are not
  counted. **Context** shows how full the model's context is, when the provider
  reports its size.
- Chat with files is only in the desktop app for now.

It was used on Linux. The release build runs its tests on Windows, but nobody
has tried it there by hand yet. There is no macOS build.

## Building from source

```text
npm run build:desktop     # frontend + tauri bundle -> nova-desktop.exe
npm run build:server      # nova-server/Cargo.toml -> nova-server.exe
npm run test:rust
npm run test:frontend
scripts/install-linux-user.sh   # Linux: build + install into the app launcher
```

There is no root Cargo workspace; each crate has its own manifest.
