//! # Agmatia Beacon
//!
//! Lightweight, privacy-first telemetry and sanitized crash-reporting framework.
//!
//! ## Example
//!
//! ```no_run
//! use agmatia_beacon::{BeaconClient, BeaconOptions};
//! use std::borrow::Cow;
//!
//! let beacon = BeaconClient::init(BeaconOptions {
//!     app_name: Cow::Borrowed("my-app"),
//!     app_version: Cow::Borrowed("0.1.0"),
//!     custom_endpoint: None,
//! });
//!
//! beacon.record_event("session", "started");
//! beacon.record_metric("startup_ms", 18.4);
//! ```

pub mod config;
mod crash;
mod models;
#[cfg(feature = "stock-ui")]
mod ui;
mod worker;

use config::TelemetryConfig;
use crossbeam_queue::ArrayQueue;
use models::BeaconCommand;
use std::borrow::Cow;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

const QUEUE_CAPACITY: usize = 512;

pub struct BeaconOptions {
    pub app_name: Cow<'static, str>,
    pub app_version: Cow<'static, str>,
    pub custom_endpoint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TelemetrySettingsView {
    pub enabled: bool,
    pub blocked_by_dnt: bool,
    pub anonymous_id: String,
    pub crash_reports: bool,
    pub environment: bool,
    pub metrics: bool,
}

pub(crate) struct BeaconInner {
    pub(crate) queue: ArrayQueue<BeaconCommand>,
    pub(crate) running: AtomicBool,
    pub(crate) active: AtomicBool,
}

pub struct BeaconClient {
    app_name: String,
    inner: Arc<BeaconInner>,
    worker: Option<JoinHandle<()>>,
}

impl BeaconClient {
    pub fn init(options: BeaconOptions) -> Self {
        let app_name = options.app_name.into_owned();
        let mut cfg = TelemetryConfig::load_or_create(&app_name).unwrap_or_default();
        if let Some(ep) = options.custom_endpoint {
            cfg.transport.endpoint = ep;
        }

        let inner = Arc::new(BeaconInner {
            queue: ArrayQueue::new(QUEUE_CAPACITY),
            running: AtomicBool::new(true),
            active: AtomicBool::new(cfg.is_sending_allowed()),
        });

        #[cfg(feature = "crash-hook")]
        crash::install_panic_hook(app_name.clone());

        if let Some(crash_record) = crash::take_pending_crash(&app_name) {
            let _ = inner.queue.push(BeaconCommand::Crash(crash_record));
        }

        let _ = inner.queue.push(BeaconCommand::Handshake {
            app_version: options.app_version.into_owned(),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        });

        let worker = worker::spawn_worker(app_name.clone(), cfg, Arc::clone(&inner));
        Self {
            app_name,
            inner,
            worker: Some(worker),
        }
    }

    #[inline]
    pub fn record_event(
        &self,
        category: impl Into<Cow<'static, str>>,
        name: impl Into<Cow<'static, str>>,
    ) {
        if self.inner.active.load(Ordering::Relaxed) {
            let _ = self.inner.queue.push(BeaconCommand::Event {
                category: category.into(),
                name: name.into(),
                timestamp_ms: now_ms(),
            });
        }
    }

    #[inline]
    pub fn record_metric(&self, key: impl Into<Cow<'static, str>>, value: f64) {
        if self.inner.active.load(Ordering::Relaxed) && value.is_finite() {
            let _ = self.inner.queue.push(BeaconCommand::Metric {
                key: key.into(),
                value,
                timestamp_ms: now_ms(),
            });
        }
    }

    #[inline]
    pub fn flush(&self) {
        if self.inner.active.load(Ordering::Relaxed) {
            let _ = self.inner.queue.push(BeaconCommand::Flush);
        }
    }

    pub fn settings(&self) -> io::Result<TelemetrySettingsView> {
        config::read_settings_view(&self.app_name)
    }

    pub fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        let allowed = config::update_enabled(&self.app_name, enabled)?;
        self.inner.active.store(allowed, Ordering::Release);
        let _ = self.inner.queue.push(BeaconCommand::ReloadConfig);
        Ok(())
    }

    pub fn set_collection(&self, crash: bool, env: bool, metrics: bool) -> io::Result<()> {
        config::update_collection(&self.app_name, crash, env, metrics)?;
        let _ = self.inner.queue.push(BeaconCommand::ReloadConfig);
        Ok(())
    }

    pub fn reset_anonymous_id(&self) -> io::Result<String> {
        let id = config::rotate_anonymous_id(&self.app_name)?;
        let _ = self.inner.queue.push(BeaconCommand::ReloadConfig);
        Ok(id)
    }

    pub fn inspect_last_payload(&self) -> Option<String> {
        config::read_last_payload(&self.app_name)
    }

    pub fn open_settings_ui(&self) -> Result<(), String> {
        #[cfg(feature = "stock-ui")]
        {
            ui::open_settings_window(&self.app_name, Arc::clone(&self.inner))
        }
        #[cfg(not(feature = "stock-ui"))]
        {
            Err("Library was build without stock-ui feature".to_string())
        }
    }
}

impl Drop for BeaconClient {
    fn drop(&mut self) {
        let _ = self.inner.queue.push(BeaconCommand::Shutdown);
        self.inner.running.store(false, Ordering::Release);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}