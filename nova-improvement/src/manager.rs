use crate::errors::ImprovementError;
use crate::store::ImprovementStore;
use crate::types::{
    is_allowed_target, validate_target_value, ImprovementProposal, ImprovementStatus, Metric,
    ProposalStatus,
};
use chrono::Utc;
use nova_platform::fs::{ensure_private_dir, read_private_file, write_private_file};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;

pub struct ImprovementManager {
    store: ImprovementStore,
    db_path: PathBuf,
    overrides_path: PathBuf,
    initial_values: HashMap<String, i64>,
    file_lock: Mutex<()>,
}

impl ImprovementManager {
    pub fn new(
        directory: &Path,
        initial_values: HashMap<String, i64>,
    ) -> Result<Self, ImprovementError> {
        ensure_private_dir(directory)?;
        Ok(Self {
            store: ImprovementStore::open(&directory.join("improvement.sqlite3"))?,
            db_path: directory.join("improvement.sqlite3"),
            overrides_path: directory.join("overrides.toml"),
            initial_values,
            file_lock: Mutex::new(()),
        })
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn overrides_path(&self) -> &Path {
        &self.overrides_path
    }

    pub fn list_proposals(&self, limit: i64) -> Result<Vec<ImprovementProposal>, ImprovementError> {
        self.store.list_proposals(limit)
    }

    pub fn status(&self) -> Result<ImprovementStatus, ImprovementError> {
        self.store.status()
    }

    pub fn list_metrics(&self) -> Result<Vec<Metric>, ImprovementError> {
        self.store.list_metrics()
    }

    pub fn record_metric(
        &self,
        name: impl Into<String>,
        value: i64,
    ) -> Result<(), ImprovementError> {
        self.store.record_metric(&Metric::new(name, value))
    }

    pub fn increment_metric(&self, name: &str) -> Result<(), ImprovementError> {
        let next = self.store.metric(name)?.unwrap_or(0).saturating_add(1);
        self.store.record_metric(&Metric::new(name, next))
    }

    pub fn current_value(&self, target: &str) -> Result<Option<i64>, ImprovementError> {
        if !is_allowed_target(target) {
            return Err(ImprovementError::Invalid(format!(
                "target is not allowed: {target}"
            )));
        }
        let _guard = self
            .file_lock
            .lock()
            .map_err(|_| ImprovementError::LockPoisoned)?;
        if let Some(text) = self.read_overrides()? {
            let doc: toml::Value = toml::from_str(&text)?;
            if let Some((section, key)) = target.split_once('.') {
                let value = doc
                    .get(section)
                    .and_then(|section| section.get(key))
                    .and_then(toml::Value::as_integer);
                if let Some(value) = value {
                    return Ok(Some(value));
                }
            }
        }
        Ok(self.initial_values.get(target).copied())
    }

    pub fn create_proposal(
        &self,
        title: impl Into<String>,
        rationale: impl Into<String>,
        target: impl Into<String>,
        proposed_value: i64,
    ) -> Result<ImprovementProposal, ImprovementError> {
        let title = title.into().trim().to_string();
        let rationale = rationale.into().trim().to_string();
        let target = target.into().trim().to_string();
        if title.len() < 3 || rationale.len() < 3 {
            return Err(ImprovementError::Invalid(
                "title and rationale must each be at least 3 characters".to_string(),
            ));
        }
        validate_target_value(&target, proposed_value).map_err(ImprovementError::Invalid)?;
        let current_value = self.current_value(&target)?;
        let proposal = ImprovementProposal {
            id: Uuid::new_v4().to_string(),
            title,
            rationale,
            target,
            proposed_value,
            current_value,
            status: ProposalStatus::Proposed,
            snapshot_before: None,
            snapshot_after: None,
            created_at: Utc::now(),
            reviewed_at: None,
            applied_at: None,
            rolled_back_at: None,
        };
        self.store.insert_proposal(&proposal)?;
        Ok(proposal)
    }

    /// Derives candidate proposals from local metrics only. Nothing is applied
    /// automatically and no external signal, telemetry, or model is consulted.
    pub fn analyze(&self) -> Result<Vec<ImprovementProposal>, ImprovementError> {
        let mut candidates = Vec::new();
        if self.store.metric("task_failure_count")?.unwrap_or(0) >= 3 {
            candidates.push((
                "Reduce local task timeouts",
                "Local task failures suggest the command timeout may be too short.",
                "tasks.command_timeout_ms",
                60_000,
            ));
        }
        if self.store.metric("monitor_suppression_count")?.unwrap_or(0) >= 10 {
            candidates.push((
                "Reduce monitor scan frequency",
                "Local monitor suppressions suggest the scan interval may be too short.",
                "events.scan_interval_seconds",
                10,
            ));
        }
        if self.store.metric("notification_backlog")?.unwrap_or(0) >= 100 {
            candidates.push((
                "Retain more local notifications",
                "The local notification backlog exceeds the current retention window.",
                "notifications.retention",
                500,
            ));
        }

        let existing = self.store.list_proposals(500)?;
        let mut created = Vec::new();
        for (title, rationale, target, proposed_value) in candidates {
            let already_handled = existing.iter().any(|proposal| {
                proposal.target == target
                    && proposal.status != ProposalStatus::Rejected
                    && proposal.status != ProposalStatus::RolledBack
            });
            if already_handled {
                continue;
            }
            let current = self.current_value(target)?;
            if current == Some(proposed_value) {
                continue;
            }
            created.push(self.create_proposal(title, rationale, target, proposed_value)?);
        }
        Ok(created)
    }

    pub fn review(&self, id: &str, approve: bool) -> Result<ImprovementProposal, ImprovementError> {
        let mut proposal = self.require_proposal(id)?;
        if proposal.status != ProposalStatus::Proposed {
            return Err(ImprovementError::InvalidState(format!(
                "only proposed improvements can be reviewed; current status is {}",
                proposal.status.as_str()
            )));
        }
        proposal.status = if approve {
            ProposalStatus::Approved
        } else {
            ProposalStatus::Rejected
        };
        proposal.reviewed_at = Some(Utc::now());
        self.store.update_proposal(&proposal)?;
        Ok(proposal)
    }

    /// Writes only an explicit allowlisted override to the local improvement
    /// override file. The previous file text is stored for exact rollback.
    pub fn apply(&self, id: &str) -> Result<ImprovementProposal, ImprovementError> {
        let mut proposal = self.require_proposal(id)?;
        if proposal.status != ProposalStatus::Approved {
            return Err(ImprovementError::InvalidState(format!(
                "only approved improvements can be applied; current status is {}",
                proposal.status.as_str()
            )));
        }
        validate_target_value(&proposal.target, proposal.proposed_value)
            .map_err(ImprovementError::Invalid)?;

        let _guard = self
            .file_lock
            .lock()
            .map_err(|_| ImprovementError::LockPoisoned)?;
        let applied_conflict = self.store.list_proposals(500)?.into_iter().any(|other| {
            other.id != proposal.id
                && other.target == proposal.target
                && other.status == ProposalStatus::Applied
        });
        if applied_conflict {
            return Err(ImprovementError::InvalidState(format!(
                "an applied override already exists for {}",
                proposal.target
            )));
        }

        let snapshot_before = self.read_overrides()?;
        proposal.current_value = self.read_target_value(&proposal.target)?;
        let snapshot_after = self.write_target_value(&proposal.target, proposal.proposed_value)?;
        proposal.snapshot_before = snapshot_before;
        proposal.snapshot_after = Some(snapshot_after);
        proposal.status = ProposalStatus::Applied;
        proposal.applied_at = Some(Utc::now());
        self.store.update_proposal(&proposal)?;
        Ok(proposal)
    }

    pub fn rollback(&self, id: &str) -> Result<ImprovementProposal, ImprovementError> {
        let mut proposal = self.require_proposal(id)?;
        if proposal.status != ProposalStatus::Applied {
            return Err(ImprovementError::InvalidState(format!(
                "only applied improvements can be rolled back; current status is {}",
                proposal.status.as_str()
            )));
        }
        let _guard = self
            .file_lock
            .lock()
            .map_err(|_| ImprovementError::LockPoisoned)?;
        match proposal.snapshot_before.as_deref() {
            Some(text) => write_private_file(&self.overrides_path, text.as_bytes())?,
            None => match std::fs::remove_file(&self.overrides_path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            },
        }
        proposal.status = ProposalStatus::RolledBack;
        proposal.rolled_back_at = Some(Utc::now());
        self.store.update_proposal(&proposal)?;
        Ok(proposal)
    }

    fn require_proposal(&self, id: &str) -> Result<ImprovementProposal, ImprovementError> {
        self.store
            .get_proposal(id)?
            .ok_or_else(|| ImprovementError::NotFound(id.to_string()))
    }

    fn read_overrides(&self) -> Result<Option<String>, ImprovementError> {
        if !self.overrides_path.exists() {
            return Ok(None);
        }
        let bytes = read_private_file(&self.overrides_path)?;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|error| ImprovementError::Invalid(error.to_string()))
    }

    fn read_target_value(&self, target: &str) -> Result<Option<i64>, ImprovementError> {
        let Some(text) = self.read_overrides()? else {
            return Ok(self.initial_values.get(target).copied());
        };
        let doc: toml::Value = toml::from_str(&text)?;
        let (section, key) = target
            .split_once('.')
            .ok_or_else(|| ImprovementError::Invalid(format!("invalid target: {target}")))?;
        Ok(doc
            .get(section)
            .and_then(|value| value.get(key))
            .and_then(toml::Value::as_integer)
            .or_else(|| self.initial_values.get(target).copied()))
    }

    fn write_target_value(&self, target: &str, value: i64) -> Result<String, ImprovementError> {
        let (section, key) = target
            .split_once('.')
            .ok_or_else(|| ImprovementError::Invalid(format!("invalid target: {target}")))?;
        let text = self.read_overrides()?.unwrap_or_default();
        let mut doc: toml::Value = toml::from_str(&text)?;
        let root = doc
            .as_table_mut()
            .ok_or_else(|| ImprovementError::Invalid("override file root is not a table".into()))?;
        let section_value = root
            .entry(section.to_string())
            .or_insert_with(|| toml::Value::Table(Default::default()));
        let section_table = section_value.as_table_mut().ok_or_else(|| {
            ImprovementError::Invalid(format!("override section {section} is not a table"))
        })?;
        section_table.insert(key.to_string(), toml::Value::Integer(value));
        let written = toml::to_string_pretty(&doc)?;
        write_private_file(&self.overrides_path, written.as_bytes())?;
        Ok(written)
    }
}
