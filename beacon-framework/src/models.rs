use serde::{Deserialize, Serialize};
use std::borrow::Cow;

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
    Flush,
    ReloadConfig,
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CrashRecord {
    pub timestamp_ms: u64,
    pub message: String,
    pub location: Option<String>,
    pub backtrace: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct EnvironmentPayload {
    pub app_version: String,
    pub os: String,
    pub arch: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct EventPayload {
    pub category: String,
    pub name: String,
    pub timestamp_ms: u64,
}

#[derive(Debug, Serialize)]
pub(crate) struct MetricPayload {
    pub key: String,
    pub value: f64,
    pub timestamp_ms: u64,
}

#[derive(Debug, Serialize)]
pub(crate) struct TelemetryBatch {
    pub schema_version: u8,
    pub app_name: String,
    pub anonymous_id: String,
    pub session_id: String,
    pub sent_at_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<EnvironmentPayload>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<EventPayload>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub metrics: Vec<MetricPayload>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub crashes: Vec<CrashRecord>,
}