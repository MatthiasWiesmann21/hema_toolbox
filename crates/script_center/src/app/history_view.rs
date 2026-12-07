//! History tab: past runs of the selected item, replayable output.

use super::{failed_run, ScriptCenterApp, Selection, Tab};
use crate::history::{self, format_local};
use crate::library::Library;
use eframe::egui::{self, RichText};
use egui_phosphor::regular as icon;
use hema_ui::theme;

impl ScriptCenterApp {
    fn selected_item_key(&self) -> Option<String> {
        match self.selection.as_ref()? {
            Selection::Task(id) => Some(format!("task:{id}")),
            Selection::Script(_) => self.selected_script().map(Library::item_key),
        }
    }

    pub(super) fn history_tab(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let Some(key) = self.selected_item_key() else { return };
        let Some(dir) = self.library.as_ref().map(Library::history_dir) else { return };
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(theme::label(icon::FOLDER_OPEN, t.history_folder, false)).clicked() {
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = hema_ui::process::open_folder(&dir);
                }
            });
        });
        let runs: Vec<_> = self.history.iter().filter(|r| r.item == key).cloned().collect();
        if runs.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(t.history_empty).weak()));
            return;
        }
        let mut show = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Grid::new("history").num_columns(4).striped(true).spacing([16.0, 6.0]).show(ui, |ui| {
                for r in &runs {
                    ui.label(format_local(r.started_unix()));
                    let (color, status) = match r.exit_code {
                        Some(0) => (theme::OK, format!("{}  0", icon::CHECK_CIRCLE)),
                        Some(c) => (theme::ERROR, format!("{}  {c}", icon::X_CIRCLE)),
                        None => (theme::WARN, format!("{}  {}", icon::PROHIBIT, t.history_cancelled)),
                    };
                    ui.label(RichText::new(status).color(color));
                    let mut info = format!("{:.1} s", r.elapsed_ms as f64 / 1000.0);
                    if r.elevated {
                        info.push_str(&format!(" · {}", t.badge_admin));
                    }
                    if r.edited {
                        info.push_str(&format!(" · {}", t.history_edited));
                    }
                    for a in &r.args {
                        info.push_str(&format!(" · {}={}", a.name, a.value));
                    }
                    ui.label(RichText::new(info).small().weak());
                    if ui.button(theme::label(icon::TERMINAL, t.history_show, false)).clicked() {
                        show = Some(r.clone());
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(r) = show {
            let title = format!("{}: {} — {}", t.history_prefix, r.title, format_local(r.started_unix()));
            let mut run = failed_run(title, history::output(&dir, &r.id));
            run.finished = Some(r.exit_code);
            run.elapsed_ms = r.elapsed_ms as u128;
            self.run = Some(run);
            self.tab = Tab::Output;
        }
    }
}
