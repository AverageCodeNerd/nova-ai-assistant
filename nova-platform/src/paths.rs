//! Platform-specific application path resolution.
//!
//! Windows preserves the existing `%USERPROFILE%` / `%HOME%` / `.` behavior so
//! installed configurations keep working. Linux uses the XDG Base Directory
//! Specification and never falls back to the current working directory.

use std::fmt;
use std::path::{Path, PathBuf};

/// Default application directory name for XDG paths.
pub const APP_DIR: &str = "nova";
/// Legacy Windows application directory name.
#[cfg(windows)]
pub const WINDOWS_APP_DIR: &str = ".nova";
/// Default agent configuration filename.
pub const AGENT_CONFIG_FILE: &str = "nova-agent.toml";

/// Category of application path being resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    Config,
    Data,
    State,
    Runtime,
    Secrets,
}

/// Failure to resolve a safe persistent path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathResolutionError {
    /// No home directory is available and a safe fallback is not permitted.
    NoHomeDirectory,
}

impl fmt::Display for PathResolutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHomeDirectory => f.write_str(
                "cannot resolve a safe application path: no home directory is available",
            ),
        }
    }
}

impl std::error::Error for PathResolutionError {}

/// Environment values used by path resolution.
///
/// Construct this directly in tests so path behavior can be verified without
/// mutating process-wide environment variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformPaths {
    user_profile: Option<PathBuf>,
    home: Option<PathBuf>,
    xdg_config_home: Option<PathBuf>,
    xdg_data_home: Option<PathBuf>,
    xdg_state_home: Option<PathBuf>,
    xdg_runtime_dir: Option<PathBuf>,
}

impl PlatformPaths {
    pub fn new(
        user_profile: Option<PathBuf>,
        home: Option<PathBuf>,
        xdg_config_home: Option<PathBuf>,
        xdg_data_home: Option<PathBuf>,
        xdg_state_home: Option<PathBuf>,
        xdg_runtime_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            user_profile,
            home,
            xdg_config_home,
            xdg_data_home,
            xdg_state_home,
            xdg_runtime_dir,
        }
    }

    pub fn from_env() -> Self {
        Self {
            user_profile: env_path("USERPROFILE"),
            home: env_path("HOME"),
            xdg_config_home: env_path("XDG_CONFIG_HOME"),
            xdg_data_home: env_path("XDG_DATA_HOME"),
            xdg_state_home: env_path("XDG_STATE_HOME"),
            xdg_runtime_dir: env_path("XDG_RUNTIME_DIR"),
        }
    }

    /// Resolve the default NOVA root directory on this platform.
    pub fn app_dir(&self, kind: PathKind) -> Result<PathBuf, PathResolutionError> {
        #[cfg(windows)]
        {
            self.app_dir_named(kind, WINDOWS_APP_DIR)
        }
        #[cfg(not(windows))]
        {
            self.app_dir_named(kind, APP_DIR)
        }
    }

    /// Resolve a named application root. Explicit application names are useful
    /// for tests and for future secondary components.
    pub fn app_dir_named(&self, kind: PathKind, app: &str) -> Result<PathBuf, PathResolutionError> {
        #[cfg(windows)]
        {
            let _ = kind;
            let home = self
                .user_profile
                .clone()
                .or_else(|| self.home.clone())
                .unwrap_or_else(|| PathBuf::from("."));
            // Preserve the historic forward-slash string shape used by NOVA on
            // Windows. Installed task identity is derived from that shape.
            Ok(PathBuf::from(format!("{}/{}", home.to_string_lossy(), app)))
        }

        #[cfg(not(windows))]
        {
            let base = match kind {
                PathKind::Config | PathKind::Secrets => self.config_base(),
                PathKind::Data => self.data_base(),
                PathKind::State => self.state_base(),
                PathKind::Runtime => self.runtime_base(),
            }
            .ok_or(PathResolutionError::NoHomeDirectory)?;
            Ok(base.join(app))
        }
    }

    /// Resolve the default agent config file. Windows keeps its historical
    /// current-directory default; Linux uses the XDG config directory.
    pub fn default_config_file(
        &self,
        app: &str,
        filename: &str,
    ) -> Result<PathBuf, PathResolutionError> {
        #[cfg(windows)]
        {
            let _ = app;
            Ok(PathBuf::from(filename))
        }

        #[cfg(not(windows))]
        {
            Ok(self.app_dir_named(PathKind::Config, app)?.join(filename))
        }
    }

    #[cfg(not(windows))]
    fn config_base(&self) -> Option<PathBuf> {
        absolute_or_none(self.xdg_config_home.clone())
            .or_else(|| self.home.as_ref().map(|home| home.join(".config")))
    }

    #[cfg(not(windows))]
    fn data_base(&self) -> Option<PathBuf> {
        absolute_or_none(self.xdg_data_home.clone()).or_else(|| {
            self.home
                .as_ref()
                .map(|home| home.join(".local").join("share"))
        })
    }

    #[cfg(not(windows))]
    fn state_base(&self) -> Option<PathBuf> {
        absolute_or_none(self.xdg_state_home.clone()).or_else(|| {
            self.home
                .as_ref()
                .map(|home| home.join(".local").join("state"))
        })
    }

    #[cfg(not(windows))]
    fn runtime_base(&self) -> Option<PathBuf> {
        // XDG_RUNTIME_DIR is session-scoped. Use the state root as a safe,
        // non-CWD fallback when it is absent.
        absolute_or_none(self.xdg_runtime_dir.clone()).or_else(|| self.state_base())
    }
}

#[cfg(windows)]
fn env_path(name: &str) -> Option<PathBuf> {
    // `std::env::var` matches the legacy string-based defaulting behavior,
    // including rejecting non-Unicode values instead of lossily rewriting them.
    std::env::var(name).ok().map(PathBuf::from)
}

#[cfg(not(windows))]
fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg(not(windows))]
fn absolute_or_none(path: Option<PathBuf>) -> Option<PathBuf> {
    path.filter(|path| path.is_absolute())
}

/// Serialize a path for TOML configuration.
///
/// Windows keeps the existing forward-slash normalization. Unix preserves the
/// path exactly, including literal backslashes, and fails on non-UTF-8 paths
/// instead of silently rewriting them.
pub fn to_config_string(path: &Path) -> Result<String, String> {
    #[cfg(windows)]
    {
        Ok(path.to_string_lossy().replace('\\', "/"))
    }

    #[cfg(not(windows))]
    {
        path.to_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("path is not valid UTF-8: {}", path.display()))
    }
}

/// Return the legacy Windows home string used to derive task identity.
///
/// This intentionally reads string environment variables exactly as the
/// pre-L1 implementation did so existing scheduled task names stay stable.
#[cfg(windows)]
pub fn windows_legacy_home_string() -> String {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    fn windows_paths() -> PlatformPaths {
        PlatformPaths::new(
            Some(PathBuf::from(r"C:\Users\Ada")),
            Some(PathBuf::from(r"C:\Users\Fallback")),
            None,
            None,
            None,
            None,
        )
    }

    #[cfg(windows)]
    #[test]
    fn windows_preserves_userprofile_first_defaults() {
        let paths = windows_paths();
        assert_eq!(
            paths.app_dir(PathKind::Data).unwrap(),
            PathBuf::from("C:/Users/Ada/.nova")
        );
        assert_eq!(
            paths.app_dir(PathKind::Secrets).unwrap(),
            PathBuf::from("C:/Users/Ada/.nova")
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_falls_back_to_home_then_current_directory() {
        let home_only = PlatformPaths::new(
            None,
            Some(PathBuf::from(r"C:\Users\Fallback")),
            None,
            None,
            None,
            None,
        );
        assert_eq!(
            home_only.app_dir(PathKind::Data).unwrap(),
            PathBuf::from("C:/Users/Fallback/.nova")
        );

        let no_home = PlatformPaths::new(None, None, None, None, None, None);
        assert_eq!(
            no_home.app_dir(PathKind::Data).unwrap(),
            PathBuf::from("./.nova")
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_keeps_current_directory_config_default() {
        assert_eq!(
            windows_paths()
                .default_config_file(APP_DIR, AGENT_CONFIG_FILE)
                .unwrap(),
            PathBuf::from(AGENT_CONFIG_FILE)
        );
    }

    #[cfg(unix)]
    fn linux_paths() -> PlatformPaths {
        PlatformPaths::new(
            // USERPROFILE must be ignored on Linux.
            Some(PathBuf::from(r"C:\Users\Ada")),
            Some(PathBuf::from("/home/ada")),
            None,
            None,
            None,
            None,
        )
    }

    #[cfg(unix)]
    #[test]
    fn linux_uses_xdg_defaults_and_ignores_userprofile() {
        let paths = linux_paths();
        assert_eq!(
            paths.app_dir(PathKind::Config).unwrap(),
            PathBuf::from("/home/ada/.config/nova")
        );
        assert_eq!(
            paths.app_dir(PathKind::Secrets).unwrap(),
            PathBuf::from("/home/ada/.config/nova")
        );
        assert_eq!(
            paths.app_dir(PathKind::Data).unwrap(),
            PathBuf::from("/home/ada/.local/share/nova")
        );
        assert_eq!(
            paths.app_dir(PathKind::State).unwrap(),
            PathBuf::from("/home/ada/.local/state/nova")
        );
        assert_eq!(
            paths.app_dir(PathKind::Runtime).unwrap(),
            PathBuf::from("/home/ada/.local/state/nova")
        );
        assert_eq!(
            paths
                .default_config_file(APP_DIR, AGENT_CONFIG_FILE)
                .unwrap(),
            PathBuf::from("/home/ada/.config/nova/nova-agent.toml")
        );
    }

    #[cfg(unix)]
    #[test]
    fn linux_honors_absolute_xdg_overrides() {
        let paths = PlatformPaths::new(
            None,
            Some(PathBuf::from("/home/ada")),
            Some(PathBuf::from("/srv/cfg")),
            Some(PathBuf::from("/srv/data")),
            Some(PathBuf::from("/srv/state")),
            Some(PathBuf::from("/run/user/1000")),
        );
        assert_eq!(
            paths.app_dir(PathKind::Config).unwrap(),
            PathBuf::from("/srv/cfg/nova")
        );
        assert_eq!(
            paths.app_dir(PathKind::Data).unwrap(),
            PathBuf::from("/srv/data/nova")
        );
        assert_eq!(
            paths.app_dir(PathKind::State).unwrap(),
            PathBuf::from("/srv/state/nova")
        );
        assert_eq!(
            paths.app_dir(PathKind::Runtime).unwrap(),
            PathBuf::from("/run/user/1000/nova")
        );
    }

    #[cfg(unix)]
    #[test]
    fn linux_ignores_relative_xdg_values() {
        let paths = PlatformPaths::new(
            None,
            Some(PathBuf::from("/home/ada")),
            Some(PathBuf::from("relative")),
            Some(PathBuf::from("relative")),
            Some(PathBuf::from("relative")),
            Some(PathBuf::from("relative")),
        );
        assert_eq!(
            paths.app_dir(PathKind::Config).unwrap(),
            PathBuf::from("/home/ada/.config/nova")
        );
        assert_eq!(
            paths.app_dir(PathKind::Runtime).unwrap(),
            PathBuf::from("/home/ada/.local/state/nova")
        );
    }

    #[cfg(unix)]
    #[test]
    fn linux_never_falls_back_to_current_directory() {
        let paths = PlatformPaths::new(None, None, None, None, None, None);
        for kind in [
            PathKind::Config,
            PathKind::Data,
            PathKind::State,
            PathKind::Runtime,
            PathKind::Secrets,
        ] {
            assert_eq!(
                paths.app_dir(kind),
                Err(PathResolutionError::NoHomeDirectory)
            );
        }
        assert_eq!(
            paths.default_config_file(APP_DIR, AGENT_CONFIG_FILE),
            Err(PathResolutionError::NoHomeDirectory)
        );
    }

    #[test]
    fn app_dir_named_uses_the_requested_application_name() {
        #[cfg(windows)]
        let expected = PathBuf::from("C:/Users/Ada/custom-app");
        #[cfg(not(windows))]
        let expected = PathBuf::from("/home/ada/.local/share/custom-app");

        let kind = if cfg!(windows) {
            PathKind::Data
        } else {
            PathKind::Data
        };
        assert_eq!(
            windows_or_linux_paths()
                .app_dir_named(kind, "custom-app")
                .unwrap(),
            expected
        );
    }

    #[cfg(windows)]
    fn windows_or_linux_paths() -> PlatformPaths {
        windows_paths()
    }

    #[cfg(not(windows))]
    fn windows_or_linux_paths() -> PlatformPaths {
        linux_paths()
    }

    #[cfg(windows)]
    #[test]
    fn windows_config_strings_keep_forward_slashes() {
        assert_eq!(
            to_config_string(Path::new(r"C:\Users\Ada\.nova\agent.token")).unwrap(),
            "C:/Users/Ada/.nova/agent.token"
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_config_strings_preserve_backslashes() {
        assert_eq!(
            to_config_string(Path::new("/home/ada/nova/weird\\name")).unwrap(),
            "/home/ada/nova/weird\\name"
        );
    }
}
