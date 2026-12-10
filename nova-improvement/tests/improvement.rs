use nova_improvement::{
    is_allowed_target, validate_target_value, ImprovementManager, ImprovementStartupConfig,
    ProposalStatus,
};
use nova_platform::fs::{ensure_private_dir, read_private_file};
use std::collections::HashMap;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

fn temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "nova-improvement-{label}-{}-{nanos}",
        std::process::id()
    ));
    ensure_private_dir(&path).expect("private temp dir");
    path
}

fn manager(root: &PathBuf) -> ImprovementManager {
    let mut values = HashMap::new();
    values.insert("tasks.command_timeout_ms".to_string(), 30_000);
    values.insert("events.scan_interval_seconds".to_string(), 5);
    values.insert("notifications.retention".to_string(), 200);
    ImprovementManager::new(root, values).expect("manager")
}

#[test]
fn protected_targets_are_rejected() {
    assert!(is_allowed_target("tasks.command_timeout_ms"));
    assert!(!is_allowed_target("auth.token"));
    assert!(!is_allowed_target("tasks.trusted_directories"));
    assert!(!is_allowed_target("tasks.permissions.allow_all"));
    assert!(!is_allowed_target("prompt.system"));
    assert!(!is_allowed_target("executable.path"));
    assert!(validate_target_value("auth.token", "secret".len() as i64).is_err());
    assert!(validate_target_value("tasks.command_timeout_ms", 60_000).is_ok());
    assert!(validate_target_value("tasks.command_timeout_ms", 5).is_err());
}

#[test]
fn improvement_config_defaults_to_local_directory() {
    let config = ImprovementStartupConfig::default();
    assert!(config.directory.is_none());
}

#[test]
fn proposal_lifecycle_requires_review_and_restores_override() {
    let root = temp_dir("lifecycle");
    let improvement = manager(&root);
    let overrides = root.join("overrides.toml");

    let proposal = improvement
        .create_proposal(
            "Longer local command timeout",
            "Local task failures suggest a longer timeout.",
            "tasks.command_timeout_ms",
            60_000,
        )
        .expect("create");
    assert_eq!(proposal.status, ProposalStatus::Proposed);
    assert_eq!(proposal.current_value, Some(30_000));
    assert!(!overrides.exists());

    assert!(improvement.apply(&proposal.id).is_err());
    let approved = improvement.review(&proposal.id, true).expect("review");
    assert_eq!(approved.status, ProposalStatus::Approved);

    let applied = improvement.apply(&proposal.id).expect("apply");
    assert_eq!(applied.status, ProposalStatus::Applied);
    let written = String::from_utf8(read_private_file(&overrides).expect("overrides")).unwrap();
    assert!(written.contains("command_timeout_ms = 60000"));
    #[cfg(unix)]
    {
        let mode = std::fs::metadata(&overrides).unwrap().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(
            std::fs::metadata(&root.join("improvement.sqlite3"))
                .unwrap()
                .mode()
                & 0o777,
            0o600
        );
    }
    assert_eq!(
        improvement
            .current_value("tasks.command_timeout_ms")
            .expect("value"),
        Some(60_000)
    );

    let rolled_back = improvement.rollback(&proposal.id).expect("rollback");
    assert_eq!(rolled_back.status, ProposalStatus::RolledBack);
    assert!(!overrides.exists());
    assert_eq!(
        improvement
            .current_value("tasks.command_timeout_ms")
            .expect("value"),
        Some(30_000)
    );
    assert!(improvement.apply(&proposal.id).is_err());
}

#[test]
fn rejection_blocks_application() {
    let root = temp_dir("rejected");
    let improvement = manager(&root);
    let proposal = improvement
        .create_proposal(
            "Longer scan interval",
            "Local monitor suppressions are frequent.",
            "events.scan_interval_seconds",
            10,
        )
        .expect("create");
    let rejected = improvement.review(&proposal.id, false).expect("reject");
    assert_eq!(rejected.status, ProposalStatus::Rejected);
    assert!(improvement.apply(&proposal.id).is_err());
    assert!(improvement.review(&proposal.id, true).is_err());
}

#[test]
fn analyze_uses_local_metrics_and_never_applies() {
    let root = temp_dir("analyze");
    let improvement = manager(&root);
    improvement
        .record_metric("task_failure_count", 4)
        .expect("metric");
    improvement
        .record_metric("monitor_suppression_count", 12)
        .expect("metric");
    improvement
        .record_metric("notification_backlog", 150)
        .expect("metric");

    let created = improvement.analyze().expect("analyze");
    assert_eq!(created.len(), 3);
    assert!(created.iter().all(|p| p.status == ProposalStatus::Proposed));
    assert!(!root.join("overrides.toml").exists());

    let again = improvement.analyze().expect("analyze again");
    assert!(again.is_empty());
    assert_eq!(improvement.status().expect("status").proposed, 3);
    assert_eq!(improvement.list_metrics().expect("metrics").len(), 3);
}

#[cfg(unix)]
#[test]
fn insecure_existing_overrides_are_rejected() {
    use std::os::unix::fs::PermissionsExt;

    let root = temp_dir("insecure-overrides");
    let overrides = root.join("overrides.toml");
    std::fs::write(&overrides, "[tasks]\ncommand_timeout_ms = 60000\n").unwrap();
    std::fs::set_permissions(&overrides, std::fs::Permissions::from_mode(0o644)).unwrap();

    let improvement = manager(&root);
    let error = improvement
        .current_value("tasks.command_timeout_ms")
        .err()
        .expect("insecure overrides must be rejected")
        .to_string();
    assert!(error.contains("0600"), "{error}");
    assert!(error.contains("0644"), "{error}");
}
