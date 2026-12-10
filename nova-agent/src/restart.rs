//! Runtime-owned restart coordination.
//!
//! HTTP handlers may only record a restart request. The actual bounded restart
//! runs after graceful shutdown has completed so it cannot be cancelled by the
//! shutdown that requested it.

use nova_platform::startup::RestartPolicy;
use std::fmt;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Bounded startup-liveness probe for a detached restart child.
const LIVENESS_POLLS: u32 = 8;
const LIVENESS_INTERVAL: Duration = Duration::from_millis(100);

/// Minimal shared flag between an HTTP request and the owning runtime.
#[derive(Clone, Default)]
pub struct RestartController {
    requested: Arc<AtomicBool>,
}

impl RestartController {
    /// Record a restart request. Returns `true` when this call set the flag.
    pub fn request(&self) -> bool {
        !self.requested.swap(true, Ordering::SeqCst)
    }

    /// Whether a restart is currently pending.
    pub fn is_requested(&self) -> bool {
        self.requested.load(Ordering::SeqCst)
    }

    /// Consume a pending restart request after graceful shutdown.
    pub fn take(&self) -> bool {
        self.requested.swap(false, Ordering::SeqCst)
    }
}

/// Typed failures from the bounded restart runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestartError {
    InvalidPolicy(String),
    Spawn(String),
    ExitedDuringStartup(String),
    Liveness(String),
}

impl fmt::Display for RestartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPolicy(message) => write!(f, "invalid restart policy: {message}"),
            Self::Spawn(message) => write!(f, "restart spawn failed: {message}"),
            Self::ExitedDuringStartup(message) => {
                write!(f, "headless agent exited during startup: {message}")
            }
            Self::Liveness(message) => write!(f, "startup liveness check failed: {message}"),
        }
    }
}

impl std::error::Error for RestartError {}

/// Final result of the bounded restart sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestartOutcome {
    Started { attempts: u32 },
    Failed { attempts: u32, error: RestartError },
}

/// Minimal view of a detached child needed by the liveness probe.
pub trait RestartProcess: Send {
    /// Returns `true` while the process is still running.
    fn is_running(&mut self) -> Result<bool, String>;
}

impl RestartProcess for Child {
    fn is_running(&mut self) -> Result<bool, String> {
        match self.try_wait() {
            Ok(None) => Ok(true),
            Ok(Some(status)) => Err(format!("process exited: {status}")),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// Spawner used by the runtime-owned restart runner.
pub trait ChildSpawner: Send + Sync {
    fn spawn(&self) -> Result<Box<dyn RestartProcess>, RestartError>;
}

impl<F> ChildSpawner for F
where
    F: Fn() -> Result<Box<dyn RestartProcess>, RestartError> + Send + Sync,
{
    fn spawn(&self) -> Result<Box<dyn RestartProcess>, RestartError> {
        self()
    }
}

/// Bounded restart execution owned by the runtime, never by an HTTP handler.
pub struct RestartRunner<S> {
    spawner: S,
    policy: RestartPolicy,
    liveness_polls: u32,
    liveness_interval: Duration,
}

impl<S: ChildSpawner> RestartRunner<S> {
    pub fn new(spawner: S, policy: RestartPolicy) -> Self {
        Self {
            spawner,
            policy,
            liveness_polls: LIVENESS_POLLS,
            liveness_interval: LIVENESS_INTERVAL,
        }
    }

    #[cfg(test)]
    fn with_probe(
        spawner: S,
        policy: RestartPolicy,
        liveness_polls: u32,
        liveness_interval: Duration,
    ) -> Self {
        Self {
            spawner,
            policy,
            liveness_polls,
            liveness_interval,
        }
    }

    pub async fn run(&self) -> RestartOutcome {
        if self.policy.attempts == 0 {
            return RestartOutcome::Failed {
                attempts: 0,
                error: RestartError::InvalidPolicy("restart attempts must be positive".into()),
            };
        }

        let mut last_error = None;
        for attempt in 1..=self.policy.attempts {
            tokio::time::sleep(Duration::from_millis(self.policy.delay_ms)).await;
            let mut child = match self.spawner.spawn() {
                Ok(child) => child,
                Err(error) => {
                    last_error = Some(error.clone());
                    tracing::warn!(
                        "bounded restart attempt {attempt}/{} failed: {error}",
                        self.policy.attempts
                    );
                    continue;
                }
            };

            match confirm_child_alive(&mut *child, self.liveness_polls, self.liveness_interval)
                .await
            {
                Ok(()) => return RestartOutcome::Started { attempts: attempt },
                Err(error) => {
                    last_error = Some(error.clone());
                    tracing::warn!(
                        "bounded restart attempt {attempt}/{} failed: {error}",
                        self.policy.attempts
                    );
                }
            }
        }

        RestartOutcome::Failed {
            attempts: self.policy.attempts,
            error: last_error.unwrap_or_else(|| {
                RestartError::ExitedDuringStartup("all bounded attempts failed".into())
            }),
        }
    }
}

async fn confirm_child_alive(
    child: &mut dyn RestartProcess,
    polls: u32,
    interval: Duration,
) -> Result<(), RestartError> {
    for _ in 0..polls {
        tokio::time::sleep(interval).await;
        match child.is_running() {
            Ok(true) => {}
            Ok(false) => {
                return Err(RestartError::ExitedDuringStartup(
                    "child exited before liveness check completed".into(),
                ));
            }
            Err(message) => return Err(RestartError::Liveness(message)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
    use std::sync::Mutex;

    struct MockProcess {
        running: Mutex<bool>,
    }

    impl RestartProcess for MockProcess {
        fn is_running(&mut self) -> Result<bool, String> {
            Ok(*self.running.lock().unwrap())
        }
    }

    #[test]
    fn restart_controller_records_one_pending_request() {
        let controller = RestartController::default();
        assert!(controller.request());
        assert!(!controller.request());
        assert!(controller.take());
        assert!(!controller.take());
    }

    #[tokio::test]
    async fn runner_retries_within_bounded_policy() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let observed = attempts.clone();
        let runner = RestartRunner::with_probe(
            move || {
                let attempt = observed.fetch_add(1, AtomicOrdering::SeqCst) + 1;
                Ok(Box::new(MockProcess {
                    running: Mutex::new(attempt == 3),
                }) as Box<dyn RestartProcess>)
            },
            RestartPolicy::bounded(3, 10).unwrap(),
            1,
            Duration::from_millis(1),
        );

        let outcome = runner.run().await;
        assert_eq!(outcome, RestartOutcome::Started { attempts: 3 });
        assert_eq!(attempts.load(AtomicOrdering::SeqCst), 3);
    }

    #[tokio::test]
    async fn runner_reports_failure_after_last_attempt() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let observed = attempts.clone();
        let runner = RestartRunner::with_probe(
            move || {
                observed.fetch_add(1, AtomicOrdering::SeqCst);
                Ok(Box::new(MockProcess {
                    running: Mutex::new(false),
                }) as Box<dyn RestartProcess>)
            },
            RestartPolicy::bounded(2, 10).unwrap(),
            1,
            Duration::from_millis(1),
        );

        let outcome = runner.run().await;
        assert_eq!(
            outcome,
            RestartOutcome::Failed {
                attempts: 2,
                error: RestartError::ExitedDuringStartup(
                    "child exited before liveness check completed".into()
                ),
            }
        );
        assert_eq!(attempts.load(AtomicOrdering::SeqCst), 2);
    }

    #[tokio::test]
    async fn runner_reports_spawn_failure_classification() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let observed = attempts.clone();
        let runner = RestartRunner::with_probe(
            move || -> Result<Box<dyn RestartProcess>, RestartError> {
                observed.fetch_add(1, AtomicOrdering::SeqCst);
                Err(RestartError::Spawn("mock spawn failure".into()))
            },
            RestartPolicy::bounded(2, 1).unwrap(),
            1,
            Duration::from_millis(1),
        );

        let outcome = runner.run().await;
        assert_eq!(
            outcome,
            RestartOutcome::Failed {
                attempts: 2,
                error: RestartError::Spawn("mock spawn failure".into()),
            }
        );
        assert_eq!(attempts.load(AtomicOrdering::SeqCst), 2);
    }
}
