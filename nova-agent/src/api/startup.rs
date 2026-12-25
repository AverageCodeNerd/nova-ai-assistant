//! Startup readiness checklist for the desktop launch screen.
//!
//! One call reports whether everything NOVA needs is working: the engine,
//! its data folders, the local model provider and installed models. Each item
//! carries a plain-language hint so the UI can tell the user how to fix it.
//!
//! nova-server does not map this route, so it stays denied for remote clients
//! (it reports local folder paths). Desktop reaches it through in-process
//! dispatch.

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::{extract::Query, extract::State, http::HeaderMap, http::StatusCode, Json};
use serde::{Deserialize, Serialize};

use crate::api::status::authorized;
use crate::api::AppState;

const PROVIDER_TIMEOUT: Duration = Duration::from_secs(5);

/// Facts the engine knows at start-up that the checklist needs later.
#[derive(Debug, Clone, Default)]
pub struct StartupInfo {
    /// Labelled data folders the engine created and uses.
    pub data_dirs: Vec<(String, PathBuf)>,
    /// `tasks.default_model` from config, if one is set.
    pub default_model: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Ok,
    Warning,
    Error,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StartupCheck {
    pub id: &'static str,
    pub label: &'static str,
    pub status: CheckStatus,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StartupReport {
    pub overall: CheckStatus,
    pub checks: Vec<StartupCheck>,
}

impl StartupReport {
    pub fn from_checks(checks: Vec<StartupCheck>) -> Self {
        let overall = checks
            .iter()
            .map(|check| check.status)
            .max()
            .unwrap_or(CheckStatus::Ok);
        Self { overall, checks }
    }
}

#[derive(Deserialize, Default)]
pub struct StartupQuery {
    pub token: Option<String>,
}

pub async fn checks(
    State(state): State<AppState>,
    Query(query): Query<StartupQuery>,
    headers: HeaderMap,
) -> Result<Json<StartupReport>, StatusCode> {
    if !authorized(&state, &headers, query.token.as_deref()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let mut checks = vec![StartupCheck {
        id: "engine",
        label: "NOVA engine",
        status: CheckStatus::Ok,
        detail: format!("Running (version {})", state.version),
        hint: None,
    }];

    let dirs = state.startup.data_dirs.clone();
    let storage = tokio::task::spawn_blocking(move || storage_check(&dirs))
        .await
        .unwrap_or_else(|error| StartupCheck {
            id: "storage",
            label: "Data folders",
            status: CheckStatus::Error,
            detail: format!("Storage check crashed: {error}"),
            hint: None,
        });
    checks.push(storage);

    let provider = tokio::time::timeout(PROVIDER_TIMEOUT, state.models.status()).await;
    let provider_ok = matches!(&provider, Ok(status) if status.available);
    checks.push(match provider {
        Ok(status) if status.available => StartupCheck {
            id: "ollama",
            label: "Ollama",
            status: CheckStatus::Ok,
            detail: format!("Reachable at {}", status.base_url),
            hint: None,
        },
        Ok(status) => StartupCheck {
            id: "ollama",
            label: "Ollama",
            status: CheckStatus::Error,
            detail: match status.error {
                Some(error) => format!("Not reachable at {}: {error}", status.base_url),
                None => format!("Not reachable at {}", status.base_url),
            },
            hint: Some(
                "Start Ollama (for example `systemctl start ollama` or `ollama serve`), then retry."
                    .to_string(),
            ),
        },
        Err(_) => StartupCheck {
            id: "ollama",
            label: "Ollama",
            status: CheckStatus::Error,
            detail: format!(
                "No answer within {} seconds",
                PROVIDER_TIMEOUT.as_secs()
            ),
            hint: Some("Check that Ollama is running and not stuck, then retry.".to_string()),
        },
    });

    if provider_ok {
        let models = tokio::time::timeout(PROVIDER_TIMEOUT, state.models.list_models()).await;
        let names = match models {
            Ok(Ok(models)) => Ok(models.into_iter().map(|model| model.name).collect()),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Err("timed out".to_string()),
        };
        checks.push(models_check(names, state.startup.default_model.as_deref()));
    } else {
        checks.push(StartupCheck {
            id: "models",
            label: "AI models",
            status: CheckStatus::Warning,
            detail: "Skipped until Ollama is reachable".to_string(),
            hint: None,
        });
    }

    // Optional cloud providers: reported from saved settings only. Startup
    // never contacts a cloud provider.
    if let Some(store) = state.models.providers.as_ref() {
        let consent = state
            .privacy
            .can(nova_privacy::CLOUD_MODELS)
            .unwrap_or(false);
        let providers: Vec<(String, bool, bool)> = store
            .list()
            .into_iter()
            .map(|view| (view.label, view.enabled, view.ready))
            .collect();
        if let Some(check) = cloud_check(consent, &providers) {
            checks.push(check);
        }
    }

    Ok(Json(StartupReport::from_checks(checks)))
}

/// Summarise cloud providers from `(label, enabled, ready)`. Returns `None`
/// when none is turned on, so the checklist is unchanged for local-only use.
pub fn cloud_check(consent: bool, providers: &[(String, bool, bool)]) -> Option<StartupCheck> {
    let enabled: Vec<&(String, bool, bool)> = providers.iter().filter(|p| p.1).collect();
    if enabled.is_empty() {
        return None;
    }
    let names = |list: &[&(String, bool, bool)]| {
        list.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join(", ")
    };
    if !consent {
        return Some(StartupCheck {
            id: "cloud",
            label: "Cloud providers",
            status: CheckStatus::Ok,
            detail: format!(
                "Set up ({}) but not used: \"Cloud AI providers\" is off in Privacy",
                names(&enabled)
            ),
            hint: None,
        });
    }
    let missing: Vec<&(String, bool, bool)> = enabled.iter().copied().filter(|p| !p.2).collect();
    if !missing.is_empty() {
        return Some(StartupCheck {
            id: "cloud",
            label: "Cloud providers",
            status: CheckStatus::Warning,
            detail: format!("Missing API key: {}", names(&missing)),
            hint: Some("Add the key in Settings → Cloud providers, or turn that provider off.".to_string()),
        });
    }
    Some(StartupCheck {
        id: "cloud",
        label: "Cloud providers",
        status: CheckStatus::Ok,
        detail: format!("On: {} (not contacted at startup)", names(&enabled)),
        hint: None,
    })
}

/// Prove each data folder exists and accepts writes, using a probe file that
/// is removed immediately.
pub fn storage_check(dirs: &[(String, PathBuf)]) -> StartupCheck {
    let mut failures = Vec::new();
    for (label, dir) in dirs {
        if let Err(error) = probe_writable(dir) {
            failures.push(format!("{label} ({}): {error}", dir.display()));
        }
    }
    if failures.is_empty() {
        StartupCheck {
            id: "storage",
            label: "Data folders",
            status: CheckStatus::Ok,
            detail: format!("{} folders readable and writable", dirs.len()),
            hint: None,
        }
    } else {
        StartupCheck {
            id: "storage",
            label: "Data folders",
            status: CheckStatus::Error,
            detail: failures.join("; "),
            hint: Some("Check disk space and that these folders belong to your user.".to_string()),
        }
    }
}

fn probe_writable(dir: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let metadata = std::fs::metadata(dir)?;
    if !metadata.is_dir() {
        return Err(std::io::Error::other("not a directory"));
    }
    let probe = dir.join(format!(".nova-write-probe-{}", uuid::Uuid::new_v4()));
    let result = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .and_then(|mut file| file.write_all(b"ok"));
    let _ = std::fs::remove_file(&probe);
    result
}

/// Judge installed models: none is an error; a configured default that is
/// not installed is a warning (chat still works with another model).
pub fn models_check(names: Result<Vec<String>, String>, default_model: Option<&str>) -> StartupCheck {
    let names = match names {
        Ok(names) => names,
        Err(error) => {
            return StartupCheck {
                id: "models",
                label: "AI models",
                status: CheckStatus::Warning,
                detail: format!("Could not list models: {error}"),
                hint: None,
            }
        }
    };
    if names.is_empty() {
        return StartupCheck {
            id: "models",
            label: "AI models",
            status: CheckStatus::Error,
            detail: "No models are installed in Ollama".to_string(),
            hint: Some("Continue, then open Models to download one that fits this computer.".to_string()),
        };
    }
    let count = names.len();
    let summary = if count == 1 {
        format!("1 model installed ({})", names[0])
    } else {
        format!("{count} models installed")
    };
    match default_model {
        Some(default) if !names.iter().any(|name| name == default) => StartupCheck {
            id: "models",
            label: "AI models",
            status: CheckStatus::Warning,
            detail: format!("{summary}; configured default `{default}` is not installed"),
            hint: Some(format!(
                "Run `ollama pull {default}` or change tasks.default_model in nova-agent.toml."
            )),
        },
        _ => StartupCheck {
            id: "models",
            label: "AI models",
            status: CheckStatus::Ok,
            detail: summary,
            hint: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overall_is_the_worst_status() {
        let check = |status| StartupCheck {
            id: "x",
            label: "x",
            status,
            detail: String::new(),
            hint: None,
        };
        assert_eq!(StartupReport::from_checks(vec![]).overall, CheckStatus::Ok);
        assert_eq!(
            StartupReport::from_checks(vec![check(CheckStatus::Ok), check(CheckStatus::Warning)])
                .overall,
            CheckStatus::Warning
        );
        assert_eq!(
            StartupReport::from_checks(vec![check(CheckStatus::Error), check(CheckStatus::Warning)])
                .overall,
            CheckStatus::Error
        );
    }

    #[test]
    fn cloud_check_cases() {
        let p = |label: &str, enabled, ready| (label.to_string(), enabled, ready);
        assert!(cloud_check(true, &[]).is_none());
        assert!(cloud_check(true, &[p("Anthropic", false, true)]).is_none());
        let off = cloud_check(false, &[p("Anthropic", true, true)]).unwrap();
        assert_eq!(off.status, CheckStatus::Ok);
        assert!(off.detail.contains("off in Privacy"));
        let missing = cloud_check(true, &[p("Anthropic", true, true), p("OpenAI", true, false)]).unwrap();
        assert_eq!(missing.status, CheckStatus::Warning);
        assert!(missing.detail.contains("OpenAI") && !missing.detail.contains("Anthropic"));
        let on = cloud_check(true, &[p("Anthropic", true, true)]).unwrap();
        assert_eq!(on.status, CheckStatus::Ok);
        assert!(on.detail.starts_with("On: Anthropic"));
    }

    #[test]
    fn models_check_cases() {
        assert_eq!(models_check(Ok(vec![]), None).status, CheckStatus::Error);
        assert_eq!(
            models_check(Ok(vec!["a".into()]), None).status,
            CheckStatus::Ok
        );
        assert_eq!(
            models_check(Ok(vec!["a".into()]), Some("a")).status,
            CheckStatus::Ok
        );
        let missing = models_check(Ok(vec!["a".into()]), Some("b"));
        assert_eq!(missing.status, CheckStatus::Warning);
        assert!(missing.hint.unwrap().contains("ollama pull b"));
        assert_eq!(
            models_check(Err("boom".into()), None).status,
            CheckStatus::Warning
        );
    }

    #[test]
    fn storage_check_detects_missing_folder_and_leaves_no_probe() {
        let root = std::env::temp_dir().join(format!("nova-startup-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let ok = storage_check(&[("memory".to_string(), root.clone())]);
        assert_eq!(ok.status, CheckStatus::Ok);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "probe file left behind");

        let missing = storage_check(&[("tasks".to_string(), root.join("absent"))]);
        assert_eq!(missing.status, CheckStatus::Error);
        assert!(missing.detail.contains("tasks"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
