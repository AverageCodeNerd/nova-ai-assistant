//! Command-line options, and finding the desktop app's settings.

use nova_platform::paths::{PathKind, PlatformPaths};
use std::path::PathBuf;

/// The desktop app's identifier, which names its data folder.
const DESKTOP_APP_ID: &str = "com.nova.app";

pub const HELP: &str = "\
NOVA in the terminal

Usage: nova-cli [--model NAME] [--config FILE]

  --model NAME    Start with this model
  --config FILE   Use this nova-agent.toml instead of the desktop app's
  -h, --help      Show this help
  -V, --version   Show the version

Uses the same settings, memories and saved chats as the NOVA desktop app.
Close the desktop app first: only one NOVA can run at a time.";

#[derive(Debug, Default, PartialEq)]
pub struct Options {
    pub model: Option<String>,
    pub config: Option<PathBuf>,
    pub help: bool,
    pub version: bool,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => {
                (name.to_string(), Some(value.to_string()))
            }
            _ => (arg, None),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| args.next())
                .filter(|v| !v.is_empty())
                .ok_or(format!("{name} needs a value"))
        };
        match name.as_str() {
            "--model" => options.model = Some(value()?),
            "--config" => options.config = Some(value()?.into()),
            "-h" | "--help" => options.help = true,
            "-V" | "--version" => options.version = true,
            _ => return Err(format!("unknown option {name}")),
        }
    }
    Ok(options)
}

/// Pick the config file, in this order: `--config`, `NOVA_AGENT_CONFIG`, the
/// desktop app's. One the user named must exist; the desktop app's is only
/// written on its first settings change, so it may be missing.
pub fn config_file(options: &Options) -> Result<PathBuf, String> {
    let desktop = desktop_config()?;
    let named = options
        .config
        .clone()
        .or_else(|| std::env::var_os("NOVA_AGENT_CONFIG").map(PathBuf::from));
    match named {
        Some(path) if path != desktop => {
            nova_agent::config::AgentConfig::validate_file(&path)?;
            Ok(path)
        }
        _ => Ok(desktop),
    }
}

/// Where Tauri puts the desktop app's data on each system.
fn desktop_config() -> Result<PathBuf, String> {
    let folder = if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .ok_or("APPDATA is not set")?
            .join(DESKTOP_APP_ID)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or("HOME is not set")?
            .join("Library/Application Support")
            .join(DESKTOP_APP_ID)
    } else {
        PlatformPaths::from_env()
            .app_dir_named(PathKind::Data, DESKTOP_APP_ID)
            .map_err(|e| e.to_string())?
    };
    Ok(folder.join("nova-agent.toml"))
}

/// Whether the engine refused to start because another NOVA holds its data.
pub fn already_running(error: &str) -> bool {
    error.contains("another NOVA instance")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Options, String> {
        parse(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn options_are_strict() {
        let options = args(&["--model", "qwen3.5", "--config=/tmp/a.toml"]).unwrap();
        assert_eq!(options.model.as_deref(), Some("qwen3.5"));
        assert_eq!(options.config, Some("/tmp/a.toml".into()));
        assert!(args(&["-h"]).unwrap().help);
        assert!(args(&["--model"]).is_err());
        assert!(args(&["--model="]).is_err());
        assert!(args(&["--what"]).is_err());
        assert!(args(&["hello"]).is_err());
    }

    #[test]
    fn a_named_config_must_exist() {
        let options = args(&["--config", "/nonexistent/nova-agent.toml"]).unwrap();
        assert!(config_file(&options)
            .unwrap_err()
            .contains("does not exist"));
    }
}
