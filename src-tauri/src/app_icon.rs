//! The app icon chosen in Settings → Appearance.
//!
//! The installers always carry the default icon (Spark). Choosing another
//! one changes what NOVA can change at run time:
//!
//! - the window icon, which Windows and Linux on X11 show in the taskbar
//!   while NOVA runs (Wayland ignores window icons, and macOS uses the
//!   bundle icon);
//! - on Linux, the icon the launcher and dock show. A copy of the chosen
//!   icon is written into the user's own icon folder
//!   (`~/.local/share/icons/hicolor`), which desktops look in before the
//!   system one. Going back to the default removes those copies again.
//!
//! Only the fixed set of icons built into the app can be chosen; the UI
//! passes an id, never a path or image data.

use tauri::{image::Image, AppHandle, Manager};

/// The icon NOVA ships with. It needs no copies on Linux.
const DEFAULT_ICON: &str = "spark";

macro_rules! variant {
    ($id:literal) => {
        (
            $id,
            [
                (32, include_bytes!(concat!("../icons/variants/", $id, "/32.png")).as_slice()),
                (128, include_bytes!(concat!("../icons/variants/", $id, "/128.png")).as_slice()),
                (256, include_bytes!(concat!("../icons/variants/", $id, "/256.png")).as_slice()),
                (512, include_bytes!(concat!("../icons/variants/", $id, "/512.png")).as_slice()),
            ],
        )
    };
}

type Sizes = [(u32, &'static [u8]); 4];

const VARIANTS: [(&str, Sizes); 5] = [
    variant!("spark"),
    variant!("glow"),
    variant!("split"),
    variant!("badge"),
    variant!("classic"),
];

fn sizes_for(id: &str) -> Option<&'static Sizes> {
    VARIANTS.iter().find(|(name, _)| *name == id).map(|(_, sizes)| sizes)
}

fn png(sizes: &Sizes, size: u32) -> &'static [u8] {
    sizes
        .iter()
        .find(|(s, _)| *s == size)
        .map(|(_, bytes)| *bytes)
        .unwrap_or(sizes[0].1)
}

/// Apply the chosen icon. Unknown ids are refused. Failing to update the
/// launcher icon is not an error for the caller: the in-app logo and the
/// window icon have already changed, and the reason is logged.
#[tauri::command]
pub fn nova_set_app_icon(app: AppHandle, icon: String) -> Result<(), String> {
    let sizes = sizes_for(&icon).ok_or_else(|| format!("unknown icon: {icon}"))?;

    if let Some(window) = app.get_webview_window("main") {
        let image = Image::from_bytes(png(sizes, 256)).map_err(|e| e.to_string())?;
        window.set_icon(image).map_err(|e| e.to_string())?;
    }

    #[cfg(target_os = "linux")]
    if let Err(error) = linux::apply(&icon, sizes) {
        eprintln!("nova: could not update the launcher icon: {error}");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{png, Sizes, DEFAULT_ICON};
    use std::path::{Path, PathBuf};

    /// Icon names NOVA is installed under: `nova-desktop` by the .deb, .rpm
    /// and Arch packages, `com.nova.app` by scripts/install-linux-user.sh.
    const PACKAGE_NAME: &str = "nova-desktop";
    const SOURCE_NAME: &str = "com.nova.app";

    fn data_home() -> Option<PathBuf> {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")))
    }

    pub fn apply(icon: &str, sizes: &Sizes) -> std::io::Result<()> {
        match data_home() {
            Some(data) => apply_in(&data, icon, sizes),
            None => Ok(()),
        }
    }

    pub(super) fn apply_in(data: &Path, icon: &str, sizes: &Sizes) -> std::io::Result<()> {
        let root = data.join("icons/hicolor");
        let default_sizes = super::sizes_for(DEFAULT_ICON).expect("default icon exists");
        write_or_remove(&root, PACKAGE_NAME, icon, sizes)?;
        // A source install keeps its only icon copy in the user folder, so it
        // is rewritten (never removed), and only if that install exists.
        if data.join("applications").join(format!("{SOURCE_NAME}.desktop")).is_file() {
            let chosen = if icon == DEFAULT_ICON { default_sizes } else { sizes };
            write_all(&root, SOURCE_NAME, chosen)?;
        }
        refresh_cache(&root);
        Ok(())
    }

    fn write_or_remove(root: &Path, name: &str, icon: &str, sizes: &Sizes) -> std::io::Result<()> {
        if icon == DEFAULT_ICON {
            for (size, _) in sizes {
                let path = root.join(format!("{size}x{size}/apps/{name}.png"));
                match std::fs::remove_file(&path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
            }
            Ok(())
        } else {
            write_all(root, name, sizes)
        }
    }

    fn write_all(root: &Path, name: &str, sizes: &Sizes) -> std::io::Result<()> {
        for (size, _) in sizes {
            let dir = root.join(format!("{size}x{size}/apps"));
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join(format!("{name}.png")), png(sizes, *size))?;
        }
        Ok(())
    }

    /// Desktops read a cache file when there is one; rebuild it so the new
    /// icon is not hidden behind a stale cache. Best effort.
    fn refresh_cache(root: &Path) {
        if root.join("icon-theme.cache").exists() {
            let _ = std::process::Command::new("gtk-update-icon-cache")
                .args(["-q", "-t", "-f"])
                .arg(root)
                .status();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_variant_has_valid_pngs() {
        for (id, sizes) in VARIANTS.iter() {
            for (size, bytes) in sizes {
                let image = Image::from_bytes(bytes)
                    .unwrap_or_else(|e| panic!("{id} {size}: {e}"));
                assert_eq!(image.width(), *size, "{id} {size}");
            }
        }
    }

    #[test]
    fn unknown_icons_are_refused() {
        assert!(sizes_for("spark").is_some());
        assert!(sizes_for("../etc/passwd").is_none());
        assert!(sizes_for("").is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_launcher_icon_is_written_and_removed() {
        let data = std::env::temp_dir().join(format!("nova-icon-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let icon = |size: u32, name: &str| {
            data.join(format!("icons/hicolor/{size}x{size}/apps/{name}.png"))
        };

        // No source install: only the package icon name is overridden.
        linux::apply_in(&data, "badge", sizes_for("badge").unwrap()).unwrap();
        for size in [32, 128, 256, 512] {
            assert!(icon(size, "nova-desktop").is_file());
            assert!(!icon(size, "com.nova.app").exists());
        }
        assert_eq!(
            std::fs::read(icon(256, "nova-desktop")).unwrap(),
            png(sizes_for("badge").unwrap(), 256)
        );

        // Back to the default: the override goes away.
        linux::apply_in(&data, "spark", sizes_for("spark").unwrap()).unwrap();
        assert!(!icon(256, "nova-desktop").exists());

        // With a source install, its icon follows the choice and is kept on reset.
        std::fs::create_dir_all(data.join("applications")).unwrap();
        std::fs::write(data.join("applications/com.nova.app.desktop"), "").unwrap();
        linux::apply_in(&data, "glow", sizes_for("glow").unwrap()).unwrap();
        assert_eq!(
            std::fs::read(icon(128, "com.nova.app")).unwrap(),
            png(sizes_for("glow").unwrap(), 128)
        );
        linux::apply_in(&data, "spark", sizes_for("spark").unwrap()).unwrap();
        assert_eq!(
            std::fs::read(icon(128, "com.nova.app")).unwrap(),
            png(sizes_for("spark").unwrap(), 128)
        );

        std::fs::remove_dir_all(&data).unwrap();
    }
}
