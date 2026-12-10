use crate::errors::IntelligenceError;
use crate::types::{
    PlanAssessment, PlanValidationRequest, VerificationEvidence, VerificationOutcome,
    VerificationRecord, VerificationStage,
};
use nova_tasks::planner::{parse_plan, validate_plan as engine_validate_plan};
use nova_tasks::tools::{register_builtin_tools, ToolRegistry};
use uuid::Uuid;

pub fn validate_plan(request: &PlanValidationRequest) -> Result<PlanAssessment, IntelligenceError> {
    let tools = ToolRegistry::new();
    register_builtin_tools(&tools)?;
    let plan = match parse_plan(&request.plan_json) {
        Ok(plan) => plan,
        Err(error) => {
            return Ok(PlanAssessment {
                valid: false,
                issues: vec![error.to_string()],
                missing_permissions: Vec::new(),
                prerequisites: Vec::new(),
                warnings: vec!["No task was created from the invalid plan.".into()],
                step_count: 0,
            })
        }
    };
    let step_count = plan.steps.len();
    let issues = match engine_validate_plan(&plan, &tools) {
        Ok(()) => Vec::new(),
        Err(error) => vec![error.to_string()],
    };

    let available: std::collections::HashSet<&str> = request
        .available_permissions
        .iter()
        .map(String::as_str)
        .collect();
    let mut missing_permissions = Vec::new();
    for permission in &plan.required_permissions {
        if !available.contains(permission.as_str()) {
            missing_permissions.push(permission.as_str().to_string());
        }
    }
    for step in &plan.steps {
        for permission in &step.required_permissions {
            if !available.contains(permission.as_str())
                && !missing_permissions.contains(&permission.as_str().to_string())
            {
                missing_permissions.push(permission.as_str().to_string());
            }
        }
    }

    let mut prerequisites = Vec::new();
    if plan.steps.iter().any(|step| {
        tools
            .get(step.tool.as_deref().unwrap_or(""))
            .map(|tool| tool.approval_required)
            .unwrap_or(false)
    }) {
        prerequisites
            .push("One or more steps require exact user approval before execution.".into());
    }
    if !plan.expected_outcome.trim().is_empty() {
        prerequisites.push(format!(
            "Verify expected outcome after execution: {}",
            plan.expected_outcome
        ));
    }

    let warnings = if issues.is_empty() {
        vec!["Plan was checked against the same tool registry and validator used by the task engine.".into()]
    } else {
        vec!["Plan validation failed; no plan was accepted for execution.".into()]
    };
    let valid = issues.is_empty() && missing_permissions.is_empty();
    Ok(PlanAssessment {
        valid,
        issues,
        missing_permissions,
        prerequisites,
        warnings,
        step_count,
    })
}

fn normalized(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

pub fn verify(
    task_id: Option<String>,
    stage: VerificationStage,
    evidence: &VerificationEvidence,
    retry_count: u32,
    retry_limit: u32,
    timeout_ms: u64,
) -> VerificationRecord {
    let mut evidence_notes = Vec::new();
    let status = evidence.status.to_ascii_lowercase();
    let failed = evidence.errors.iter().any(|error| !error.trim().is_empty())
        || matches!(status.as_str(), "failed" | "cancelled" | "error");
    let attempts_exhausted = retry_count >= retry_limit;

    let outcome = if failed {
        VerificationOutcome::ActionFailed
    } else if stage == VerificationStage::Before {
        VerificationOutcome::ActionAttempted
    } else if stage == VerificationStage::After && !evidence.expected_outcome.trim().is_empty() {
        if !evidence.observed_outcome.trim().is_empty()
            && normalized(&evidence.expected_outcome) == normalized(&evidence.observed_outcome)
        {
            VerificationOutcome::ResultVerified
        } else {
            VerificationOutcome::ResultNotVerified
        }
    } else if stage == VerificationStage::After && evidence.expected_outcome.trim().is_empty() {
        VerificationOutcome::ResultNotVerified
    } else if evidence.results_count > 0 || status == "completed" {
        VerificationOutcome::ActionCompleted
    } else {
        VerificationOutcome::ActionAttempted
    };

    evidence_notes.push(format!(
        "reported status: {}",
        if status.is_empty() {
            "unknown"
        } else {
            &status
        }
    ));
    evidence_notes.push(format!(
        "steps: {}/{} complete; recorded tool results: {}",
        evidence.steps_completed, evidence.steps_total, evidence.results_count
    ));
    if !evidence.errors.is_empty() {
        evidence_notes.extend(evidence.errors.clone());
    }
    if !evidence.expected_outcome.trim().is_empty() {
        evidence_notes.push(format!("expected: {}", evidence.expected_outcome));
    }
    if !evidence.observed_outcome.trim().is_empty() {
        evidence_notes.push(format!("observed: {}", evidence.observed_outcome));
    } else if !evidence.expected_outcome.trim().is_empty() {
        evidence_notes.push("observed outcome was not reported".to_string());
    }
    evidence_notes.push(format!(
        "retries used: {retry_count} of permitted {retry_limit}; verification timeout {timeout_ms} ms"
    ));

    let retry_recommended = outcome == VerificationOutcome::ActionFailed
        && !attempts_exhausted
        && stage == VerificationStage::During;
    let summary = match outcome {
        VerificationOutcome::ResultVerified => {
            "Observed outcome matched the expected outcome.".to_string()
        }
        VerificationOutcome::ResultNotVerified => {
            "Action completed, but the requested outcome was not verified.".to_string()
        }
        VerificationOutcome::ActionFailed => {
            "Action failed; failure evidence was recorded.".to_string()
        }
        VerificationOutcome::ActionCompleted => {
            "Action completed; outcome has not yet been independently verified.".to_string()
        }
        VerificationOutcome::ActionAttempted => {
            "Action was attempted; success was not established.".to_string()
        }
    };

    VerificationRecord {
        id: Uuid::new_v4().to_string(),
        task_id,
        stage,
        outcome,
        summary,
        evidence: evidence_notes,
        retry_recommended,
        limits_exhausted: attempts_exhausted,
        created_at: crate::types::now_utc(),
    }
}
