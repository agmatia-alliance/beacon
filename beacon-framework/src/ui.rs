use crate::config::{
    read_last_payload, read_settings_view, rotate_anonymous_id, update_collection, update_enabled,
};
use crate::models::BeaconCommand;
use crate::{BeaconInner, TelemetrySettingsView};
use eframe::egui::{self, Color32, FontFamily, RichText, Stroke, Visuals};
use std::sync::atomic::Ordering;
use std::sync::Arc;

const BG_COLOR: Color32 = Color32::from_rgb(18, 18, 20);

pub(crate) fn open_settings_window(
    app_name: &str,
    inner: Arc<BeaconInner>,
) -> Result<(), String> {
    let settings = read_settings_view(app_name).map_err(|e| e.to_string())?;
    let last_payload = read_last_payload(app_name).unwrap_or_else(|| {
        "{\n  \"info\": \"No telemetry batches have been generated for this application yet.\"\n}"
            .to_string()
    });

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!("Telemetry — {app_name}"))
        .with_inner_size([480.0, 560.0])
        .with_min_inner_size([400.0, 440.0]);

    #[cfg(target_os = "macos")]
    {
        viewport = viewport
            .with_fullsize_content_view(true)
            .with_title_shown(false);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let app_title = app_name.to_string();
    eframe::run_native(
        "Agmatia Beacon Settings",
        options,
        Box::new(move |cc| {
            apply_monochrome_theme(&cc.egui_ctx);

            #[cfg(target_os = "windows")]
            apply_windows_titlebar_color(cc, BG_COLOR);

            Ok(Box::new(BeaconSettingsApp {
                app_name: app_title,
                inner,
                settings,
                last_payload,
                status_note: None,
            }))
        }),
    )
        .map_err(|e| e.to_string())
}

struct BeaconSettingsApp {
    app_name: String,
    inner: Arc<BeaconInner>,
    settings: TelemetrySettingsView,
    last_payload: String,
    status_note: Option<String>,
}

impl eframe::App for BeaconSettingsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);

            #[cfg(target_os = "macos")]
            ui.add_space(22.0);

            ui.heading(format!("Diagnostics & Telemetry ({})", self.app_name));
            ui.label(
                RichText::new(
                    "Data is collected strictly with your consent, without hardware fingerprinting or file access.",
                )
                    .color(Color32::from_gray(170)),
            );

            ui.separator();

            if self.settings.blocked_by_dnt {
                egui::Frame::default()
                    .fill(Color32::from_rgb(45, 32, 32))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(130, 70, 70)))
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.label(
                            "DO_NOT_TRACK=1 is set in your environment. Telemetry transmission is disabled.",
                        );
                    });
            }

            if ui
                .checkbox(&mut self.settings.enabled, "Enable anonymous telemetry")
                .changed()
                && let Ok(allowed) = update_enabled(&self.app_name, self.settings.enabled)
            {
                self.inner.active.store(allowed, Ordering::Release);
                let _ = self.inner.queue.push(BeaconCommand::ReloadConfig);
                self.status_note = Some("Settings saved.".to_string());
            }

            ui.add_enabled_ui(self.settings.enabled && !self.settings.blocked_by_dnt, |ui| {
                ui.indent("collection_group", |ui| {
                    let mut changed = false;
                    changed |= ui
                        .checkbox(&mut self.settings.crash_reports, "Crash reports (panic traces)")
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut self.settings.environment,
                            "Environment (OS, architecture, app version)",
                        )
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut self.settings.metrics,
                            "Performance metrics and module events",
                        )
                        .changed();

                    if changed
                        && update_collection(
                        &self.app_name,
                        self.settings.crash_reports,
                        self.settings.environment,
                        self.settings.metrics,
                    )
                        .is_ok()
                    {
                        let _ = self.inner.queue.push(BeaconCommand::ReloadConfig);
                        self.status_note = Some("Collection categories updated.".to_string());
                    }
                });
            });

            ui.separator();

            ui.horizontal(|ui| {
                ui.label("Anonymous ID:");
                ui.label(
                    RichText::new(&self.settings.anonymous_id)
                        .family(FontFamily::Monospace)
                        .color(Color32::from_gray(210)),
                );
                if ui.button("Reset ID").clicked()
                    && let Ok(new_id) = rotate_anonymous_id(&self.app_name)
                {
                    self.settings.anonymous_id = new_id;
                    let _ = self.inner.queue.push(BeaconCommand::ReloadConfig);
                    self.status_note = Some("Generated a new random ID.".to_string());
                }
            });

            if let Some(note) = &self.status_note {
                ui.label(RichText::new(note).color(Color32::from_gray(160)).small());
            }

            ui.separator();

            ui.horizontal(|ui| {
                ui.label("Last generated JSON payload:");
                if ui.button("Refresh").clicked()
                    && let Some(fresh) = read_last_payload(&self.app_name)
                {
                    self.last_payload = fresh;
                }
            });

            egui::ScrollArea::vertical()
                .max_height(220.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.last_payload)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .interactive(false),
                    );
                });
        });
    }
}

fn apply_monochrome_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG_COLOR;
    visuals.window_fill = BG_COLOR;
    visuals.extreme_bg_color = Color32::from_rgb(12, 12, 14);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(32, 32, 36);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(44, 44, 50);
    visuals.widgets.active.bg_fill = Color32::from_rgb(56, 56, 64);
    visuals.selection.bg_fill = Color32::from_rgb(75, 75, 85);
    ctx.set_visuals(visuals);
}

#[cfg(target_os = "windows")]
fn apply_windows_titlebar_color(cc: &eframe::CreationContext<'_>, color: Color32) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const core::ffi::c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    let Ok(handle) = cc.window_handle() else {
        return;
    };

    if let RawWindowHandle::Win32(win32) = handle.as_raw() {
        let hwnd = win32.hwnd.get();
        // Win32 COLORREF використовує формат 0x00BBGGRR
        let colorref: u32 =
            (u32::from(color.b()) << 16) | (u32::from(color.g()) << 8) | u32::from(color.r());

        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                (&raw const colorref).cast(),
                size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&raw const colorref).cast(),
                size_of::<u32>() as u32,
            );
        }
    }
}