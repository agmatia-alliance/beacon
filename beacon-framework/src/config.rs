use crate::TelemetrySettingsView;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TelemetryConfig {
    pub general: GeneralConfig,
    pub collection: CollectionConfig,
    pub transport: TransportConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub enabled: bool,
    pub respect_do_not_track: bool,
    pub anonymous_id: String,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            respect_do_not_track: true,
            anonymous_id: Uuid::new_v4().to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectionConfig {
    pub crash_reports: bool,
    pub environment: bool,
    pub metrics: bool,
}

impl Default for CollectionConfig {
    fn default() -> Self {
        Self {
            crash_reports: true,
            environment: true,
            metrics: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TransportConfig {
    pub endpoint: String,
    pub timeout_ms: u64,
    pub flush_interval_secs: u64,
    pub max_batch_size: usize,
}

impl Default for TransportConfig {
    fn default() -> Self {
        Self {
            endpoint: "https://telemetry.agmatia.org/v1/ingest".to_string(),
            timeout_ms: 1500,
            flush_interval_secs: 20,
            max_batch_size: 50,
        }
    }
}

impl TelemetryConfig {
    pub fn app_dir(app_name: &str) -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("agmatia")
            .join(app_name)
    }

    pub fn config_path(app_name: &str) -> PathBuf {
        Self::app_dir(app_name).join("telemetry.toml")
    }

    pub fn last_payload_path(app_name: &str) -> PathBuf {
        Self::app_dir(app_name).join("last_payload.json")
    }

    pub fn pending_crash_path(app_name: &str) -> PathBuf {
        Self::app_dir(app_name).join("pending_crash.json")
    }

    pub fn load_or_create(app_name: &str) -> io::Result<Self> {
        let path = Self::config_path(app_name);
        if path.exists() {
            let raw = fs::read_to_string(&path)?;
            toml::from_str(&raw).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
        } else {
            let cfg = Self::default();
            cfg.save_atomic(app_name)?;
            Ok(cfg)
        }
    }

    pub fn save_atomic(&self, app_name: &str) -> io::Result<()> {
        let path = Self::config_path(app_name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let serialized = toml::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

        let tmp_path = path.with_extension("toml.tmp");
        fs::write(&tmp_path, serialized)?;
        fs::rename(tmp_path, path)
    }

    pub fn is_dnt_active(&self) -> bool {
        if !self.general.respect_do_not_track {
            return false;
        }
        std::env::var("DO_NOT_TRACK")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false)
    }

    pub fn is_sending_allowed(&self) -> bool {
        self.general.enabled && !self.is_dnt_active()
    }
}

pub(crate) fn read_settings_view(app_name: &str) -> io::Result<TelemetrySettingsView> {
    let cfg = TelemetryConfig::load_or_create(app_name)?;
    Ok(TelemetrySettingsView {
        enabled: cfg.general.enabled,
        blocked_by_dnt: cfg.is_dnt_active(),
        anonymous_id: cfg.general.anonymous_id,
        crash_reports: cfg.collection.crash_reports,
        environment: cfg.collection.environment,
        metrics: cfg.collection.metrics,
    })
}

pub(crate) fn update_enabled(app_name: &str, enabled: bool) -> io::Result<bool> {
    let mut cfg = TelemetryConfig::load_or_create(app_name)?;
    cfg.general.enabled = enabled;
    cfg.save_atomic(app_name)?;
    Ok(cfg.is_sending_allowed())
}

pub(crate) fn update_collection(
    app_name: &str,
    crash: bool,
    env: bool,
    metrics: bool,
) -> io::Result<()> {
    let mut cfg = TelemetryConfig::load_or_create(app_name)?;
    cfg.collection.crash_reports = crash;
    cfg.collection.environment = env;
    cfg.collection.metrics = metrics;
    cfg.save_atomic(app_name)
}

pub(crate) fn rotate_anonymous_id(app_name: &str) -> io::Result<String> {
    let mut cfg = TelemetryConfig::load_or_create(app_name)?;
    let new_id = Uuid::new_v4().to_string();
    cfg.general.anonymous_id = new_id.clone();
    cfg.save_atomic(app_name)?;
    Ok(new_id)
}

pub(crate) fn read_last_payload(app_name: &str) -> Option<String> {
    let path = TelemetryConfig::last_payload_path(app_name);
    fs::read_to_string(path).ok()
}

pub(crate) fn write_last_payload(app_name: &str, pretty_json: &str) {
    let path = TelemetryConfig::last_payload_path(app_name);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, pretty_json);
}