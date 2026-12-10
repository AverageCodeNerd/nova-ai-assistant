use crate::types::{ModelRoute, RouteCandidate, RoutingPreferences, RoutingTaskKind};
use nova_models::ModelInfo;
use std::collections::HashSet;
use uuid::Uuid;

fn context_window(model: &ModelInfo) -> (u64, bool) {
    if let Some(length) = model
        .details
        .as_ref()
        .and_then(|details| details.context_length)
        .filter(|value| *value > 0)
    {
        return (length, true);
    }
    let known_long = model.capabilities.iter().any(|capability| {
        matches!(
            capability.to_ascii_lowercase().as_str(),
            "long_context" | "long-context"
        )
    });
    (if known_long { 32_768 } else { 4_096 }, false)
}

fn parameter_billions(model: &ModelInfo) -> Option<f64> {
    let raw = model
        .details
        .as_ref()
        .and_then(|details| details.parameter_size.as_deref())
        .map(str::to_ascii_lowercase)
        .or_else(|| Some(model.name.to_ascii_lowercase()))?;
    let bytes = raw.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() && bytes[index] != b'.' {
            index += 1;
            continue;
        }
        let mut end = index;
        while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
            end += 1;
        }
        if let Ok(value) = raw[index..end].parse::<f64>() {
            let suffix = raw[end..].trim_start();
            if suffix.starts_with('b') {
                return Some(value);
            }
            if suffix.starts_with('m') {
                return Some(value / 1_000.0);
            }
        }
        index = end.max(index + 1);
    }
    None
}

fn has_any(text: &str, needles: &[&str]) -> bool {
    let lower = text.to_ascii_lowercase();
    needles.iter().any(|needle| lower.contains(needle))
}

fn kind_score(model: &ModelInfo, kind: RoutingTaskKind) -> (i32, &'static str) {
    let family = model
        .details
        .as_ref()
        .and_then(|details| details.family.as_deref())
        .unwrap_or("");
    let identity = format!("{} {} {}", model.name, family, model.capabilities.join(" "));
    let size = parameter_billions(model);
    let small = size.map(|value| value <= 9.0).unwrap_or(false);
    let large = size.map(|value| value >= 20.0).unwrap_or(false);

    match kind {
        RoutingTaskKind::Programming => {
            if has_any(&identity, &["code", "coder", "devstral", "programming"]) {
                (6, "model advertises coding-oriented metadata")
            } else if has_any(&identity, &["instruct", "reason", "general"]) {
                (2, "general instruction model can perform programming work")
            } else {
                (0, "no programming-specific signal in installed metadata")
            }
        }
        RoutingTaskKind::GeneralReasoning => {
            if has_any(&identity, &["reason", "think", "instruct", "general"]) {
                (5, "model advertises reasoning or instruction following")
            } else {
                (1, "installed model is a general fallback")
            }
        }
        RoutingTaskKind::Summarization => {
            if has_any(&identity, &["summar", "instruct"]) {
                (5, "model advertises summarization or instruction following")
            } else if small {
                (3, "smaller model is efficient for extractive work")
            } else {
                (0, "no summarization-specific signal")
            }
        }
        RoutingTaskKind::ComplexPlanning => {
            if has_any(&identity, &["reason", "think", "r1", "plan"]) && large {
                (7, "large reasoning-oriented model suits complex planning")
            } else if has_any(&identity, &["reason", "think", "plan"]) {
                (5, "reasoning-oriented model suits complex planning")
            } else if large {
                (
                    2,
                    "large model may help, but reasoning capability is unverified",
                )
            } else {
                (0, "no complex-planning signal in installed metadata")
            }
        }
        RoutingTaskKind::Classification => {
            if small || has_any(&identity, &["fast", "mini", "nano", "flash"]) {
                (6, "small/fast model suits lightweight classification")
            } else if has_any(&identity, &["instruct"]) {
                (
                    2,
                    "instruction model can classify but is not optimized for it",
                )
            } else {
                (0, "no lightweight classification signal")
            }
        }
        RoutingTaskKind::Unknown => (
            2,
            "task type is unknown; using conservative general-purpose selection",
        ),
    }
}

fn memory_score(size: Option<f64>, available_memory_mb: Option<u64>) -> (i32, Option<String>) {
    let Some(memory_mb) = available_memory_mb else {
        return (0, None);
    };
    let Some(billions) = size else {
        return (
            -1,
            Some("model parameter size is unknown; memory fit could not be verified".into()),
        );
    };
    let estimated_mb = billions * 2_000.0;
    if estimated_mb <= memory_mb as f64 {
        (1, None)
    } else {
        (
            -5,
            Some(format!(
                "estimated {:.0} MB footprint exceeds the reported {memory_mb} MB budget",
                estimated_mb
            )),
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub fn route(
    task_kind: RoutingTaskKind,
    models: &[ModelInfo],
    preferences: &RoutingPreferences,
    required_context_tokens: u64,
    available_memory_mb: Option<u64>,
    routing_enabled: bool,
) -> ModelRoute {
    let mut warnings = Vec::new();
    let mut candidates = Vec::new();
    let mut preferred_installed = false;

    if !routing_enabled {
        warnings.push(
            "intelligent routing is disabled; only explicit/default selection applies".into(),
        );
    }

    let preferred = preferences
        .preferred_models
        .get(task_kind.as_str())
        .filter(|value| !value.trim().is_empty())
        .map(String::as_str);
    let default = preferences
        .default_model
        .as_deref()
        .filter(|value| !value.trim().is_empty());

    let installed: HashSet<&str> = models.iter().map(|model| model.name.as_str()).collect();
    if let Some(name) = preferred {
        if installed.contains(name) {
            preferred_installed = true;
        } else {
            warnings.push(format!(
                "preferred model {name} is not installed; no download was attempted"
            ));
        }
    }
    if let Some(name) = default {
        if !installed.contains(name) {
            warnings.push(format!(
                "default model {name} is not installed; no download was attempted"
            ));
        }
    }

    for model in models {
        let (window, known_window) = context_window(model);
        let mut model_warnings = Vec::new();
        if !known_window {
            model_warnings
                .push("context window was not reported; using a conservative estimate".into());
        }
        if required_context_tokens > window {
            model_warnings.push(format!(
                "required {required_context_tokens} tokens exceeds the estimated {window}-token window"
            ));
        }
        let (kind_points, kind_reason) = kind_score(model, task_kind);
        let (memory_points, memory_warning) =
            memory_score(parameter_billions(model), available_memory_mb);
        if let Some(warning) = memory_warning {
            model_warnings.push(warning);
        }
        let mut score = kind_points + memory_points;
        let mut reason = kind_reason.to_string();
        if preferred == Some(model.name.as_str()) {
            score += 8;
            reason.push_str("; user preference for this task type");
        }
        if default == Some(model.name.as_str()) {
            score += 4;
            reason.push_str("; user default model preference");
        }
        if required_context_tokens <= window {
            score += 2;
        } else {
            score -= 6;
        }
        if !routing_enabled {
            score =
                if default == Some(model.name.as_str()) || preferred == Some(model.name.as_str()) {
                    10
                } else {
                    0
                };
        }
        candidates.push(RouteCandidate {
            name: model.name.clone(),
            score,
            reason,
            context_window_estimate: window,
            warnings: model_warnings,
        });
    }

    candidates.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));

    let selected = if routing_enabled {
        if let Some(name) = preferred.filter(|_| preferred_installed) {
            Some(name.to_string())
        } else {
            candidates.first().map(|candidate| candidate.name.clone())
        }
    } else {
        preferred
            .filter(|_| preferred_installed)
            .map(str::to_string)
            .or_else(|| {
                default
                    .filter(|name| installed.contains(name))
                    .map(str::to_string)
            })
    };

    // A fallback is only meaningful when a requested model was unavailable.
    // Selecting a different model because of local heuristic ranking is not a
    // fallback from an installed preference.
    let preferred_unavailable = preferred.is_some() && !preferred_installed;
    let default_unavailable = default
        .map(|name| !installed.contains(name))
        .unwrap_or(false);
    let fallback_used = match selected.as_deref() {
        Some(name) => {
            (preferred_unavailable && Some(name) != preferred)
                || (preferred.is_none() && default_unavailable && Some(name) != default)
        }
        None => false,
    };

    let reason = if let Some(name) = selected.as_deref() {
        let candidate = candidates.iter().find(|candidate| candidate.name == name);
        match candidate {
            Some(candidate) => format!(
                "Selected {name}: {} (heuristic score {}, not a measured quality score)",
                candidate.reason, candidate.score
            ),
            None => format!("Selected {name} from explicit user preference"),
        }
    } else {
        "No installed local model is available; the task was not marked complete.".into()
    };
    if selected.is_none() {
        warnings.push("Ollama is unavailable or no local models are installed.".into());
    }

    ModelRoute {
        id: Uuid::new_v4().to_string(),
        task_kind,
        selected_model: selected,
        reason,
        candidates,
        warnings,
        fallback_used,
        requested_context_tokens: required_context_tokens,
        available_memory_mb,
        created_at: crate::types::now_utc(),
    }
}
