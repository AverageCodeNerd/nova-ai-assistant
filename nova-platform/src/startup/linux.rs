//! Linux user-level startup integration.
//!
//! systemd user services are primary. XDG autostart is used only for a real
//! desktop session when systemd user management is unavailable. All generated
//! paths are under the XDG config root and every file carries a NOVA marker so
//! unrelated user configuration is never overwritten or deleted.

use super::{
    default_mechanism, spawn_detached, CommandOutput, CommandRunner, StartupDescriptor,
    StartupEnvironment, StartupMechanism, StartupOperation, StartupOperationError, StartupRoots,
    StartupStatus, GENERATED_MARKER,
};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Result of checking whether a user-level startup mechanism can be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendSelection {
    pub mechanism: StartupMechanism,
    pub supported: bool,
    pub message: Option<String>,
}

pub fn validate_descriptor(descriptor: &StartupDescriptor) -> Result<(), String> {
    if !descriptor.executable.is_absolute() {
        return Err(format!(
            "startup executable must be an absolute path on Linux; refusing {}",
            descriptor.executable.display()
        ));
    }
    if !descriptor.config_path.is_absolute() {
        return Err(format!(
            "startup config path must be an absolute path on Linux; refusing {}",
            descriptor.config_path.display()
        ));
    }
    if unit_name(&descriptor.id).is_empty() {
        return Err("startup identity cannot be converted to a Linux unit name".to_string());
    }
    Ok(())
}

/// Convert an arbitrary stable identity into a safe systemd/XDG file base name.
pub fn unit_name(id: &str) -> String {
    let mut name = String::new();
    for character in id.chars() {
        if character.is_ascii_alphanumeric() {
            name.push(character.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    name.trim_matches('-').to_string()
}

pub fn systemd_unit_file(roots: &StartupRoots, descriptor: &StartupDescriptor) -> PathBuf {
    roots
        .config_home
        .join("systemd")
        .join("user")
        .join(format!("{}.service", unit_name(&descriptor.id)))
}

pub fn autostart_file(roots: &StartupRoots, descriptor: &StartupDescriptor) -> PathBuf {
    roots
        .config_home
        .join("autostart")
        .join(format!("{}.desktop", unit_name(&descriptor.id)))
}

/// Quote one argument for systemd `ExecStart` or an XDG `Exec` line. This is
/// unit-file quoting, not a shell string; arguments remain separate.
pub fn quote_unit_argument(value: &str) -> String {
    // systemd expands `%` specifiers and `$` environment variables in unit
    // files. Both are escaped so generated paths are used literally.
    let escaped = value
        .replace('%', "%%")
        .replace('$', "$$")
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("\"{escaped}\"")
}

pub fn systemd_exec_start(descriptor: &StartupDescriptor) -> String {
    format!(
        "{} --config={}",
        quote_unit_argument(&descriptor.executable.to_string_lossy()),
        quote_unit_argument(&descriptor.config_path.to_string_lossy())
    )
}

pub fn generate_systemd_unit(descriptor: &StartupDescriptor) -> String {
    format!(
        "{GENERATED_MARKER}\n\
         [Unit]\n\
         Description={label} headless agent\n\
         After=network.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         ExecStart={exec}\n\
         Restart=no\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        label = descriptor.label,
        exec = systemd_exec_start(descriptor)
    )
}

pub fn generate_autostart_entry(descriptor: &StartupDescriptor, enabled: bool) -> String {
    format!(
        "{GENERATED_MARKER}\n\
         [Desktop Entry]\n\
         Type=Application\n\
         Name={label}\n\
         Exec={exec}\n\
         Terminal=false\n\
         NoDisplay=true\n\
         Hidden={hidden}\n\
         X-GNOME-Autostart-enabled={enabled}\n",
        label = descriptor.label.replace('\\', "\\\\").replace(';', "\\;"),
        exec = systemd_exec_start(descriptor),
        hidden = if enabled { "false" } else { "true" },
        enabled = if enabled { "true" } else { "false" },
    )
}

fn autostart_enabled(contents: &str) -> bool {
    !contents
        .lines()
        .any(|line| line.trim().eq_ignore_ascii_case("Hidden=true"))
}

/// Parse the argument list from a generated `ExecStart=` or `Exec=` line.
pub fn parse_exec_arguments(line: &str) -> Option<Vec<String>> {
    let body = line
        .strip_prefix("ExecStart=")
        .or_else(|| line.strip_prefix("Exec="))?;
    let mut characters = body.trim().chars().peekable();
    let mut arguments = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut escaped = false;
    let mut started = false;

    while let Some(character) = characters.next() {
        if escaped {
            match character {
                'n' => current.push('\n'),
                't' => current.push('\t'),
                other => current.push(other),
            }
            escaped = false;
            started = true;
            continue;
        }
        if character == '\\' {
            escaped = true;
            started = true;
            continue;
        }
        if character == '"' {
            in_quotes = !in_quotes;
            started = true;
            continue;
        }
        if !in_quotes && character.is_whitespace() {
            if started {
                arguments.push(std::mem::take(&mut current));
                started = false;
            }
            continue;
        }
        if character == '%' && characters.peek() == Some(&'%') {
            characters.next();
            current.push('%');
            started = true;
            continue;
        }
        if character == '$' && characters.peek() == Some(&'$') {
            characters.next();
            current.push('$');
            started = true;
            continue;
        }
        current.push(character);
        started = true;
    }

    if escaped || in_quotes {
        return None;
    }
    if started {
        arguments.push(current);
    }
    Some(arguments)
}

/// Detect a usable user session without mutating environment variables.
pub fn select_backend<R: CommandRunner>(runner: &R, roots: &StartupRoots) -> BackendSelection {
    let environment = roots
        .environment
        .clone()
        .unwrap_or_else(StartupEnvironment::from_env);
    let systemctl = runner.run("systemctl", &["--user", "show-environment"]);
    let systemd_command_available = systemctl
        .as_ref()
        .map(|output| output.success)
        .unwrap_or(false);

    if systemd_command_available && environment.has_user_runtime_dir() {
        return BackendSelection {
            mechanism: StartupMechanism::SystemdUser,
            supported: true,
            message: None,
        };
    }

    if environment.has_desktop_session() {
        let reason = if !systemd_command_available {
            "systemd user services are unavailable; using XDG autostart for the desktop session"
        } else {
            "systemd user session is unavailable because XDG_RUNTIME_DIR is not an existing absolute directory; using XDG autostart"
        };
        return BackendSelection {
            mechanism: StartupMechanism::XdgAutostart,
            supported: true,
            message: Some(reason.to_string()),
        };
    }

    let reason = if !systemd_command_available {
        "systemd user services are unavailable and no XDG desktop session was detected"
    } else {
        "systemd user session is unavailable because XDG_RUNTIME_DIR is not an existing absolute directory, and no XDG desktop session was detected"
    };
    BackendSelection {
        mechanism: StartupMechanism::SystemdUser,
        supported: false,
        message: Some(format!("automatic startup is unsupported: {reason}")),
    }
}

pub fn register<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    roots: &StartupRoots,
) -> Result<StartupStatus, String> {
    validate_descriptor(descriptor)?;
    let selection = select_backend(runner, roots);
    if !selection.supported {
        return Err(selection.message.unwrap_or_else(|| {
            "automatic startup is unsupported on this Linux session".to_string()
        }));
    }

    match selection.mechanism {
        StartupMechanism::SystemdUser => {
            let unit_file = systemd_unit_file(roots, descriptor);
            let unit = unit_file
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| "generated systemd unit has an invalid file name".to_string())?;
            write_generated_file(&unit_file, &generate_systemd_unit(descriptor))?;

            let reload = run_checked(
                runner,
                "systemctl",
                &["--user", "daemon-reload"],
                "systemd user daemon-reload",
            );
            if let Err(error) = reload {
                let _ = remove_generated_file(&unit_file);
                let _ = runner.run("systemctl", &["--user", "daemon-reload"]);
                return Err(error);
            }

            let enable = run_checked(
                runner,
                "systemctl",
                &["--user", "enable", unit],
                "systemd user enable",
            );
            if let Err(error) = enable {
                let _ = remove_generated_file(&unit_file);
                let _ = runner.run("systemctl", &["--user", "daemon-reload"]);
                return Err(error);
            }
        }
        StartupMechanism::XdgAutostart => {
            let desktop_file = autostart_file(roots, descriptor);
            write_generated_file(&desktop_file, &generate_autostart_entry(descriptor, true))?;
        }
        StartupMechanism::WindowsTaskScheduler => {
            return Err("Windows Task Scheduler cannot be used on Linux".to_string());
        }
    }

    status(descriptor, runner, roots)
}

pub fn unregister<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    roots: &StartupRoots,
) -> Result<StartupStatus, String> {
    let unit_file = systemd_unit_file(roots, descriptor);
    let desktop_file = autostart_file(roots, descriptor);
    let unit_exists = inspect_generated_file(&unit_file)?.is_some();
    let desktop_exists = inspect_generated_file(&desktop_file)?.is_some();
    let mut warnings = Vec::new();

    if unit_exists {
        let unit = unit_file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "generated systemd unit has an invalid file name".to_string())?;
        let disable_ok = runner
            .run("systemctl", &["--user", "disable", unit])
            .ok()
            .is_some_and(|output| output.success);
        // The file is always removed; surface the service-manager warning
        // rather than silently claiming a clean disable.
        if !disable_ok {
            warnings.push(format!(
                "systemd user disable did not succeed for {}; the generated unit file was still removed",
                unit_file.display()
            ));
        }
        remove_generated_file(&unit_file)?;
        let _ = runner.run("systemctl", &["--user", "daemon-reload"]);
    }

    // Both generated entries are removed when a host has stale artifacts from
    // a previous mechanism switch. Unrelated files are still never touched.
    if desktop_exists {
        remove_generated_file(&desktop_file)?;
    }

    if unit_exists || desktop_exists {
        let mut result = status(descriptor, runner, roots)?;
        if !warnings.is_empty() {
            result.message = Some(warnings.join("; "));
        }
        return Ok(result);
    }

    let selection = select_backend(runner, roots);
    Ok(StartupStatus::absent(
        selection.mechanism,
        selection
            .message
            .unwrap_or_else(|| "No user-level startup entry is installed.".to_string()),
    ))
}

pub fn enable<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    roots: &StartupRoots,
) -> Result<StartupStatus, String> {
    validate_descriptor(descriptor)?;
    let unit_file = systemd_unit_file(roots, descriptor);
    if inspect_generated_file(&unit_file)?.is_some() {
        let unit = unit_file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "generated systemd unit has an invalid file name".to_string())?;
        return run_checked(
            runner,
            "systemctl",
            &["--user", "enable", unit],
            "systemd user enable",
        )
        .and_then(|_| status(descriptor, runner, roots));
    }

    let desktop_file = autostart_file(roots, descriptor);
    if inspect_generated_file(&desktop_file)?.is_some() {
        write_generated_file(&desktop_file, &generate_autostart_entry(descriptor, true))?;
        return status(descriptor, runner, roots);
    }

    Err("startup entry must be registered before it can be enabled".to_string())
}

pub fn disable<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    roots: &StartupRoots,
) -> Result<StartupStatus, String> {
    let unit_file = systemd_unit_file(roots, descriptor);
    if inspect_generated_file(&unit_file)?.is_some() {
        let unit = unit_file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "generated systemd unit has an invalid file name".to_string())?;
        return run_checked(
            runner,
            "systemctl",
            &["--user", "disable", unit],
            "systemd user disable",
        )
        .and_then(|_| status(descriptor, runner, roots));
    }

    let desktop_file = autostart_file(roots, descriptor);
    if inspect_generated_file(&desktop_file)?.is_some() {
        // Keep the generated entry and mark it hidden so enable can restore it
        // without recreating or touching unrelated desktop configuration.
        write_generated_file(&desktop_file, &generate_autostart_entry(descriptor, false))?;
        return status(descriptor, runner, roots);
    }

    Ok(StartupStatus::absent(
        default_mechanism(),
        "No user-level startup entry is installed.",
    ))
}

pub fn start<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    roots: &StartupRoots,
) -> Result<StartupStatus, StartupOperationError> {
    let operation = StartupOperation::Start;
    validate_descriptor(descriptor)
        .map_err(|message| StartupOperationError::failed(operation, message))?;

    let unit_file = systemd_unit_file(roots, descriptor);
    if inspect_generated_file(&unit_file)
        .map_err(|message| StartupOperationError::failed(operation, message))?
        .is_some()
    {
        let unit = unit_file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                StartupOperationError::failed(
                    operation,
                    "generated systemd unit has an invalid file name",
                )
            })?;
        run_checked(
            runner,
            "systemctl",
            &["--user", "start", unit],
            "systemd user start",
        )
        .map_err(|message| StartupOperationError::failed(operation, message))?;
        return status(descriptor, runner, roots)
            .map_err(|message| StartupOperationError::failed(operation, message));
    }

    let desktop_file = autostart_file(roots, descriptor);
    if inspect_generated_file(&desktop_file)
        .map_err(|message| StartupOperationError::failed(operation, message))?
        .is_some()
    {
        spawn_detached(&descriptor.executable, &descriptor.config_path)
            .map_err(|message| StartupOperationError::failed(operation, message))?;
        return status(descriptor, runner, roots)
            .map_err(|message| StartupOperationError::failed(operation, message));
    }

    Err(StartupOperationError::failed(
        operation,
        "startup entry must be registered before it can be started",
    ))
}

pub fn stop<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    roots: &StartupRoots,
) -> Result<StartupStatus, StartupOperationError> {
    let operation = StartupOperation::Stop;
    let unit_file = systemd_unit_file(roots, descriptor);
    if inspect_generated_file(&unit_file)
        .map_err(|message| StartupOperationError::failed(operation, message))?
        .is_some()
    {
        let unit = unit_file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                StartupOperationError::failed(
                    operation,
                    "generated systemd unit has an invalid file name",
                )
            })?;
        run_checked(
            runner,
            "systemctl",
            &["--user", "stop", unit],
            "systemd user stop",
        )
        .map_err(|message| StartupOperationError::failed(operation, message))?;
        return status(descriptor, runner, roots)
            .map_err(|message| StartupOperationError::failed(operation, message));
    }

    let desktop_file = autostart_file(roots, descriptor);
    if inspect_generated_file(&desktop_file)
        .map_err(|message| StartupOperationError::failed(operation, message))?
        .is_some()
    {
        return Err(StartupOperationError::unsupported(
            StartupMechanism::XdgAutostart,
            operation,
            "XDG autostart entries have no queryable service to stop",
        ));
    }

    Err(StartupOperationError::failed(
        operation,
        "startup entry must be registered before it can be stopped",
    ))
}

pub fn status<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    roots: &StartupRoots,
) -> Result<StartupStatus, String> {
    let unit_file = systemd_unit_file(roots, descriptor);
    let desktop_file = autostart_file(roots, descriptor);

    if inspect_generated_file(&unit_file)?.is_some() {
        let unit = unit_file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "generated systemd unit has an invalid file name".to_string())?;
        let enabled_output = runner.run("systemctl", &["--user", "is-enabled", unit]);
        let active_output = runner.run("systemctl", &["--user", "is-active", unit]);
        let enabled = enabled_output
            .as_ref()
            .map(|output| output.success && output.first_line().starts_with("enabled"))
            .unwrap_or(false);
        let running = active_output
            .as_ref()
            .map(|output| output.success && output.first_line() == "active")
            .unwrap_or(false);
        let query_errors: Vec<String> =
            [enabled_output.as_ref().err(), active_output.as_ref().err()]
                .into_iter()
                .flatten()
                .cloned()
                .collect();
        let message = if enabled_output
            .as_ref()
            .map(|output| output.success)
            .unwrap_or(false)
            && active_output
                .as_ref()
                .map(|output| output.success)
                .unwrap_or(false)
        {
            None
        } else {
            let error_detail = if query_errors.is_empty() {
                String::new()
            } else {
                format!("; query errors: {}", query_errors.join("; "))
            };
            Some(format!(
                "systemd status query was inconclusive or failed: enabled={}; active={}{error_detail}",
                enabled_output
                    .as_ref()
                    .map(|output| output.combined().trim().to_string())
                    .unwrap_or_else(|error| error.clone()),
                active_output
                    .as_ref()
                    .map(|output| output.combined().trim().to_string())
                    .unwrap_or_else(|error| error.clone())
            ))
        };
        return Ok(StartupStatus {
            installed: true,
            running,
            enabled,
            mechanism: StartupMechanism::SystemdUser,
            message,
        });
    }

    if let Some(contents) = inspect_generated_file(&desktop_file)? {
        let enabled = autostart_enabled(&contents);
        let message = if enabled {
            "XDG autostart runs at desktop login; it has no queryable running state"
        } else {
            "XDG autostart entry is installed but disabled; it has no queryable running state"
        };
        return Ok(StartupStatus {
            installed: true,
            running: false,
            enabled,
            mechanism: StartupMechanism::XdgAutostart,
            message: Some(message.to_string()),
        });
    }

    let selection = select_backend(runner, roots);
    Ok(StartupStatus::absent(
        selection.mechanism,
        selection
            .message
            .unwrap_or_else(|| "No user-level startup entry is installed.".to_string()),
    ))
}

fn run_checked<R: CommandRunner>(
    runner: &R,
    program: &str,
    args: &[&str],
    label: &str,
) -> Result<CommandOutput, String> {
    let output = runner
        .run(program, args)
        .map_err(|error| format!("{label} failed: {error}"))?;
    if !output.success {
        let detail = if output.stderr.trim().is_empty() {
            output.stdout.trim()
        } else {
            output.stderr.trim()
        };
        return Err(format!(
            "{label} failed: {}",
            if detail.is_empty() {
                "no diagnostic output"
            } else {
                detail
            }
        ));
    }
    Ok(output)
}

/// Reject symlinks in an existing parent chain so generated startup files
/// cannot be redirected into unrelated configuration directories. With
/// `require_complete`, every parent component must exist; otherwise the first
/// missing component stops the check for read-only inspection of absent files.
fn validate_parent_components(path: &Path, require_complete: bool) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("startup file path has no parent: {}", path.display()))?;
    #[cfg(unix)]
    {
        let mut current = PathBuf::new();
        for component in parent.components() {
            if matches!(component, std::path::Component::CurDir) {
                continue;
            }
            current.push(component.as_os_str());
            match fs::symlink_metadata(&current) {
                Ok(metadata) => {
                    if metadata.file_type().is_symlink() {
                        return Err(format!(
                            "startup path parent {} is a symlink; refusing to use it",
                            current.display()
                        ));
                    }
                    if !metadata.is_dir() {
                        return Err(format!(
                            "startup path parent {} is not a directory; refusing to use it",
                            current.display()
                        ));
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if require_complete {
                        return Err(format!(
                            "startup path parent {} does not exist: {error}",
                            current.display()
                        ));
                    }
                    break;
                }
                Err(error) => {
                    return Err(format!(
                        "cannot inspect startup path parent {}: {error}",
                        current.display()
                    ));
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (parent, require_complete);
    }
    Ok(())
}

/// Inspect a generated startup file. `None` means absent; an existing file
/// without the NOVA marker is an explicit error and is never touched.
fn inspect_generated_file(path: &Path) -> Result<Option<String>, String> {
    validate_parent_components(path, false)?;
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "cannot inspect startup file {}: {error}",
                path.display()
            ))
        }
    };
    if !metadata.is_file() {
        return Err(format!(
            "startup path {} is not a regular file; refusing to modify it",
            path.display()
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o777 != 0o600 {
            return Err(format!(
                "insecure permissions on startup file {}: expected 0600; refusing to modify it",
                path.display()
            ));
        }
    }
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("cannot read startup file {}: {error}", path.display()))?;
    if !contents.contains(GENERATED_MARKER) {
        return Err(format!(
            "existing startup file {} was not generated by NOVA; refusing to overwrite or remove it",
            path.display()
        ));
    }
    Ok(Some(contents))
}

fn write_generated_file(path: &Path, contents: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("startup file path has no parent: {}", path.display()))?;
    fs::create_dir_all(parent).map_err(|error| {
        format!(
            "cannot create startup directory {}: {error}",
            parent.display()
        )
    })?;
    validate_parent_components(path, true)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).map_err(|error| {
            format!(
                "cannot secure startup directory {}: {error}",
                parent.display()
            )
        })?;
    }

    inspect_generated_file(path)?;

    let file_name = path
        .file_name()
        .ok_or_else(|| format!("startup file path has no file name: {}", path.display()))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let sequence = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut staging_name = std::ffi::OsString::from(".");
    staging_name.push(file_name);
    staging_name.push(format!(
        ".nova-tmp-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    let staging = path.with_file_name(staging_name);

    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut file = options.open(&staging)?;
        file.write_all(contents.as_bytes())?;
        file.flush()?;
        drop(file);
        fs::rename(&staging, path)
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&staging);
        return Err(format!(
            "cannot write startup file {}: {error}",
            path.display()
        ));
    }
    Ok(())
}

fn remove_generated_file(path: &Path) -> Result<bool, String> {
    if inspect_generated_file(path)?.is_none() {
        return Ok(false);
    }
    fs::remove_file(path)
        .map(|_| true)
        .map_err(|error| format!("cannot remove startup file {}: {error}", path.display()))
}

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::startup::test_support::MockCommandRunner;
    use std::path::PathBuf;

    struct Fixture {
        root: PathBuf,
        runtime: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "nova-startup-linux-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&root).unwrap();
            let runtime = root.join("runtime");
            fs::create_dir_all(&runtime).unwrap();
            Self { root, runtime }
        }

        fn roots(&self) -> StartupRoots {
            StartupRoots::new(self.root.join("config")).with_environment(StartupEnvironment {
                xdg_runtime_dir: Some(self.runtime.clone()),
                display: None,
                wayland_display: None,
            })
        }

        fn descriptor(&self) -> StartupDescriptor {
            let executable = self.root.join("bin").join("nova-agent-headless");
            fs::create_dir_all(executable.parent().unwrap()).unwrap();
            fs::write(&executable, b"not a real binary").unwrap();
            let config = self.root.join("config").join("nova-agent.toml");
            StartupDescriptor {
                id: "NOVA Agent 0123456789abcdef".to_string(),
                label: "NOVA Agent".to_string(),
                executable,
                config_path: config,
            }
        }

        fn systemd_runner() -> MockCommandRunner {
            MockCommandRunner::new()
                .respond(
                    "systemctl",
                    &["--user", "show-environment"],
                    CommandOutput::new(true, "XDG_RUNTIME_DIR=test\n", ""),
                )
                .respond(
                    "systemctl",
                    &["--user", "daemon-reload"],
                    CommandOutput::new(true, "", ""),
                )
                .respond(
                    "systemctl",
                    &["--user", "enable", "nova-agent-0123456789abcdef.service"],
                    CommandOutput::new(true, "", ""),
                )
                .respond(
                    "systemctl",
                    &[
                        "--user",
                        "is-enabled",
                        "nova-agent-0123456789abcdef.service",
                    ],
                    CommandOutput::new(true, "enabled\n", ""),
                )
                .respond(
                    "systemctl",
                    &["--user", "is-active", "nova-agent-0123456789abcdef.service"],
                    CommandOutput::new(true, "active\n", ""),
                )
                .respond(
                    "systemctl",
                    &["--user", "disable", "nova-agent-0123456789abcdef.service"],
                    CommandOutput::new(true, "", ""),
                )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn unit_names_are_safe_and_stable() {
        assert_eq!(
            unit_name("NOVA Agent 0123456789abcdef"),
            "nova-agent-0123456789abcdef"
        );
        assert_eq!(unit_name("!!!"), "");
    }

    #[test]
    fn generated_unit_round_trips_quoted_paths() {
        let fixture = Fixture::new();
        let mut descriptor = fixture.descriptor();
        descriptor.executable = fixture
            .root
            .join("bin path with spaces")
            .join("nova-agent-headless");
        descriptor.config_path = fixture
            .root
            .join("config dir")
            .join("agent $ % config.toml");

        let unit = generate_systemd_unit(&descriptor);
        assert!(unit.contains(GENERATED_MARKER));
        let line = unit
            .lines()
            .find(|line| line.starts_with("ExecStart="))
            .unwrap();
        assert_eq!(
            parse_exec_arguments(line),
            Some(vec![
                descriptor.executable.to_string_lossy().to_string(),
                format!("--config={}", descriptor.config_path.to_string_lossy())
            ])
        );

        let desktop = generate_autostart_entry(&descriptor, true);
        let exec = desktop
            .lines()
            .find(|line| line.starts_with("Exec="))
            .unwrap();
        assert_eq!(
            parse_exec_arguments(exec),
            Some(vec![
                descriptor.executable.to_string_lossy().to_string(),
                format!("--config={}", descriptor.config_path.to_string_lossy())
            ])
        );
    }

    #[test]
    fn systemd_registration_is_idempotent_and_reports_status() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let runner = Fixture::systemd_runner();
        let roots = fixture.roots();

        let first = register(&descriptor, &runner, &roots).unwrap();
        assert!(first.installed);
        assert!(first.enabled);
        assert!(first.running);
        assert_eq!(first.mechanism, StartupMechanism::SystemdUser);

        let second = register(&descriptor, &runner, &roots).unwrap();
        assert!(second.installed);
        assert!(second.enabled);

        let unit = systemd_unit_file(&roots, &descriptor);
        assert!(unit.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(fs::metadata(&unit).unwrap().mode() & 0o777, 0o600);
            assert_eq!(
                fs::metadata(unit.parent().unwrap()).unwrap().mode() & 0o777,
                0o700
            );
        }

        let unregistered = unregister(&descriptor, &runner, &roots).unwrap();
        assert!(!unregistered.installed);
        assert!(!unit.exists());
        let again = unregister(&descriptor, &runner, &roots).unwrap();
        assert!(!again.installed);
    }

    #[test]
    fn systemd_install_status_start_stop_and_uninstall_use_a_temporary_unit() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let roots = fixture.roots();
        let unit = "nova-agent-0123456789abcdef.service";
        let runner = MockCommandRunner::new()
            .respond(
                "systemctl",
                &["--user", "show-environment"],
                CommandOutput::new(true, "XDG_RUNTIME_DIR=test\n", ""),
            )
            .respond(
                "systemctl",
                &["--user", "daemon-reload"],
                CommandOutput::new(true, "", ""),
            )
            .respond(
                "systemctl",
                &["--user", "enable", unit],
                CommandOutput::new(true, "", ""),
            )
            .respond(
                "systemctl",
                &["--user", "is-enabled", unit],
                CommandOutput::new(true, "enabled\n", ""),
            )
            .respond_once(
                "systemctl",
                &["--user", "is-active", unit],
                CommandOutput::new(true, "active\n", ""),
            )
            .respond_once(
                "systemctl",
                &["--user", "is-active", unit],
                CommandOutput::new(true, "active\n", ""),
            )
            .respond(
                "systemctl",
                &["--user", "is-active", unit],
                CommandOutput::new(true, "inactive\n", ""),
            )
            .respond(
                "systemctl",
                &["--user", "start", unit],
                CommandOutput::new(true, "", ""),
            )
            .respond(
                "systemctl",
                &["--user", "stop", unit],
                CommandOutput::new(true, "", ""),
            )
            .respond(
                "systemctl",
                &["--user", "disable", unit],
                CommandOutput::new(true, "", ""),
            );
        let unit_file = systemd_unit_file(&roots, &descriptor);

        let installed = register(&descriptor, &runner, &roots).unwrap();
        assert!(installed.installed);
        assert!(installed.enabled);
        assert!(installed.running);
        assert!(unit_file.is_file(), "temporary unit must be installed");

        let started = start(&descriptor, &runner, &roots).unwrap();
        assert!(started.running);
        let stopped = stop(&descriptor, &runner, &roots).unwrap();
        assert!(!stopped.running);

        let removed = unregister(&descriptor, &runner, &roots).unwrap();
        assert!(!removed.installed);
        assert!(!unit_file.exists(), "temporary unit must be cleaned up");

        let calls = runner.calls();
        assert!(calls
            .iter()
            .any(|call| { call.program == "systemctl" && call.args == ["--user", "start", unit] }));
        assert!(calls
            .iter()
            .any(|call| { call.program == "systemctl" && call.args == ["--user", "stop", unit] }));
    }

    #[test]
    fn xdg_stop_is_typed_unsupported() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let roots = fixture.roots().with_environment(StartupEnvironment {
            xdg_runtime_dir: Some(fixture.runtime.clone()),
            display: Some(":0".to_string()),
            wayland_display: None,
        });
        let runner = MockCommandRunner::new().fail(
            "systemctl",
            &["--user", "show-environment"],
            "systemd not installed",
        );
        register(&descriptor, &runner, &roots).unwrap();

        let error = stop(&descriptor, &runner, &roots).unwrap_err();
        assert_eq!(
            error,
            StartupOperationError::Unsupported {
                mechanism: StartupMechanism::XdgAutostart,
                operation: StartupOperation::Stop,
                reason: "XDG autostart entries have no queryable service to stop".to_string(),
            }
        );
        assert!(autostart_file(&roots, &descriptor).is_file());
    }

    #[test]
    fn xdg_fallback_is_used_for_a_desktop_without_systemd() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let roots = fixture.roots().with_environment(StartupEnvironment {
            xdg_runtime_dir: Some(fixture.runtime.clone()),
            display: Some(":0".to_string()),
            wayland_display: None,
        });
        let runner = MockCommandRunner::new().fail(
            "systemctl",
            &["--user", "show-environment"],
            "systemd not installed",
        );

        let status = register(&descriptor, &runner, &roots).unwrap();
        assert_eq!(status.mechanism, StartupMechanism::XdgAutostart);
        assert!(status.installed);
        assert!(status.enabled);
        assert!(!status.running);
        assert!(autostart_file(&roots, &descriptor).is_file());

        let removed = unregister(&descriptor, &runner, &roots).unwrap();
        assert!(!removed.installed);
        assert!(!autostart_file(&roots, &descriptor).exists());
    }

    #[test]
    fn xdg_disable_hides_the_generated_entry_and_enable_restores_it() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let roots = fixture.roots().with_environment(StartupEnvironment {
            xdg_runtime_dir: Some(fixture.runtime.clone()),
            display: Some(":0".to_string()),
            wayland_display: None,
        });
        let runner = MockCommandRunner::new().fail(
            "systemctl",
            &["--user", "show-environment"],
            "systemd not installed",
        );
        let desktop_file = autostart_file(&roots, &descriptor);

        register(&descriptor, &runner, &roots).unwrap();
        let disabled = disable(&descriptor, &runner, &roots).unwrap();
        assert!(disabled.installed);
        assert!(!disabled.enabled);
        assert!(desktop_file.is_file(), "disable must not delete the entry");
        let hidden = fs::read_to_string(&desktop_file).unwrap();
        assert!(hidden.contains("Hidden=true"));
        assert!(hidden.contains("X-GNOME-Autostart-enabled=false"));

        let enabled = enable(&descriptor, &runner, &roots).unwrap();
        assert!(enabled.installed);
        assert!(enabled.enabled);
        let restored = fs::read_to_string(&desktop_file).unwrap();
        assert!(restored.contains("Hidden=false"));
        assert!(restored.contains("X-GNOME-Autostart-enabled=true"));

        let removed = unregister(&descriptor, &runner, &roots).unwrap();
        assert!(!removed.installed);
        assert!(!desktop_file.exists());
    }

    #[test]
    fn missing_systemd_and_session_is_explicit_and_unsupported() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let roots = fixture
            .roots()
            .with_environment(StartupEnvironment::default());
        let runner = MockCommandRunner::new().fail(
            "systemctl",
            &["--user", "show-environment"],
            "systemd not installed",
        );

        let error = register(&descriptor, &runner, &roots).unwrap_err();
        assert!(
            error.contains("automatic startup is unsupported"),
            "{error}"
        );
        assert!(!systemd_unit_file(&roots, &descriptor).exists());
        assert!(!autostart_file(&roots, &descriptor).exists());
    }

    #[test]
    fn unrelated_startup_file_is_never_overwritten_or_removed() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let roots = fixture.roots();
        let unit = systemd_unit_file(&roots, &descriptor);
        fs::create_dir_all(unit.parent().unwrap()).unwrap();
        fs::write(&unit, b"[Service]\nExecStart=/unrelated\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&unit, fs::Permissions::from_mode(0o600)).unwrap();
        }

        let error = register(&descriptor, &Fixture::systemd_runner(), &roots).unwrap_err();
        assert!(error.contains("not generated by NOVA"), "{error}");
        assert_eq!(
            fs::read_to_string(&unit).unwrap(),
            "[Service]\nExecStart=/unrelated\n"
        );

        let unregister_error =
            unregister(&descriptor, &Fixture::systemd_runner(), &roots).unwrap_err();
        assert!(
            unregister_error.contains("not generated by NOVA"),
            "{unregister_error}"
        );
        assert!(unit.exists());
    }

    #[test]
    fn unregister_removes_both_generated_entries() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let roots = fixture.roots();
        let runner = Fixture::systemd_runner();
        let unit = systemd_unit_file(&roots, &descriptor);
        let desktop = autostart_file(&roots, &descriptor);
        write_generated_file(&unit, &generate_systemd_unit(&descriptor)).unwrap();
        write_generated_file(&desktop, &generate_autostart_entry(&descriptor, true)).unwrap();

        let result = unregister(&descriptor, &runner, &roots).unwrap();
        assert!(!result.installed);
        assert!(!unit.exists(), "stale systemd unit must be removed");
        assert!(!desktop.exists(), "stale XDG entry must be removed");

        let calls = runner.calls();
        let unit_name = unit.file_name().unwrap().to_str().unwrap();
        assert!(calls.iter().any(|call| {
            call.program == "systemctl" && call.args == ["--user", "disable", unit_name]
        }));
        assert!(calls.iter().any(|call| {
            call.program == "systemctl" && call.args == ["--user", "daemon-reload"]
        }));
    }

    #[test]
    fn systemd_status_query_errors_are_surfaced() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let roots = fixture.roots();
        let unit = systemd_unit_file(&roots, &descriptor);
        write_generated_file(&unit, &generate_systemd_unit(&descriptor)).unwrap();
        let unit_name = unit.file_name().unwrap().to_str().unwrap();
        let runner = MockCommandRunner::new()
            .fail(
                "systemctl",
                &["--user", "is-enabled", unit_name],
                "is-enabled unavailable",
            )
            .fail(
                "systemctl",
                &["--user", "is-active", unit_name],
                "is-active unavailable",
            );

        let status = status(&descriptor, &runner, &roots).unwrap();
        assert!(status.installed);
        assert!(!status.enabled);
        assert!(!status.running);
        let message = status.message.expect("status must explain query failure");
        assert!(message.contains("query errors:"), "{message}");
        assert!(message.contains("is-enabled unavailable"), "{message}");
        assert!(message.contains("is-active unavailable"), "{message}");
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_startup_parent_is_rejected() {
        use std::os::unix::fs::symlink;

        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let roots = fixture.roots();
        let unit = systemd_unit_file(&roots, &descriptor);
        let parent = unit.parent().unwrap();
        let outside = fixture.root.join("outside-config");
        fs::create_dir_all(parent.parent().unwrap()).unwrap();
        fs::create_dir_all(&outside).unwrap();
        symlink(&outside, parent).unwrap();

        let error = register(&descriptor, &Fixture::systemd_runner(), &roots).unwrap_err();
        assert!(error.contains("symlink"), "{error}");
        assert!(
            fs::read_dir(&outside).unwrap().next().is_none(),
            "no startup file may be written through a symlinked parent"
        );
    }

    #[test]
    fn failed_systemd_enable_rolls_back_generated_unit() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let unit = "nova-agent-0123456789abcdef.service";
        let runner = MockCommandRunner::new()
            .respond(
                "systemctl",
                &["--user", "show-environment"],
                CommandOutput::new(true, "", ""),
            )
            .respond(
                "systemctl",
                &["--user", "daemon-reload"],
                CommandOutput::new(true, "", ""),
            )
            .respond(
                "systemctl",
                &["--user", "enable", unit],
                CommandOutput::new(false, "", "permission denied"),
            );
        let roots = fixture.roots();

        let error = register(&descriptor, &runner, &roots).unwrap_err();
        assert!(error.contains("permission denied"), "{error}");
        assert!(!systemd_unit_file(&roots, &descriptor).exists());
    }

    #[cfg(unix)]
    #[test]
    fn permission_denied_parent_is_reported_explicitly() {
        use std::os::unix::fs::PermissionsExt;

        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        if unsafe { libc::geteuid() } == 0 && Path::new("/proc").is_dir() {
            // Root bypasses ordinary mode bits, so use a genuinely read-only
            // virtual filesystem to keep this test meaningful under root.
            let roots = StartupRoots::new(PathBuf::from("/proc/nova-startup-readonly"))
                .with_environment(StartupEnvironment {
                    xdg_runtime_dir: Some(fixture.runtime.clone()),
                    display: None,
                    wayland_display: None,
                });
            let error = register(&descriptor, &Fixture::systemd_runner(), &roots).unwrap_err();
            assert!(error.contains("cannot create startup directory"), "{error}");
            return;
        }

        let blocked = fixture.root.join("blocked");
        fs::create_dir_all(&blocked).unwrap();
        fs::set_permissions(&blocked, fs::Permissions::from_mode(0o500)).unwrap();
        let roots =
            StartupRoots::new(blocked.join("config")).with_environment(StartupEnvironment {
                xdg_runtime_dir: Some(fixture.runtime.clone()),
                display: None,
                wayland_display: None,
            });

        let error = register(&descriptor, &Fixture::systemd_runner(), &roots).unwrap_err();
        assert!(error.contains("cannot create startup directory"), "{error}");
        assert!(
            error.to_lowercase().contains("permission denied"),
            "{error}"
        );

        fs::set_permissions(&blocked, fs::Permissions::from_mode(0o700)).unwrap();
    }
}
