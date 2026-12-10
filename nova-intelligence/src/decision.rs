use crate::types::{
    Alternative, DecisionEvaluation, DecisionInput, DecisionKind, Evidence, EvidenceKind,
};

/// Ordinal heuristic margins. These are documented decision rules, not
/// calibrated probabilities or confidence percentages.
pub const CLEAR_LEAD: i32 = 2;
pub const AMBIGUITY_MARGIN: i32 = 2;
pub const MIN_DECISION_SCORE: i32 = 3;

fn evidence_basis(alternative: &Alternative) -> Vec<String> {
    let verified = alternative
        .evidence
        .iter()
        .filter(|item| item.verified)
        .count();
    let assumptions = alternative
        .evidence
        .iter()
        .filter(|item| item.kind == EvidenceKind::Assumption)
        .count();
    let mut basis = Vec::new();
    basis.push(format!(
        "{} has {} verified evidence item(s) and {} explicit assumption(s)",
        alternative.id, verified, assumptions
    ));
    if !alternative.advantages.is_empty() {
        basis.push(format!(
            "{} advantages were recorded",
            alternative.advantages.len()
        ));
    }
    if !alternative.disadvantages.is_empty() {
        basis.push(format!(
            "{} disadvantages were recorded",
            alternative.disadvantages.len()
        ));
    }
    basis
}

pub fn evaluate(input: &DecisionInput) -> DecisionEvaluation {
    let mut warnings = Vec::new();
    let mut basis = Vec::new();

    if let Some(reason) = input
        .blocked_reason
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        return DecisionEvaluation {
            kind: DecisionKind::Blocked,
            selected_alternative_id: None,
            rationale: format!("Decision is blocked: {reason}"),
            basis: vec![reason.to_string()],
            warnings: vec![
                "No option may proceed until the blocking constraint is resolved.".into(),
            ],
        };
    }
    if input.permission_denied {
        return DecisionEvaluation {
            kind: DecisionKind::Blocked,
            selected_alternative_id: None,
            rationale: "Required permissions or approvals are unavailable.".into(),
            basis: vec![
                "Permission boundaries are authoritative for intelligence decisions.".into(),
            ],
            warnings: vec!["Intelligence cannot grant permissions or bypass approvals.".into()],
        };
    }
    if !input.missing_information.is_empty() {
        return DecisionEvaluation {
            kind: DecisionKind::NeedsInformation,
            selected_alternative_id: None,
            rationale: format!(
                "Important information is missing: {}",
                input.missing_information.join("; ")
            ),
            basis: input.missing_information.clone(),
            warnings: vec!["Missing knowledge was not treated as a preference ambiguity.".into()],
        };
    }
    if input.alternatives.is_empty() {
        return DecisionEvaluation {
            kind: DecisionKind::Unknown,
            selected_alternative_id: None,
            rationale: "There is no supported answer or viable alternative available.".into(),
            basis: vec!["No alternatives were supplied for evaluation.".into()],
            warnings: vec!["NOVA does not know the answer; no result was fabricated.".into()],
        };
    }

    let mut scored: Vec<(String, i32, &Alternative)> = input
        .alternatives
        .iter()
        .map(|alternative| {
            let mut clamped = alternative.clone();
            clamped.scores.clamp();
            (alternative.id.clone(), clamped.scores.total(), alternative)
        })
        .collect();
    for (_, _, alternative) in &scored {
        basis.extend(evidence_basis(alternative));
    }
    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let top_score = scored[0].1;
    let top_id = scored[0].0.clone();
    let near_top: Vec<&str> = scored
        .iter()
        .filter(|(_, score, _)| top_score - *score <= AMBIGUITY_MARGIN)
        .map(|(id, _, _)| id.as_str())
        .collect();

    let preferred: Vec<&str> = near_top
        .iter()
        .copied()
        .filter(|id| input.preferred_alternative_ids.iter().any(|p| p == id))
        .collect();

    if preferred.len() == 1 && !input.user_preferences.is_empty() {
        return DecisionEvaluation {
            kind: DecisionKind::Decided,
            selected_alternative_id: Some(preferred[0].to_string()),
            rationale: format!(
                "A recorded user preference resolves the otherwise close alternatives: {}",
                preferred[0]
            ),
            basis: {
                let mut values = input.user_preferences.clone();
                values.push(format!("Selected alternative: {}", preferred[0]));
                values
            },
            warnings,
        };
    }

    if near_top.len() > 1 && input.user_preferences.is_empty() {
        return DecisionEvaluation {
            kind: DecisionKind::NeedsUserChoice,
            selected_alternative_id: None,
            rationale: format!(
                "Meaningful alternatives remain close after heuristic evaluation: {}",
                near_top.join(", ")
            ),
            basis: near_top
                .iter()
                .map(|id| format!("{id} is within {AMBIGUITY_MARGIN} points of the leading option"))
                .collect(),
            warnings: vec![
                "The user's preference, not missing knowledge, determines the next step.".into(),
            ],
        };
    }

    let selected = scored
        .iter()
        .find(|(id, _, _)| id == &top_id)
        .expect("scored alternatives are non-empty");
    if selected.2.scores.permissions < 0 {
        warnings.push("The leading option has a negative permission fit score.".into());
        return DecisionEvaluation {
            kind: DecisionKind::Blocked,
            selected_alternative_id: None,
            rationale: format!(
                "The leading option {} cannot proceed within current permission boundaries.",
                selected.0
            ),
            basis: evidence_basis(selected.2),
            warnings,
        };
    }

    let verified_any = input
        .alternatives
        .iter()
        .any(|alternative| alternative.evidence.iter().any(|item| item.verified));
    if !verified_any && input.user_preferences.is_empty() {
        warnings.push(
            "No alternative has verified evidence; this remains a heuristic recommendation.".into(),
        );
    }

    if top_score < MIN_DECISION_SCORE {
        return DecisionEvaluation {
            kind: DecisionKind::Unknown,
            selected_alternative_id: None,
            rationale: format!(
                "The best alternative scored {top_score}, below the documented minimum of {MIN_DECISION_SCORE}."
            ),
            basis,
            warnings,
        };
    }

    // A single viable alternative has no runner-up; its margin is its own
    // documented score rather than an out-of-bounds comparison.
    let lead = scored
        .get(1)
        .map(|(_, score, _)| top_score - *score)
        .unwrap_or(top_score);
    if lead < CLEAR_LEAD && input.user_preferences.is_empty() {
        return DecisionEvaluation {
            kind: DecisionKind::NeedsUserChoice,
            selected_alternative_id: None,
            rationale: format!("The leading option does not have a clear {CLEAR_LEAD}-point lead."),
            basis,
            warnings,
        };
    }

    DecisionEvaluation {
        kind: DecisionKind::Decided,
        selected_alternative_id: Some(top_id.clone()),
        rationale: format!(
            "Selected {top_id} using ordinal factor scoring (score {top_score}, lead {lead}); this is a heuristic decision basis, not a calibrated probability."
        ),
        basis,
        warnings,
    }
}

pub fn make_evidence(kind: EvidenceKind, text: impl Into<String>) -> Evidence {
    Evidence::new(kind, text)
}
