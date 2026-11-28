//! Customer tools screen: one card per tool in `TOOLS`.

use super::{centered_column, origin_label, status_label, theme, ToolboxApp};
use crate::i18n::fmt;
use crate::i18n::Tr;
use crate::launcher::{Detection, ToolSpec, TOOLS};
use crate::settings;
use eframe::egui::{self, RichText};
use egui_phosphor::regular as icon;
use std::path::PathBuf;

enum CardAction {
    Launch(PathBuf),
    Browse,
    Reset,
}

impl ToolboxApp {
    pub(super) fn tools(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let mut clicked = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            centered_column(ui, 760.0, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::TOOLBOX).size(30.0).color(theme::ACCENT));
                    ui.label(RichText::new(t.home_tools_title).size(24.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(theme::label(icon::ARROW_CLOCKWISE, t.refresh, false))
                            .on_hover_text(t.refresh_tip)
                            .clicked()
                        {
                            self.detect_all();
                            self.status = Some(t.msg_refreshed.into());
                        }
                    });
                });
                ui.add_space(12.0);
                for (i, spec) in TOOLS.iter().enumerate() {
                    let has_override = self.settings.tool_paths.contains_key(spec.id);
                    if let Some(det) = self.detections.get(i)
                        && let Some(a) = tool_card(ui, t, spec, det, has_override)
                    {
                        clicked = Some((*spec, a));
                    }
                    ui.add_space(10.0);
                }
            });
        });
        match clicked {
            Some((spec, CardAction::Launch(exe))) => {
                self.launch(spec, &exe);
            }
            Some((spec, CardAction::Browse)) => self.browse(spec),
            Some((spec, CardAction::Reset)) => self.reset_path(spec),
            None => {}
        }
    }

    fn browse(&mut self, spec: &ToolSpec) {
        let t = self.tr();
        let mut dialog = rfd::FileDialog::new().add_filter(t.exe_filter, &["exe"]);
        let current = TOOLS
            .iter()
            .position(|s| s.id == spec.id)
            .and_then(|i| self.detections.get(i)?.exe.as_ref()?.parent().map(|p| p.to_path_buf()));
        if let Some(dir) = current {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.settings.tool_paths.insert(spec.id.to_string(), path);
            settings::save(&self.settings);
            self.detect_all();
            self.status = Some(fmt(t.msg_path_set, &[("name", &spec.name)]));
        }
    }

    fn reset_path(&mut self, spec: &ToolSpec) {
        self.settings.tool_paths.remove(spec.id);
        settings::save(&self.settings);
        self.detect_all();
        self.status = Some(fmt(self.tr().msg_auto, &[("name", &spec.name)]));
    }
}

fn tool_card(
    ui: &mut egui::Ui,
    t: &Tr,
    spec: &ToolSpec,
    det: &Detection,
    has_override: bool,
) -> Option<CardAction> {
    let (status_text, status_color) = status_label(t, &det.status);
    let mut action = None;
    theme::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.label(RichText::new(tool_icon(spec.id)).size(36.0).color(theme::ACCENT));
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(spec.name).size(16.0).strong());
                    theme::pill(ui, status_text, status_color.gamma_multiply(0.18), status_color);
                });
                ui.label(RichText::new(tool_desc(t, spec.id)).weak());
                ui.add_space(4.0);
                match &det.exe {
                    Some(exe) => {
                        let origin = det.origin.map(|o| origin_label(t, o)).unwrap_or("");
                        let path = exe.display().to_string();
                        ui.add(
                            egui::Label::new(RichText::new(format!("{origin} · {path}")).small().weak())
                                .truncate(),
                        )
                        .on_hover_text(path);
                    }
                    None => {
                        ui.label(RichText::new(t.hint_not_found).small().weak());
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ready = det.ready_exe();
                    if ui
                        .add_enabled(ready.is_some(), theme::primary(theme::label(icon::PLAY, t.launch, false)))
                        .on_hover_text(t.launch_tip)
                        .clicked()
                        && let Some(exe) = ready
                    {
                        action = Some(CardAction::Launch(exe.to_path_buf()));
                    }
                    if ui
                        .button(theme::label(icon::FOLDER_OPEN, t.browse, false))
                        .on_hover_text(t.browse_tip)
                        .clicked()
                    {
                        action = Some(CardAction::Browse);
                    }
                    if has_override
                        && ui
                            .button(theme::label(icon::MAGIC_WAND, t.auto, false))
                            .on_hover_text(t.auto_tip)
                            .clicked()
                    {
                        action = Some(CardAction::Reset);
                    }
                });
            });
        });
    });
    action
}

fn tool_icon(id: &str) -> &'static str {
    match id {
        "hema_pdf_tool" => icon::FILE_PDF,
        _ => icon::WRENCH,
    }
}

fn tool_desc(t: &Tr, id: &str) -> &'static str {
    match id {
        "hema_pdf_tool" => t.pdf_desc,
        _ => "",
    }
}

