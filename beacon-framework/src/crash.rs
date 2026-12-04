use crate::config::TelemetryConfig;
use crate::models::CrashRecord;
use std::fs;
use std::panic::PanicHookInfo;

#[cfg(feature = "crash-hook")]
pub(crate) fn install_panic_hook(app_name: String) {
    let prev_hook = std::panic::take_hook();

    std::panic::set_hook(Box::new(move |info: &PanicHookInfo<'_>| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", sanitize_path(l.file()), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".to_string());

        let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic payload".to_string()
        };

        let raw_bt = std::backtrace::Backtrace::force_capture().to_string();
        let record = CrashRecord {
            timestamp_ms: crate::now_ms(),
            message,
            location: Some(location),
            backtrace: Some(sanitize_path(&raw_bt)),
        };

        if let Ok(json) = serde_json::to_string(&record) {
            let path = TelemetryConfig::pending_crash_path(&app_name);
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(path, json);
        }

        prev_hook(info);
    }));
}

pub(crate) fn take_pending_crash(app_name: &str) -> Option<CrashRecord> {
    let path = TelemetryConfig::pending_crash_path(app_name);
    let raw = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(&path);
    serde_json::from_str(&raw).ok()
}

fn sanitize_path(input: &str) -> String {
    let mut out = input.to_string();
    if let Some(home) = dirs::home_dir().and_then(|p| p.to_str().map(str::to_owned)) {
        out = out.replace(&home, "~");
    }
    for var in ["USERNAME", "USER"] {
        if let Ok(user) = std::env::var(var)
            && user.len() >= 2
        {
            out = out.replace(&format!("\\{user}\\"), "\\<user>\\");
            out = out.replace(&format!("/{user}/"), "/<user>/");
        }
    }
    out
}