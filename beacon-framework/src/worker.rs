use crate::config::{self, TelemetryConfig};
use crate::models::{
    BeaconCommand, CrashRecord, EnvironmentPayload, EventPayload, MetricPayload, TelemetryBatch,
};
use crate::{now_ms, BeaconInner};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Default)]
struct BatchBuffer {
    events: Vec<EventPayload>,
    metrics: Vec<MetricPayload>,
    crashes: Vec<CrashRecord>,
}

impl BatchBuffer {
    fn total_items(&self) -> usize {
        self.events.len() + self.metrics.len() + self.crashes.len()
    }

    fn is_empty(&self) -> bool {
        self.total_items() == 0
    }

    fn has_urgent_data(&self) -> bool {
        !self.crashes.is_empty()
    }

    fn clear(&mut self) {
        self.events.clear();
        self.metrics.clear();
        self.crashes.clear();
    }
}

#[cfg(feature = "http")]
fn build_agent(timeout_ms: u64) -> ureq::Agent {
    let req_timeout = Duration::from_millis(timeout_ms.max(500));
    ureq::AgentBuilder::new()
        .timeout_connect(req_timeout)
        .timeout(req_timeout)
        .build()
}

pub(crate) fn spawn_worker(
    app_name: String,
    mut cfg: TelemetryConfig,
    inner: Arc<BeaconInner>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name(format!("beacon-worker-{app_name}"))
        .spawn(move || {
            let mut buffer = BatchBuffer::default();
            let mut cached_env: Option<EnvironmentPayload> = None;
            let mut last_flush = Instant::now();

            #[cfg(feature = "http")]
            let mut agent = build_agent(cfg.transport.timeout_ms);

            loop {
                let mut should_shutdown = false;
                let mut force_flush = false;

                while let Some(cmd) = inner.queue.pop() {
                    match cmd {
                        BeaconCommand::Handshake {
                            app_version,
                            os,
                            arch,
                        } => {
                            cached_env = Some(EnvironmentPayload {
                                app_version,
                                os: os.to_string(),
                                arch: arch.to_string(),
                            });
                        }
                        BeaconCommand::Event {
                            category,
                            name,
                            timestamp_ms,
                        } => {
                            buffer.events.push(EventPayload {
                                category: category.into_owned(),
                                name: name.into_owned(),
                                timestamp_ms,
                            });
                        }
                        BeaconCommand::Metric {
                            key,
                            value,
                            timestamp_ms,
                        } => {
                            buffer.metrics.push(MetricPayload {
                                key: key.into_owned(),
                                value,
                                timestamp_ms,
                            });
                        }
                        BeaconCommand::Crash(record) => {
                            buffer.crashes.push(record);
                        }
                        BeaconCommand::Flush => {
                            force_flush = true;
                        }
                        BeaconCommand::ReloadConfig => {
                            if let Ok(fresh) = TelemetryConfig::load_or_create(&app_name) {
                                #[cfg(feature = "http")]
                                if fresh.transport.timeout_ms != cfg.transport.timeout_ms {
                                    agent = build_agent(fresh.transport.timeout_ms);
                                }
                                cfg = fresh;
                            }
                        }
                        BeaconCommand::Shutdown => {
                            should_shutdown = true;
                        }
                    }
                }

                let max_batch = cfg.transport.max_batch_size.max(1);
                let flush_interval = Duration::from_secs(cfg.transport.flush_interval_secs.max(1));

                let time_to_flush = buffer.total_items() >= max_batch
                    || buffer.has_urgent_data()
                    || (!buffer.is_empty() && (force_flush || last_flush.elapsed() >= flush_interval))
                    || (should_shutdown && !buffer.is_empty());

                if time_to_flush {
                    flush_batch(
                        &app_name,
                        &cfg,
                        cached_env.as_ref(),
                        &mut buffer,
                        #[cfg(feature = "http")]
                        &agent,
                    );
                    last_flush = Instant::now();
                }

                if should_shutdown {
                    break;
                }

                thread::sleep(POLL_INTERVAL);
            }
        })
        .expect("Failed to spawn Agmatia Beacon worker thread")
}

fn flush_batch(
    app_name: &str,
    cfg: &TelemetryConfig,
    cached_env: Option<&EnvironmentPayload>,
    buffer: &mut BatchBuffer,
    #[cfg(feature = "http")] agent: &ureq::Agent,
) {
    if !cfg.is_sending_allowed() {
        buffer.clear();
        return;
    }

    let environment = if cfg.collection.environment {
        cached_env.cloned()
    } else {
        None
    };

    let events = if cfg.collection.metrics {
        std::mem::take(&mut buffer.events)
    } else {
        buffer.events.clear();
        Vec::new()
    };

    let metrics = if cfg.collection.metrics {
        std::mem::take(&mut buffer.metrics)
    } else {
        buffer.metrics.clear();
        Vec::new()
    };

    let crashes = if cfg.collection.crash_reports {
        std::mem::take(&mut buffer.crashes)
    } else {
        buffer.crashes.clear();
        Vec::new()
    };

    if events.is_empty() && metrics.is_empty() && crashes.is_empty() {
        return;
    }

    let batch = TelemetryBatch {
        schema_version: 1,
        app_name: app_name.to_string(),
        anonymous_id: cfg.general.anonymous_id.clone(),
        sent_at_ms: now_ms(),
        environment,
        events,
        metrics,
        crashes,
    };

    if let Ok(pretty_json) = serde_json::to_string_pretty(&batch) {
        let _ = config::write_last_payload(app_name, &pretty_json);
    }

    #[cfg(feature = "http")]
    if !cfg.transport.endpoint.is_empty()
        && let Ok(compact_json) = serde_json::to_string(&batch)
    {
        let _ = agent
            .post(&cfg.transport.endpoint)
            .set("Content-Type", "application/json")
            .set(
                "User-Agent",
                &format!("AgmatiaBeacon/{}", env!("CARGO_PKG_VERSION")),
            )
            .send_string(&compact_json);
    }
}