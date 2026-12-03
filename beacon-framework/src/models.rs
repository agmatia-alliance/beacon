use crate::config::TelemetryConfig;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CrashRecord {
    pub location: String,
    pub message: String,
    pub backtrace: String,
}

pub(crate) enum BeaconCommand {
    Handshake {
        app_version: String,
        os: &'static str,
        arch: &'static str,
    },
    Event {
        category: Cow<'static, str>,
        name: Cow<'static, str>,
        timestamp_ms: u64,
    },
    Metric {
        key: Cow<'static, str>,
        value: f64,
        timestamp_ms: u64,
    },
    Crash(CrashRecord),
    ReloadConfig,
    Shutdown,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct EnvSnapshot {
    pub app_version: String,
    pub os: String,
    pub arch: String,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct EventItem {
    pub category: String,
    pub name: String,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct MetricItem {
    pub key: String,
    pub value: f64,
    pub timestamp_ms: u64,
}

#[derive(Debug, Serialize)]
pub(crate) struct TelemetryPayload {
    pub schema_version: u8,
    pub app: String,
    pub anonymous_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<EnvSnapshot>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<EventItem>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub metrics: Vec<MetricItem>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub crashes: Vec<CrashRecord>,
}

impl TelemetryPayload {
    pub fn new(app_name: &str, cfg: &TelemetryConfig) -> Self {
        Self {
            schema_version: 1,
            app: app_name.to_string(),
            anonymous_id: cfg.general.anonymous_id.clone(),
            env: None,
            events: Vec::new(),
            metrics: Vec::new(),
            crashes: Vec::new(),
        }
    }

    pub fn item_count(&self) -> usize {
        self.events.len() + self.metrics.len() + self.crashes.len()
    }
}