use beacon_framework::{BeaconClient, BeaconOptions};
use std::borrow::Cow;
use std::sync::Arc;

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum BeaconError {
    #[error("{0}")]
    OperationFailed(String),
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct TelemetrySettings {
    pub enabled: bool,
    pub blocked_by_dnt: bool,
    pub anonymous_id: String,
    pub crash_reports: bool,
    pub environment: bool,
    pub metrics: bool,
}

#[derive(uniffi::Object)]
pub struct Beacon {
    inner: BeaconClient,
}

#[uniffi::export]
impl Beacon {
    #[uniffi::constructor]
    pub fn new(
        app_name: String,
        app_version: String,
        custom_endpoint: Option<String>,
    ) -> Arc<Self> {
        let client = BeaconClient::init(BeaconOptions {
            app_name: Cow::Owned(app_name),
            app_version: Cow::Owned(app_version),
            custom_endpoint,
        });
        Arc::new(Self { inner: client })
    }

    pub fn record_event(&self, category: String, name: String) {
        self.inner
            .record_event(Cow::Owned(category), Cow::Owned(name));
    }

    pub fn record_metric(&self, key: String, value: f64) {
        self.inner.record_metric(Cow::Owned(key), value);
    }

    pub fn settings(&self) -> Result<TelemetrySettings, BeaconError> {
        let view = self
            .inner
            .settings()
            .map_err(|e| BeaconError::OperationFailed(e.to_string()))?;

        Ok(TelemetrySettings {
            enabled: view.enabled,
            blocked_by_dnt: view.blocked_by_dnt,
            anonymous_id: view.anonymous_id,
            crash_reports: view.crash_reports,
            environment: view.environment,
            metrics: view.metrics,
        })
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), BeaconError> {
        self.inner
            .set_enabled(enabled)
            .map_err(|e| BeaconError::OperationFailed(e.to_string()))
    }

    pub fn set_collection(
        &self,
        crash_reports: bool,
        environment: bool,
        metrics: bool,
    ) -> Result<(), BeaconError> {
        self.inner
            .set_collection(crash_reports, environment, metrics)
            .map_err(|e| BeaconError::OperationFailed(e.to_string()))
    }

    pub fn reset_anonymous_id(&self) -> Result<String, BeaconError> {
        self.inner
            .reset_anonymous_id()
            .map_err(|e| BeaconError::OperationFailed(e.to_string()))
    }

    pub fn inspect_last_payload(&self) -> Option<String> {
        self.inner.inspect_last_payload()
    }

    pub fn open_settings_ui(&self) -> Result<(), BeaconError> {
        // #[cfg(feature = "stock-ui")]
        // {
        //     self.inner
        //         .open_settings_ui()
        //         .map_err(BeaconError::OperationFailed)
        // }
        // #[cfg(not(feature = "stock-ui"))]
        // {
            Err(BeaconError::OperationFailed(
                "Бібліотеку зібрано без підтримки stock-ui".to_string(),
            ))
        // }
    }
}