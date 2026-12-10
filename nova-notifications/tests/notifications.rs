use nova_notifications::{
    severity_for, should_notify, title_for, NotificationManager, NotificationSeverity,
};
use std::path::PathBuf;

fn temp_dir(label: &str) -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("nova-notifications-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

#[test]
fn notification_filter_excludes_routine_events() {
    assert!(should_notify("automation.paused"));
    assert!(should_notify("scheduler.run_failed"));
    assert!(should_notify("events.rule_triggered"));
    assert!(should_notify("task_completed"));
    assert!(!should_notify("task_created"));
    assert!(!should_notify("step_started"));
    assert!(!should_notify("chat_completed"));
}

#[test]
fn classification_maps_title_and_severity() {
    assert_eq!(title_for("automation.paused"), "Automation paused");
    assert_eq!(
        title_for("events.rule_triggered"),
        "Monitor triggered a task"
    );
    assert_eq!(
        severity_for("scheduler.run_failed"),
        NotificationSeverity::Error
    );
    assert_eq!(
        severity_for("automation.paused"),
        NotificationSeverity::Warning
    );
    assert_eq!(
        severity_for("task_completed"),
        NotificationSeverity::Success
    );
    assert_eq!(severity_for("service.status"), NotificationSeverity::Info);
}

#[test]
fn notifications_persist_read_state_and_can_be_cleared() {
    let root = temp_dir("store");
    let manager =
        NotificationManager::new(&root.join("notifications.sqlite3"), 50).expect("manager");

    assert!(manager
        .record_event("task_created", "{\"message\":\"Routine\"}")
        .expect("routine")
        .is_none());
    let created = manager
        .record_event(
            "scheduler.run_failed",
            "{\"message\":\"Scheduled task failed locally\"}",
        )
        .expect("record")
        .expect("notification");
    assert_eq!(created.severity, NotificationSeverity::Error);
    assert_eq!(created.message, "Scheduled task failed locally");

    let status = manager.status().expect("status");
    assert_eq!(status.total, 1);
    assert_eq!(status.unread, 1);

    manager.mark_read(&created.id).expect("mark read");
    assert_eq!(manager.status().expect("status").unread, 0);
    assert!(manager.list(10).expect("list")[0].read);

    assert!(manager.dismiss(&created.id).expect("dismiss"));
    assert_eq!(manager.status().expect("status").total, 0);
}
