use nova_privacy::{
    is_external_category, ConsentChoices, PrivacyManager, PrivacyStartupConfig,
    EXTERNAL_CATEGORIES, EXTERNAL_IMPROVEMENT_SHARING, IMPROVEMENT_ANALYSIS, LOCAL_MEMORY,
};
use std::path::PathBuf;

fn temp_dir(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("nova-privacy-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

#[test]
fn privacy_config_defaults_to_local_directory() {
    assert!(PrivacyStartupConfig::default().directory.is_none());
}

#[test]
fn all_consent_is_ineffective_until_setup() {
    let root = temp_dir("setup");
    let privacy = PrivacyManager::new(&root.join("privacy.sqlite3")).expect("manager");
    assert!(!privacy.status().expect("status").setup_complete);
    let before = privacy.status().expect("status");
    assert!(before.categories.iter().all(|category| !category.effective));
    assert!(!privacy.can(LOCAL_MEMORY).expect("local memory consent"));
}

#[test]
fn setup_records_independent_choices_and_external_defaults_off() {
    let root = temp_dir("choices");
    let privacy = PrivacyManager::new(&root.join("privacy.sqlite3")).expect("manager");
    let status = privacy
        .complete_setup(&ConsentChoices {
            local_memory: Some(true),
            improvement_analysis: Some(true),
            external_bug_reports: Some(true),
            ..ConsentChoices::default()
        })
        .expect("setup");
    assert!(status.setup_complete);
    assert!(privacy.can(LOCAL_MEMORY).expect("local memory"));
    assert!(privacy.can(IMPROVEMENT_ANALYSIS).expect("improvement"));
    assert!(!privacy
        .can(EXTERNAL_IMPROVEMENT_SHARING)
        .expect("external improvement sharing stays off by default"));
    let enabled: Vec<&str> = status
        .categories
        .iter()
        .filter(|category| category.effective)
        .map(|category| category.id.as_str())
        .collect();
    assert_eq!(
        enabled,
        vec![
            "local_memory",
            "improvement_analysis",
            "external_bug_reports"
        ]
    );
    assert!(EXTERNAL_CATEGORIES
        .iter()
        .all(|id| is_external_category(id)));
}

#[test]
fn withdrawal_is_immediate_and_persisted() {
    let root = temp_dir("withdraw");
    let privacy = PrivacyManager::new(&root.join("privacy.sqlite3")).expect("manager");
    privacy
        .complete_setup(&ConsentChoices {
            local_memory: Some(true),
            improvement_analysis: Some(true),
            external_bug_reports: Some(true),
            ..ConsentChoices::default()
        })
        .expect("setup");

    privacy
        .set(IMPROVEMENT_ANALYSIS, false)
        .expect("withdraw one");
    assert!(!privacy.can(IMPROVEMENT_ANALYSIS).expect("withdrawn"));
    assert!(privacy.can(LOCAL_MEMORY).expect("independent"));

    privacy.withdraw_all().expect("withdraw all");
    let status = privacy.status().expect("status");
    assert!(status.setup_complete);
    assert!(status.categories.iter().all(|category| !category.effective));

    let reopened = PrivacyManager::new(&root.join("privacy.sqlite3")).expect("reopen");
    assert!(!reopened.can(LOCAL_MEMORY).expect("persisted"));
}

#[test]
fn cloud_categories_are_external_and_start_off() {
    let root = temp_dir("cloud");
    let privacy = PrivacyManager::new(&root.join("privacy.sqlite3")).expect("manager");
    for id in [
        nova_privacy::CLOUD_MODELS,
        nova_privacy::CLOUD_MEMORY_CONTEXT,
    ] {
        assert!(is_external_category(id), "{id} must be external");
        assert!(!privacy.can(id).unwrap(), "{id} must be off before setup");
    }
    // Completing setup with other categories on leaves cloud use off.
    privacy
        .complete_setup(&ConsentChoices {
            local_memory: Some(true),
            ..ConsentChoices::default()
        })
        .expect("setup");
    assert!(!privacy.can(nova_privacy::CLOUD_MODELS).unwrap());
    assert!(!privacy.can(nova_privacy::CLOUD_MEMORY_CONTEXT).unwrap());

    privacy.set(nova_privacy::CLOUD_MODELS, true).unwrap();
    assert!(privacy.can(nova_privacy::CLOUD_MODELS).unwrap());
    assert!(!privacy.can(nova_privacy::CLOUD_MEMORY_CONTEXT).unwrap());
    privacy.withdraw_all().unwrap();
    assert!(!privacy.can(nova_privacy::CLOUD_MODELS).unwrap());
}
