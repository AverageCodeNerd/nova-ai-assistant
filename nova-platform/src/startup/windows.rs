//! Windows user-level Task Scheduler integration.
//!
//! The existing task identity, argument layout, and `/F` update behavior are
//! preserved. All commands are executed through argument arrays; the only
//! quoted string is the `/TR` task action, built exactly as before.

use super::{
    CommandRunner, StartupDescriptor, StartupMechanism, StartupOperation, StartupOperationError,
    StartupRoots, StartupStatus,
};

/// Quote one Windows command-line argument. This preserves the pre-L3
/// `quote_windows_arg` behavior used in scheduled task actions.
pub fn quote_windows_arg(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\\\""))
}

/// Build the exact Task Scheduler action string used by previous releases.
pub fn task_command(descriptor: &StartupDescriptor) -> String {
    format!(
        "{} --config={}",
        quote_windows_arg(&descriptor.executable.to_string_lossy()),
        quote_windows_arg(&descriptor.config_path.to_string_lossy())
    )
}

pub fn register<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    _roots: &StartupRoots,
) -> Result<StartupStatus, String> {
    if !descriptor.executable.is_file() {
        return Err(format!(
            "headless executable not found: {}",
            descriptor.executable.display()
        ));
    }
    let command = task_command(descriptor);
    let output = runner
        .run(
            "schtasks",
            &[
                "/Create",
                "/SC",
                "ONLOGON",
                "/RL",
                "LIMITED",
                "/TN",
                &descriptor.id,
                "/TR",
                &command,
                "/F",
            ],
        )
        .map_err(|error| format!("failed to run schtasks: {error}"))?;
    if !output.success {
        return Err(format!("schtasks create failed: {}", output.stderr.trim()));
    }
    status(descriptor, runner, _roots)
}

pub fn unregister<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    roots: &StartupRoots,
) -> Result<StartupStatus, String> {
    let query = runner
        .run(
            "schtasks",
            &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
        )
        .map_err(|error| format!("failed to run schtasks: {error}"))?;
    if !query.success {
        return status(descriptor, runner, roots);
    }

    let output = runner
        .run("schtasks", &["/Delete", "/TN", &descriptor.id, "/F"])
        .map_err(|error| format!("failed to run schtasks: {error}"))?;
    if !output.success {
        return Err(format!("schtasks delete failed: {}", output.stderr.trim()));
    }
    status(descriptor, runner, roots)
}

pub fn enable<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    roots: &StartupRoots,
) -> Result<StartupStatus, String> {
    let current = status(descriptor, runner, roots)?;
    if current.installed {
        Ok(current)
    } else {
        Err("startup task must be registered before it can be enabled".to_string())
    }
}

pub fn disable<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    roots: &StartupRoots,
) -> Result<StartupStatus, String> {
    // The established Windows design has no separate disabled state: the
    // user-level logon task is either registered or absent. Removing our own
    // task is the only disable operation, and idempotency is handled by
    // `unregister`.
    unregister(descriptor, runner, roots)
}

/// Explicitly run the registered Task Scheduler entry. Registration continues
/// to use the exact historical `/Create` command and task identity.
pub fn start<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    roots: &StartupRoots,
) -> Result<StartupStatus, StartupOperationError> {
    let operation = StartupOperation::Start;
    let current = status(descriptor, runner, roots)
        .map_err(|message| StartupOperationError::failed(operation, message))?;
    if !current.installed {
        return Err(StartupOperationError::failed(
            operation,
            "startup task must be registered before it can be started",
        ));
    }

    let output = runner
        .run("schtasks", &["/Run", "/TN", &descriptor.id])
        .map_err(|error| {
            StartupOperationError::failed(operation, format!("failed to run schtasks: {error}"))
        })?;
    if !output.success {
        return Err(StartupOperationError::failed(
            operation,
            format!("schtasks run failed: {}", output.stderr.trim()),
        ));
    }

    status(descriptor, runner, roots)
        .map_err(|message| StartupOperationError::failed(operation, message))
}

/// Windows logon tasks have no safe generic stop operation through this
/// integration. Stopping the agent itself uses graceful in-process shutdown.
pub fn stop<R: CommandRunner>(
    _descriptor: &StartupDescriptor,
    _runner: &R,
    _roots: &StartupRoots,
) -> Result<StartupStatus, StartupOperationError> {
    Err(StartupOperationError::unsupported(
        StartupMechanism::WindowsTaskScheduler,
        StartupOperation::Stop,
        "Windows logon tasks have no queryable stop operation; use graceful agent shutdown",
    ))
}

pub fn status<R: CommandRunner>(
    descriptor: &StartupDescriptor,
    runner: &R,
    _roots: &StartupRoots,
) -> Result<StartupStatus, String> {
    let query = runner.run(
        "schtasks",
        &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
    );
    let output = match query {
        Ok(output) if output.success => output,
        Ok(output) => {
            let detail = output.stderr.trim();
            return Ok(StartupStatus::absent(
                StartupMechanism::WindowsTaskScheduler,
                if detail.is_empty() {
                    "No user-level logon task is installed."
                } else {
                    detail
                },
            ));
        }
        Err(error) => {
            return Ok(StartupStatus::absent(
                StartupMechanism::WindowsTaskScheduler,
                format!("schtasks query failed: {error}"),
            ));
        }
    };

    let running = output.stdout.lines().any(|line| {
        let line = line.trim();
        line.starts_with("Status:") && line.to_lowercase().contains("running")
    });
    Ok(StartupStatus {
        installed: true,
        running,
        enabled: true,
        mechanism: StartupMechanism::WindowsTaskScheduler,
        message: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::startup::{test_support::MockCommandRunner, CommandOutput};
    use std::fs;
    use std::path::PathBuf;

    struct Fixture {
        root: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "nova-startup-windows-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&root).unwrap();
            Self { root }
        }

        fn descriptor(&self) -> StartupDescriptor {
            let executable = self.root.join("nova-agent-headless.exe");
            fs::write(&executable, b"placeholder").unwrap();
            StartupDescriptor {
                id: "NOVA Agent 0123456789abcdef".to_string(),
                label: "NOVA Agent".to_string(),
                executable,
                config_path: PathBuf::from("C:/Users/Ada/.nova/nova-agent.toml"),
            }
        }

        fn roots(&self) -> StartupRoots {
            StartupRoots::new(&self.root)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn task_command_preserves_historical_quoting() {
        let fixture = Fixture::new();
        let descriptor = StartupDescriptor {
            id: "id".to_string(),
            label: "label".to_string(),
            executable: PathBuf::from(r"C:\Program Files\NOVA\nova-agent-headless.exe"),
            config_path: PathBuf::from("C:/Users/Ada/.nova/nova-agent.toml"),
        };
        assert_eq!(
            task_command(&descriptor),
            "\"C:\\Program Files\\NOVA\\nova-agent-headless.exe\" --config=\"C:/Users/Ada/.nova/nova-agent.toml\""
        );
        assert_eq!(quote_windows_arg("a\"b"), "\"a\\\"b\"");
        let _ = fixture;
    }

    #[test]
    fn register_uses_exact_schtasks_create_arguments() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let runner = MockCommandRunner::new()
            .respond(
                "schtasks",
                &[
                    "/Create",
                    "/SC",
                    "ONLOGON",
                    "/RL",
                    "LIMITED",
                    "/TN",
                    &descriptor.id,
                    "/TR",
                    &task_command(&descriptor),
                    "/F",
                ],
                CommandOutput::new(true, "", ""),
            )
            .respond(
                "schtasks",
                &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
                CommandOutput::new(true, "Status: Running\n", ""),
            );

        let status = register(&descriptor, &runner, &fixture.roots()).unwrap();
        assert!(status.installed);
        assert!(status.running);
        assert_eq!(status.mechanism, StartupMechanism::WindowsTaskScheduler);

        let calls = runner.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].program, "schtasks");
        assert_eq!(calls[0].args[0], "/Create");
        assert_eq!(calls[0].args[1], "/SC");
        assert_eq!(calls[0].args[2], "ONLOGON");
        assert_eq!(calls[0].args[3], "/RL");
        assert_eq!(calls[0].args[4], "LIMITED");
        assert_eq!(calls[0].args[5], "/TN");
        assert_eq!(calls[0].args[6], descriptor.id);
        assert_eq!(calls[0].args[7], "/TR");
        assert_eq!(calls[0].args[8], task_command(&descriptor));
        assert_eq!(calls[0].args[9], "/F");
    }

    #[test]
    fn unregister_is_idempotent_and_never_deletes_unrelated_tasks() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let runner = MockCommandRunner::new()
            .respond_once(
                "schtasks",
                &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
                CommandOutput::new(true, "Status: Ready\n", ""),
            )
            .respond_once(
                "schtasks",
                &["/Delete", "/TN", &descriptor.id, "/F"],
                CommandOutput::new(true, "", ""),
            )
            .fail(
                "schtasks",
                &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
                "ERROR: The system cannot find the file specified.",
            );

        let first = unregister(&descriptor, &runner, &fixture.roots()).unwrap();
        assert!(!first.installed);
        let calls_after_first = runner.calls().len();
        assert_eq!(calls_after_first, 3);

        let absent_runner = MockCommandRunner::new().respond(
            "schtasks",
            &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
            CommandOutput::new(
                false,
                "",
                "ERROR: The system cannot find the file specified.",
            ),
        );
        let second = unregister(&descriptor, &absent_runner, &fixture.roots()).unwrap();
        assert!(!second.installed);
        assert!(absent_runner
            .calls()
            .iter()
            .all(|call| call.args.first().map(String::as_str) != Some("/Delete")));
    }

    #[test]
    fn query_failure_is_surfaced_in_status() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let runner = MockCommandRunner::new().fail(
            "schtasks",
            &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
            "schtasks is unavailable",
        );
        let status = status(&descriptor, &runner, &fixture.roots()).unwrap();
        assert!(!status.installed);
        assert!(status
            .message
            .unwrap()
            .contains("schtasks query failed: schtasks is unavailable"));
    }

    #[test]
    fn start_runs_the_registered_task_identity() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let runner = MockCommandRunner::new()
            .respond(
                "schtasks",
                &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
                CommandOutput::new(true, "Status: Ready\n", ""),
            )
            .respond(
                "schtasks",
                &["/Run", "/TN", &descriptor.id],
                CommandOutput::new(true, "", ""),
            );

        let status = start(&descriptor, &runner, &fixture.roots()).unwrap();
        assert!(status.installed);

        let calls = runner.calls();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[1].program, "schtasks");
        assert_eq!(calls[1].args, vec!["/Run", "/TN", descriptor.id.as_str()]);
    }

    #[test]
    fn start_requires_a_registered_task() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let runner = MockCommandRunner::new().respond(
            "schtasks",
            &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
            CommandOutput::new(false, "", "task not found"),
        );

        let error = start(&descriptor, &runner, &fixture.roots()).unwrap_err();
        assert!(matches!(error, StartupOperationError::Failed { .. }));
        assert!(error.to_string().contains("must be registered"));
        assert!(runner
            .calls()
            .iter()
            .all(|call| call.args.first().map(String::as_str) != Some("/Run")));
    }

    #[test]
    fn stop_is_typed_unsupported() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let runner = MockCommandRunner::new();

        let error = stop(&descriptor, &runner, &fixture.roots()).unwrap_err();
        assert_eq!(
            error,
            StartupOperationError::Unsupported {
                mechanism: StartupMechanism::WindowsTaskScheduler,
                operation: StartupOperation::Stop,
                reason: "Windows logon tasks have no queryable stop operation; use graceful agent shutdown"
                    .to_string(),
            }
        );
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn enable_is_an_idempotent_registered_task_check() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let runner = MockCommandRunner::new().respond(
            "schtasks",
            &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
            CommandOutput::new(true, "Status: Ready\n", ""),
        );

        let first = enable(&descriptor, &runner, &fixture.roots()).unwrap();
        let second = enable(&descriptor, &runner, &fixture.roots()).unwrap();
        assert!(first.installed);
        assert!(second.installed);
        assert_eq!(runner.calls().len(), 2);
        assert!(runner.calls().iter().all(|call| {
            call.program == "schtasks" && call.args.first().map(String::as_str) == Some("/Query")
        }));
    }

    #[test]
    fn enable_requires_a_registered_task() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let runner = MockCommandRunner::new().respond(
            "schtasks",
            &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
            CommandOutput::new(false, "", "task not found"),
        );

        let error = enable(&descriptor, &runner, &fixture.roots()).unwrap_err();
        assert!(error.contains("must be registered"), "{error}");
        assert_eq!(runner.calls().len(), 1);
    }

    #[test]
    fn disable_unregisters_only_the_named_task() {
        let fixture = Fixture::new();
        let descriptor = fixture.descriptor();
        let runner = MockCommandRunner::new()
            .respond_once(
                "schtasks",
                &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
                CommandOutput::new(true, "Status: Ready\n", ""),
            )
            .respond_once(
                "schtasks",
                &["/Delete", "/TN", &descriptor.id, "/F"],
                CommandOutput::new(true, "", ""),
            )
            .respond(
                "schtasks",
                &["/Query", "/TN", &descriptor.id, "/FO", "LIST", "/V"],
                CommandOutput::new(false, "", "task not found"),
            );

        let disabled = disable(&descriptor, &runner, &fixture.roots()).unwrap();
        assert!(!disabled.installed);
        let calls = runner.calls();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[1].program, "schtasks");
        assert_eq!(
            calls[1].args,
            vec!["/Delete", "/TN", descriptor.id.as_str(), "/F"]
        );

        let calls_after_first = runner.calls().len();
        let second = disable(&descriptor, &runner, &fixture.roots()).unwrap();
        assert!(!second.installed);
        // An absent task takes the query-then-status path; it never deletes.
        assert_eq!(runner.calls().len(), calls_after_first + 2);
        assert!(runner.calls()[calls_after_first..].iter().all(|call| call
            .args
            .first()
            .map(String::as_str)
            == Some("/Query")));
    }
}
