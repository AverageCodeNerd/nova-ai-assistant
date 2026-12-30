# Releasing NOVA and in-app updates

NOVA 0.2.0 and newer update themselves: the desktop app checks GitHub Releases
for a signed `latest.json`, shows "NOVA x.y.z is available", and on **Install
and restart** downloads the new installer, verifies its signature, stops the
engine cleanly, installs, and restarts.

## How a release works

1. Tag a plain version and push it to the public repository:

   ```sh
   git tag -a v0.2.1 -m "NOVA v0.2.1"
   git push public refs/tags/v0.2.1
   ```

   Tags must look like `v1.2.3`. The workflow writes that version into
   `src-tauri/tauri.conf.json`; the updater compares versions, and Windows
   `.msi` installers reject suffixes such as `-beta.4`. Releases are still
   named "(public beta)".
2. `.github/workflows/release.yml` runs every test, then builds and signs the
   Linux (`.deb`, `.rpm`, AppImage) and Windows (NSIS `.exe`, `.msi`)
   installers and uploads them with their `.sig` files and `latest.json` to a
   **draft** release. `NovaInstaller.exe` is added as a copy of the NSIS
   installer; `latest.json` points at the original file name. A last job
   repackages the `.deb` as an Arch package (`packaging/arch/PKGBUILD`) and
   adds the `.pkg.tar.zst` to the same draft. The `cli` job tests `nova-cli` on
   Linux and Windows and adds `nova-cli_<version>_linux_x86_64.tar.gz` and
   `nova-cli_<version>_windows_x86_64.zip`, made by `scripts/package-cli.sh`.
3. Review the draft, then click **Publish release**. Only then does
   `releases/latest/download/latest.json` change, so no one is offered an
   update before you publish. Releases are not marked as pre-releases, because
   GitHub's "latest" skips pre-releases.

## The update signing key

Updates are signed with a minisign key pair made by `tauri signer generate`.

- **Public key:** `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`.
  Every installed copy trusts only this key.
- **Private key and password:** on the maintainer's computer in `~/.tauri/`
  (`nova-updater.key`, `nova-updater.key.password`, owner-only). They are
  never committed.
- **CI:** repository secrets `TAURI_SIGNING_PRIVATE_KEY` (the private key
  file's contents) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. The release
  workflow stops with a clear error if the key secret is missing.

Back up the private key and password somewhere safe and offline. If they are
lost, installed copies cannot accept updates signed with a new key; users
would have to install a new version by hand once. If the key leaks, anyone
holding it could sign updates: generate a new pair, ship it in a release, and
ask users to reinstall by hand.

## What each install type does

| Installed from | Update behaviour |
|---|---|
| Windows `NovaInstaller.exe` / NSIS | NOVA stops its engine, the installer runs in passive mode, NOVA opens again |
| AppImage | The AppImage file is replaced, then NOVA restarts |
| `.deb` / `.rpm` | The system asks for an administrator password (`pkexec`), the package is installed, then NOVA restarts. Cancelling leaves NOVA unchanged |
| Arch `.pkg.tar.zst` | Updated by hand: NOVA says a new version is out and links to the website's downloads; install the new package with `sudo pacman -U` |
| `nova-cli` (terminal version) | Updated by hand: download the new file and replace the old one. It doesn't check for updates |
| Source build (`scripts/install-linux-user.sh`) | Updated by hand: `git pull` and run the script again. NOVA does not replace a source build with the AppImage |

The website's download picker (`site/index.html`, `#download`) asks the GitHub
API for the latest release and links each button to its file; if that fails,
the buttons open the releases page.

Versions before 0.2.0 have no updater and must install 0.2.0 by hand once.

## Privacy

Automatic checks run at start-up and at most once a day, only after the
first-run privacy screen, and can be turned off there or in **Settings →
Updates**. A check downloads `latest.json` from GitHub; NOVA sends no data of
its own beyond the normal HTTPS request. Nothing installs without a click.
