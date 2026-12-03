use beacon_framework::{BeaconClient, BeaconOptions};
use std::borrow::Cow;
use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

/// Непрозорий дескриптор клієнта телеметрії для C / C++
pub struct BeaconHandle(BeaconClient);

/// Базова структура прапорців налаштувань (POD)
#[repr(C)]
pub struct CTelemetrySettings {
    pub enabled: bool,
    pub blocked_by_dnt: bool,
    pub crash_reports: bool,
    pub environment: bool,
    pub metrics: bool,
}

/// Ініціалізує клієнт телеметрії. Повертає NULL у разі помилки параметрів.
/// `custom_endpoint` може бути NULL або порожнім рядком для використання стандартного сервера.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beacon_init(
    app_name: *const c_char,
    app_version: *const c_char,
    custom_endpoint: *const c_char,
) -> *mut BeaconHandle {
    catch_unwind(|| {
        let name = unsafe { cstr_to_string(app_name) }?;
        let version = unsafe { cstr_to_string(app_version) }?;
        let endpoint = unsafe { cstr_to_string(custom_endpoint) }.filter(|s| !s.is_empty());

        let client = BeaconClient::init(BeaconOptions {
            app_name: Cow::Owned(name),
            app_version: Cow::Owned(version),
            custom_endpoint: endpoint,
        });

        Some(Box::into_raw(Box::new(BeaconHandle(client))))
    })
        .ok()
        .flatten()
        .unwrap_or(ptr::null_mut())
}

/// Неблокуючий запис події в чергу
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beacon_record_event(
    handle: *const BeaconHandle,
    category: *const c_char,
    name: *const c_char,
) {
    if handle.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let cat = unsafe { cstr_to_string(category) };
        let evt = unsafe { cstr_to_string(name) };
        if let (Some(c), Some(n)) = (cat, evt) {
            unsafe { &(*handle).0 }.record_event(Cow::Owned(c), Cow::Owned(n));
        }
    }));
}

/// Неблокуючий запис числової метрики в чергу
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beacon_record_metric(
    handle: *const BeaconHandle,
    key: *const c_char,
    value: f64,
) {
    if handle.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(k) = unsafe { cstr_to_string(key) } {
            unsafe { &(*handle).0 }.record_metric(Cow::Owned(k), value);
        }
    }));
}

/// Зчитує поточні прапорці налаштувань у структуру `out_settings`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beacon_get_settings(
    handle: *const BeaconHandle,
    out_settings: *mut CTelemetrySettings,
) -> bool {
    if handle.is_null() || out_settings.is_null() {
        return false;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let Ok(s) = unsafe { &(*handle).0 }.settings() else {
            return false;
        };
        unsafe {
            *out_settings = CTelemetrySettings {
                enabled: s.enabled,
                blocked_by_dnt: s.blocked_by_dnt,
                crash_reports: s.crash_reports,
                environment: s.environment,
                metrics: s.metrics,
            };
        }
        true
    }))
        .unwrap_or(false)
}

/// Зберігає нові налаштування та миттєво оновлює стан фонового воркера
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beacon_apply_settings(
    handle: *const BeaconHandle,
    enabled: bool,
    crash_reports: bool,
    environment: bool,
    metrics: bool,
) -> bool {
    if handle.is_null() {
        return false;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let client = unsafe { &(*handle).0 };
        client.set_enabled(enabled).is_ok()
            && client
            .set_collection(crash_reports, environment, metrics)
            .is_ok()
    }))
        .unwrap_or(false)
}

/// Повертає поточний випадковий UUID v4. Рядок потрібно звільнити через `beacon_free_string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beacon_get_anonymous_id(handle: *const BeaconHandle) -> *mut c_char {
    if handle.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(AssertUnwindSafe(|| {
        let s = unsafe { &(*handle).0 }.settings().ok()?;
        CString::new(s.anonymous_id).ok().map(CString::into_raw)
    }))
        .ok()
        .flatten()
        .unwrap_or(ptr::null_mut())
}

/// Генерує новий UUID v4 і повертає його. Рядок потрібно звільнити через `beacon_free_string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beacon_reset_anonymous_id(handle: *const BeaconHandle) -> *mut c_char {
    if handle.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(AssertUnwindSafe(|| {
        let new_id = unsafe { &(*handle).0 }.reset_anonymous_id().ok()?;
        CString::new(new_id).ok().map(CString::into_raw)
    }))
        .ok()
        .flatten()
        .unwrap_or(ptr::null_mut())
}

/// Повертає відформатований JSON останнього сформованого пакета або NULL.
/// Рядок потрібно звільнити через `beacon_free_string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beacon_inspect_last_payload(handle: *const BeaconHandle) -> *mut c_char {
    if handle.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(AssertUnwindSafe(|| {
        let json = unsafe { &(*handle).0 }.inspect_last_payload()?;
        CString::new(json).ok().map(CString::into_raw)
    }))
        .ok()
        .flatten()
        .unwrap_or(ptr::null_mut())
}

/// Відкриває нативне вікно налаштувань (викликати лише з головного UI-потоку)
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beacon_open_settings_ui(handle: *const BeaconHandle) -> bool {
    if handle.is_null() {
        return false;
    }

    // #[cfg(feature = "stock-ui")]
    // {
    //     catch_unwind(AssertUnwindSafe(|| {
    //         unsafe { &(*handle).0 }.open_settings_ui().is_ok()
    //     }))
    //         .unwrap_or(false)
    // }
    //
    // #[cfg(not(feature = "stock-ui"))]
    // {
        false
    // }
}

/// Звільняє пам'ять рядка, повернутого функціями `beacon_*`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beacon_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        let _ = unsafe { CString::from_raw(ptr) };
    }
}

/// Завершує роботу фонового потоку, скидає буфер і звільняє дескриптор
#[unsafe(no_mangle)]
pub unsafe extern "C" fn beacon_shutdown(handle: *mut BeaconHandle) {
    if !handle.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            drop(unsafe { Box::from_raw(handle) });
        }));
    }
}

unsafe fn cstr_to_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .ok()
        .map(str::to_owned)
}