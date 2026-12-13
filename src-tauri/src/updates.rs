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
    /// `rpm`, or `other`. The UI uses it to explain what will happen.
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
        if std::env::var_os("APPIMAGE").is_some() {
            return "appimage";
        }
        return match tauri::utils::platform::bundle_type() {
            Some(tauri::utils::config::BundleType::Deb) => "deb",
            Some(tauri::utils::config::BundleType::Rpm) => "rpm",
            Some(tauri::utils::config::BundleType::AppImage) => "appimage",
            _ => "other",
        };
    }
    "other"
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
