//! About and diagnostics windows.

use super::{origin_label, ToolboxApp};
use hema_ui::theme;
use crate::i18n::fmt;
use crate::launcher::{Check, TOOLS};
use crate::settings;
use eframe::egui::{self, RichText};
use egui_phosphor::regular as icon;

impl ToolboxApp {
    pub(super) fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let t = self.tr();
        egui::Window::new(t.help_title)
            .open(&mut self.about_open)
            .resizable(false)
            .collapsible(false)
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(icon::TOOLBOX).size(28.0).color(theme::ACCENT));
                    ui.label(t.help_body);
                });
            });
    }

    pub(super) fn diag_window(&mut self, ctx: &egui::Context) {
        if !self.diag_open {
            return;
        }
        let t = self.tr();
        let detections = &self.detections;
        egui::Window::new(t.diag_title)
            .open(&mut self.diag_open)
            .collapsible(false)
            .default_width(620.0)
            .show(ctx, |ui| {
                let show = |p: Option<std::path::PathBuf>| {
                    p.map(|p| p.display().to_string()).unwrap_or_else(|| "-".into())
                };
                egui::Grid::new("diag_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label(RichText::new(t.diag_version).strong());
                    ui.label(env!("CARGO_PKG_VERSION"));
                    ui.end_row();
                    ui.label(RichText::new(t.diag_settings).strong());
                    ui.label(RichText::new(show(settings::settings_path())).monospace());
                    ui.end_row();
                    ui.label(RichText::new(t.diag_log).strong());
                    ui.label(RichText::new(show(settings::log_path())).monospace());
                    ui.end_row();
                });
                if let Some(dir) = settings::data_dir()
                    && ui.button(theme::label(icon::FOLDER_OPEN, t.open_folder, false)).clicked()
                {
                    let _ = std::fs::create_dir_all(&dir);
                    // explorer.exe started directly with the folder as its
                    // only argument - no shell involved.
                    if let Err(e) = std::process::Command::new("explorer.exe").arg(&dir).spawn() {
                        settings::log(&format!("open data folder failed: {e}"));
                    }
                }

                ui.separator();
                ui.label(RichText::new(t.diag_checked).strong());
                for (spec, det) in TOOLS.iter().zip(detections) {
                    ui.add_space(4.0);
                    ui.label(RichText::new(spec.name).strong());
                    egui::Grid::new(spec.id).num_columns(3).spacing([10.0, 4.0]).show(ui, |ui| {
                        for (origin, path, check) in &det.checked {
                            let (text, color) = match check {
                                Check::Ok => (t.check_ok.to_string(), theme::OK),
                                Check::ExeMissing => (t.check_missing.to_string(), ui.visuals().weak_text_color()),
                                Check::CompanionMissing(f) => {
                                    (fmt(t.check_companion, &[("file", f)]), theme::ERROR)
                                }
                            };
                            ui.label(RichText::new(text).color(color));
                            ui.label(RichText::new(origin_label(t, *origin)).weak());
                            ui.label(RichText::new(path.display().to_string()).monospace().small());
                            ui.end_row();
                        }
                    });
                }
            });
    }
}
