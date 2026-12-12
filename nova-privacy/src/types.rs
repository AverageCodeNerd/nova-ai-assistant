use serde::{Deserialize, Serialize};

pub const LOCAL_MEMORY: &str = "local_memory";
pub const IMPROVEMENT_ANALYSIS: &str = "improvement_analysis";
pub const EXTERNAL_BUG_REPORTS: &str = "external_bug_reports";
pub const EXTERNAL_USAGE_ANALYTICS: &str = "external_usage_analytics";
pub const EXTERNAL_MODEL_FEEDBACK: &str = "external_model_feedback";
pub const EXTERNAL_IMPROVEMENT_SHARING: &str = "external_improvement_sharing";
/// Chats that use a cloud model are sent to that provider.
pub const CLOUD_MODELS: &str = "cloud_models";
/// Relevant memories may be attached to chats with cloud models.
pub const CLOUD_MEMORY_CONTEXT: &str = "cloud_memory_context";

pub const ALL_CATEGORIES: [&str; 8] = [
    LOCAL_MEMORY,
    IMPROVEMENT_ANALYSIS,
    EXTERNAL_BUG_REPORTS,
    EXTERNAL_USAGE_ANALYTICS,
    EXTERNAL_MODEL_FEEDBACK,
    EXTERNAL_IMPROVEMENT_SHARING,
    CLOUD_MODELS,
    CLOUD_MEMORY_CONTEXT,
];

pub const EXTERNAL_CATEGORIES: [&str; 6] = [
    EXTERNAL_BUG_REPORTS,
    EXTERNAL_USAGE_ANALYTICS,
    EXTERNAL_MODEL_FEEDBACK,
    EXTERNAL_IMPROVEMENT_SHARING,
    CLOUD_MODELS,
    CLOUD_MEMORY_CONTEXT,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyCategory {
    pub id: String,
    pub label: String,
    pub description: String,
    pub external: bool,
    pub enabled: bool,
    /// Effective consent is false until first-launch setup is completed and
    /// the user explicitly enables the category.
    pub effective: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyStatus {
    pub setup_complete: bool,
    pub categories: Vec<PrivacyCategory>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ConsentChoices {
    pub local_memory: Option<bool>,
    pub improvement_analysis: Option<bool>,
    pub external_bug_reports: Option<bool>,
    pub external_usage_analytics: Option<bool>,
    pub external_model_feedback: Option<bool>,
    pub external_improvement_sharing: Option<bool>,
    pub cloud_models: Option<bool>,
    pub cloud_memory_context: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct PrivacyStartupConfig {
    pub directory: Option<String>,
}

pub fn is_known_category(id: &str) -> bool {
    ALL_CATEGORIES.contains(&id)
}

pub fn is_external_category(id: &str) -> bool {
    EXTERNAL_CATEGORIES.contains(&id)
}

pub fn category_metadata(id: &str) -> PrivacyCategory {
    let (label, description, external) = match id {
        LOCAL_MEMORY => (
            "Local memory",
            "Remember useful details from conversations in the local database only.",
            false,
        ),
        IMPROVEMENT_ANALYSIS => (
            "Local improvement analysis",
            "Use local runtime metrics to propose non-security tuning changes. Nothing is applied automatically.",
            false,
        ),
        EXTERNAL_BUG_REPORTS => (
            "Bug reports",
            "Consent to share diagnostic reports. NOVA has no built-in transmission target.",
            true,
        ),
        EXTERNAL_USAGE_ANALYTICS => (
            "Usage analytics",
            "Consent to local-only usage analytics. No cloud telemetry is built in.",
            true,
        ),
        EXTERNAL_MODEL_FEEDBACK => (
            "Model feedback",
            "Consent to share feedback about local model responses. No upload endpoint is built in.",
            true,
        ),
        EXTERNAL_IMPROVEMENT_SHARING => (
            "Improvement sharing",
            "Consent to share local improvement proposals. NOVA never transmits them automatically.",
            true,
        ),
        CLOUD_MODELS => (
            "Cloud AI providers",
            "Allow chats with cloud models you configure (for example Claude or ChatGPT). Messages in those chats are sent to that provider. Local models are not affected.",
            true,
        ),
        CLOUD_MEMORY_CONTEXT => (
            "Share memories with cloud models",
            "Attach relevant memories to chats with cloud models. When off, memories stay on this computer even in cloud chats.",
            true,
        ),
        _ => ("Unknown", "Unknown consent category", false),
    };
    PrivacyCategory {
        id: id.to_string(),
        label: label.to_string(),
        description: description.to_string(),
        external,
        enabled: false,
        effective: false,
    }
}
