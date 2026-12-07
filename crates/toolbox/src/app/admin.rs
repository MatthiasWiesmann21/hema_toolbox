//! Supporter area: admin password login and the protected pro tools.
//!
//! The session only lives in memory and ends as soon as the supporter
//! leaves the area (back, Esc or sign out).

use super::{centered_column, theme, Screen, ToolboxApp};
use hema_ui::auth::{self, Gate, Idle, Login};
use crate::i18n::fmt;
use crate::i18n::Tr;
use crate::settings;
use eframe::egui::{self, RichText};
use egui_phosphor::regular as icon;
use std::time::SystemTime;

#[derive(Default)]
pub(super) struct LoginState {
    password: String,
    pub(super) error: Option<String>,
    focus_set: bool,
    /// Throttle state, persisted and shared with the other hema apps.
    gate: Gate,
    pub(super) idle: Idle,
}

impl LoginState {
    pub(super) fn reset(&mut self) {
        self.password.clear();
        self.error = None;
        self.focus_set = false;
    }
}

/// Protected tools, wired to their launcher specs.
struct ProTool {
    spec: &'static crate::launcher::ToolSpec,
    icon: &'static str,
    text: fn(&Tr) -> (&'static str, &'static str),
}

const PRO_TOOLS: [ProTool; 7] = [
    ProTool { spec: &crate::launcher::SCRIPT_CENTER, icon: icon::TERMINAL_WINDOW, text: |t| (t.pro_scripts, t.pro_scripts_desc) },
    ProTool { spec: &crate::launcher::WIFI_ANALYZER, icon: icon::WIFI_HIGH, text: |t| (t.pro_wifi, t.pro_wifi_desc) },
    ProTool { spec: &crate::launcher::M365_TOOLKIT, icon: icon::ENVELOPE_SIMPLE, text: |t| (t.pro_m365, t.pro_m365_desc) },
    ProTool { spec: &crate::launcher::NETWORK_SYSTEM, icon: icon::NETWORK, text: |t| (t.pro_network, t.pro_network_desc) },
    ProTool { spec: &crate::launcher::LOG_COLLECTOR, icon: icon::FILE_TEXT, text: |t| (t.pro_logs, t.pro_logs_desc) },
    ProTool { spec: &crate::launcher::PRINTER_TOOLKIT, icon: icon::PRINTER, text: |t| (t.pro_printer, t.pro_printer_desc) },
    ProTool { spec: &crate::launcher::WINDOWS_UPDATE, icon: icon::ARROWS_CLOCKWISE, text: |t| (t.pro_wu, t.pro_wu_desc) },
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
                .try_login(hash.as_deref(), &self.login.password, SystemTime::now());
            self.login.password.clear();
            self.login.focus_set = false;
            settings::log(&format!("supporter login: {result:?}"));
            match result {
                Login::Ok => {
                    self.login.error = None;
                    self.login.idle.touch();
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
        let mut action = None;
        let mut upd_action = None;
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

                upd_action = self.update_card(ui);

                let cols = if ui.available_width() > 620.0 { 2 } else { 1 };
                let gap = 12.0;
                let w = (ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32;
                for row in PRO_TOOLS.chunks(cols) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for tool in row {
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                let det = crate::launcher::SUPPORTER_TOOLS
                                    .iter()
                                    .position(|s| s.id == tool.spec.id)
                                    .and_then(|i| self.supporter.get(i));
                                let bundle = self
                                    .bundles
                                    .iter()
                                    .find(|b| b.tool_id == crate::manage::installer_stem(tool.spec));
                                let job = self.manage_job.as_ref().map(|j| (j.tool_id, j.uninstalling));
                                if let Some(act) = pro_card(ui, t, tool, det, bundle, job) {
                                    action = Some((tool.spec, act));
                                }
                            });
                        }
                    });
                    ui.add_space(gap);
                }
            });
        });
        if let Some((spec, act)) = action {
            match act {
                CardAction::Launch(exe) => {
                    self.launch(spec, &exe);
                }
                CardAction::Install => self.start_install(spec),
                CardAction::UninstallAsk => self.uninstall_pending = Some(spec),
            }
        }
        match upd_action {
            Some(UpdAction::Check) => self.start_update_check(),
            Some(UpdAction::DownloadAll) => self.start_update_download(),
            Some(UpdAction::SelfUpdateAsk) => self.self_update_confirm = true,
            None => {}
        }
        self.uninstall_modal(ui);
        self.self_update_modal(ui);
        if logout {
            settings::log("supporter logout");
            self.go(Screen::Home);
            self.status = Some(t.msg_logged_out.into());
        }
    }

    /// Confirmation modal for uninstalling a supporter tool.
    fn uninstall_modal(&mut self, ui: &mut egui::Ui) {
        let Some(spec) = self.uninstall_pending else { return };
        let t = self.tr();
        let mut close = false;
        let mut confirm = false;
        egui::Modal::new(egui::Id::new("uninstall_modal")).show(ui.ctx(), |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(fmt(t.uninstall_title, &[("name", &spec.name)])).size(17.0).strong());
            ui.add_space(6.0);
            ui.label(RichText::new(t.uninstall_body).weak());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let danger = egui::Button::new(RichText::new(t.pro_uninstall).color(egui::Color32::WHITE)).fill(theme::ERROR);
                if ui.add(danger).clicked() {
                    confirm = true;
                }
                if ui.button(t.cancel).clicked() {
                    close = true;
                }
            });
        });
        if confirm {
            let exe = crate::launcher::SUPPORTER_TOOLS
                .iter()
                .position(|s| s.id == spec.id)
                .and_then(|i| self.supporter.get(i))
                .and_then(|d| d.exe.clone());
            if let Some(exe) = exe {
                self.start_uninstall(spec, exe);
            }
            self.uninstall_pending = None;
        } else if close {
            self.uninstall_pending = None;
        }
    }

    /// The online update card at the top of the supporter area: manual
    /// check button, results, downloads. Everything degrades gracefully
    /// when offline — the bundled installers remain the fallback.
    fn update_card(&mut self, ui: &mut egui::Ui) -> Option<UpdAction> {
        let t = self.tr();
        let mut action = None;
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::CLOUD_ARROW_DOWN).size(20.0).color(theme::ACCENT));
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let busy = self.update_check.is_some() || self.update_dl.is_some() || self.self_update_dl.is_some();
                        if ui
                            .add_enabled(!busy, egui::Button::new(theme::label(icon::CLOUD_ARROW_DOWN, t.upd_check, false)))
                            .clicked()
                        {
                            action = Some(UpdAction::Check);
                        }
                        if self.update_check.is_some() {
                            ui.spinner();
                            ui.label(RichText::new(t.upd_checking).weak());
                        } else if self.update_dl.is_some() || self.self_update_dl.is_some() {
                            ui.spinner();
                            ui.label(RichText::new(t.upd_downloading).weak());
                        } else {
                            match &self.update_result {
                                None => {}
                                Some(Err(_)) => {
                                    ui.label(RichText::new(format!("{}  {}", icon::WIFI_SLASH, t.upd_offline)).weak().color(theme::WARN));
                                }
                                Some(Ok(summary)) if summary.outdated.is_empty() && summary.toolbox.is_none() => {
                                    ui.label(RichText::new(format!("{}  {}", icon::CHECK_CIRCLE, t.upd_none)).color(theme::OK));
                                }
                                Some(Ok(_)) => {}
                            }
                        }
                    });
                    if let Some(Ok(summary)) = &self.update_result {
                        for app in &summary.outdated {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(icon::ARROW_CLOCKWISE).color(theme::ACCENT));
                                let name = crate::launcher::SUPPORTER_TOOLS
                                    .iter()
                                    .find(|s| s.id == app.id)
                                    .map(|s| s.name)
                                    .unwrap_or(app.id.as_str());
                                ui.label(RichText::new(fmt(t.upd_row, &[("name", &name), ("version", &app.version)])));
                            });
                        }
                        if !summary.outdated.is_empty()
                            && self.update_dl.is_none()
                            && ui
                                .add(theme::primary(theme::label(icon::DOWNLOAD_SIMPLE, t.upd_download, false)))
                                .clicked()
                        {
                            action = Some(UpdAction::DownloadAll);
                        }
                        if let Some(toolbox) = &summary.toolbox {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{}  {}",
                                        icon::WARNING,
                                        fmt(t.upd_toolbox_row, &[("version", &toolbox.version)])
                                    ))
                                    .color(theme::WARN),
                                );
                                if self.self_update_dl.is_none()
                                    && ui
                                        .add(theme::primary(theme::label(icon::ROCKET_LAUNCH, t.upd_toolbox_install, false)))
                                        .clicked()
                                {
                                    action = Some(UpdAction::SelfUpdateAsk);
                                }
                            });
                        }
                    }
                });
            });
        });
        ui.add_space(12.0);
        action
    }

    /// Confirmation modal for the toolbox self-update: the app closes and
    /// Inno installs the newer version silently.
    fn self_update_modal(&mut self, ui: &mut egui::Ui) {
        if !self.self_update_confirm {
            return;
        }
        let t = self.tr();
        let mut close = false;
        let mut confirm = false;
        egui::Modal::new(egui::Id::new("self_update_modal")).show(ui.ctx(), |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(t.upd_toolbox_title).size(17.0).strong());
            ui.add_space(6.0);
            ui.label(RichText::new(t.upd_toolbox_body).weak());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.add(theme::primary(t.upd_toolbox_install)).clicked() {
                    confirm = true;
                }
                if ui.button(t.cancel).clicked() {
                    close = true;
                }
            });
        });
        if confirm {
            self.self_update_confirm = false;
            self.start_self_update();
        } else if close {
            self.self_update_confirm = false;
            settings::log("self-update cancelled");
        }
    }
}

/// What the user asked the update card to do.
pub(super) enum UpdAction {
    Check,
    DownloadAll,
    SelfUpdateAsk,
}

/// What the user asked a card to do.
pub(super) enum CardAction {
    Launch(std::path::PathBuf),
    Install,
    UninstallAsk,
}

/// Renders one pro tool card: detection status, version, start button and
/// the install/update/uninstall actions the bundled installers allow.
fn pro_card(
    ui: &mut egui::Ui,
    t: &Tr,
    tool: &ProTool,
    det: Option<&crate::launcher::Detection>,
    bundle: Option<&crate::manage::Bundle>,
    job: Option<(&'static str, bool)>,
) -> Option<CardAction> {
    let (name, desc) = (tool.text)(t);
    let mut action = None;
    theme::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(96.0);
        ui.horizontal_top(|ui| {
            ui.label(RichText::new(tool.icon).size(30.0).color(theme::ACCENT));
            ui.add_space(4.0);
            ui.vertical(|ui| {
                let Some(det) = det else {
                    ui.label(RichText::new(name).size(16.0).strong());
                    ui.label(RichText::new(desc).weak());
                    return;
                };
                let (status_text, status_color) = super::status_label(t, &det.status);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).size(16.0).strong());
                    theme::pill(ui, status_text, status_color.gamma_multiply(0.18), status_color);
                });
                ui.label(RichText::new(desc).weak());
                match &det.exe {
                    Some(exe) => {
                        let origin = det.origin.map(|o| super::origin_label(t, o)).unwrap_or("");
                        let version = det.version.as_deref().map(|v| format!("v{} · ", crate::version::short(v))).unwrap_or_default();
                        let path = exe.display().to_string();
                        ui.add(
                            egui::Label::new(RichText::new(format!("{version}{origin} · {path}")).small().weak()).truncate(),
                        )
                        .on_hover_text(path);
                    }
                    None => {
                        ui.label(RichText::new(t.pro_not_installed).small().weak());
                    }
                }
                ui.add_space(6.0);

                // While this tool is being installed/uninstalled: progress
                // instead of buttons.
                if let Some((job_tool, uninstalling)) = job
                    && job_tool == tool.spec.id
                {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(if uninstalling { t.pro_uninstalling } else { t.pro_installing }).weak());
                    });
                    return;
                }
                let busy = job.is_some();
                // Only installer-managed origins count as "installed" for
                // install/update decisions: a dev build or a copy bundled
                // inside the toolbox is not an installation, and offering
                // the real install next to it is both useful (dev testing)
                // and harmless in production (never occurs there).
                let installed_version = match det.origin {
                    Some(crate::launcher::Origin::UserInstall) | Some(crate::launcher::Origin::SystemInstall) => det.version.as_deref(),
                    _ => None,
                };
                let availability = crate::manage::availability(installed_version, bundle);
                ui.horizontal(|ui| {
                    // Start button (when ready).
                    let ready = det.ready_exe();
                    if ui
                        .add_enabled(ready.is_some() && !busy, theme::primary(theme::label(icon::PLAY, t.launch, false)))
                        .on_hover_text(t.launch_tip)
                        .clicked()
                        && let Some(exe) = ready
                    {
                        action = Some(CardAction::Launch(exe.to_path_buf()));
                    }

                    // Install / update from the bundled installer.
                    match &availability {
                        crate::manage::Availability::Installable { version } => {
                            let label = format!("{} (v{})", t.pro_install, crate::version::short(version));
                            if ui.add_enabled(!busy, theme::primary(theme::label(icon::DOWNLOAD_SIMPLE, &label, false))).clicked() {
                                action = Some(CardAction::Install);
                            }
                        }
                        crate::manage::Availability::Update { from, to } => {
                            let label = format!("{} (v{} → v{})", t.pro_update, crate::version::short(from), crate::version::short(to));
                            if ui.add_enabled(!busy, theme::primary(theme::label(icon::ARROW_CLOCKWISE, &label, false))).clicked() {
                                action = Some(CardAction::Install);
                            }
                        }
                        _ => {
                            if det.exe.is_none() && bundle.is_none() {
                                ui.label(RichText::new(t.pro_no_installer).small().weak());
                            }
                        }
                    }

                    // Uninstall — only installer-managed origins.
                    if crate::manage::uninstallable(det.origin)
                        && ui
                            .add_enabled(!busy, egui::Button::new(theme::label(icon::TRASH, t.pro_uninstall, false)))
                            .clicked()
                    {
                        action = Some(CardAction::UninstallAsk);
                    }
                });
            });
        });
    });
    action
}
