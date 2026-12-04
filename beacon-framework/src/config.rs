use crate::TelemetrySettingsView;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::PathBuf;
use uuid::Uuid;

const MAX_SPOOL_FILES: usize = 16;
const MAX_SPOOL_BYTES: u64 = 512 * 1024;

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
    pub consent_prompted: bool,
    pub respect_do_not_track: bool,
    pub anonymous_id: String,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            consent_prompted: false,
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

    pub fn spool_dir(app_name: &str) -> PathBuf {
        Self::app_dir(app_name).join("spool")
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

pub(crate) fn should_prompt_consent(app_name: &str) -> bool {
    let Ok(cfg) = TelemetryConfig::load_or_create(app_name) else {
        return false;
    };
    !cfg.general.consent_prompted && !cfg.is_dnt_active()
}

pub(crate) fn read_settings_view(app_name: &str) -> io::Result<TelemetrySettingsView> {
    let cfg = TelemetryConfig::load_or_create(app_name)?;
    Ok(TelemetrySettingsView {
        enabled: cfg.general.enabled,
        consent_prompted: cfg.general.consent_prompted,
        blocked_by_dnt: cfg.is_dnt_active(),
        anonymous_id: cfg.general.anonymous_id,
        crash_reports: cfg.collection.crash_reports,
        environment: cfg.collection.environment,
        metrics: cfg.collection.metrics,
    })
}

pub(crate) fn submit_consent_choice(
    app_name: &str,
    enabled: bool,
    crash: bool,
    env: bool,
    metrics: bool,
) -> io::Result<bool> {
    let mut cfg = TelemetryConfig::load_or_create(app_name)?;
    cfg.general.enabled = enabled;
    cfg.general.consent_prompted = true;
    cfg.collection.crash_reports = crash;
    cfg.collection.environment = env;
    cfg.collection.metrics = metrics;
    cfg.save_atomic(app_name)?;
    Ok(cfg.is_sending_allowed())
}

pub(crate) fn update_enabled(app_name: &str, enabled: bool) -> io::Result<bool> {
    let mut cfg = TelemetryConfig::load_or_create(app_name)?;
    cfg.general.enabled = enabled;
    cfg.general.consent_prompted = true;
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
    cfg.general.consent_prompted = true;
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

#[cfg(feature = "http")]
pub(crate) fn write_spooled_batch(app_name: &str, compact_json: &str) {
    let dir = TelemetryConfig::spool_dir(app_name);
    if fs::create_dir_all(&dir).is_err() {
        return;
    }

    let suffix = &Uuid::new_v4().simple().to_string()[..8];
    let file_name = format!("{:016}_{suffix}.json", crate::now_ms());
    let target = dir.join(&file_name);
    let tmp = dir.join(format!("{file_name}.tmp"));

    if fs::write(&tmp, compact_json).is_ok() {
        let _ = fs::rename(tmp, target);
    }

    prune_spool(&dir);
}

#[cfg(feature = "http")]
pub(crate) fn drain_spooled_batches(app_name: &str) -> Vec<String> {
    let dir = TelemetryConfig::spool_dir(app_name);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();

    files.sort();

    let mut out = Vec::with_capacity(files.len());
    for path in files {
        if let Ok(content) = fs::read_to_string(&path) {
            out.push(content);
        }
        let _ = fs::remove_file(&path);
    }
    out
}

#[cfg(feature = "http")]
pub(crate) fn clear_spool(app_name: &str) {
    let dir = TelemetryConfig::spool_dir(app_name);
    let _ = fs::remove_dir_all(dir);
}

#[cfg(feature = "http")]
fn prune_spool(dir: &PathBuf) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    let mut files: Vec<(PathBuf, u64)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                return None;
            }
            let size = e.metadata().ok()?.len();
            Some((path, size))
        })
        .collect();

    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut total_bytes: u64 = files.iter().map(|(_, sz)| *sz).sum();
    let mut count = files.len();

    for (path, size) in files {
        if count <= MAX_SPOOL_FILES && total_bytes <= MAX_SPOOL_BYTES {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            count = count.saturating_sub(1);
            total_bytes = total_bytes.saturating_sub(size);
        }
    }
}