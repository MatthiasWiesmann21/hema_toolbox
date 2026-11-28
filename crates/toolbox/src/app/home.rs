//! Start page: two large choices side by side, supporter entry below.

use super::{Screen, ToolboxApp};
use hema_ui::theme;
use eframe::egui::{self, RichText};
use egui_phosphor::regular as icon;

const GAP: f32 = 24.0;

impl ToolboxApp {
    pub(super) fn home(&mut self, ui: &mut egui::Ui) {
        // Keyboard: 1 = help, 2 = tools, 3 = supporter. Also documents the
        // order for keyboard-minded users and makes the flow testable.
        let key_choice = if ui.input(|i| i.key_pressed(egui::Key::Num1)) {
            Some(Screen::Support)
        } else if ui.input(|i| i.key_pressed(egui::Key::Num2)) {
            Some(Screen::Tools)
        } else if ui.input(|i| i.key_pressed(egui::Key::Num3)) {
            Some(Screen::AdminLogin)
        } else {
            None
        };
        let t = self.tr();
        let avail = ui.available_size();
        // Side by side when there is room, stacked on narrow windows.
        let stacked = avail.x < 2.0 * 260.0 + GAP + 40.0;
        let tile = if stacked {
            egui::vec2(avail.x.min(420.0), 200.0)
        } else {
            let w = ((avail.x - GAP - 40.0) / 2.0).clamp(260.0, 340.0);
            egui::vec2(w, (w * 0.72).clamp(210.0, 250.0))
        };
        let tiles_h = if stacked { 2.0 * tile.y + GAP } else { tile.y };
        let content_h = 64.0 + 34.0 + 26.0 + 28.0 + tiles_h + 28.0 + 32.0;

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.add_space(((avail.y - content_h) / 2.0).max(8.0));
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(icon::TOOLBOX).size(52.0).color(theme::ACCENT));
                ui.label(RichText::new(t.home_title).size(28.0).strong());
                ui.label(RichText::new(t.home_subtitle).size(16.0).weak());
            });
            ui.add_space(28.0);

            let help = |ui: &mut egui::Ui| {
                theme::big_choice(ui, tile, icon::LIFEBUOY, t.home_help_title, t.home_help_desc, theme::WARN)
                    .clicked()
            };
            let tools = |ui: &mut egui::Ui| {
                theme::big_choice(ui, tile, icon::TOOLBOX, t.home_tools_title, t.home_tools_desc, theme::ACCENT)
                    .clicked()
            };
            let (help_clicked, tools_clicked) = if stacked {
                ui.vertical_centered(|ui| {
                    let h = help(ui);
                    ui.add_space(GAP);
                    (h, tools(ui))
                })
                .inner
            } else {
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - 2.0 * tile.x - GAP) / 2.0).max(0.0));
                    let h = help(ui);
                    ui.add_space(GAP);
                    (h, tools(ui))
                })
                .inner
            };
            let mut choice = key_choice;
            if help_clicked {
                choice = Some(Screen::Support);
            }
            if tools_clicked {
                choice = Some(Screen::Tools);
            }

            ui.add_space(28.0);
            ui.vertical_centered(|ui| {
                let supporter = egui::Button::new(
                    RichText::new(format!("{}  {}", icon::SHIELD_CHECK, t.home_supporter)).weak(),
                )
                .frame_when_inactive(false);
                if ui.add(supporter).on_hover_text(t.home_supporter_tip).clicked() {
                    choice = Some(Screen::AdminLogin);
                }
            });

            if let Some(screen) = choice {
                self.go(screen);
            }
        });
    }
}
