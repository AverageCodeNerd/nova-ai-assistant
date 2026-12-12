use crate::errors::PrivacyError;
use crate::store::PrivacyStore;
use crate::types::{
    category_metadata, is_known_category, ConsentChoices, PrivacyCategory, PrivacyStatus,
    ALL_CATEGORIES,
};
use std::collections::HashMap;
use std::path::Path;

pub struct PrivacyManager {
    store: PrivacyStore,
}

impl PrivacyManager {
    pub fn new(path: &Path) -> Result<Self, PrivacyError> {
        Ok(Self {
            store: PrivacyStore::open(path)?,
        })
    }

    pub fn status(&self) -> Result<PrivacyStatus, PrivacyError> {
        let setup_complete = self.store.setup_complete()?;
        let categories = ALL_CATEGORIES
            .iter()
            .map(|id| {
                let enabled = self.store.enabled(id)?;
                let mut category: PrivacyCategory = category_metadata(id);
                category.enabled = enabled;
                category.effective = setup_complete && enabled;
                Ok(category)
            })
            .collect::<Result<Vec<_>, PrivacyError>>()?;
        Ok(PrivacyStatus {
            setup_complete,
            categories,
        })
    }

    /// Consent is read on every check so withdrawal takes effect immediately.
    pub fn can(&self, category: &str) -> Result<bool, PrivacyError> {
        if !is_known_category(category) {
            return Err(PrivacyError::UnknownCategory(category.to_string()));
        }
        if !self.store.setup_complete()? {
            return Ok(false);
        }
        self.store.enabled(category)
    }

    pub fn complete_setup(&self, choices: &ConsentChoices) -> Result<PrivacyStatus, PrivacyError> {
        let mut values = HashMap::new();
        values.insert(
            "local_memory".to_string(),
            choices.local_memory.unwrap_or(true),
        );
        values.insert(
            "improvement_analysis".to_string(),
            choices.improvement_analysis.unwrap_or(false),
        );
        values.insert(
            "external_bug_reports".to_string(),
            choices.external_bug_reports.unwrap_or(false),
        );
        values.insert(
            "external_usage_analytics".to_string(),
            choices.external_usage_analytics.unwrap_or(false),
        );
        values.insert(
            "external_model_feedback".to_string(),
            choices.external_model_feedback.unwrap_or(false),
        );
        values.insert(
            "external_improvement_sharing".to_string(),
            choices.external_improvement_sharing.unwrap_or(false),
        );
        values.insert(
            "cloud_models".to_string(),
            choices.cloud_models.unwrap_or(false),
        );
        values.insert(
            "cloud_memory_context".to_string(),
            choices.cloud_memory_context.unwrap_or(false),
        );
        self.store.complete_setup(&values)?;
        self.status()
    }

    pub fn set(&self, category: &str, enabled: bool) -> Result<PrivacyStatus, PrivacyError> {
        if !is_known_category(category) {
            return Err(PrivacyError::UnknownCategory(category.to_string()));
        }
        self.store.set(category, enabled)?;
        self.status()
    }

    pub fn withdraw_all(&self) -> Result<PrivacyStatus, PrivacyError> {
        self.store.withdraw_all()?;
        self.status()
    }
}
