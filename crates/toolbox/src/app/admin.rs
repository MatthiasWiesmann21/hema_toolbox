//! Supporter area: admin password login and the protected pro tools.
//!
//! The session only lives in memory and ends as soon as the supporter
//! leaves the area (back, Esc or sign out).

use super::{centered_column, theme, Screen, ToolboxApp};
use hema_ui::auth::{self, Gate, Login};
use crate::i18n::fmt;
use crate::i18n::Tr;
use crate::settings;
use eframe::egui::{self, RichText};
use egui_phosphor::regular as icon;
use std::time::Instant;

#[derive(Default)]
pub(super) struct LoginState {
    password: String,
    error: Option<String>,
    focus_set: bool,
    /// Kept across sessions so leaving the screen does not reset throttling.
    gate: Gate,
}

impl LoginState {
    pub(super) fn reset(&mut self) {
        self.password.clear();
        self.error = None;
        self.focus_set = false;
    }
}

/// Planned protected tools. Stable ids for later permissions / updates.
struct ProTool {
    #[allow(dead_code)]
    id: &'static str,
    icon: &'static str,
    text: fn(&Tr) -> (&'static str, &'static str),
}

const PRO_TOOLS: [ProTool; 5] = [
    ProTool { id: "script_center", icon: icon::TERMINAL_WINDOW, text: |t| (t.pro_scripts, t.pro_scripts_desc) },
    ProTool { id: "wifi_analyzer", icon: icon::WIFI_HIGH, text: |t| (t.pro_wifi, t.pro_wifi_desc) },
    ProTool { id: "m365_toolkit", icon: icon::ENVELOPE_SIMPLE, text: |t| (t.pro_m365, t.pro_m365_desc) },
    ProTool { id: "network_system", icon: icon::NETWORK, text: |t| (t.pro_network, t.pro_network_desc) },
    ProTool { id: "log_collector", icon: icon::FILE_TEXT, text: |t| (t.pro_logs, t.pro_logs_desc) },
];

impl ToolboxApp {
    pub(super) fn admin_login(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let hash = auth::configured_hash();
        let mut submit = false;

        ui.add_space(((ui.available_height() - 330.0) / 2.0).max(8.0));
        centered_column(ui, 400.0, |ui| {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(icon::LOCK_KEY).size(40.0).color(theme::ACCENT));
                    ui.label(RichText::new(t.admin_title).size(20.0).strong());
                    ui.label(RichText::new(t.admin_subtitle).weak());
                });
                ui.add_space(14.0);

                if hash.is_none() {
                    ui.label(RichText::new(t.login_not_configured).color(theme::WARN));
                    return;
                }
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.login.password)
                        .password(true)
                        .hint_text(t.password)
                        .desired_width(f32::INFINITY),
                );
                if !self.login.focus_set {
                    field.request_focus();
                    self.login.focus_set = true;
                }
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                ui.add_space(8.0);
                let button = theme::primary(theme::label(icon::SIGN_IN, t.login, false))
                    .min_size(egui::vec2(ui.available_width(), 34.0));
                if ui
                    .add_enabled(!self.login.password.is_empty(), button)
                    .clicked()
                {
                    submit = true;
                }
                if let Some(err) = &self.login.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(err).color(theme::ERROR));
                }
            });
        });

        if submit && !self.login.password.is_empty() {
            let result = self
                .login
                .gate
                .try_login(hash.as_deref(), &self.login.password, Instant::now());
            self.login.password.clear();
            self.login.focus_set = false;
            settings::log(&format!("supporter login: {result:?}"));
            match result {
                Login::Ok => {
                    self.login.error = None;
                    self.screen = Screen::Admin;
                    self.status = None;
                }
                Login::Wrong => self.login.error = Some(t.login_wrong.into()),
                Login::Locked(secs) => {
                    self.login.error = Some(fmt(t.login_locked, &[("secs", &secs)]));
                }
                Login::NotConfigured => self.login.error = Some(t.login_not_configured.into()),
            }
        }
    }

    pub(super) fn admin(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let mut logout = false;
        let mut launch_sc = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            centered_column(ui, 860.0, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::SHIELD_CHECK).size(32.0).color(theme::ACCENT));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(t.pro_title).size(24.0).strong());
                        ui.label(RichText::new(t.pro_subtitle).weak());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(theme::label(icon::SIGN_OUT, t.logout, false)).clicked() {
                            logout = true;
                        }
                    });
                });
                ui.add_space(14.0);

                let cols = if ui.available_width() > 620.0 { 2 } else { 1 };
                let gap = 12.0;
                let w = (ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32;
                for row in PRO_TOOLS.chunks(cols) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for tool in row {
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                let sc = (tool.id == "script_center").then_some(&self.script_center);
                                if let Some(exe) = pro_card(ui, t, tool, sc) {
                                    launch_sc = Some(exe);
                                }
                            });
                        }
                    });
                    ui.add_space(gap);
                }
            });
        });
        if let Some(exe) = launch_sc {
            self.launch(&crate::launcher::SCRIPT_CENTER, &exe);
        }
        if logout {
            settings::log("supporter logout");
            self.go(Screen::Home);
            self.status = Some(t.msg_logged_out.into());
        }
    }
}

/// Renders one pro tool card. Returns the exe to launch when its start
/// button was clicked. `sc` is the detection for the Script Center card.
fn pro_card(
    ui: &mut egui::Ui,
    t: &Tr,
    tool: &ProTool,
    sc: Option<&crate::launcher::Detection>,
) -> Option<std::path::PathBuf> {
    let (name, desc) = (tool.text)(t);
    let mut launch = None;
    theme::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(96.0);
        ui.horizontal_top(|ui| {
            ui.label(RichText::new(tool.icon).size(30.0).color(theme::ACCENT));
            ui.add_space(4.0);
            ui.vertical(|ui| {
                match sc {
                    // Implemented tool: real status, path and start button.
                    Some(det) => {
                        let (status_text, status_color) = super::status_label(t, &det.status);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(name).size(16.0).strong());
                            theme::pill(ui, status_text, status_color.gamma_multiply(0.18), status_color);
                        });
                        ui.label(RichText::new(desc).weak());
                        match &det.exe {
                            Some(exe) => {
                                let origin = det.origin.map(|o| super::origin_label(t, o)).unwrap_or("");
                                let path = exe.display().to_string();
                                ui.add(
                                    egui::Label::new(RichText::new(format!("{origin} · {path}")).small().weak())
                                        .truncate(),
                                )
                                .on_hover_text(path);
                            }
                            None => {
                                ui.label(RichText::new(t.pro_not_installed).small().weak());
                            }
                        }
                        ui.add_space(6.0);
                        let ready = det.ready_exe();
                        if ui
                            .add_enabled(ready.is_some(), theme::primary(theme::label(icon::PLAY, t.launch, false)))
                            .on_hover_text(t.launch_tip)
                            .clicked()
                            && let Some(exe) = ready
                        {
                            launch = Some(exe.to_path_buf());
                        }
                    }
                    // Placeholder for the planned tools.
                    None => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(name).size(16.0).strong());
                            theme::pill(ui, t.coming_soon, theme::WARN.gamma_multiply(0.15), theme::WARN);
                        });
                        ui.label(RichText::new(desc).weak());
                        ui.add_space(6.0);
                        ui.add_enabled(false, egui::Button::new(theme::label(icon::PLAY, t.launch, false)))
                            .on_disabled_hover_text(t.coming_soon);
                    }
                }
            });
        });
    });
    launch
}
