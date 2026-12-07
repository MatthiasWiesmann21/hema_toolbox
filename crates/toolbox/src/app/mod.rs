//! egui launcher GUI.
//!
//! Screens: start page (help / tools / supporter), support guide, customer
//! tools, supporter login and the protected supporter area.
//!
//! The UI is purely event driven: no timers, no background threads and no
//! continuous repaints, so the launcher idles at ~0% CPU.

mod admin;
mod home;
mod support;
mod tools;
mod windows;

use crate::i18n::{self, fmt, Tr};
use hema_ui::lang::picker;
use hema_ui::theme;
use crate::launcher::{self, Detection, Origin, SearchRoots, ToolSpec, PCVISIT, SUPPORTER_TOOLS, TOOLS};
use crate::settings::{self, Settings};
use eframe::egui::{self, Margin, RichText};
use egui_phosphor::regular as icon;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Home,
    Support,
    Tools,
    AdminLogin,
    /// Only reachable after a successful login.
    Admin,
}

/// A running install/uninstall of a supporter tool.
pub(super) struct ManageJob {
    pub tool_id: &'static str,
    pub uninstalling: bool,
    pub job: hema_ui::jobs::Job<Result<(), String>>,
}

pub struct ToolboxApp {
    settings: Settings,
    roots: SearchRoots,
    screen: Screen,
    /// One entry per `TOOLS` element, same order.
    detections: Vec<Detection>,
    pcvisit: Detection,
    /// One entry per `SUPPORTER_TOOLS` element, same order.
    supporter: Vec<Detection>,
    /// Newest bundled installer per tool id (offline reinstallation).
    bundles: Vec<crate::manage::Bundle>,
    /// Running install/uninstall — buttons are disabled while `Some`.
    manage_job: Option<ManageJob>,
    /// Tool awaiting the uninstall confirmation modal.
    uninstall_pending: Option<&'static crate::launcher::ToolSpec>,
    /// Last status message; `None` shows the localized "ready" hint.
    status: Option<String>,
    about_open: bool,
    diag_open: bool,
    /// Window focus during the previous frame (re-detect on focus gain).
    focused: bool,
    login: admin::LoginState,
}

impl ToolboxApp {
    pub fn new(settings: Settings, ctx: &egui::Context) -> Self {
        theme::install(ctx);
        theme::apply_theme(ctx, settings.theme);
        let roots = SearchRoots::system();
        let pcvisit = launcher::detect(&PCVISIT, None, &roots);
        let mut app = Self {
            settings,
            roots,
            screen: Screen::Home,
            detections: Vec::new(),
            supporter: Vec::new(),
            bundles: Vec::new(),
            manage_job: None,
            uninstall_pending: None,
            pcvisit,
            status: None,
            about_open: false,
            diag_open: false,
            focused: true,
            login: admin::LoginState::default(),
        };
        app.detect_all();
        app
    }

    fn tr(&self) -> &'static Tr {
        i18n::tr(self.settings.language)
    }

    fn go(&mut self, screen: Screen) {
        // Leaving the supporter area always ends the session.
        if screen != Screen::Admin && screen != Screen::AdminLogin {
            self.login.reset();
        }
        self.screen = screen;
    }

    /// Ends an idle supporter session (postponed while a job runs).
    fn idle_check(&mut self, ctx: &egui::Context) {
        if self.screen == Screen::Admin
            && self.login.idle.check(ctx, self.settings.idle_minutes, hema_ui::jobs::busy())
        {
            settings::log("supporter logout: idle timeout");
            self.login.reset();
            self.login.error = Some(hema_ui::strings::s(self.settings.language).idle_logged_out.into());
            self.screen = Screen::AdminLogin;
        }
    }

    fn detect_all(&mut self) {
        let fresh: Vec<Detection> = TOOLS
            .iter()
            .map(|spec| {
                let custom = self.settings.tool_paths.get(spec.id).map(|p| p.as_path());
                launcher::detect(spec, custom, &self.roots)
            })
            .collect();
        for (i, (spec, d)) in TOOLS.iter().zip(&fresh).enumerate() {
            let changed = self
                .detections
                .get(i)
                .is_none_or(|old| old.status != d.status || old.exe != d.exe);
            if changed {
                settings::log(&format!("detect {}: {:?} {:?} {:?}", spec.id, d.status, d.origin, d.exe));
            }
        }
        self.detections = fresh;
        self.pcvisit = launcher::detect(&PCVISIT, None, &self.roots);
        self.supporter = SUPPORTER_TOOLS
            .iter()
            .map(|spec| launcher::detect(spec, None, &self.roots))
            .collect();
        self.bundles = self
            .roots
            .launcher_dir
            .as_deref()
            .map(|d| crate::manage::scan_bundles(&crate::manage::bundle_dirs(d)))
            .unwrap_or_default();
    }

    /// Polls a running install/uninstall. On completion the detection is
    /// refreshed — that is the success check, not the exit code alone.
    fn poll_manage_job(&mut self, ctx: &egui::Context) {
        let Some(manage) = &self.manage_job else { return };
        let Some(result) = manage.job.poll(ctx) else { return };
        let t = self.tr();
        let name = SUPPORTER_TOOLS
            .iter()
            .find(|s| s.id == manage.tool_id)
            .map(|s| s.name)
            .unwrap_or(manage.tool_id);
        let uninstalling = manage.uninstalling;
        self.manage_job = None;
        self.status = Some(match (uninstalling, result) {
            (false, Ok(())) => fmt(t.msg_install_done, &[("name", &name)]),
            (false, Err(e)) => fmt(t.msg_install_failed, &[("name", &name), ("err", &e)]),
            (true, Ok(())) => fmt(t.msg_uninstall_done, &[("name", &name)]),
            (true, Err(e)) => fmt(t.msg_uninstall_failed, &[("name", &name), ("err", &e)]),
        });
        settings::log(&format!("manage job finished: {:?}", self.status));
        self.detect_all();
    }

    /// Starts the silent install or update of a tool from its bundled
    /// installer. No confirmation — the button itself is explicit enough
    /// and the action is reversible.
    pub(super) fn start_install(&mut self, spec: &'static ToolSpec) {
        let Some(bundle) = self
            .roots
            .launcher_dir
            .as_deref()
            .and_then(|d| crate::manage::bundle_for(spec, &crate::manage::bundle_dirs(d)))
        else {
            return;
        };
        settings::log(&format!("installing {} from {}", spec.id, bundle.installer.display()));
        let installer = bundle.installer.clone();
        self.manage_job = Some(ManageJob {
            tool_id: spec.id,
            uninstalling: false,
            job: hema_ui::jobs::Job::spawn(move || crate::manage::install(&installer).map_err(|e| format!("{e:#}"))),
        });
    }

    /// Starts the silent uninstall of a tool (after the confirm modal).
    pub(super) fn start_uninstall(&mut self, spec: &'static ToolSpec, exe: std::path::PathBuf) {
        settings::log(&format!("uninstalling {} via {}", spec.id, exe.display()));
        self.manage_job = Some(ManageJob {
            tool_id: spec.id,
            uninstalling: true,
            job: hema_ui::jobs::Job::spawn(move || crate::manage::uninstall(&exe).map_err(|e| format!("{e:#}"))),
        });
    }

    fn launch(&mut self, spec: &ToolSpec, exe: &std::path::Path) -> bool {
        let t = self.tr();
        // Signed-in supporter: hand the session to the tool (one-time ticket).
        let ticket = (self.screen == Screen::Admin && SUPPORTER_TOOLS.iter().any(|s| s.id == spec.id))
            .then(|| hema_ui::handoff::issue(exe))
            .and_then(|r| r.map_err(|e| settings::log(&format!("handoff failed: {e:#}"))).ok());
        let result = match &ticket {
            Some(id) => hema_ui::process::launch_detached_with(exe, &[hema_ui::handoff::ARG, id]),
            None => launcher::launch(exe),
        };
        match result {
            Ok(pid) => {
                settings::log(&format!("launched {} pid {pid}: {}", spec.id, exe.display()));
                self.status = Some(fmt(t.msg_launched, &[("name", &spec.name)]));
                true
            }
            Err(e) => {
                settings::log(&format!("launch {} failed: {e:#}", spec.id));
                self.status = Some(fmt(
                    t.msg_launch_failed,
                    &[("name", &spec.name), ("err", &format!("{e:#}"))],
                ));
                false
            }
        }
    }

    fn open_url(&mut self, url: &str) -> bool {
        match launcher::open_url(url) {
            Ok(()) => true,
            Err(e) => {
                settings::log(&format!("open {url} failed: {e:#}"));
                self.status = Some(fmt(self.tr().msg_open_failed, &[("err", &format!("{e:#}"))]));
                false
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let frame = egui::Frame::new()
            .fill(theme::bar_fill(ui.visuals()))
            .inner_margin(Margin::symmetric(14, 10));
        egui::Panel::top("header").frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                if self.screen != Screen::Home {
                    if ui
                        .button(theme::label(icon::ARROW_LEFT, t.back, false))
                        .on_hover_text(t.back_tip)
                        .clicked()
                    {
                        self.go(Screen::Home);
                    }
                    ui.add_space(6.0);
                }
                ui.label(RichText::new(icon::TOOLBOX).size(26.0).color(theme::ACCENT));
                ui.label(RichText::new("hema Toolbox").size(18.0).strong());
                ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).small().weak());

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(theme::icon_button(icon::INFO).selected(self.about_open))
                        .on_hover_text(format!("{}\n{}", t.help, t.help_tip))
                        .clicked()
                    {
                        self.about_open = !self.about_open;
                    }
                    if ui
                        .add(theme::icon_button(icon::STETHOSCOPE).selected(self.diag_open))
                        .on_hover_text(format!("{}\n{}", t.diag, t.diag_tip))
                        .clicked()
                    {
                        self.diag_open = !self.diag_open;
                    }

                    if let Some(mode) = picker::theme_button(
                        ui,
                        self.settings.theme,
                        (t.theme_system, t.theme_light, t.theme_dark),
                        t.theme_tip,
                    ) {
                        self.settings.theme = mode;
                        theme::apply_theme(ui.ctx(), mode);
                        settings::save(&self.settings);
                    }

                    self.language_picker(ui);
                    if self.screen == Screen::Admin
                        && let Some(m) = hema_ui::shell::idle_picker(ui, self.settings.idle_minutes, hema_ui::strings::s(self.settings.language))
                    {
                        self.settings.idle_minutes = m;
                        settings::save(&self.settings);
                    }
                });
            });
        });
    }

    fn language_picker(&mut self, ui: &mut egui::Ui) {
        if let Some(chosen) = picker::language_picker(ui, self.settings.language, self.tr().language_tip) {
            self.settings.language = chosen;
            settings::save(&self.settings);
        }
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        let t = self.tr();
        let frame = egui::Frame::new()
            .fill(theme::bar_fill(ui.visuals()))
            .inner_margin(Margin::symmetric(14, 6));
        egui::Panel::bottom("status").frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                theme::pill(
                    ui,
                    format!("{}  {}", icon::WIFI_SLASH, t.offline_badge),
                    theme::OK.gamma_multiply(0.18),
                    theme::OK,
                )
                .on_hover_text(t.offline_tip);
                if self.screen == Screen::Admin {
                    theme::pill(
                        ui,
                        format!("{}  {}", icon::SHIELD_CHECK, t.msg_logged_in),
                        theme::ACCENT.gamma_multiply(0.18),
                        theme::ACCENT,
                    );
                }
                let status = self.status.as_deref().unwrap_or(t.msg_ready);
                ui.add(egui::Label::new(RichText::new(status).weak()).truncate())
                    .on_hover_text(status);
            });
        });
    }

    fn central(&mut self, ui: &mut egui::Ui) {
        let frame = egui::Frame::central_panel(ui.style()).inner_margin(Margin::same(20));
        egui::CentralPanel::default().frame(frame).show(ui, |ui| match self.screen {
            Screen::Home => self.home(ui),
            Screen::Support => self.support(ui),
            Screen::Tools => self.tools(ui),
            Screen::AdminLogin => self.admin_login(ui),
            Screen::Admin => self.admin(ui),
        });
    }

    /// Re-checks tools when the window regains focus, so a tool installed
    /// meanwhile shows up without polling.
    fn redetect_on_focus(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        if focused && !self.focused {
            self.detect_all();
        }
        self.focused = focused;
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.screen != Screen::Home && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.go(Screen::Home);
        }
    }
}

/// Centers a column of at most `max_width` horizontally.
fn centered_column<R>(ui: &mut egui::Ui, max_width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let width = ui.available_width().min(max_width);
    let pad = ((ui.available_width() - width) / 2.0).max(0.0);
    ui.horizontal_top(|ui| {
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width(width);
            add(ui)
        })
        .inner
    })
    .inner
}

fn status_label(t: &Tr, status: &crate::launcher::Status) -> (String, eframe::egui::Color32) {
    use crate::launcher::Status;
    match status {
        Status::Ready => (format!("{}  {}", icon::CHECK_CIRCLE, t.st_ready), theme::OK),
        Status::NotFound => (format!("{}  {}", icon::QUESTION, t.st_not_found), theme::WARN),
        Status::CompanionMissing(f) => (
            format!("{}  {}", icon::WARNING, fmt(t.st_companion, &[("file", f)])),
            theme::ERROR,
        ),
        Status::InvalidPath => (format!("{}  {}", icon::WARNING, t.st_invalid), theme::ERROR),
    }
}

fn origin_label(t: &Tr, origin: Origin) -> &'static str {
    match origin {
        Origin::Custom => t.origin_custom,
        Origin::Bundled => t.origin_bundled,
        Origin::UserInstall => t.origin_user,
        Origin::SystemInstall => t.origin_system,
        Origin::DevBuild => t.origin_dev,
    }
}

impl eframe::App for ToolboxApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.redetect_on_focus(&ctx);
        self.poll_manage_job(&ctx);
        self.idle_check(&ctx);
        self.shortcuts(&ctx);
        self.header(ui);
        self.status_bar(ui);
        self.central(ui);
        self.about_window(&ctx);
        self.diag_window(&ctx);
    }
}

