//! Script Center UI: admin login, then a two-pane browser (list + detail
//! with live output console). Event driven; the only repaints happen while
//! a run is in progress.

use crate::i18n::{self, fmt, Tr};
use crate::scripts::{self, Origin, RunEvent, ScriptEntry};
use crate::settings::{self, Settings};
use crate::tasks::{self, BuiltinTask};
use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke, Vec2};
use egui_phosphor::regular as icon;
use hema_ui::auth::{self, Gate, Login};
use hema_ui::lang::picker;
use hema_ui::theme;
use std::path::PathBuf;
use std::time::Instant;

const OUTPUT_CAP: usize = 512 * 1024;

#[derive(Clone, PartialEq)]
enum Selection {
    Task(&'static str),
    Script(PathBuf),
}

enum ActiveRun {
    Streamed(scripts::RunHandle),
    Elevated { file: PathBuf, offset: u64 },
}

struct RunState {
    title: String,
    output: String,
    started: Instant,
    finished: Option<Option<i32>>,
    elapsed_ms: u128,
    active: Option<ActiveRun>,
}

#[derive(Default)]
struct LoginState {
    password: String,
    error: Option<String>,
    focus_set: bool,
    gate: Gate,
    unlocked: bool,
}

impl LoginState {
    fn reset(&mut self) {
        self.password.clear();
        self.error = None;
        self.focus_set = false;
        self.unlocked = false;
    }
}

pub struct ScriptCenterApp {
    settings: Settings,
    login: LoginState,
    scripts: Vec<ScriptEntry>,
    search: String,
    category: Option<String>,
    selection: Option<Selection>,
    elevated: bool,
    run: Option<RunState>,
}

impl ScriptCenterApp {
    pub fn new(settings: Settings, ctx: &egui::Context) -> Self {
        theme::install(ctx);
        theme::apply_theme(ctx, settings.theme);
        Self {
            settings,
            login: LoginState::default(),
            scripts: Vec::new(),
            search: String::new(),
            category: None,
            selection: None,
            elevated: false,
            run: None,
        }
    }

    fn tr(&self) -> &'static Tr {
        i18n::tr(self.settings.language)
    }

    fn rescan(&mut self) {
        self.scripts = scripts::scan_all();
        settings::log(&format!("scanned: {} scripts", self.scripts.len()));
    }

    fn categories(&self) -> Vec<String> {
        let mut cats: Vec<String> = self
            .scripts
            .iter()
            .map(|s| s.category.clone())
            .filter(|c| !c.is_empty())
            .collect();
        cats.sort();
        cats.dedup();
        cats
    }

    fn matches(&self, s: &ScriptEntry) -> bool {
        if let Some(cat) = &self.category
            && &s.category != cat
        {
            return false;
        }
        let q = self.search.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        s.title.to_lowercase().contains(&q)
            || s.description.to_lowercase().contains(&q)
            || s.category.to_lowercase().contains(&q)
    }

    fn task_matches(&self, task: &BuiltinTask) -> bool {
        if self.category.is_some() {
            return false;
        }
        let q = self.search.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let (title, desc) = task_text(self.tr(), task.id);
        title.to_lowercase().contains(&q) || desc.to_lowercase().contains(&q)
    }

    fn start_selected(&mut self) {
        let Some(sel) = self.selection.clone() else { return };
        let dir = std::env::temp_dir().join("hema_scriptCenter");
        let elevated = self.elevated;
        match sel {
            Selection::Script(path) => {
                let Some(entry) = self.scripts.iter().find(|s| s.path == path).cloned() else {
                    return;
                };
                let title = entry.title.clone();
                let args: Vec<String> = Vec::new();
                let active = if elevated || entry.needs_admin {
                    match scripts::run_elevated(&entry, &args, &dir) {
                        Ok(er) => Some(ActiveRun::Elevated {
                            file: er.output_file,
                            offset: 0,
                        }),
                        Err(e) => {
                            self.run = Some(failed_run(title, format!("{e:#}")));
                            return;
                        }
                    }
                } else {
                    Some(ActiveRun::Streamed(scripts::run_streamed(&entry, &args)))
                };
                settings::log(&format!("run started: {}", entry.path.display()));
                self.run = Some(RunState {
                    title,
                    output: String::new(),
                    started: Instant::now(),
                    finished: None,
                    elapsed_ms: 0,
                    active,
                });
            }
            Selection::Task(id) => {
                let Some(task) = tasks::task(id) else { return };
                let (title, _) = task_text(self.tr(), id);
                let title = title.to_string();
                let active = if elevated || task.needs_admin {
                    match tasks::run_elevated(task, &dir) {
                        Ok(er) => Some(ActiveRun::Elevated {
                            file: er.output_file,
                            offset: 0,
                        }),
                        Err(e) => {
                            self.run = Some(failed_run(title, format!("{e:#}")));
                            return;
                        }
                    }
                } else {
                    Some(ActiveRun::Streamed(scripts::RunHandle::from_receiver(
                        tasks::run_streamed(task),
                    )))
                };
                settings::log(&format!("task started: {id}"));
                self.run = Some(RunState {
                    title,
                    output: String::new(),
                    started: Instant::now(),
                    finished: None,
                    elapsed_ms: 0,
                    active,
                });
            }
        }
    }

    fn poll_run(&mut self, ctx: &egui::Context) {
        if self.run.as_ref().is_none_or(|r| r.finished.is_some()) {
            return;
        }
        let lang = self.settings.language;
        let Some(run) = self.run.as_mut() else { return };
        let mut done: Option<Option<i32>> = None;
        let mut lines: Vec<(bool, String)> = Vec::new();
        let mut spawn_err: Option<String> = None;

        if let Some(active) = run.active.as_mut() {
            match active {
                ActiveRun::Streamed(handle) => {
                    while let Ok(ev) = handle.events.try_recv() {
                        match ev {
                            RunEvent::Line { stderr, text } => lines.push((stderr, text)),
                            RunEvent::Done { code, elapsed_ms } => {
                                run.elapsed_ms = elapsed_ms;
                                done = Some(code);
                            }
                            RunEvent::SpawnError(e) => spawn_err = Some(e),
                        }
                    }
                }
                ActiveRun::Elevated { file, offset } => {
                    let (text, code, new_offset) = scripts::poll_elevated(file, *offset);
                    *offset = new_offset;
                    if !text.is_empty() {
                        lines.push((false, text.trim_end().to_string()));
                    }
                    if let Some(c) = code {
                        done = Some(Some(c));
                        run.elapsed_ms = run.started.elapsed().as_millis();
                        let wrapper = file.with_extension("cmd");
                        let _ = std::fs::remove_file(file);
                        let _ = std::fs::remove_file(wrapper);
                    }
                }
            }
        }
        for (_, text) in lines {
            for line in text.lines() {
                run.output.push_str(line);
                run.output.push('\n');
            }
        }
        if run.output.len() > OUTPUT_CAP {
            let cut = run.output.len() - OUTPUT_CAP;
            run.output.drain(..cut);
        }
        if let Some(err) = spawn_err {
            let t = i18n::tr(lang);
            run.output.push_str(&format!("{}: {err}\n", t.spawn_error));
            done = Some(None);
        }
        match done {
            Some(code) => {
                run.finished = Some(code);
                if let Some(ActiveRun::Streamed(handle)) = run.active.as_mut() {
                    handle.cancel();
                }
                run.active = None;
            }
            None => ctx.request_repaint_after(std::time::Duration::from_millis(150)),
        }
    }

    // ------------------------------------------------------------- header

    fn header(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let frame = egui::Frame::new()
            .fill(theme::bar_fill(ui.visuals()))
            .inner_margin(Margin::symmetric(14, 10));
        egui::Panel::top("header").frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::TERMINAL_WINDOW).size(26.0).color(theme::ACCENT));
                ui.label(RichText::new("hema Script Center").size(18.0).strong());
                ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).small().weak());

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.login.unlocked
                        && ui
                            .add(theme::icon_button(icon::SIGN_OUT))
                            .on_hover_text(t.logout)
                            .clicked()
                    {
                        settings::log("logout");
                        self.login.reset();
                        self.scripts.clear();
                        self.selection = None;
                        self.run = None;
                        return;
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
                    if let Some(chosen) =
                        picker::language_picker(ui, self.settings.language, t.language_tip)
                    {
                        self.settings.language = chosen;
                        settings::save(&self.settings);
                    }
                    if self.login.unlocked
                        && ui
                            .add(theme::icon_button(icon::ARROW_CLOCKWISE))
                            .on_hover_text(t.refresh_tip)
                            .clicked()
                    {
                        self.rescan();
                    }
                });
            });
        });
    }

    // -------------------------------------------------------------- login

    fn login_screen(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let hash = auth::configured_hash();
        let mut submit = false;

        ui.add_space(((ui.available_height() - 340.0) / 2.0).max(8.0));
        centered_column(ui, 400.0, |ui| {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(icon::LOCK_KEY).size(40.0).color(theme::ACCENT));
                    ui.label(RichText::new(t.login_heading).size(20.0).strong());
                    ui.label(RichText::new(t.login_hint).weak());
                });
                ui.add_space(14.0);

                if hash.is_none() {
                    ui.label(RichText::new(t.no_admin).color(theme::WARN));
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
            settings::log(&format!("login: {result:?}"));
            match result {
                Login::Ok => {
                    self.login.error = None;
                    self.login.unlocked = true;
                    self.rescan();
                }
                Login::Wrong => self.login.error = Some(t.wrong_password.into()),
                Login::Locked(secs) => {
                    self.login.error = Some(fmt(t.locked, &[("secs", &secs)]));
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                }
                Login::NotConfigured => self.login.error = Some(t.no_admin.into()),
            }
        }
    }

    // ------------------------------------------------------------ browser

    fn browser(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let frame = egui::Frame::new()
            .fill(theme::bar_fill(ui.visuals()))
            .inner_margin(Margin::symmetric(10, 8));
        egui::Panel::left("browser")
            .resizable(true)
            .default_size(300.0)
            .size_range(220.0..=440.0)
            .frame(frame)
            .show(ui, |ui| {
                let search = egui::TextEdit::singleline(&mut self.search)
                    .hint_text(format!("{}  {}", icon::MAGNIFYING_GLASS, t.search_tip))
                    .desired_width(f32::INFINITY);
                ui.add(search);
                ui.add_space(4.0);

                let cats = self.categories();
                if !cats.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        let all = self.category.is_none();
                        if ui
                            .selectable_label(all, RichText::new(t.cat_all).size(12.0))
                            .clicked()
                        {
                            self.category = None;
                        }
                        for cat in &cats {
                            let active = self.category.as_deref() == Some(cat);
                            if ui
                                .selectable_label(active, RichText::new(cat).size(12.0))
                                .clicked()
                            {
                                self.category = if active { None } else { Some(cat.clone()) };
                            }
                        }
                    });
                }

                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_space(6.0);
                    let list: Vec<&BuiltinTask> = tasks::TASKS
                        .iter()
                        .filter(|task| self.task_matches(task))
                        .collect();
                    if !list.is_empty() {
                        ui.label(RichText::new(t.section_tasks.to_uppercase()).small().weak());
                        for task in list {
                            let (title, _) = task_text(t, task.id);
                            let sel = Selection::Task(task.id);
                            let active = self.selection.as_ref() == Some(&sel);
                            if item_row(ui, title, t.badge_hema, task.needs_admin, t.badge_admin, active) {
                                self.selection = Some(sel);
                            }
                        }
                        ui.add_space(8.0);
                    }

                    let shown: Vec<&ScriptEntry> =
                        self.scripts.iter().filter(|s| self.matches(s)).collect();
                    if !shown.is_empty() {
                        ui.label(RichText::new(t.section_scripts.to_uppercase()).small().weak());
                        for s in shown {
                            let sel = Selection::Script(s.path.clone());
                            let active = self.selection.as_ref() == Some(&sel);
                            let badge = match s.origin {
                                Origin::Bundled => t.badge_hema,
                                Origin::User => t.badge_own,
                            };
                            if item_row(ui, &s.title, badge, s.needs_admin, t.badge_admin, active) {
                                self.selection = Some(sel);
                            }
                        }
                    } else {
                        ui.add_space(14.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(t.empty_title).weak());
                            ui.add_space(6.0);
                            let dir = settings::scripts_dir()
                                .map(|d| d.display().to_string())
                                .unwrap_or_default();
                            ui.label(
                                RichText::new(fmt(t.empty_hint, &[("dir", &dir)])).small().weak(),
                            );
                            ui.add_space(8.0);
                            if ui.button(t.open_scripts_folder).clicked()
                                && let Some(dir) = settings::scripts_dir()
                            {
                                let _ = hema_ui::process::open_folder(&dir);
                            }
                        });
                    }
                });
            });
    }

    // ------------------------------------------------------------- detail

    fn detail(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let frame = egui::Frame::central_panel(ui.style()).inner_margin(Margin::same(16));
        let mut start = false;
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            let Some(sel) = self.selection.clone() else {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.4);
                    ui.label(RichText::new(t.select_hint).size(15.0).weak());
                });
                return;
            };

            match &sel {
                Selection::Task(id) => {
                    if let Some(task) = tasks::task(id) {
                        let (title, desc) = task_text(t, id);
                        detail_header(ui, t, title, desc, t.badge_hema, task.needs_admin, None);
                        ui.add_space(10.0);
                        start = self.run_controls(ui, task.needs_admin);
                    }
                }
                Selection::Script(path) => {
                    if let Some(entry) = self.scripts.iter().find(|s| &s.path == path).cloned() {
                        let badge = match entry.origin {
                            Origin::Bundled => t.badge_hema,
                            Origin::User => t.badge_own,
                        };
                        detail_header(
                            ui,
                            t,
                            &entry.title,
                            &entry.description,
                            badge,
                            entry.needs_admin,
                            Some(&entry.path),
                        );
                        ui.add_space(10.0);
                        start = self.run_controls(ui, entry.needs_admin);
                    }
                }
            }
            ui.add_space(8.0);
            self.output_console(ui);
        });
        if start {
            self.start_selected();
        }
    }

    /// Returns true when the run button was clicked.
    fn run_controls(&mut self, ui: &mut egui::Ui, needs_admin: bool) -> bool {
        let t = self.tr();
        let running = self.run.as_ref().is_some_and(|r| r.finished.is_none());
        let mut start = false;

        ui.horizontal(|ui| {
            if needs_admin {
                self.elevated = true;
                ui.label(
                    RichText::new(format!("{}  {}", icon::SHIELD_WARNING, t.needs_admin_note))
                        .small()
                        .color(theme::WARN),
                );
            } else {
                ui.checkbox(&mut self.elevated, t.run_elevated);
            }
        });
        ui.horizontal(|ui| {
            let label = if running { t.running } else { t.run };
            let button = if running {
                egui::Button::new(theme::label(icon::PLAY, label, false))
            } else {
                theme::primary(theme::label(icon::PLAY, label, false))
            }
            .min_size(Vec2::new(130.0, 34.0));
            if ui.add_enabled(!running, button).clicked() {
                start = true;
            }
            if running
                && matches!(self.run.as_ref().and_then(|r| r.active.as_ref()), Some(ActiveRun::Streamed(_)))
                && ui
                    .button(theme::label(icon::STOP, t.cancel, false))
                    .clicked()
                && let Some(run) = self.run.as_mut()
            {
                if let Some(ActiveRun::Streamed(h)) = run.active.as_mut() {
                    h.cancel();
                }
                run.finished = Some(None);
                run.output.push_str(&format!("\n{}\n", t.exit_cancelled));
                run.active = None;
            }
        });
        start
    }

    fn output_console(&mut self, ui: &mut egui::Ui) {
        if self.run.is_none() {
            return;
        }
        let t = self.tr();
        let mut clear = false;
        let mut save = false;
        ui.separator();
        let title = self.run.as_ref().map(|r| r.title.clone()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} — {}", t.output_title, title)).size(13.5).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(theme::icon_button(icon::TRASH)).on_hover_text(t.clear_output).clicked() {
                    clear = true;
                }
                if ui.add(theme::icon_button(icon::FLOPPY_DISK)).on_hover_text(t.save_output).clicked() {
                    save = true;
                }
                if ui.add(theme::icon_button(icon::COPY)).on_hover_text(t.copy_output).clicked()
                    && let Some(run) = self.run.as_ref()
                {
                    ui.ctx().copy_text(run.output.clone());
                }
            });
        });
        if clear {
            self.run = None;
            return;
        }
        if save {
            self.save_output();
        }
        ui.add_space(4.0);

        let dark_console = egui::Color32::from_rgb(20, 20, 26);
        let frame = egui::Frame::new()
            .fill(dark_console)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(10))
            .stroke(Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));
        frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let height = (ui.available_height() - 30.0).max(80.0);
            egui::ScrollArea::vertical()
                .max_height(height)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.set_min_height(height);
                    let Some(run) = self.run.as_ref() else { return };
                    if run.output.is_empty() && run.finished.is_none() {
                        let elevated = matches!(run.active, Some(ActiveRun::Elevated { .. }));
                        ui.label(
                            RichText::new(if elevated { t.uac_hint } else { t.running })
                                .small()
                                .color(egui::Color32::from_rgb(150, 150, 160)),
                        );
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(&run.output)
                                .size(12.0)
                                .family(egui::FontFamily::Monospace)
                                .color(egui::Color32::from_rgb(200, 205, 210)),
                        )
                        .wrap(),
                    );
                });
        });
        let footer = self.run.as_ref().and_then(|run| {
            run.finished.map(|code| {
                let secs = run.elapsed_ms as f64 / 1000.0;
                match code {
                    Some(c) => (
                        if c == 0 { theme::OK } else { theme::ERROR },
                        fmt(t.exit_line, &[("code", &c), ("secs", &format!("{secs:.1}"))]),
                    ),
                    None => (theme::WARN, t.exit_cancelled.to_string()),
                }
            })
        });
        if let Some((color, text)) = footer {
            ui.add_space(4.0);
            ui.label(RichText::new(text).small().color(color));
        }
    }

    fn save_output(&mut self) {
        let Some(run) = self.run.as_ref() else { return };
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name("output.txt")
            .save_file()
        {
            let _ = std::fs::write(path, &run.output);
        }
    }
}

impl eframe::App for ScriptCenterApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_run(&ctx);
        self.header(ui);
        if !self.login.unlocked {
            egui::CentralPanel::default().show(ui, |ui| self.login_screen(ui));
            return;
        }
        self.keyboard(&ctx);
        self.browser(ui);
        self.detail(ui);
    }
}

impl ScriptCenterApp {
    /// The visible, filtered entries in browser order (tasks then scripts).
    fn visible_items(&self) -> Vec<Selection> {
        let mut out: Vec<Selection> = tasks::TASKS
            .iter()
            .filter(|t| self.task_matches(t))
            .map(|t| Selection::Task(t.id))
            .collect();
        out.extend(
            self.scripts
                .iter()
                .filter(|s| self.matches(s))
                .map(|s| Selection::Script(s.path.clone())),
        );
        out
    }

    /// Arrow keys move the selection, Enter starts the selected item —
    /// unless the search field is focused (it owns the keys then).
    fn keyboard(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let items = self.visible_items();
        if items.is_empty() {
            return;
        }
        let pos = self
            .selection
            .as_ref()
            .and_then(|sel| items.iter().position(|i| i == sel));
        let mut new_pos = None;
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
            new_pos = Some(pos.map_or(0, |p| (p + 1).min(items.len() - 1)));
        } else if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
            new_pos = Some(pos.map_or(0, |p| p.saturating_sub(1)));
        }
        if let Some(p) = new_pos {
            self.selection = items.get(p).cloned();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Enter))
            && self.selection.is_some()
            && self.run.as_ref().is_none_or(|r| r.finished.is_some())
        {
            self.start_selected();
        }
    }
}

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

pub fn task_text(tr: &Tr, id: &str) -> (&'static str, &'static str) {
    match id {
        "task_flush_dns" => (tr.t_flush_dns, tr.d_flush_dns),
        "task_show_network" => (tr.t_show_network, tr.d_show_network),
        "task_restart_spooler" => (tr.t_restart_spooler, tr.d_restart_spooler),
        _ => (tr.t_system_info, tr.d_system_info),
    }
}

fn failed_run(title: String, err: String) -> RunState {
    RunState {
        title,
        output: err,
        started: Instant::now(),
        finished: Some(None),
        elapsed_ms: 0,
        active: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn detail_header(
    ui: &mut egui::Ui,
    t: &Tr,
    title: &str,
    desc: &str,
    badge: &str,
    needs_admin: bool,
    path: Option<&PathBuf>,
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(20.0).strong());
                theme::pill(ui, badge, theme::ACCENT.gamma_multiply(0.15), theme::ACCENT);
                if needs_admin {
                    theme::pill(
                        ui,
                        t.badge_admin,
                        theme::WARN.gamma_multiply(0.15),
                        theme::WARN,
                    );
                }
            });
            if !desc.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(desc).weak());
            }
            if let Some(p) = path {
                ui.add_space(2.0);
                ui.label(RichText::new(p.display().to_string()).small().weak());
            }
        });
    });
}

/// One clickable row in the browser list.
fn item_row(
    ui: &mut egui::Ui,
    title: &str,
    badge: &str,
    needs_admin: bool,
    admin_label: &str,
    active: bool,
) -> bool {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(120.0), 42.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let v = ui.visuals();
    let bg = if active {
        theme::ACCENT.gamma_multiply(0.20)
    } else if resp.hovered() {
        v.widgets.hovered.bg_fill
    } else {
        egui::Color32::TRANSPARENT
    };
    let inner = rect.shrink2(Vec2::new(2.0, 1.0));
    ui.painter().rect(inner, CornerRadius::same(8), bg, Stroke::NONE, egui::StrokeKind::Inside);
    ui.painter().text(
        rect.min + Vec2::new(12.0, 7.0),
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(13.5),
        v.text_color(),
    );
    ui.painter().text(
        rect.min + Vec2::new(12.0, 25.0),
        egui::Align2::LEFT_TOP,
        if needs_admin {
            format!("{badge} · {admin_label}")
        } else {
            badge.to_string()
        },
        egui::FontId::proportional(10.5),
        v.weak_text_color(),
    );
    resp.clicked()
}
