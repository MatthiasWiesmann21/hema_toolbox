//! App frame shared by the hema supporter tools: settings + log in
//! `%APPDATA%\<data_dir>`, renderer fallback start, admin login screen,
//! header bar, confirmation dialog and output console.
//!
//! A tool only implements its content; `run` and `Shell` do the rest, so
//! every tool looks and behaves the same.

use crate::auth::{self, Gate, Idle, Login};
use crate::lang::picker;
use crate::strings::{self, S};
use crate::{fmt, storage, theme, Lang, ThemeMode};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use egui_phosphor::regular as icon;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::SystemTime;

pub struct AppInfo {
    /// Window + header title, e.g. "hema WLAN Analyzer".
    pub title: &'static str,
    /// Folder name under %APPDATA% / %TEMP%, e.g. "hema_wifiAnalyzer".
    pub data_dir: &'static str,
    /// Env var pinning the renderer of the child process.
    pub renderer_env: &'static str,
    pub icon: &'static str,
    pub version: &'static str,
    pub size: [f32; 2],
    pub min_size: [f32; 2],
}

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u32,
    pub language: Lang,
    pub theme: ThemeMode,
    /// Renderer that worked last time; tried first.
    pub renderer: Option<String>,
    /// Sign out after this many idle minutes; 0 = never.
    pub idle_minutes: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            language: Lang::default(),
            theme: ThemeMode::default(),
            renderer: None,
            idle_minutes: auth::IDLE_DEFAULT_MINUTES,
        }
    }
}

fn data_dir(info: &AppInfo) -> Option<PathBuf> {
    storage::data_dir(info.data_dir)
}

fn settings_path(info: &AppInfo) -> Option<PathBuf> {
    data_dir(info).map(|d| d.join("settings.json"))
}

pub fn load_settings(info: &AppInfo) -> Settings {
    settings_path(info).map(|p| storage::read_json(&p)).unwrap_or_default()
}

pub fn save_settings(info: &AppInfo, s: &Settings) {
    if let Some(p) = settings_path(info)
        && let Err(e) = storage::write_json(&p, s)
    {
        log(info, &format!("saving settings failed: {e:#}"));
    }
}

pub fn log_path(info: &AppInfo) -> Option<PathBuf> {
    data_dir(info).map(|d| d.join("app.log"))
}

pub fn log(info: &AppInfo, msg: &str) {
    if let Some(p) = log_path(info) {
        storage::log_line(&p, msg);
    }
}

/// Starts the app with the renderer fallback (see `renderer`). Never
/// returns. `make` builds the app once the window exists.
pub fn run(info: &'static AppInfo, make: impl FnOnce(Shell) -> Box<dyn eframe::App> + 'static) -> ! {
    std::panic::set_hook(Box::new(move |p| log(info, &format!("panic: {p}"))));
    log(info, &format!("start (v{})", info.version));
    let renderer = match crate::renderer::role(info.renderer_env) {
        crate::renderer::Role::Child(r) => r,
        crate::renderer::Role::Parent => {
            let order = crate::renderer::fallback_order(load_settings(info).renderer.as_deref());
            crate::renderer::run_parent(
                info.renderer_env,
                order,
                |m| log(info, m),
                |name| {
                    let mut s = load_settings(info);
                    if s.renderer.as_deref() != Some(name) {
                        s.renderer = Some(name.to_string());
                        save_settings(info, &s);
                    }
                },
                |details| {
                    let log = log_path(info).map(|p| p.display().to_string()).unwrap_or_default();
                    let text = strings::s(load_settings(info).language).start_error;
                    rfd::MessageDialog::new()
                        .set_title(info.title)
                        .set_description(format!("{text}\n\n{details}\n\n{log}"))
                        .set_level(rfd::MessageLevel::Error)
                        .show();
                },
            );
            // Could not re-spawn: run in-process with glow.
            eframe::Renderer::Glow
        }
    };
    log(info, &format!("child renderer {renderer}"));
    let options = eframe::NativeOptions {
        renderer,
        viewport: egui::ViewportBuilder::default()
            .with_title(info.title)
            .with_inner_size(info.size)
            .with_min_inner_size(info.min_size),
        ..Default::default()
    };
    let result = eframe::run_native(
        info.title,
        options,
        Box::new(move |cc| Ok(make(Shell::new(info, &cc.egui_ctx)))),
    );
    match result {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            log(info, &format!("renderer {renderer} failed: {e}"));
            std::process::exit(1)
        }
    }
}

#[derive(Default)]
struct LoginState {
    password: String,
    error: Option<String>,
    focus_set: bool,
    gate: Gate,
    unlocked: bool,
    idle: Idle,
}

pub struct Shell {
    pub info: &'static AppInfo,
    pub settings: Settings,
    login: LoginState,
}

impl Shell {
    pub fn new(info: &'static AppInfo, ctx: &egui::Context) -> Self {
        let settings = load_settings(info);
        theme::install(ctx);
        theme::apply_theme(ctx, settings.theme);
        let mut login = LoginState::default();
        if crate::handoff::redeem_from_args() {
            log(info, "login: handoff from toolbox");
            login.unlocked = true;
        }
        Self { info, settings, login }
    }

    pub fn lang(&self) -> Lang {
        self.settings.language
    }

    pub fn s(&self) -> &'static S {
        strings::s(self.settings.language)
    }

    pub fn log(&self, msg: &str) {
        log(self.info, msg);
    }

    /// `%APPDATA%\<data_dir>` — for app files like history or exports.
    pub fn data_dir(&self) -> Option<PathBuf> {
        data_dir(self.info)
    }

    /// `%TEMP%\<data_dir>` — scratch space (elevated scripts, staging).
    pub fn temp_dir(&self) -> PathBuf {
        crate::cmd::temp_dir(self.info.data_dir)
    }

    pub fn unlocked(&self) -> bool {
        self.login.unlocked
    }

    pub fn logout(&mut self) {
        self.log("logout");
        self.login = LoginState { gate: std::mem::take(&mut self.login.gate), ..Default::default() };
    }

    /// Signs out after the configured idle time (postponed while a
    /// background job runs). Called by `header` every frame.
    fn idle_check(&mut self, ctx: &egui::Context) {
        if self.login.unlocked && self.login.idle.check(ctx, self.settings.idle_minutes, crate::jobs::busy()) {
            self.log("logout: idle timeout");
            self.logout();
            self.login.error = Some(self.s().idle_logged_out.into());
        }
    }

    /// Header bar. `extra` adds buttons left of the language picker (only
    /// shown when unlocked). Returns true when "sign out" was clicked.
    pub fn header(&mut self, ui: &mut egui::Ui, extra: impl FnOnce(&mut egui::Ui)) -> bool {
        self.idle_check(ui.ctx());
        let s = self.s();
        let frame = egui::Frame::new().fill(theme::bar_fill(ui.visuals())).inner_margin(Margin::symmetric(14, 10));
        let mut logout = false;
        egui::Panel::top("header").frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.info.icon).size(26.0).color(theme::ACCENT));
                ui.label(RichText::new(self.info.title).size(18.0).strong());
                ui.label(RichText::new(format!("v{}", self.info.version)).small().weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.login.unlocked && ui.add(theme::icon_button(icon::SIGN_OUT)).on_hover_text(s.logout).clicked() {
                        logout = true;
                    }
                    if let Some(mode) = picker::theme_button(
                        ui,
                        self.settings.theme,
                        (s.theme_system, s.theme_light, s.theme_dark),
                        s.theme_tip,
                    ) {
                        self.settings.theme = mode;
                        theme::apply_theme(ui.ctx(), mode);
                        save_settings(self.info, &self.settings);
                    }
                    if let Some(lang) = picker::language_picker(ui, self.settings.language, s.language_tip) {
                        self.settings.language = lang;
                        save_settings(self.info, &self.settings);
                    }
                    if let Some(m) = idle_picker(ui, self.settings.idle_minutes, s) {
                        self.settings.idle_minutes = m;
                        save_settings(self.info, &self.settings);
                    }
                    if self.login.unlocked {
                        extra(ui);
                    }
                });
            });
        });
        if logout {
            self.logout();
        }
        logout
    }

    /// Admin login card. Returns true in the frame the login succeeded.
    pub fn login_screen(&mut self, ui: &mut egui::Ui) -> bool {
        let s = self.s();
        let hash = auth::configured_hash();
        let mut submit = false;
        ui.add_space(((ui.available_height() - 340.0) / 2.0).max(8.0));
        let width = ui.available_width().min(400.0);
        ui.horizontal_top(|ui| {
            ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(width);
                theme::card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(icon::LOCK_KEY).size(40.0).color(theme::ACCENT));
                        ui.label(RichText::new(s.login_heading).size(20.0).strong());
                        ui.label(RichText::new(s.login_hint).weak());
                    });
                    ui.add_space(14.0);
                    if hash.is_none() {
                        ui.label(RichText::new(s.no_admin).color(theme::WARN));
                        return;
                    }
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.login.password)
                            .id(egui::Id::new("admin_password"))
                            .password(true)
                            .hint_text(s.password)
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
                    let button = theme::primary(theme::label(icon::SIGN_IN, s.login, false))
                        .min_size(egui::vec2(ui.available_width(), 34.0));
                    if ui.add_enabled(!self.login.password.is_empty(), button).clicked() {
                        submit = true;
                    }
                    if let Some(err) = &self.login.error {
                        ui.add_space(6.0);
                        ui.label(RichText::new(err).color(theme::ERROR));
                    }
                });
            });
        });
        if !submit || self.login.password.is_empty() {
            return false;
        }
        let result = self.login.gate.try_login(hash.as_deref(), &self.login.password, SystemTime::now());
        self.login.password.clear();
        self.login.focus_set = false;
        self.log(&format!("login: {result:?}"));
        match result {
            Login::Ok => {
                self.login.error = None;
                self.login.unlocked = true;
                self.login.idle.touch();
                return true;
            }
            Login::Wrong => self.login.error = Some(s.wrong_password.into()),
            Login::Locked(secs) => self.login.error = Some(fmt(s.locked, &[("secs", &secs)])),
            Login::NotConfigured => self.login.error = Some(s.no_admin.into()),
        }
        false
    }
}

/// Idle sign-out picker for app headers. Returns the new minutes (0 = never).
pub fn idle_picker(ui: &mut egui::Ui, current: u32, s: &S) -> Option<u32> {
    let label = |m: u32| if m == 0 { s.idle_never.to_string() } else { fmt(s.idle_minutes, &[("n", &m)]) };
    let mut chosen = current;
    egui::ComboBox::from_id_salt("idle_minutes")
        .selected_text(format!("{}  {}", icon::TIMER, label(current)))
        .width(90.0)
        .show_ui(ui, |ui| {
            for m in auth::IDLE_CHOICES {
                ui.selectable_value(&mut chosen, m, label(m));
            }
        })
        .response
        .on_hover_text(s.idle_tip);
    (chosen != current).then_some(chosen)
}

// ------------------------------------------------------------ confirmation

/// A pending "are you sure?" for a changing action.
#[derive(Debug, Clone)]
pub struct Confirm {
    pub title: String,
    /// What will happen, in plain words.
    pub body: String,
    /// Consequences that need attention (shown highlighted).
    pub warning: Option<String>,
    pub confirm_label: String,
    /// Destructive: red confirm button.
    pub danger: bool,
    pub needs_admin: bool,
}

/// Shows the dialog. `Some(true)` = confirmed, `Some(false)` = cancelled.
pub fn confirm_modal(ctx: &egui::Context, c: &Confirm, s: &S) -> Option<bool> {
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::new("hema_confirm")).show(ctx, |ui| {
        ui.set_width(460.0);
        ui.label(RichText::new(&c.title).size(18.0).strong());
        ui.add_space(6.0);
        ui.label(&c.body);
        if let Some(w) = &c.warning {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(theme::WARN.gamma_multiply(0.12))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("{}  {}: {w}", icon::WARNING, s.warning)).color(theme::WARN));
                });
        }
        if c.needs_admin {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("{}  {}", icon::SHIELD_WARNING, s.needs_admin)).small().weak());
        }
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            let fill = if c.danger { theme::ERROR } else { theme::ACCENT };
            let ok = egui::Button::new(RichText::new(&c.confirm_label).color(Color32::WHITE).strong()).fill(fill);
            if ui.add(ok).clicked() {
                answer = Some(true);
            }
            if ui.button(s.cancel).clicked() {
                answer = Some(false);
            }
        });
    });
    if answer.is_none() && modal.should_close() {
        answer = Some(false);
    }
    answer
}

// ----------------------------------------------------------------- widgets

/// Dark monospace output console with copy button.
pub fn console(ui: &mut egui::Ui, id: &str, text: &str, height: f32, s: &S) {
    egui::Frame::new()
        .fill(Color32::from_rgb(20, 20, 26))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
        .stroke(Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(s.output).small().color(Color32::from_rgb(150, 150, 160)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(theme::icon_button(icon::COPY)).on_hover_text(s.copy).clicked() {
                        ui.ctx().copy_text(text.to_string());
                    }
                });
            });
            egui::ScrollArea::vertical().id_salt(id).max_height(height).stick_to_bottom(true).show(ui, |ui| {
                ui.set_min_height(height.min(60.0));
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .size(12.0)
                            .family(egui::FontFamily::Monospace)
                            .color(Color32::from_rgb(200, 205, 210)),
                    )
                    .wrap(),
                );
            });
        });
}

/// Section heading used inside tool pages.
pub fn section(ui: &mut egui::Ui, glyph: &str, title: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(glyph).size(18.0).color(theme::ACCENT));
        ui.label(RichText::new(title).size(16.0).strong());
    });
    ui.add_space(4.0);
}

/// Key/value grid row helper: `kv(ui, "SSID", "Büro")`.
pub fn kv(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.label(RichText::new(key).weak());
    ui.add(egui::Label::new(value).wrap());
    ui.end_row();
}

/// Left navigation entry; returns true when clicked.
pub fn nav_item(ui: &mut egui::Ui, glyph: &str, title: &str, active: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let v = ui.visuals();
    let bg = if active {
        theme::ACCENT.gamma_multiply(0.20)
    } else if resp.hovered() {
        v.widgets.hovered.bg_fill
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect.shrink2(egui::vec2(2.0, 1.0)), CornerRadius::same(8), bg);
    let color = if active { theme::ACCENT } else { v.text_color() };
    ui.painter().text(
        rect.left_center() + egui::vec2(12.0, 0.0),
        egui::Align2::LEFT_CENTER,
        glyph,
        egui::FontId::proportional(17.0),
        color,
    );
    ui.painter().text(
        rect.left_center() + egui::vec2(40.0, 0.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.0),
        v.text_color(),
    );
    resp.clicked()
}
