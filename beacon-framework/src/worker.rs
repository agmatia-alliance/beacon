use crate::config::{write_last_payload, TelemetryConfig};
use crate::models::{BeaconCommand, EnvSnapshot, EventItem, MetricItem, TelemetryPayload};
use crate::BeaconInner;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub(crate) fn spawn_worker(
    app_name: String,
    cfg: TelemetryConfig,
    inner: Arc<BeaconInner>,
) -> Option<JoinHandle<()>> {
    thread::Builder::new()
        .name("agmatia-beacon-worker".into())
        .spawn(move || worker_loop(app_name, cfg, inner))
        .ok()
}

fn worker_loop(app_name: String, mut cfg: TelemetryConfig, inner: Arc<BeaconInner>) {
    let mut cached_env: Option<(String, &'static str, &'static str)> = None;
    let mut batch = TelemetryPayload::new(&app_name, &cfg);
    let mut last_flush = Instant::now();

    #[cfg(feature = "http")]
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(cfg.transport.timeout_ms))
        .timeout_write(Duration::from_millis(cfg.transport.timeout_ms))
        .timeout_read(Duration::from_millis(cfg.transport.timeout_ms))
        .user_agent("Agmatia-Beacon/0.1.0")
        .build();

    while inner.running.load(Ordering::Acquire) || !inner.queue.is_empty() {
        let Some(cmd) = inner.queue.pop() else {
            let interval = Duration::from_secs(cfg.transport.flush_interval_secs.max(1));
            if last_flush.elapsed() >= interval && batch.item_count() > 0 {
                flush(
                    &app_name,
                    &cfg,
                    &mut batch,
                    &cached_env,
                    #[cfg(feature = "http")]
                    &agent,
                );
                last_flush = Instant::now();
            }
            thread::sleep(Duration::from_millis(40));
            continue;
        };

        let mut force_flush = false;

        match cmd {
            BeaconCommand::Handshake {
                app_version,
                os,
                arch,
            } => {
                cached_env = Some((app_version.clone(), os, arch));
                if cfg.collection.environment {
                    batch.env = Some(EnvSnapshot {
                        app_version,
                        os: os.to_string(),
                        arch: arch.to_string(),
                    });
                }
            }
            BeaconCommand::Event {
                category,
                name,
                timestamp_ms,
            } => {
                if cfg.collection.metrics {
                    batch.events.push(EventItem {
                        category: category.into_owned(),
                        name: name.into_owned(),
                        timestamp_ms,
                    });
                }
            }
            BeaconCommand::Metric {
                key,
                value,
                timestamp_ms,
            } => {
                if cfg.collection.metrics {
                    batch.metrics.push(MetricItem {
                        key: key.into_owned(),
                        value,
                        timestamp_ms,
                    });
                }
            }
            BeaconCommand::Crash(record) => {
                if cfg.collection.crash_reports {
                    batch.crashes.push(record);
                    force_flush = true;
                }
            }
            BeaconCommand::ReloadConfig => {
                if let Ok(new_cfg) = TelemetryConfig::load_or_create(&app_name) {
                    cfg = new_cfg;
                    inner
                        .active
                        .store(cfg.is_sending_allowed(), Ordering::Release);
                    batch.anonymous_id = cfg.general.anonymous_id.clone();
                }
            }
            BeaconCommand::Shutdown => {
                force_flush = true;
            }
        }

        if force_flush || batch.item_count() >= cfg.transport.max_batch_size {
            flush(
                &app_name,
                &cfg,
                &mut batch,
                &cached_env,
                #[cfg(feature = "http")]
                &agent,
            );
            last_flush = Instant::now();
        }
    }
}

fn flush(
    app_name: &str,
    cfg: &TelemetryConfig,
    batch: &mut TelemetryPayload,
    cached_env: &Option<(String, &'static str, &'static str)>,
    #[cfg(feature = "http")] agent: &ureq::Agent,
) {
    if batch.item_count() == 0 {
        return;
    }

    if let Ok(pretty) = serde_json::to_string_pretty(batch) {
        write_last_payload(app_name, &pretty);
    }

    #[cfg(feature = "http")]
    if cfg.is_sending_allowed() {
        let _ = agent
            .post(&cfg.transport.endpoint)
            .set("Content-Type", "application/json")
            .send_json(&*batch);
    }

    *batch = TelemetryPayload::new(app_name, cfg);
    if cfg.collection.environment
        && let Some((ver, os, arch)) = cached_env
    {
        batch.env = Some(EnvSnapshot {
            app_version: ver.clone(),
            os: (*os).to_string(),
            arch: (*arch).to_string(),
        });
    }
}