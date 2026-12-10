use crate::context::assemble;
use crate::decision::evaluate;
use crate::errors::IntelligenceError;
use crate::router::route;
use crate::store::IntelligenceStore;
use crate::types::*;
use crate::verification::{validate_plan, verify};
use async_trait::async_trait;
use nova_models::ModelProvider;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use uuid::Uuid;

/// Sub-agents receive only read-only permissions unless the caller explicitly
/// requests a subset of the coordinator's effective task permissions. Writes
/// and command execution still require the normal task approval flow.
const DEFAULT_DELEGATION_PERMISSIONS: [&str; 6] = [
    "fs.read",
    "fs.list",
    "fs.search",
    "system.info",
    "system.disk",
    "project.inspect",
];

pub trait IntelligenceEventSink: Send + Sync {
    fn emit(&self, event: IntelligenceEvent);
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaunchRequest {
    pub delegation_id: String,
    pub role: String,
    pub objective: String,
    pub scope: String,
    pub context: Vec<String>,
    pub coordinator_task_id: Option<String>,
    pub inherited_permissions: Vec<String>,
    pub limits: DelegationLimits,
    pub suggested_model: Option<String>,
}

#[async_trait]
pub trait DelegationLauncher: Send + Sync {
    async fn launch(&self, request: LaunchRequest) -> Result<String, String>;
    async fn status(&self, task_id: &str) -> Result<DelegationTaskStatus, String>;
}

pub struct IntelligenceManager {
    store: IntelligenceStore,
    db_path: PathBuf,
    config: RwLock<IntelligenceStartupConfig>,
    allowed_permissions: RwLock<Vec<String>>,
    provider: Arc<dyn ModelProvider>,
    events: Arc<dyn IntelligenceEventSink>,
    launcher: Option<Arc<dyn DelegationLauncher>>,
}

impl IntelligenceManager {
    pub fn new(
        directory: &Path,
        config: IntelligenceStartupConfig,
        provider: Arc<dyn ModelProvider>,
        events: Arc<dyn IntelligenceEventSink>,
        launcher: Option<Arc<dyn DelegationLauncher>>,
    ) -> Result<Self, IntelligenceError> {
        std::fs::create_dir_all(directory)?;
        let store = IntelligenceStore::open(&directory.join("intelligence.sqlite3"))?;
        let persisted: Option<IntelligenceStartupConfig> = store.setting("config")?;
        let config = persisted.unwrap_or(config).validated();
        store.set_setting("config", &config)?;
        if store
            .setting::<RoutingPreferences>("routing_preferences")?
            .is_none()
        {
            store.set_setting(
                "routing_preferences",
                &RoutingPreferences {
                    default_model: config.default_model.clone(),
                    preferred_models: config.preferred_models.clone(),
                },
            )?;
        }
        Ok(Self {
            store,
            db_path: directory.join("intelligence.sqlite3"),
            config: RwLock::new(config),
            allowed_permissions: RwLock::new(Vec::new()),
            provider,
            events,
            launcher,
        })
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn config(&self) -> IntelligenceStartupConfig {
        self.config
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn set_allowed_permissions(&self, permissions: Vec<String>) {
        if let Ok(mut guard) = self.allowed_permissions.write() {
            *guard = permissions;
        }
    }

    pub async fn provider_status(&self) -> nova_models::ProviderStatus {
        self.provider.status().await
    }

    pub fn update_config(
        &self,
        patch: IntelligenceSettingsPatch,
    ) -> Result<IntelligenceStartupConfig, IntelligenceError> {
        let routing_changed = patch.default_model.is_some() || patch.preferred_models.is_some();
        let mut config = self
            .config
            .write()
            .map_err(|_| IntelligenceError::LockPoisoned)?;
        config.apply_patch(patch);
        self.store.set_setting("config", &*config)?;
        if routing_changed {
            self.store.set_setting(
                "routing_preferences",
                &RoutingPreferences {
                    default_model: config.default_model.clone(),
                    preferred_models: config.preferred_models.clone(),
                },
            )?;
        }
        self.emit(
            "intelligence.settings_updated",
            "Intelligence settings updated",
            json!({
                "routing_enabled": config.routing_enabled,
                "max_concurrent_agents": config.max_concurrent_agents,
                "max_delegation_depth": config.max_delegation_depth
            }),
        );
        Ok(config.clone())
    }

    pub async fn status(&self) -> Result<IntelligenceStatus, IntelligenceError> {
        let provider_status = self.provider_status().await;
        Ok(IntelligenceStatus {
            config: self.config(),
            decisions: self.store.decision_counts()?,
            delegations: self.store.delegation_counts()?,
            verification_records: self.store.verifications::<VerificationRecord>(500)?.len(),
            route_decisions: self.store.routes::<ModelRoute>(500)?.len(),
            context_assemblies: self.store.contexts::<ContextAssembly>(500)?.len(),
            experience_records: self.store.experiences::<ExperienceRecord>(500)?.len(),
            provider_available: provider_status.available,
            provider_error: provider_status.error,
        })
    }

    fn emit(&self, kind: &str, message: &str, payload: Value) {
        self.events
            .emit(IntelligenceEvent::new(kind, message, payload));
    }

    // ----- Decisions -----

    pub fn create_decision(
        &self,
        input: DecisionInput,
    ) -> Result<DecisionRequest, IntelligenceError> {
        if input.question.trim().len() < 3 {
            return Err(IntelligenceError::Invalid(
                "decision question must be at least 3 characters".into(),
            ));
        }
        let evaluation = evaluate(&input);
        let recommendation = evaluation
            .selected_alternative_id
            .as_ref()
            .and_then(|id| input.alternatives.iter().find(|item| &item.id == id))
            .map(|item| item.title.clone());
        let why = match evaluation.kind {
            DecisionKind::NeedsUserChoice => Some(
                "Multiple meaningful alternatives remain after evaluating objective fit, feasibility, risk, cost, reversibility, and permissions.".into(),
            ),
            DecisionKind::NeedsInformation => Some(
                "Important information is missing; NOVA will not present speculation as fact.".into(),
            ),
            DecisionKind::Blocked => Some(
                "A permission or constraint blocks independent progress.".into(),
            ),
            DecisionKind::Unknown => Some(
                "NOVA does not have enough verified knowledge to select an option; no answer was fabricated.".into(),
            ),
            _ => None,
        };
        let after_choice = match evaluation.kind {
            DecisionKind::NeedsUserChoice => Some(
                "NOVA will create or update the structured task plan using the selected option and continue through the existing task engine.".into(),
            ),
            DecisionKind::NeedsInformation => Some(
                "After the missing information is supplied, NOVA will re-evaluate the decision.".into(),
            ),
            DecisionKind::Blocked => Some(
                "After the blocking constraint is resolved, NOVA will re-evaluate available options.".into(),
            ),
            DecisionKind::Unknown => Some(
                "After verified information or a viable option is supplied, NOVA will re-evaluate the decision.".into(),
            ),
            _ => None,
        };

        let status = if evaluation.kind.is_outstanding() {
            DecisionStatus::Open
        } else {
            DecisionStatus::Resolved
        };
        let created_at = crate::types::now_utc();
        let request = DecisionRequest {
            id: Uuid::new_v4().to_string(),
            kind: evaluation.kind,
            status,
            question: input.question.trim().to_string(),
            context: input.context,
            alternatives: input.alternatives,
            evidence: input
                .verified_facts
                .iter()
                .map(|text| Evidence::new(EvidenceKind::VerifiedFact, text.clone()))
                .chain(
                    input
                        .assumptions
                        .iter()
                        .map(|text| Evidence::new(EvidenceKind::Assumption, text.clone())),
                )
                .chain(
                    input
                        .user_preferences
                        .iter()
                        .map(|text| Evidence::new(EvidenceKind::UserPreference, text.clone())),
                )
                .collect(),
            recommendation,
            why_user_input_required: why,
            after_choice,
            evaluation,
            created_at,
            resolved_at: if status == DecisionStatus::Resolved {
                Some(created_at)
            } else {
                None
            },
            resolution: if status == DecisionStatus::Resolved {
                Some(DecisionResolution {
                    choice_id: input.preferred_alternative_ids.first().cloned(),
                    free_text: None,
                    decided_by: "nova".into(),
                    note: Some("Decided independently from documented heuristic evidence.".into()),
                    resolved_at: created_at,
                })
            } else {
                None
            },
        };
        self.store.save_decision(
            &request.id,
            request.status.as_str(),
            &request.created_at.to_rfc3339(),
            &request,
        )?;
        self.emit(
            if request.status == DecisionStatus::Open {
                "decision.required"
            } else {
                "decision.created"
            },
            &format!("Decision recorded: {}", request.kind.as_str()),
            json!({ "id": request.id, "kind": request.kind.as_str(), "status": request.status.as_str() }),
        );
        Ok(request)
    }

    pub fn decisions(
        &self,
        outstanding_only: bool,
        limit: i64,
    ) -> Result<Vec<DecisionRequest>, IntelligenceError> {
        let mut decisions: Vec<DecisionRequest> = self.store.decisions(limit)?;
        if outstanding_only {
            decisions.retain(|item| item.status == DecisionStatus::Open);
        }
        Ok(decisions)
    }

    pub fn decision(&self, id: &str) -> Result<DecisionRequest, IntelligenceError> {
        self.store
            .decision(id)?
            .ok_or_else(|| IntelligenceError::NotFound(format!("decision {id}")))
    }

    pub fn resolve_decision(
        &self,
        id: &str,
        input: ResolveDecisionInput,
    ) -> Result<DecisionRequest, IntelligenceError> {
        let mut request = self.decision(id)?;
        if request.status != DecisionStatus::Open {
            return Err(IntelligenceError::InvalidState(format!(
                "decision is already {}",
                request.status.as_str()
            )));
        }
        let choice_id = input
            .choice_id
            .as_deref()
            .filter(|value| !value.trim().is_empty());
        let free_text = input
            .free_text
            .as_deref()
            .filter(|value| !value.trim().is_empty());
        if choice_id.is_none() && free_text.is_none() {
            return Err(IntelligenceError::Invalid(
                "select an option or provide a free-text answer".into(),
            ));
        }
        if let Some(choice) = choice_id {
            if !request.alternatives.iter().any(|item| item.id == choice) {
                return Err(IntelligenceError::Invalid(format!(
                    "unknown decision option: {choice}"
                )));
            }
        }
        let resolved_at = crate::types::now_utc();
        request.status = DecisionStatus::Resolved;
        request.resolved_at = Some(resolved_at);
        request.resolution = Some(DecisionResolution {
            choice_id: choice_id.map(str::to_string),
            free_text: free_text.map(str::to_string),
            decided_by: "user".into(),
            note: input.note,
            resolved_at,
        });
        self.store.save_decision(
            &request.id,
            request.status.as_str(),
            &request.created_at.to_rfc3339(),
            &request,
        )?;
        self.emit(
            "decision.resolved",
            "Decision resolved by user",
            json!({ "id": request.id, "choice_id": request.resolution.as_ref().and_then(|r| r.choice_id.clone()) }),
        );
        Ok(request)
    }

    // ----- Routing -----

    pub fn routing_preferences(&self) -> Result<RoutingPreferences, IntelligenceError> {
        Ok(self
            .store
            .setting("routing_preferences")?
            .unwrap_or_else(|| RoutingPreferences {
                default_model: self.config().default_model,
                preferred_models: self.config().preferred_models,
            }))
    }

    pub fn update_routing_preferences(
        &self,
        preferences: RoutingPreferences,
    ) -> Result<RoutingPreferences, IntelligenceError> {
        self.store
            .set_setting("routing_preferences", &preferences)?;
        {
            let mut config = self
                .config
                .write()
                .map_err(|_| IntelligenceError::LockPoisoned)?;
            config.default_model = preferences.default_model.clone();
            config.preferred_models = preferences.preferred_models.clone();
            self.store.set_setting("config", &*config)?;
        }
        self.emit(
            "intelligence.routing_preferences_updated",
            "Model routing preferences updated",
            json!({ "default_model": preferences.default_model }),
        );
        Ok(preferences)
    }

    pub fn routes(&self, limit: i64) -> Result<Vec<ModelRoute>, IntelligenceError> {
        self.store.routes(limit)
    }

    pub async fn select_model(
        &self,
        kind: RoutingTaskKind,
        required_context_tokens: u64,
        available_memory_mb: Option<u64>,
    ) -> Result<ModelRoute, IntelligenceError> {
        let models = self.provider.list_models().await?;
        let config = self.config();
        let selected = route(
            kind,
            &models,
            &self.routing_preferences()?,
            required_context_tokens.max(config.context_reserve_tokens),
            available_memory_mb,
            config.routing_enabled,
        );
        self.store
            .save_route(&selected.id, &selected.created_at.to_rfc3339(), &selected)?;
        self.emit(
            "intelligence.model_routed",
            &format!(
                "Model route selected: {}",
                selected
                    .selected_model
                    .clone()
                    .unwrap_or_else(|| "none".into())
            ),
            json!({
                "id": selected.id,
                "task_kind": selected.task_kind.as_str(),
                "selected_model": selected.selected_model,
                "fallback_used": selected.fallback_used,
                "warnings": selected.warnings
            }),
        );
        Ok(selected)
    }

    // ----- Context -----

    pub fn assemble_context(
        &self,
        request: ContextAssemblyRequest,
    ) -> Result<ContextAssembly, IntelligenceError> {
        let config = self.config();
        let mut bounded = request;
        bounded.budget_tokens = bounded
            .budget_tokens
            .min(config.context_budget_tokens)
            .max(256);
        let assembly = assemble(&bounded);
        self.store
            .save_context(&assembly.id, &assembly.created_at.to_rfc3339(), &assembly)?;
        self.emit(
            "intelligence.context_assembled",
            "Task context assembled",
            json!({
                "id": assembly.id,
                "estimated_tokens": assembly.estimated_tokens,
                "budget_tokens": assembly.budget_tokens,
                "included": assembly.included.len(),
                "omitted": assembly.omitted.len()
            }),
        );
        Ok(assembly)
    }

    // ----- Verification -----

    pub fn validate_plan(
        &self,
        request: PlanValidationRequest,
    ) -> Result<PlanAssessment, IntelligenceError> {
        let assessment = validate_plan(&request)?;
        if !assessment.valid {
            self.emit(
                "intelligence.plan_invalid",
                "Plan validation failed",
                json!({ "issues": assessment.issues, "missing_permissions": assessment.missing_permissions }),
            );
        }
        Ok(assessment)
    }

    pub fn verify(
        &self,
        task_id: Option<String>,
        stage: VerificationStage,
        evidence: VerificationEvidence,
        retry_count: u32,
    ) -> Result<VerificationRecord, IntelligenceError> {
        let config = self.config();
        let record = verify(
            task_id,
            stage,
            &evidence,
            retry_count,
            config.verification_retry_limit,
            config.verification_timeout_ms,
        );
        self.store.save_verification(
            &record.id,
            record.task_id.as_deref(),
            record.stage.as_str(),
            &record.created_at.to_rfc3339(),
            &record,
        )?;
        self.emit(
            "intelligence.verification_recorded",
            &record.summary,
            json!({
                "id": record.id,
                "task_id": record.task_id,
                "stage": record.stage.as_str(),
                "outcome": record.outcome.as_str(),
                "retry_recommended": record.retry_recommended
            }),
        );
        Ok(record)
    }

    pub fn verifications(
        &self,
        task_id: Option<String>,
        limit: i64,
    ) -> Result<Vec<VerificationRecord>, IntelligenceError> {
        match task_id {
            Some(id) => self.store.verifications_for_task(&id, limit),
            None => self.store.verifications(limit),
        }
    }

    // ----- Multi-agent orchestration -----

    fn active_delegations(&self) -> Result<Vec<Delegation>, IntelligenceError> {
        let all: Vec<Delegation> = self.store.delegations(500)?;
        Ok(all
            .into_iter()
            .filter(|item| !item.status.is_terminal())
            .collect())
    }

    fn delegated_depth(&self, id: &str) -> Result<Option<u32>, IntelligenceError> {
        Ok(self
            .store
            .delegation::<Delegation>(id)?
            .map(|item| item.depth))
    }

    pub async fn delegate(
        &self,
        request: DelegationRequest,
    ) -> Result<Delegation, IntelligenceError> {
        let role = request.role.trim().to_ascii_lowercase().replace(' ', "_");
        if !KNOWN_AGENT_ROLES.contains(&role.as_str()) {
            return Err(IntelligenceError::Invalid(format!(
                "unknown sub-agent role: {}; allowed roles: {}",
                role,
                KNOWN_AGENT_ROLES.join(", ")
            )));
        }
        if request.objective.trim().len() < 3 {
            return Err(IntelligenceError::Invalid(
                "delegation objective must be at least 3 characters".into(),
            ));
        }
        let scope = if request.scope.trim().is_empty() {
            "read-only analysis within the assigned task context".to_string()
        } else {
            request.scope.trim().to_string()
        };
        let config = self.config();
        if self.active_delegations()?.len() >= config.max_concurrent_agents {
            return Err(IntelligenceError::Limit(format!(
                "maximum of {} concurrent sub-agents is active",
                config.max_concurrent_agents
            )));
        }
        let parent_depth = match request.parent_delegation_id.as_deref() {
            Some(id) => self.delegated_depth(id)?,
            None => None,
        };
        let depth = parent_depth
            .map(|value| value.saturating_add(1))
            .unwrap_or(0);
        if depth > config.max_delegation_depth {
            return Err(IntelligenceError::Limit(format!(
                "delegation depth {depth} exceeds the configured maximum {}",
                config.max_delegation_depth
            )));
        }

        let allowed: HashSet<String> = self
            .allowed_permissions
            .read()
            .map_err(|_| IntelligenceError::LockPoisoned)?
            .iter()
            .cloned()
            .collect();
        let requested: HashSet<String> = request
            .requested_permissions
            .iter()
            .map(|item| item.to_ascii_lowercase())
            .collect();
        let denied: Vec<String> = requested.difference(&allowed).cloned().collect();
        if !denied.is_empty() {
            return Err(IntelligenceError::PermissionDenied(format!(
                "sub-agent cannot inherit unavailable permissions: {}",
                denied.join(", ")
            )));
        }
        let inherited: Vec<String> = if requested.is_empty() {
            let default_set: HashSet<String> = DEFAULT_DELEGATION_PERMISSIONS
                .iter()
                .map(|value| value.to_string())
                .collect();
            allowed.intersection(&default_set).cloned().collect()
        } else {
            requested.intersection(&allowed).cloned().collect()
        };

        let limits = DelegationLimits {
            max_concurrent: config.max_concurrent_agents,
            max_depth: config.max_delegation_depth,
            max_duration_ms: config.max_delegation_duration_ms,
            max_model_calls: config.max_model_calls_per_task,
        };
        let created_at = crate::types::now_utc();
        let mut delegation = Delegation {
            id: Uuid::new_v4().to_string(),
            role: role.clone(),
            objective: request.objective.trim().to_string(),
            scope,
            context_item_ids: request.context_item_ids,
            context: request.context.clone(),
            coordinator_task_id: request.coordinator_task_id,
            parent_delegation_id: request.parent_delegation_id,
            depth,
            status: DelegationStatus::Queued,
            assigned_task_id: None,
            inherited_permissions: inherited.clone(),
            limits: limits.clone(),
            created_at,
            started_at: Some(created_at),
            completed_at: None,
            result: None,
            error: None,
        };
        self.store.save_delegation(
            &delegation.id,
            delegation.status.as_str(),
            &delegation.created_at.to_rfc3339(),
            &delegation,
        )?;

        let launcher = self
            .launcher
            .as_ref()
            .ok_or_else(|| {
                IntelligenceError::InvalidState("delegation launcher is not configured".into())
            })?
            .clone();
        let launch = LaunchRequest {
            delegation_id: delegation.id.clone(),
            role: role.clone(),
            objective: delegation.objective.clone(),
            scope: delegation.scope.clone(),
            context: request.context,
            coordinator_task_id: delegation.coordinator_task_id.clone(),
            inherited_permissions: inherited,
            limits,
            suggested_model: config.default_model,
        };

        match launcher.launch(launch).await {
            Ok(task_id) => {
                delegation.assigned_task_id = Some(task_id.clone());
                delegation.status = DelegationStatus::Running;
            }
            Err(error) => {
                delegation.status = DelegationStatus::Failed;
                delegation.error = Some(error.clone());
                delegation.completed_at = Some(crate::types::now_utc());
            }
        }
        self.store.save_delegation(
            &delegation.id,
            delegation.status.as_str(),
            &delegation.created_at.to_rfc3339(),
            &delegation,
        )?;
        self.emit(
            if delegation.status == DelegationStatus::Failed {
                "delegation.failed"
            } else {
                "delegation.started"
            },
            &format!("Sub-agent {} {}", role, delegation.status.as_str()),
            json!({
                "id": delegation.id,
                "role": role,
                "status": delegation.status.as_str(),
                "task_id": delegation.assigned_task_id,
                "depth": delegation.depth
            }),
        );
        Ok(delegation)
    }

    pub fn delegations(&self, limit: i64) -> Result<Vec<Delegation>, IntelligenceError> {
        self.store.delegations(limit)
    }

    pub fn delegation(&self, id: &str) -> Result<Delegation, IntelligenceError> {
        self.store
            .delegation(id)?
            .ok_or_else(|| IntelligenceError::NotFound(format!("delegation {id}")))
    }

    pub async fn refresh_delegations(&self) -> Result<Vec<Delegation>, IntelligenceError> {
        let Some(launcher) = self.launcher.as_ref() else {
            return Ok(Vec::new());
        };
        let launcher = launcher.clone();
        let active = self.active_delegations()?;
        let config = self.config();
        let now = crate::types::now_utc();
        let mut updated = Vec::new();
        let mut completed_by_goal: HashMap<String, Vec<Delegation>> = HashMap::new();

        for mut delegation in active {
            let age_ms = now
                .signed_duration_since(delegation.created_at)
                .num_milliseconds()
                .max(0) as u64;
            if age_ms > config.max_delegation_duration_ms {
                delegation.status = DelegationStatus::Failed;
                delegation.error = Some("delegation execution time limit exceeded".into());
                delegation.completed_at = Some(now);
            } else if let Some(task_id) = delegation.assigned_task_id.clone() {
                match launcher.status(&task_id).await {
                    Ok(status) => {
                        let next = DelegationStatus::parse(&status.status);
                        if next != delegation.status {
                            delegation.status = next;
                        }
                        if delegation.status.is_terminal() {
                            delegation.completed_at = Some(now);
                            delegation.error = status.error;
                            delegation.result = status.summary.map(|summary| DelegationResult {
                                summary,
                                evidence: Vec::new(),
                                outcome: delegation.status.as_str().to_string(),
                            });
                        }
                    }
                    Err(error) => {
                        delegation.status = DelegationStatus::Failed;
                        delegation.error = Some(error);
                        delegation.completed_at = Some(now);
                    }
                }
            }
            self.store.save_delegation(
                &delegation.id,
                delegation.status.as_str(),
                &delegation.created_at.to_rfc3339(),
                &delegation,
            )?;
            self.emit(
                "delegation.updated",
                &format!(
                    "Sub-agent {} {}",
                    delegation.role,
                    delegation.status.as_str()
                ),
                json!({
                    "id": delegation.id,
                    "role": delegation.role,
                    "status": delegation.status.as_str(),
                    "task_id": delegation.assigned_task_id
                }),
            );
            if delegation.status == DelegationStatus::Completed {
                completed_by_goal
                    .entry(format!(
                        "{}|{}",
                        delegation.coordinator_task_id.clone().unwrap_or_default(),
                        delegation.objective
                    ))
                    .or_default()
                    .push(delegation.clone());
            }
            updated.push(delegation);
        }

        for (goal, results) in completed_by_goal {
            let outcomes: HashSet<&str> = results
                .iter()
                .filter_map(|item| item.result.as_ref())
                .map(|result| result.outcome.as_str())
                .collect();
            if outcomes.len() > 1 {
                self.emit(
                    "delegation.contradiction",
                    "Sub-agent results disagree",
                    json!({
                        "goal": goal,
                        "delegation_ids": results.iter().map(|item| item.id.clone()).collect::<Vec<_>>()
                    }),
                );
            }
        }
        Ok(updated)
    }

    // ----- Learning -----

    pub fn record_experience(
        &self,
        request: FeedbackRequest,
    ) -> Result<(ExperienceRecord, Option<MemoryCandidateProposal>), IntelligenceError> {
        if !self.config().learning_enabled {
            return Err(IntelligenceError::InvalidState(
                "local learning is disabled in intelligence settings".into(),
            ));
        }
        let subject = request.subject.trim().to_string();
        let lesson = request.lesson.trim().to_string();
        let outcome = request.outcome.trim().to_string();
        if subject.len() < 3 || lesson.len() < 3 {
            return Err(IntelligenceError::Invalid(
                "subject and lesson must each be at least 3 characters".into(),
            ));
        }
        let existing: Vec<ExperienceRecord> = self.store.experiences(500)?;
        let now = crate::types::now_utc();
        if let Some(mut record) = existing.into_iter().find(|item| {
            item.subject == subject && item.lesson == lesson && item.kind == request.kind
        }) {
            record.occurrences = record.occurrences.saturating_add(1);
            record.updated_at = now;
            record.outcome = outcome;
            record.source_reference = request.source_reference.clone();
            self.store.save_experience(
                &record.id,
                &record.subject,
                record.kind.as_str(),
                &record.created_at.to_rfc3339(),
                &record.updated_at.to_rfc3339(),
                record.occurrences as i64,
                &record,
            )?;
            let candidate = self.memory_candidate(&record, request.propose_memory);
            return Ok((record, candidate));
        }
        let record = ExperienceRecord {
            id: Uuid::new_v4().to_string(),
            kind: request.kind,
            subject,
            outcome,
            lesson,
            source_reference: request.source_reference,
            occurrences: 1,
            memory_pending_id: None,
            created_at: now,
            updated_at: now,
        };
        self.store.save_experience(
            &record.id,
            &record.subject,
            record.kind.as_str(),
            &record.created_at.to_rfc3339(),
            &record.updated_at.to_rfc3339(),
            record.occurrences as i64,
            &record,
        )?;
        let candidate = self.memory_candidate(&record, request.propose_memory);
        self.emit(
            "intelligence.experience_recorded",
            "Local experience recorded",
            json!({ "id": record.id, "kind": record.kind.as_str(), "occurrences": record.occurrences }),
        );
        Ok((record, candidate))
    }

    fn memory_candidate(
        &self,
        record: &ExperienceRecord,
        propose_memory: bool,
    ) -> Option<MemoryCandidateProposal> {
        if !propose_memory
            || !matches!(
                record.kind,
                ExperienceKind::UserPreference
                    | ExperienceKind::RepeatedCorrection
                    | ExperienceKind::ProjectConvention
                    | ExperienceKind::ProblemSolution
                    | ExperienceKind::SuccessfulApproach
            )
        {
            return None;
        }
        Some(MemoryCandidateProposal {
            content: format!("{}: {}", record.subject, record.lesson),
            category: "preferences".into(),
            tags: vec!["preference".into(), record.kind.as_str().to_string()],
            source: "user_feedback".into(),
            confidence: 0.6,
            sensitivity: "ordinary".into(),
            persistence: "persistent".into(),
        })
    }

    pub fn mark_memory_pending(
        &self,
        id: &str,
        pending_id: &str,
    ) -> Result<ExperienceRecord, IntelligenceError> {
        let existing: Vec<ExperienceRecord> = self.store.experiences(500)?;
        let mut record = existing
            .into_iter()
            .find(|item: &ExperienceRecord| item.id == id)
            .ok_or_else(|| IntelligenceError::NotFound(format!("experience {id}")))?;
        record.memory_pending_id = Some(pending_id.to_string());
        self.store.save_experience(
            &record.id,
            &record.subject,
            record.kind.as_str(),
            &record.created_at.to_rfc3339(),
            &record.updated_at.to_rfc3339(),
            record.occurrences as i64,
            &record,
        )?;
        Ok(record)
    }

    pub fn experiences(&self, limit: i64) -> Result<Vec<ExperienceRecord>, IntelligenceError> {
        self.store.experiences(limit)
    }
}
