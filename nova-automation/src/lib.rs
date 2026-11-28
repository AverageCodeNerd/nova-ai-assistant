pub mod errors;
pub mod manager;
pub mod store;
pub mod types;

pub use errors::AutomationError;
pub use manager::{AutomationEventSink, AutomationManager, NoopAutomationEventSink};
pub use types::{
    AutomationComponent, AutomationConfig, AutomationEvent, AutomationStartupConfig,
    AutomationStatus, Capabilities, EffectiveCapabilities, OperatingMode, CAPABILITY_NAMES,
};
