//! Settings and API keys for optional cloud model providers.
//!
//! See docs/design/cloud-providers.md. Two owner-only files live in the
//! providers data directory:
//!
//! - `providers.toml`: non-secret settings (enabled, label, base URL, ...).
//! - `provider-keys.toml`: API keys only.
//!
//! Keys are write-only: they are never returned by `list`/`get`, never logged,
//! and `ProviderView` only carries a short hint such as `…a1b2`.

use nova_models::model_id::{custom_slug, is_cloud_provider_id, ANTHROPIC, OPENAI, OPENROUTER};
use nova_models::{AnthropicProvider, ApiKey, ModelProvider, OpenAiProvider};
use nova_platform::fs::{ensure_private_dir, read_private_file, write_private_file};
use nova_platform::outbound::{is_loopback_url_str, validate_api_base_url};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const SETTINGS_FILE: &str = "providers.toml";
pub const KEYS_FILE: &str = "provider-keys.toml";
const MAX_LABEL_CHARS: usize = 60;
const MAX_TOKENS_LIMIT: u32 = 200_000;
const MAX_CUSTOM_PROVIDERS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Anthropic,
    Openai,
    Openrouter,
    OpenaiCompatible,
}

/// Non-secret settings of one provider, as stored in `providers.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderSettings {
    pub id: String,
    pub kind: ProviderKind,
    pub label: String,
    #[serde(default)]
    pub enabled: bool,
    /// Only for OpenAI-compatible services; built-ins use fixed addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Anthropic requires a reply length limit; `None` uses the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
}

/// What the API shows about a provider. Never contains the key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProviderView {
    pub id: String,
    pub kind: ProviderKind,
    pub label: String,
    pub enabled: bool,
    pub built_in: bool,
    pub base_url: String,
    pub max_tokens: Option<u32>,
    pub key_set: bool,
    pub key_hint: Option<String>,
    /// False when a key is required but missing.
    pub ready: bool,
}

/// A change requested through the API. `None` leaves a field unchanged.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ProviderUpdate {
    pub enabled: Option<bool>,
    pub label: Option<String>,
    pub base_url: Option<String>,
    pub max_tokens: Option<u32>,
    /// Write-only. Never echoed back.
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderStoreError {
    /// The request is not valid (bad id, URL, label, missing key, ...).
    Invalid(String),
    NotFound(String),
    /// Reading or writing the private files failed.
    Storage(String),
}

impl fmt::Display for ProviderStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(m) => write!(f, "{m}"),
            Self::NotFound(id) => write!(f, "provider '{id}' not found"),
            Self::Storage(m) => write!(f, "provider storage error: {m}"),
        }
    }
}

impl std::error::Error for ProviderStoreError {}

#[derive(Default, Serialize, Deserialize)]
struct SettingsFile {
    #[serde(default)]
    providers: Vec<ProviderSettings>,
}

#[derive(Default, Serialize, Deserialize)]
struct KeysFile {
    #[serde(default)]
    keys: BTreeMap<String, String>,
}

struct Inner {
    settings: BTreeMap<String, ProviderSettings>,
    keys: BTreeMap<String, ApiKey>,
}

pub struct ProviderStore {
    dir: PathBuf,
    inner: Mutex<Inner>,
}

impl fmt::Debug for ProviderStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderStore")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

fn built_in(id: &str) -> Option<ProviderSettings> {
    let (kind, label) = match id {
        ANTHROPIC => (ProviderKind::Anthropic, "Anthropic (Claude)"),
        OPENAI => (ProviderKind::Openai, "OpenAI (ChatGPT)"),
        OPENROUTER => (ProviderKind::Openrouter, "OpenRouter"),
        _ => return None,
    };
    Some(ProviderSettings {
        id: id.to_string(),
        kind,
        label: label.to_string(),
        enabled: false,
        base_url: None,
        max_tokens: None,
    })
}

fn fixed_base_url(kind: ProviderKind) -> Option<&'static str> {
    match kind {
        ProviderKind::Anthropic => Some(nova_models::anthropic::ANTHROPIC_BASE_URL),
        ProviderKind::Openai => Some(nova_models::openai::OPENAI_BASE_URL),
        ProviderKind::Openrouter => Some(nova_models::openai::OPENROUTER_BASE_URL),
        ProviderKind::OpenaiCompatible => None,
    }
}

/// A key is optional only for an OpenAI-compatible server on this computer.
fn key_required(settings: &ProviderSettings) -> bool {
    match settings.kind {
        ProviderKind::OpenaiCompatible => !settings
            .base_url
            .as_deref()
            .is_some_and(is_loopback_url_str),
        _ => true,
    }
}

fn validate_label(label: &str) -> Result<String, ProviderStoreError> {
    let label = label.trim();
    if label.is_empty() || label.chars().count() > MAX_LABEL_CHARS {
        return Err(ProviderStoreError::Invalid(format!(
            "name must be 1–{MAX_LABEL_CHARS} characters"
        )));
    }
    if label.chars().any(char::is_control) {
        return Err(ProviderStoreError::Invalid(
            "name must not contain control characters".into(),
        ));
    }
    Ok(label.to_string())
}

fn invalid(error: impl fmt::Display) -> ProviderStoreError {
    ProviderStoreError::Invalid(error.to_string())
}

fn storage(error: impl fmt::Display) -> ProviderStoreError {
    ProviderStoreError::Storage(error.to_string())
}

impl ProviderStore {
    /// Open the store, creating the private directory if needed. Existing
    /// files must be owner-only; an unsafe or malformed file is an error, not
    /// a reason to start without it.
    pub fn open(dir: &Path) -> Result<Self, ProviderStoreError> {
        ensure_private_dir(dir).map_err(storage)?;
        let settings_file: SettingsFile = read_toml(&dir.join(SETTINGS_FILE))?;
        let keys_file: KeysFile = read_toml(&dir.join(KEYS_FILE))?;

        let mut settings = BTreeMap::new();
        for id in [ANTHROPIC, OPENAI, OPENROUTER] {
            settings.insert(id.to_string(), built_in(id).expect("built-in"));
        }
        for stored in settings_file.providers {
            match built_in(&stored.id) {
                // Built-ins keep their fixed kind, label and address.
                Some(mut fixed) => {
                    fixed.enabled = stored.enabled;
                    fixed.max_tokens = stored.max_tokens;
                    settings.insert(fixed.id.clone(), fixed);
                }
                None if custom_slug(&stored.id).is_some()
                    && stored.kind == ProviderKind::OpenaiCompatible =>
                {
                    let base_url = stored
                        .base_url
                        .as_deref()
                        .ok_or_else(|| invalid(format!("provider '{}' has no address", stored.id)))
                        .and_then(|u| validate_api_base_url(u).map_err(invalid))?;
                    let label = validate_label(&stored.label)?;
                    settings.insert(
                        stored.id.clone(),
                        ProviderSettings {
                            base_url: Some(base_url),
                            label,
                            ..stored
                        },
                    );
                }
                None => {
                    return Err(invalid(format!(
                        "unknown provider '{}' in {SETTINGS_FILE}",
                        stored.id
                    )))
                }
            }
        }

        let mut keys = BTreeMap::new();
        for (id, key) in keys_file.keys {
            if settings.contains_key(&id) {
                let key = ApiKey::new(key)
                    .map_err(|_| invalid(format!("stored key for '{id}' is not valid")))?;
                keys.insert(id, key);
            }
        }

        Ok(Self {
            dir: dir.to_path_buf(),
            inner: Mutex::new(Inner { settings, keys }),
        })
    }

    pub fn directory(&self) -> &Path {
        &self.dir
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn list(&self) -> Vec<ProviderView> {
        let inner = self.lock();
        inner
            .settings
            .values()
            .map(|s| view(s, inner.keys.get(&s.id)))
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<ProviderView> {
        let inner = self.lock();
        inner.settings.get(id).map(|s| view(s, inner.keys.get(id)))
    }

    /// Create (custom providers only) or change a provider.
    pub fn update(
        &self,
        id: &str,
        update: ProviderUpdate,
    ) -> Result<ProviderView, ProviderStoreError> {
        if !is_cloud_provider_id(id) {
            return Err(invalid(
                "provider id must be 'anthropic', 'openai', 'openrouter', or 'custom:<name>' \
                 (lowercase letters, digits, '-')",
            ));
        }
        let mut inner = self.lock();
        let custom_count = inner
            .settings
            .values()
            .filter(|s| s.kind == ProviderKind::OpenaiCompatible)
            .count();
        let existing = inner.settings.get(id).cloned();
        let mut settings = match existing {
            Some(s) => s,
            None => {
                if custom_count >= MAX_CUSTOM_PROVIDERS {
                    return Err(invalid(format!(
                        "at most {MAX_CUSTOM_PROVIDERS} custom services are supported"
                    )));
                }
                ProviderSettings {
                    id: id.to_string(),
                    kind: ProviderKind::OpenaiCompatible,
                    label: custom_slug(id).unwrap_or(id).to_string(),
                    enabled: false,
                    base_url: None,
                    max_tokens: None,
                }
            }
        };
        let custom = settings.kind == ProviderKind::OpenaiCompatible;

        if let Some(label) = &update.label {
            if !custom {
                return Err(invalid("the name of a built-in provider cannot be changed"));
            }
            settings.label = validate_label(label)?;
        }
        if let Some(base_url) = &update.base_url {
            if !custom {
                return Err(invalid(
                    "the address of a built-in provider cannot be changed",
                ));
            }
            settings.base_url = Some(validate_api_base_url(base_url).map_err(invalid)?);
        }
        if custom && settings.base_url.is_none() {
            return Err(invalid("a custom service needs an address (base_url)"));
        }
        if let Some(max_tokens) = update.max_tokens {
            if max_tokens == 0 || max_tokens > MAX_TOKENS_LIMIT {
                return Err(invalid(format!(
                    "max_tokens must be between 1 and {MAX_TOKENS_LIMIT}"
                )));
            }
            settings.max_tokens = Some(max_tokens);
        }
        let new_key = match &update.api_key {
            Some(key) => Some(ApiKey::new(key.as_str()).map_err(invalid)?),
            None => None,
        };
        if let Some(enabled) = update.enabled {
            settings.enabled = enabled;
        }

        let key = new_key.clone().or_else(|| inner.keys.get(id).cloned());
        if settings.enabled && key.is_none() && key_required(&settings) {
            return Err(invalid("add an API key before turning this provider on"));
        }
        // Make sure the configuration actually produces a working client.
        build_provider(&settings, key.clone()).map_err(invalid)?;

        let mut next_settings = inner.settings.clone();
        next_settings.insert(id.to_string(), settings.clone());
        let mut next_keys = inner.keys.clone();
        if let Some(key) = new_key {
            next_keys.insert(id.to_string(), key);
        }
        self.persist(&next_settings, &next_keys)?;
        inner.settings = next_settings;
        inner.keys = next_keys;
        Ok(view(&settings, inner.keys.get(id)))
    }

    /// Delete the stored key. A provider that needs a key is turned off.
    pub fn forget_key(&self, id: &str) -> Result<ProviderView, ProviderStoreError> {
        let mut inner = self.lock();
        let mut settings = inner
            .settings
            .get(id)
            .cloned()
            .ok_or_else(|| ProviderStoreError::NotFound(id.to_string()))?;
        if key_required(&settings) {
            settings.enabled = false;
        }
        let mut next_settings = inner.settings.clone();
        next_settings.insert(id.to_string(), settings.clone());
        let mut next_keys = inner.keys.clone();
        next_keys.remove(id);
        self.persist(&next_settings, &next_keys)?;
        inner.settings = next_settings;
        inner.keys = next_keys;
        Ok(view(&settings, None))
    }

    /// Remove a custom service and its key. Built-ins cannot be removed.
    pub fn remove(&self, id: &str) -> Result<(), ProviderStoreError> {
        let mut inner = self.lock();
        let settings = inner
            .settings
            .get(id)
            .ok_or_else(|| ProviderStoreError::NotFound(id.to_string()))?;
        if settings.kind != ProviderKind::OpenaiCompatible {
            return Err(invalid(
                "built-in providers cannot be removed; turn them off instead",
            ));
        }
        let mut next_settings = inner.settings.clone();
        next_settings.remove(id);
        let mut next_keys = inner.keys.clone();
        next_keys.remove(id);
        self.persist(&next_settings, &next_keys)?;
        inner.settings = next_settings;
        inner.keys = next_keys;
        Ok(())
    }

    /// Clients for every enabled provider. A provider that cannot be built is
    /// reported in the second value and left out.
    pub fn build_enabled(
        &self,
    ) -> (
        BTreeMap<String, Arc<dyn ModelProvider>>,
        BTreeMap<String, String>,
    ) {
        let inner = self.lock();
        let mut providers = BTreeMap::new();
        let mut errors = BTreeMap::new();
        for settings in inner.settings.values().filter(|s| s.enabled) {
            match build_provider(settings, inner.keys.get(&settings.id).cloned()) {
                Ok(provider) => {
                    providers.insert(settings.id.clone(), provider);
                }
                Err(error) => {
                    errors.insert(settings.id.clone(), error);
                }
            }
        }
        (providers, errors)
    }

    /// A client for one provider whether or not it is enabled (used by
    /// "Test connection" before turning a provider on).
    pub fn build(&self, id: &str) -> Result<Arc<dyn ModelProvider>, ProviderStoreError> {
        let inner = self.lock();
        let settings = inner
            .settings
            .get(id)
            .ok_or_else(|| ProviderStoreError::NotFound(id.to_string()))?;
        let key = inner.keys.get(id).cloned();
        if key.is_none() && key_required(settings) {
            return Err(invalid("add an API key first"));
        }
        build_provider(settings, key).map_err(invalid)
    }

    fn persist(
        &self,
        settings: &BTreeMap<String, ProviderSettings>,
        keys: &BTreeMap<String, ApiKey>,
    ) -> Result<(), ProviderStoreError> {
        let settings_file = SettingsFile {
            // Untouched built-ins are left out, so versions that don't know
            // a newer one can still read the file.
            providers: settings
                .values()
                .filter(|s| built_in(&s.id).as_ref() != Some(*s))
                .cloned()
                .collect(),
        };
        let keys_file = KeysFile {
            keys: keys
                .iter()
                .map(|(id, key)| (id.clone(), key.expose_for_storage().to_string()))
                .collect(),
        };
        let settings_text = toml::to_string_pretty(&settings_file).map_err(storage)?;
        let keys_text = toml::to_string_pretty(&keys_file).map_err(storage)?;
        write_private_file(&self.dir.join(SETTINGS_FILE), settings_text.as_bytes())
            .map_err(storage)?;
        write_private_file(&self.dir.join(KEYS_FILE), keys_text.as_bytes()).map_err(storage)?;
        Ok(())
    }
}

fn read_toml<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> Result<T, ProviderStoreError> {
    if !path.exists() {
        return Ok(T::default());
    }
    let bytes = read_private_file(path)
        .map_err(|e| storage(format!("cannot read {} safely: {e}", path.display())))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| storage(format!("{} is not valid UTF-8", path.display())))?;
    toml::from_str(&text).map_err(|e| storage(format!("invalid {}: {e}", path.display())))
}

fn view(settings: &ProviderSettings, key: Option<&ApiKey>) -> ProviderView {
    let base_url = settings
        .base_url
        .clone()
        .or_else(|| fixed_base_url(settings.kind).map(str::to_string))
        .unwrap_or_default();
    ProviderView {
        id: settings.id.clone(),
        kind: settings.kind,
        label: settings.label.clone(),
        enabled: settings.enabled,
        built_in: settings.kind != ProviderKind::OpenaiCompatible,
        base_url,
        max_tokens: settings.max_tokens,
        key_set: key.is_some(),
        key_hint: key.map(ApiKey::hint),
        ready: key.is_some() || !key_required(settings),
    }
}

fn build_provider(
    settings: &ProviderSettings,
    key: Option<ApiKey>,
) -> Result<Arc<dyn ModelProvider>, String> {
    let missing = || format!("no API key for '{}'", settings.id);
    Ok(match settings.kind {
        ProviderKind::Anthropic => {
            let mut provider =
                AnthropicProvider::new(key.ok_or_else(missing)?).map_err(|e| e.to_string())?;
            if let Some(max_tokens) = settings.max_tokens {
                provider = provider.with_max_tokens(max_tokens);
            }
            Arc::new(provider)
        }
        ProviderKind::Openai => {
            Arc::new(OpenAiProvider::openai(key.ok_or_else(missing)?).map_err(|e| e.to_string())?)
        }
        ProviderKind::Openrouter => Arc::new(
            OpenAiProvider::openrouter(key.ok_or_else(missing)?).map_err(|e| e.to_string())?,
        ),
        ProviderKind::OpenaiCompatible => {
            let base_url = settings
                .base_url
                .as_deref()
                .ok_or_else(|| "a custom service needs an address".to_string())?;
            Arc::new(OpenAiProvider::compatible(base_url, key).map_err(|e| e.to_string())?)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nova-providers-{label}-{}", uuid::Uuid::new_v4()));
        ensure_private_dir(&dir).unwrap();
        dir
    }

    fn key_update(key: &str) -> ProviderUpdate {
        ProviderUpdate {
            api_key: Some(key.into()),
            ..ProviderUpdate::default()
        }
    }

    #[test]
    fn fresh_store_has_built_ins_switched_off() {
        let store = ProviderStore::open(&temp_dir("fresh")).unwrap();
        let list = store.list();
        let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec!["anthropic", "openai", "openrouter"]);
        assert!(list
            .iter()
            .all(|p| !p.enabled && !p.key_set && !p.ready && p.built_in));
        assert_eq!(list[0].base_url, "https://api.anthropic.com");
        let (active, errors) = store.build_enabled();
        assert!(active.is_empty() && errors.is_empty());
    }

    #[test]
    fn keys_are_write_only_and_survive_a_restart() {
        let dir = temp_dir("roundtrip");
        let store = ProviderStore::open(&dir).unwrap();
        let view = store
            .update("anthropic", key_update("sk-ant-secret-a1b2"))
            .unwrap();
        assert!(view.key_set);
        assert_eq!(view.key_hint.as_deref(), Some("…a1b2"));
        let shown = serde_json::to_string(&store.list()).unwrap();
        assert!(
            !shown.contains("sk-ant-secret"),
            "keys must never be listed"
        );
        assert!(!format!("{store:?}").contains("sk-ant-secret"));

        store
            .update(
                "anthropic",
                ProviderUpdate {
                    enabled: Some(true),
                    max_tokens: Some(1024),
                    ..Default::default()
                },
            )
            .unwrap();
        // Settings file holds no secrets; keys live only in the key file.
        let settings = std::fs::read_to_string(dir.join(SETTINGS_FILE)).unwrap();
        assert!(!settings.contains("sk-ant-secret"));
        assert!(std::fs::read_to_string(dir.join(KEYS_FILE))
            .unwrap()
            .contains("sk-ant-secret-a1b2"));

        let reopened = ProviderStore::open(&dir).unwrap();
        let anthropic = reopened.get("anthropic").unwrap();
        assert!(anthropic.enabled && anthropic.key_set);
        assert_eq!(anthropic.max_tokens, Some(1024));
        let (active, _) = reopened.build_enabled();
        assert_eq!(active.keys().collect::<Vec<_>>(), vec!["anthropic"]);
    }

    #[cfg(unix)]
    #[test]
    fn files_are_owner_only_and_a_loose_key_file_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("modes");
        let store = ProviderStore::open(&dir).unwrap();
        store.update("openai", key_update("sk-proj-x")).unwrap();
        let mode = |name: &str| {
            std::fs::metadata(dir.join(name))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode(SETTINGS_FILE), 0o600);
        assert_eq!(mode(KEYS_FILE), 0o600);
        drop(store);

        std::fs::set_permissions(dir.join(KEYS_FILE), std::fs::Permissions::from_mode(0o644))
            .unwrap();
        assert!(matches!(
            ProviderStore::open(&dir),
            Err(ProviderStoreError::Storage(_))
        ));
    }

    #[test]
    fn turning_on_needs_a_key_and_forgetting_it_turns_off() {
        let store = ProviderStore::open(&temp_dir("needkey")).unwrap();
        let on = ProviderUpdate {
            enabled: Some(true),
            ..Default::default()
        };
        assert!(matches!(
            store.update("openai", on.clone()),
            Err(ProviderStoreError::Invalid(_))
        ));

        store
            .update(
                "openai",
                ProviderUpdate {
                    enabled: Some(true),
                    api_key: Some("sk-proj-x".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let view = store.forget_key("openai").unwrap();
        assert!(!view.enabled && !view.key_set);
        assert!(store.build_enabled().0.is_empty());
    }

    #[test]
    fn openrouter_is_built_in_and_only_saved_once_used() {
        let dir = temp_dir("openrouter");
        let store = ProviderStore::open(&dir).unwrap();
        store
            .update(
                "openai",
                ProviderUpdate {
                    enabled: Some(true),
                    ..key_update("sk-proj-x")
                },
            )
            .unwrap();
        let saved = || std::fs::read_to_string(dir.join(SETTINGS_FILE)).unwrap();
        assert!(
            !saved().contains("openrouter"),
            "older versions reject unknown ids"
        );

        // A service the user added by hand before stays separate.
        store
            .update(
                "custom:openrouter",
                ProviderUpdate {
                    base_url: Some("https://openrouter.ai/api/v1".into()),
                    ..key_update("sk-or-old")
                },
            )
            .unwrap();
        let view = store
            .update(
                "openrouter",
                ProviderUpdate {
                    enabled: Some(true),
                    ..key_update("sk-or-v1-a1b2")
                },
            )
            .unwrap();
        assert!(view.built_in && view.enabled && view.ready);
        assert_eq!(view.base_url, "https://openrouter.ai/api/v1");
        assert!(store
            .update(
                "openrouter",
                ProviderUpdate {
                    base_url: Some("https://evil.example/v1".into()),
                    ..Default::default()
                }
            )
            .is_err());

        let reopened = ProviderStore::open(&dir).unwrap();
        assert!(reopened.get("openrouter").unwrap().enabled);
        assert!(reopened.get("custom:openrouter").unwrap().key_set);
        let (active, _) = reopened.build_enabled();
        assert_eq!(active["openrouter"].provider_name(), "openrouter");
    }

    #[test]
    fn custom_services_are_validated() {
        let store = ProviderStore::open(&temp_dir("custom")).unwrap();
        let add = |url: &str, key: Option<&str>| ProviderUpdate {
            label: Some("My router".into()),
            base_url: Some(url.into()),
            api_key: key.map(str::to_string),
            enabled: Some(true),
            ..Default::default()
        };
        // Remote services need HTTPS and a key.
        assert!(store
            .update(
                "custom:router",
                add("http://router.example.com/v1", Some("k"))
            )
            .is_err());
        assert!(store
            .update("custom:router", add("https://router.example.com/v1", None))
            .is_err());
        let view = store
            .update(
                "custom:router",
                add("https://router.example.com/v1/", Some("k-1")),
            )
            .unwrap();
        assert_eq!(view.base_url, "https://router.example.com/v1");
        assert_eq!(view.label, "My router");
        assert!(!view.built_in);
        // A server on this computer may run without a key.
        let local = store
            .update("custom:lm-studio", add("http://127.0.0.1:1234/v1", None))
            .unwrap();
        assert!(local.enabled && local.ready && !local.key_set);

        assert!(store
            .update("custom:Bad", add("https://x.example.com", Some("k")))
            .is_err());
        assert!(
            store
                .update("custom:none", ProviderUpdate::default())
                .is_err(),
            "address required"
        );
        assert!(store
            .update(
                "anthropic",
                ProviderUpdate {
                    base_url: Some("https://evil.example.com".into()),
                    ..Default::default()
                }
            )
            .is_err());
        assert!(store
            .update(
                "anthropic",
                ProviderUpdate {
                    label: Some("x".into()),
                    ..Default::default()
                }
            )
            .is_err());
        assert!(store
            .update(
                "anthropic",
                ProviderUpdate {
                    max_tokens: Some(0),
                    ..Default::default()
                }
            )
            .is_err());
        assert!(store.update("unknown", ProviderUpdate::default()).is_err());
        assert!(store.update("openai", key_update("sk bad")).is_err());

        store.remove("custom:router").unwrap();
        assert!(store.get("custom:router").is_none());
        assert!(store.remove("anthropic").is_err());
        assert_eq!(
            store.remove("custom:gone"),
            Err(ProviderStoreError::NotFound("custom:gone".into()))
        );
    }

    #[test]
    fn failed_validation_changes_nothing() {
        let dir = temp_dir("atomic");
        let store = ProviderStore::open(&dir).unwrap();
        assert!(store
            .update(
                "anthropic",
                ProviderUpdate {
                    api_key: Some("sk-ant-ok".into()),
                    max_tokens: Some(0),
                    ..Default::default()
                }
            )
            .is_err());
        assert!(!store.get("anthropic").unwrap().key_set);
        assert!(!dir.join(KEYS_FILE).exists());
    }
}
