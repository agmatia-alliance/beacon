//! # Agmatia Beacon
//!
//! Lightweight, privacy-first telemetry and sanitized crash-reporting framework.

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
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const QUEUE_CAPACITY: usize = 512;

pub struct BeaconOptions {
    pub app_name: Cow<'static, str>,
    pub app_version: Cow<'static, str>,
    pub custom_endpoint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TelemetrySettingsView {
    pub enabled: bool,
    pub consent_prompted: bool,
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
    session_id: String,
    inner: Arc<BeaconInner>,
    worker: Option<JoinHandle<()>>,
}

impl BeaconClient {
    pub fn init(options: BeaconOptions) -> Self {
        let app_name = options.app_name.into_owned();
        let session_id = Uuid::new_v4().to_string();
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

        let worker = worker::spawn_worker(
            app_name.clone(),
            session_id.clone(),
            cfg,
            Arc::clone(&inner),
        );
        Self {
            app_name,
            session_id,
            inner,
            worker: Some(worker),
        }
    }

    #[inline]
    pub fn session_id(&self) -> &str {
        &self.session_id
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
    pub fn timer(&self, key: impl Into<Cow<'static, str>>) -> MetricTimer<'_> {
        MetricTimer {
            client: self,
            key: Some(key.into()),
            start: Instant::now(),
        }
    }

    pub fn flush_samples(&self, prefix: &str, acc: &mut SampleAccumulator) {
        if let Some(summary) = acc.take_summary() {
            self.record_metric(format!("{prefix}_avg"), summary.avg);
            self.record_metric(format!("{prefix}_peak"), summary.max);
        }
    }

    pub fn flush_atomic_samples(&self, prefix: &str, acc: &AtomicSampleAccumulator) {
        if let Some(summary) = acc.take_summary() {
            self.record_metric(format!("{prefix}_avg"), summary.avg);
            self.record_metric(format!("{prefix}_peak"), summary.max);
        }
    }

    #[inline]
    pub fn flush(&self) {
        if self.inner.active.load(Ordering::Relaxed) {
            let _ = self.inner.queue.push(BeaconCommand::Flush);
        }
    }

    pub fn needs_consent_prompt(&self) -> bool {
        config::should_prompt_consent(&self.app_name)
    }

    pub fn submit_consent(
        &self,
        enabled: bool,
        crash: bool,
        env: bool,
        metrics: bool,
    ) -> io::Result<()> {
        let allowed =
            config::submit_consent_choice(&self.app_name, enabled, crash, env, metrics)?;
        self.inner.active.store(allowed, Ordering::Release);
        let _ = self.inner.queue.push(BeaconCommand::ReloadConfig);
        Ok(())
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
            Err("Library was built without stock-ui feature".to_string())
        }
    }

    pub fn open_consent_ui_if_needed(&self) -> Result<bool, String> {
        if !self.needs_consent_prompt() {
            return Ok(false);
        }
        #[cfg(feature = "stock-ui")]
        {
            ui::open_consent_window(&self.app_name, Arc::clone(&self.inner))?;
            Ok(true)
        }
        #[cfg(not(feature = "stock-ui"))]
        {
            Err("Library was built without stock-ui feature".to_string())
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

pub struct MetricTimer<'a> {
    client: &'a BeaconClient,
    key: Option<Cow<'static, str>>,
    start: Instant,
}

impl MetricTimer<'_> {
    #[inline]
    pub fn cancel(mut self) {
        self.key = None;
    }
}

impl Drop for MetricTimer<'_> {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            let elapsed_ms = self.start.elapsed().as_secs_f64() * 1000.0;
            self.client.record_metric(key, elapsed_ms);
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SampleSummary {
    pub count: u32,
    pub min: f64,
    pub max: f64,
    pub avg: f64,
}

#[derive(Debug, Default, Clone)]
pub struct SampleAccumulator {
    count: u32,
    sum: f64,
    min: f64,
    max: f64,
}

impl SampleAccumulator {
    pub const fn new() -> Self {
        Self {
            count: 0,
            sum: 0.0,
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
        }
    }

    #[inline]
    pub fn push(&mut self, value: f64) {
        if !value.is_finite() {
            return;
        }
        if self.count == 0 {
            self.min = value;
            self.max = value;
        } else {
            if value < self.min {
                self.min = value;
            }
            if value > self.max {
                self.max = value;
            }
        }
        self.sum += value;
        self.count = self.count.saturating_add(1);
    }

    pub fn take_summary(&mut self) -> Option<SampleSummary> {
        if self.count == 0 {
            return None;
        }
        let summary = SampleSummary {
            count: self.count,
            min: self.min,
            max: self.max,
            avg: self.sum / f64::from(self.count),
        };
        *self = Self::new();
        Some(summary)
    }
}

pub struct AtomicSampleAccumulator {
    count: AtomicU32,
    sum_bits: AtomicU64,
    min_bits: AtomicU64,
    max_bits: AtomicU64,
}

impl Default for AtomicSampleAccumulator {
    fn default() -> Self {
        Self::new()
    }
}

impl AtomicSampleAccumulator {
    pub const fn new() -> Self {
        Self {
            count: AtomicU32::new(0),
            sum_bits: AtomicU64::new(0.0_f64.to_bits()),
            min_bits: AtomicU64::new(f64::INFINITY.to_bits()),
            max_bits: AtomicU64::new(f64::NEG_INFINITY.to_bits()),
        }
    }

    #[inline]
    pub fn push(&self, value: f64) {
        if !value.is_finite() {
            return;
        }

        let _ = self
            .sum_bits
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |bits| {
                Some((f64::from_bits(bits) + value).to_bits())
            });

        let _ = self
            .min_bits
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |bits| {
                let cur = f64::from_bits(bits);
                if value < cur {
                    Some(value.to_bits())
                } else {
                    None
                }
            });

        let _ = self
            .max_bits
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |bits| {
                let cur = f64::from_bits(bits);
                if value > cur {
                    Some(value.to_bits())
                } else {
                    None
                }
            });

        self.count.fetch_add(1, Ordering::Release);
    }

    pub fn take_summary(&self) -> Option<SampleSummary> {
        let count = self.count.swap(0, Ordering::AcqRel);
        if count == 0 {
            return None;
        }
        let sum = f64::from_bits(self.sum_bits.swap(0.0_f64.to_bits(), Ordering::Relaxed));
        let min = f64::from_bits(
            self.min_bits
                .swap(f64::INFINITY.to_bits(), Ordering::Relaxed),
        );
        let max = f64::from_bits(
            self.max_bits
                .swap(f64::NEG_INFINITY.to_bits(), Ordering::Relaxed),
        );

        Some(SampleSummary {
            count,
            min,
            max,
            avg: sum / f64::from(count),
        })
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}