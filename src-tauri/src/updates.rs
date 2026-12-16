//! In-app updates through the Tauri updater plugin.
//!
//! The endpoint and the public signing key live in `tauri.conf.json`
//! (`plugins.updater`). Every downloaded update is verified against that key
//! before it is installed, so only releases signed with NOVA's private update
//! key can be applied. Nothing is checked or installed unless the UI asks.

use serde::Serialize;
use tauri::{ipc::Channel, AppHandle, Manager};
use tauri_plugin_updater::UpdaterExt;

use crate::DesktopRuntime;

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    pub notes: Option<String>,
    pub date: Option<String>,
    /// How this copy of NOVA was installed: `windows`, `appimage`, `deb`,
    /// `rpm`, `arch`, or `other`. The UI uses it to explain what will happen;
    /// `arch` and `other` are updated by hand (see [`can_self_install`]).
    pub install_kind: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum UpdateProgress {
    Downloading { downloaded: u64, total: Option<u64> },
    Installing,
    Restarting,
}

/// Which installer format this running copy came from.
pub fn install_kind() -> &'static str {
    if cfg!(target_os = "windows") {
        return "windows";
    }
    if cfg!(target_os = "linux") {
        let in_usr = std::env::current_exe()
            .map(|exe| exe.starts_with("/usr"))
            .unwrap_or(false);
        return linux_install_kind(
            std::env::var_os("APPIMAGE").is_some(),
            tauri::utils::platform::bundle_type(),
            in_usr,
            std::path::Path::new("/usr/bin/pacman").exists(),
        );
    }
    "other"
}

/// The Linux part of [`install_kind`], kept pure so it can be tested.
///
/// The Arch package repackages the release `.deb`, so its binary still says
/// "deb". A copy under `/usr` on a system with pacman is that package: pacman
/// owns its files, and `dpkg` is not there to install an update.
fn linux_install_kind(
    appimage: bool,
    bundle: Option<tauri::utils::config::BundleType>,
    exe_in_usr: bool,
    has_pacman: bool,
) -> &'static str {
    use tauri::utils::config::BundleType;
    if appimage {
        return "appimage";
    }
    if exe_in_usr && has_pacman {
        return "arch";
    }
    match bundle {
        Some(BundleType::Deb) => "deb",
        Some(BundleType::Rpm) => "rpm",
        Some(BundleType::AppImage) => "appimage",
        _ => "other",
    }
}

/// Whether NOVA can install an update itself. Arch packages are owned by
/// pacman, and source builds are not an installer format: the updater would
/// otherwise replace the running program with the AppImage.
pub fn can_self_install(kind: &str) -> bool {
    !matches!(kind, "arch" | "other")
}

fn updater_error(error: impl std::fmt::Display) -> String {
    format!("update check failed: {error}")
}

/// Ask the release server whether a newer, signed version exists.
#[tauri::command]
pub async fn nova_update_check(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    let update = app
        .updater()
        .map_err(updater_error)?
        .check()
        .await
        .map_err(updater_error)?;
    Ok(update.map(|update| UpdateInfo {
        version: update.version.clone(),
        current_version: update.current_version.clone(),
        notes: update.body.clone(),
        date: update.date.map(|date| date.to_string()),
        install_kind: install_kind(),
    }))
}

/// Download, verify, and install the latest update, then restart NOVA.
///
/// The engine runs inside this process, so it is stopped cleanly before the
/// app exits. On Linux the package is installed first: a cancelled password
/// prompt then leaves NOVA running as it was. On Windows the installer takes
/// over the app's files, so the engine must stop before it starts.
#[tauri::command]
pub async fn nova_update_install(
    app: AppHandle,
    channel: Channel<UpdateProgress>,
) -> Result<(), String> {
    if !can_self_install(install_kind()) {
        return Err("This copy of NOVA is updated by hand: download the new version from the website, or update it the way you installed it.".to_string());
    }
    let update = app
        .updater()
        .map_err(updater_error)?
        .check()
        .await
        .map_err(updater_error)?
        .ok_or_else(|| "NOVA is already up to date".to_string())?;

    let mut downloaded: u64 = 0;
    let bytes = update
        .download(
            |chunk, total| {
                downloaded += chunk as u64;
                let _ = channel.send(UpdateProgress::Downloading { downloaded, total });
            },
            || {},
        )
        .await
        .map_err(|error| format!("download failed: {error}"))?;

    let _ = channel.send(UpdateProgress::Installing);
    if cfg!(target_os = "windows") {
        stop_engine(&app).await;
        if let Err(error) = update.install(&bytes) {
            // The engine is already stopped; start over on the old version
            // rather than leave a window without an engine.
            eprintln!("nova-desktop update install failed: {error}");
            app.restart();
        }
    } else {
        update
            .install(&bytes)
            .map_err(|error| format!("install failed: {error}"))?;
        stop_engine(&app).await;
    }

    let _ = channel.send(UpdateProgress::Restarting);
    app.restart();
}

async fn stop_engine(app: &AppHandle) {
    if let Some(runtime) = app.try_state::<DesktopRuntime>() {
        runtime.engine.shutdown_now().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::utils::config::BundleType;

    #[test]
    fn linux_install_kinds() {
        assert_eq!(linux_install_kind(true, Some(BundleType::Deb), true, true), "appimage");
        assert_eq!(linux_install_kind(false, Some(BundleType::Deb), true, true), "arch");
        assert_eq!(linux_install_kind(false, Some(BundleType::Deb), true, false), "deb");
        assert_eq!(linux_install_kind(false, Some(BundleType::Rpm), true, false), "rpm");
        // A source build in the home folder on Arch is not the Arch package.
        assert_eq!(linux_install_kind(false, None, false, true), "other");
        assert_eq!(linux_install_kind(false, None, false, false), "other");
    }

    #[test]
    fn manual_kinds_never_self_install() {
        for kind in ["windows", "appimage", "deb", "rpm"] {
            assert!(can_self_install(kind), "{kind}");
        }
        assert!(!can_self_install("arch"));
        assert!(!can_self_install("other"));
    }
}
