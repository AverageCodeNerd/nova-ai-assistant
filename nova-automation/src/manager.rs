use crate::errors::AutomationError;
use crate::store::AutomationStore;
use crate::types::{
    AutomationComponent, AutomationConfig, AutomationEvent, AutomationStartupConfig,
    AutomationStatus, Capabilities, EffectiveCapabilities, OperatingMode, CAPABILITY_NAMES,
};
use serde_json::json;
use std::path::Path;
use std::sync::{Arc, RwLock};

/// Sink used to publish automation changes over the existing agent event bus.
pub trait AutomationEventSink: Send + Sync {
    fn emit(&self, event: AutomationEvent);
}

pub struct NoopAutomationEventSink;

impl AutomationEventSink for NoopAutomationEventSink {
    fn emit(&self, _event: AutomationEvent) {}
}

/// Central runtime policy for operating mode, capabilities, and global pause.
///
/// Mode transitions never mutate capability flags or task permissions. Components
/// ask `can_run` before starting work, so disabling one flag stops only that
/// component.
pub struct AutomationManager {
    store: AutomationStore,
    config: RwLock<AutomationConfig>,
    sink: Arc<dyn AutomationEventSink>,
}

impl AutomationManager {
    pub fn new(
        db_path: &Path,
        defaults: AutomationStartupConfig,
        sink: Arc<dyn AutomationEventSink>,
    ) -> Result<Self, AutomationError> {
        let store = AutomationStore::open(db_path)?;
        let config = match store.get::<AutomationConfig>("config")? {
            Some(config) => config,
            None => AutomationConfig {
                mode: defaults.mode,
                capabilities: defaults.capabilities,
                paused: false,
            },
        };
        store.set("config", &config)?;
        Ok(Self {
            store,
            config: RwLock::new(config),
            sink,
        })
    }

    pub fn config(&self) -> AutomationConfig {
        self.config
            .read()
            .map_err(|_| AutomationError::LockPoisoned)
            .expect("automation config lock")
            .clone()
    }

    pub fn mode(&self) -> OperatingMode {
        self.config().mode
    }

    pub fn capabilities(&self) -> Capabilities {
        self.config().capabilities
    }

    pub fn is_paused(&self) -> bool {
        self.config().paused
    }

    pub fn effective_capabilities(&self) -> EffectiveCapabilities {
        let config = self.config();
        let mut effective = EffectiveCapabilities::default();
        for name in CAPABILITY_NAMES {
            let component = AutomationComponent::parse(name).expect("constant capability name");
            let enabled = config.capabilities.enabled(component) && config.mode.allows(component);
            effective.set(component, enabled);
        }
        effective
    }

    pub fn status(&self) -> AutomationStatus {
        let config = self.config();
        let effective = self.effective_capabilities();
        let mut active_components = Vec::new();
        for name in CAPABILITY_NAMES {
            let component = AutomationComponent::parse(name).expect("constant capability name");
            let active = if component == AutomationComponent::Notifications {
                effective.enabled(component)
            } else {
                !config.paused && effective.enabled(component)
            };
            if active {
                active_components.push((*name).to_string());
            }
        }
        AutomationStatus {
            mode: config.mode,
            mode_label: config.mode.label().to_string(),
            capabilities: config.capabilities,
            effective_capabilities: effective,
            paused: config.paused,
            active_components,
        }
    }

    /// Whether a runtime component may start work right now.
    pub fn can_run(&self, component: AutomationComponent) -> bool {
        let config = self.config();
        if component == AutomationComponent::Notifications {
            return config.capabilities.notifications;
        }
        if config.paused {
            return false;
        }
        config.capabilities.enabled(component) && config.mode.allows(component)
    }

    pub fn set_mode(&self, mode: OperatingMode) -> Result<AutomationStatus, AutomationError> {
        let mut config = self.config();
        config.mode = mode;
        self.persist(config)?;
        self.sink.emit(AutomationEvent::new(
            "automation.mode_changed",
            format!("Operating mode changed to {}", mode.label()),
            json!({ "mode": mode.as_str() }),
        ));
        Ok(self.status())
    }

    pub fn set_capability(
        &self,
        name: &str,
        enabled: bool,
    ) -> Result<AutomationStatus, AutomationError> {
        let component = AutomationComponent::parse(name)
            .ok_or_else(|| AutomationError::UnknownCapability(name.to_string()))?;
        let mut config = self.config();
        config.capabilities.set(component, enabled);
        self.persist(config)?;
        self.sink.emit(AutomationEvent::new(
            "automation.capability_changed",
            format!(
                "Capability {} {}",
                name,
                if enabled { "enabled" } else { "disabled" }
            ),
            json!({ "capability": name, "enabled": enabled }),
        ));
        Ok(self.status())
    }

    pub fn set_capabilities(
        &self,
        capabilities: Capabilities,
    ) -> Result<AutomationStatus, AutomationError> {
        let mut config = self.config();
        config.capabilities = capabilities;
        self.persist(config)?;
        self.sink.emit(AutomationEvent::new(
            "automation.capabilities_changed",
            "Capability configuration updated",
            json!({ "capabilities": self.capabilities().as_map() }),
        ));
        Ok(self.status())
    }

    pub fn pause_all(&self) -> Result<AutomationStatus, AutomationError> {
        let mut config = self.config();
        if config.paused {
            return Ok(self.status());
        }
        config.paused = true;
        self.persist(config)?;
        self.sink.emit(AutomationEvent::new(
            "automation.paused",
            "All automation activity paused",
            json!({ "paused": true }),
        ));
        Ok(self.status())
    }

    pub fn resume_all(&self) -> Result<AutomationStatus, AutomationError> {
        let mut config = self.config();
        if !config.paused {
            return Ok(self.status());
        }
        config.paused = false;
        self.persist(config)?;
        self.sink.emit(AutomationEvent::new(
            "automation.resumed",
            "Automation activity resumed",
            json!({ "paused": false }),
        ));
        Ok(self.status())
    }

    /// Stops automation cleanly. Persistent data is intentionally untouched.
    pub fn shutdown(&self) -> Result<(), AutomationError> {
        let config = self.config();
        self.store.set("config", &config)?;
        Ok(())
    }

    fn persist(&self, config: AutomationConfig) -> Result<(), AutomationError> {
        self.store.set("config", &config)?;
        let mut guard = self
            .config
            .write()
            .map_err(|_| AutomationError::LockPoisoned)?;
        *guard = config;
        Ok(())
    }
}
