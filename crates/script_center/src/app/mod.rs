//! Script Center UI: admin login, then a two-pane browser (list + detail
//! with script editor, output console and run history). Event driven; the
//! only repaints happen while a run or syntax check is in progress.

mod editor;
mod history_view;

use crate::history::{self, RunRecord};
use crate::i18n::{self, fmt, Tr};
use crate::library::{self, Library};
use crate::scripts::{self, Origin, RunEvent, ScriptArg, ScriptEntry, ScriptKind, SyntaxResult};
use crate::settings::{self, Settings};
use crate::tasks::{self, BuiltinTask};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
use egui_phosphor::regular as icon;
use hema_ui::auth::{self, Gate, Idle, Login};
use hema_ui::lang::picker;
use hema_ui::theme;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::Instant;

const OUTPUT_CAP: usize = 512 * 1024;

#[derive(Clone, PartialEq)]
enum Selection {
    Task(&'static str),
    Script(PathBuf),
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Script,
    Output,
    History,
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
    /// Written to the history when the run ends; `None` for replays.
    record: Option<RunRecord>,
    /// Replaces the exit-code footer (e.g. "syntax errors, not started").
    note: Option<(Color32, String)>,
}

/// Everything needed to start a run once the syntax check passed.
struct PreparedRun {
    title: String,
    /// `path` points at the file that runs (temp copy for unsaved edits).
    entry: ScriptEntry,
    args: Vec<ScriptArg>,
    elevated: bool,
    record: RunRecord,
}

#[derive(Default)]
struct SyntaxState {
    rx: Option<Receiver<SyntaxResult>>,
    /// Result of the last check, shown under the editor.
    result: Option<SyntaxResult>,
    /// A run waiting for the check.
    then_run: Option<PreparedRun>,
}

/// What to do once unsaved changes are dealt with.
enum After {
    Select(Option<Selection>),
    Logout,
    Close,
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
    library: Option<Library>,
    scripts: Vec<ScriptEntry>,
    search: String,
    category: Option<String>,
    selection: Option<Selection>,
    tab: Tab,
    editor: Option<editor::Editor>,
    editor_error: Option<String>,
    params: BTreeMap<String, String>,
    syntax: SyntaxState,
    save_dialog: Option<editor::SaveDialog>,
    new_dialog: Option<editor::NewDialog>,
    history: Vec<RunRecord>,
    elevated: bool,
    run: Option<RunState>,
    /// Set once the user decided about unsaved changes on window close.
    allow_close: bool,
}

impl ScriptCenterApp {
    pub fn new(settings: Settings, ctx: &egui::Context) -> Self {
        theme::install(ctx);
        theme::apply_theme(ctx, settings.theme);
        let mut app = Self {
            settings,
            login: LoginState::default(),
            library: Library::system(),
            scripts: Vec::new(),
            search: String::new(),
            category: None,
            selection: None,
            tab: Tab::Output,
            editor: None,
            editor_error: None,
            params: BTreeMap::new(),
            syntax: SyntaxState::default(),
            save_dialog: None,
            new_dialog: None,
            history: Vec::new(),
            elevated: false,
            run: None,
            allow_close: false,
        };
        if hema_ui::handoff::redeem_from_args() {
            settings::log("login: handoff from toolbox");
            app.login.unlocked = true;
            app.rescan();
        }
        app
    }

    fn tr(&self) -> &'static Tr {
        i18n::tr(self.settings.language)
    }

    fn rescan(&mut self) {
        self.scripts = self.library.as_ref().map(Library::scan).unwrap_or_default();
        settings::log(&format!("scanned: {} scripts", self.scripts.len()));
    }

    fn reload_history(&mut self) {
        self.history = self.library.as_ref().map(|l| history::list(&l.history_dir())).unwrap_or_default();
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

    fn dirty(&self) -> bool {
        self.editor.as_ref().is_some_and(editor::Editor::dirty)
    }

    // --------------------------------------------------------- navigation

    /// Runs `after` now, or first asks about unsaved changes.
    fn request(&mut self, after: After) {
        if self.dirty() {
            let title = self.live_entry().map(|e| e.title).unwrap_or_default();
            self.save_dialog = Some(editor::SaveDialog::new(Some(after), &title, self.tr()));
        } else {
            self.proceed(after, None);
        }
    }

    /// Idle sign-out; a running script postpones it, unsaved edits go
    /// through the usual save dialog instead of being dropped.
    fn idle_check(&mut self, ctx: &egui::Context) {
        let busy = hema_ui::jobs::busy() || self.run.as_ref().is_some_and(|r| r.active.is_some());
        if self.login.unlocked
            && self.save_dialog.is_none()
            && self.login.idle.check(ctx, self.settings.idle_minutes, busy)
        {
            settings::log("idle timeout");
            self.request(After::Logout);
            if !self.login.unlocked {
                self.login.error = Some(hema_ui::strings::s(self.settings.language).idle_logged_out.into());
            }
        }
    }

    fn proceed(&mut self, after: After, ctx: Option<&egui::Context>) {
        match after {
            After::Select(sel) => self.apply_select(sel),
            After::Logout => {
                settings::log("logout");
                self.login.reset();
                self.scripts.clear();
                self.apply_select(None);
                self.run = None;
            }
            After::Close => {
                self.allow_close = true;
                if let Some(ctx) = ctx {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn select(&mut self, sel: Option<Selection>) {
        if sel != self.selection {
            self.request(After::Select(sel));
        }
    }

    /// Switches the detail view; loads the script into the editor.
    fn apply_select(&mut self, sel: Option<Selection>) {
        self.selection = sel;
        self.editor = None;
        self.editor_error = None;
        self.params.clear();
        self.syntax.result = None;
        let entry = self.selected_script().cloned();
        if let (Some(entry), Some(lib)) = (&entry, &self.library) {
            match lib.load(entry) {
                Ok((text, encoding)) => self.editor = Some(editor::Editor::new(text, encoding)),
                Err(e) => self.editor_error = Some(fmt(self.tr().load_error, &[("err", &format!("{e:#}"))])),
            }
        }
        if let Some(entry) = &entry {
            for p in &entry.params {
                self.params.insert(p.name.clone(), p.default.clone());
            }
        }
        // Scripts open on the script tab; tasks show their output.
        if entry.is_some() {
            self.tab = Tab::Script;
        } else if self.tab == Tab::Script {
            self.tab = Tab::Output;
        }
        if self.tab == Tab::History {
            self.reload_history();
        }
    }

    /// After saving/restoring: rescan and point everything at `path`.
    fn reselect(&mut self, path: PathBuf) {
        let params = std::mem::take(&mut self.params);
        self.rescan();
        let tab = self.tab;
        self.apply_select(Some(Selection::Script(path)));
        self.tab = tab;
        // Keep the values the supporter already typed in.
        for (k, v) in params {
            if let Some(slot) = self.params.get_mut(&k) {
                *slot = v;
            }
        }
    }

    fn selected_script(&self) -> Option<&ScriptEntry> {
        match &self.selection {
            Some(Selection::Script(path)) => self.scripts.iter().find(|s| &s.path == path),
            _ => None,
        }
    }

    /// The selected script with metadata parsed from the editor buffer, so
    /// parameters and the admin flag always match what will actually run.
    fn live_entry(&self) -> Option<ScriptEntry> {
        let entry = self.selected_script()?;
        let Some(ed) = &self.editor else { return Some(entry.clone()) };
        let mut live = scripts::parse_text(&entry.path, entry.origin, &ed.text)?;
        live.overridden = entry.overridden;
        Some(live)
    }

    // ---------------------------------------------------------- execution

    fn start_selected(&mut self) {
        let Some(sel) = self.selection.clone() else { return };
        let t = self.tr();
        self.tab = Tab::Output;
        match sel {
            Selection::Script(_) => {
                let (Some(entry), Some(lib)) = (self.live_entry(), self.library.clone()) else { return };
                let title = entry.title.clone();
                let args: Vec<ScriptArg> = entry
                    .params
                    .iter()
                    .map(|p| ScriptArg {
                        name: p.name.clone(),
                        value: self.params.get(&p.name).cloned().unwrap_or_else(|| p.default.clone()),
                    })
                    .collect();
                if let Err(c) = scripts::validate_args(&args) {
                    let label = args
                        .iter()
                        .zip(&entry.params)
                        .find(|(a, _)| a.value.contains(c))
                        .map(|(_, p)| p.label.clone())
                        .unwrap_or_default();
                    let mut run = failed_run(title, fmt(t.param_invalid, &[("c", &c), ("name", &label)]));
                    run.note = Some((theme::ERROR, t.spawn_error.to_string()));
                    self.run = Some(run);
                    return;
                }
                let edited = self.dirty();
                let (file, bytes) = match self.file_to_run(&lib, &entry) {
                    Ok(v) => v,
                    Err(e) => {
                        self.run = Some(failed_run(title, format!("{e:#}")));
                        return;
                    }
                };
                let record = RunRecord {
                    id: now_id(),
                    item: Library::item_key(&entry),
                    title: title.clone(),
                    elevated: self.elevated || entry.needs_admin,
                    edited,
                    content_hash: Some(library::content_hash(&bytes)),
                    args: args.clone(),
                    ..Default::default()
                };
                let kind = entry.kind;
                let prepared = PreparedRun {
                    title: title.clone(),
                    elevated: record.elevated,
                    entry: ScriptEntry { path: file.clone(), ..entry },
                    args,
                    record,
                };
                if kind == ScriptKind::PowerShell {
                    // Check first; `poll_syntax` starts the run if it passes.
                    self.syntax.rx = Some(scripts::syntax_check(&file, kind));
                    self.syntax.then_run = Some(prepared);
                    self.run = Some(RunState {
                        title,
                        output: String::new(),
                        started: Instant::now(),
                        finished: None,
                        elapsed_ms: 0,
                        active: None,
                        record: None,
                        note: Some((theme::ACCENT, t.syntax_checking.to_string())),
                    });
                } else {
                    self.launch(prepared);
                }
            }
            Selection::Task(id) => {
                let Some(task) = tasks::task(id) else { return };
                let dir = std::env::temp_dir().join("hema_scriptCenter");
                let title = task_text(t, id).0.to_string();
                let elevated = self.elevated || task.needs_admin;
                let active = if elevated {
                    match tasks::run_elevated(task, &dir) {
                        Ok(er) => ActiveRun::Elevated { file: er.output_file, offset: 0 },
                        Err(e) => {
                            self.run = Some(failed_run(title, format!("{e:#}")));
                            return;
                        }
                    }
                } else {
                    ActiveRun::Streamed(scripts::RunHandle::from_receiver(tasks::run_streamed(task)))
                };
                settings::log(&format!("task started: {id}"));
                let record = RunRecord {
                    id: now_id(),
                    item: format!("task:{id}"),
                    title: title.clone(),
                    elevated,
                    ..Default::default()
                };
                self.run = Some(running(title, active, record));
            }
        }
    }

    /// The saved file, or a temp copy of the editor buffer when it has
    /// unsaved changes. Also returns the bytes for the content hash.
    fn file_to_run(&self, lib: &Library, entry: &ScriptEntry) -> anyhow::Result<(PathBuf, Vec<u8>)> {
        match &self.editor {
            Some(ed) if ed.dirty() => {
                let path = lib.write_temp(entry, &ed.text, ed.encoding)?;
                let bytes = std::fs::read(&path)?;
                Ok((path, bytes))
            }
            _ => Ok((entry.path.clone(), std::fs::read(&entry.path)?)),
        }
    }

    fn launch(&mut self, p: PreparedRun) {
        let dir = std::env::temp_dir().join("hema_scriptCenter");
        let active = if p.elevated {
            match scripts::run_elevated(&p.entry, &p.args, &dir) {
                Ok(er) => ActiveRun::Elevated { file: er.output_file, offset: 0 },
                Err(e) => {
                    self.run = Some(failed_run(p.title, format!("{e:#}")));
                    return;
                }
            }
        } else {
            ActiveRun::Streamed(scripts::run_streamed(&p.entry, &p.args))
        };
        settings::log(&format!("run started: {}", p.entry.path.display()));
        self.run = Some(running(p.title, active, p.record));
    }

    /// Manual "check syntax" from the editor toolbar.
    fn check_syntax(&mut self) {
        let (Some(entry), Some(lib)) = (self.live_entry(), self.library.clone()) else { return };
        match self.file_to_run(&lib, &entry) {
            Ok((file, _)) => {
                self.syntax.rx = Some(scripts::syntax_check(&file, entry.kind));
                self.syntax.result = None;
            }
            Err(e) => self.syntax.result = Some(Err(format!("{e:#}"))),
        }
    }

    fn poll_syntax(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.syntax.rx else { return };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("syntax check stopped".into()),
        };
        self.syntax.rx = None;
        self.syntax.result = Some(result.clone());
        let Some(prepared) = self.syntax.then_run.take() else { return };
        let t = self.tr();
        match result {
            Ok(issues) if !issues.is_empty() => {
                let mut out = String::new();
                for i in &issues {
                    let line = fmt(t.syntax_issue, &[("line", &i.line), ("col", &i.column), ("msg", &i.message)]);
                    out.push_str(&line);
                    out.push('\n');
                }
                let mut run = failed_run(prepared.title, out);
                run.note = Some((theme::ERROR, t.syntax_blocked.to_string()));
                self.run = Some(run);
                // Jump to the problem.
                self.tab = Tab::Script;
            }
            Ok(_) => self.launch(prepared),
            Err(e) => {
                // The check itself failed (no PowerShell?) — the run will
                // report the real problem; don't block on the helper.
                settings::log(&format!("syntax check failed: {e}"));
                self.launch(prepared);
            }
        }
    }

    fn poll_run(&mut self, ctx: &egui::Context) {
        if self.run.as_ref().is_none_or(|r| r.finished.is_some() || r.active.is_none()) {
            return;
        }
        let lang = self.settings.language;
        let history_dir = self.library.as_ref().map(Library::history_dir);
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
                if let Some(ActiveRun::Streamed(handle)) = run.active.as_mut() {
                    handle.cancel();
                }
                finish(run, code, history_dir.as_deref());
                if self.tab == Tab::History {
                    self.reload_history();
                }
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
        let mut logout = false;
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
                        logout = true;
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
                    if let Some(m) = hema_ui::shell::idle_picker(ui, self.settings.idle_minutes, hema_ui::strings::s(self.settings.language)) {
                        self.settings.idle_minutes = m;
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
        if logout {
            self.request(After::Logout);
        }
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
                .try_login(hash.as_deref(), &self.login.password, std::time::SystemTime::now());
            self.login.password.clear();
            self.login.focus_set = false;
            settings::log(&format!("login: {result:?}"));
            match result {
                Login::Ok => {
                    self.login.error = None;
                    self.login.unlocked = true;
                    self.login.idle.touch();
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
        let mut clicked: Option<Selection> = None;
        let mut new_script = false;
        let mut import = false;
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
                ui.horizontal(|ui| {
                    new_script = ui
                        .button(theme::label(icon::PLUS, t.new_script, false))
                        .on_hover_text(t.new_script_tip)
                        .clicked();
                    import = ui
                        .button(theme::label(icon::FILE_ARROW_DOWN, t.import_script, false))
                        .on_hover_text(t.import_tip)
                        .clicked();
                    if ui.add(theme::icon_button(icon::FOLDER_OPEN)).on_hover_text(t.folder_tip).clicked()
                        && let Some(lib) = &self.library
                    {
                        let dir = lib.user_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = hema_ui::process::open_folder(&dir);
                    }
                });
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
                                clicked = Some(sel);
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
                            let badge = origin_badge(t, s);
                            let title = if active && self.dirty() {
                                format!("{} •", s.title)
                            } else {
                                s.title.clone()
                            };
                            if item_row(ui, &title, &badge, s.needs_admin, t.badge_admin, active) {
                                clicked = Some(sel);
                            }
                        }
                    }
                    if !self.scripts.iter().any(|s| s.origin == Origin::User) && self.search.is_empty() {
                        ui.add_space(14.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(t.empty_title).weak());
                            let dir = self
                                .library
                                .as_ref()
                                .map(|l| l.user_dir().display().to_string())
                                .unwrap_or_default();
                            ui.label(
                                RichText::new(fmt(t.empty_hint, &[("dir", &dir)])).small().weak(),
                            );
                        });
                    }
                });
            });
        if let Some(sel) = clicked {
            self.select(Some(sel));
        }
        if new_script {
            self.new_dialog = Some(editor::NewDialog::default());
        }
        if import {
            self.import_script();
        }
    }

    fn import_script(&mut self) {
        let Some(lib) = self.library.clone() else { return };
        let Some(src) = rfd::FileDialog::new()
            .add_filter("Scripts", &["ps1", "bat", "cmd"])
            .pick_file()
        else {
            return;
        };
        match lib.import(&src) {
            Ok(path) => {
                settings::log(&format!("imported: {}", path.display()));
                self.rescan();
                self.select(Some(Selection::Script(path)));
            }
            Err(e) => {
                self.run = Some(failed_run(src.display().to_string(), format!("{e:#}")));
                self.tab = Tab::Output;
            }
        }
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

            let is_script = match &sel {
                Selection::Task(id) => {
                    if let Some(task) = tasks::task(id) {
                        let (title, desc) = task_text(t, id);
                        detail_header(ui, t, title, desc, t.badge_hema, task.needs_admin, false, None);
                        ui.add_space(10.0);
                        start = self.run_controls(ui, task.needs_admin);
                    }
                    false
                }
                Selection::Script(_) => {
                    if let Some(entry) = self.live_entry() {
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
                            entry.overridden,
                            Some(&entry.path),
                        );
                        if !entry.params.is_empty() {
                            ui.add_space(8.0);
                            self.param_fields(ui, &entry);
                        }
                        ui.add_space(10.0);
                        start = self.run_controls(ui, entry.needs_admin);
                    }
                    true
                }
            };
            ui.add_space(8.0);
            self.tab_bar(ui, is_script);
            ui.add_space(6.0);
            match self.tab {
                Tab::Script if is_script => self.editor_tab(ui),
                Tab::History => self.history_tab(ui),
                _ => self.output_console(ui),
            }
        });
        if start {
            self.start_selected();
        }
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui, is_script: bool) {
        let t = self.tr();
        let before = self.tab;
        ui.horizontal(|ui| {
            if is_script {
                let label = if self.dirty() { format!("{} •", t.tab_script) } else { t.tab_script.to_string() };
                ui.selectable_value(&mut self.tab, Tab::Script, theme::label(icon::CODE, &label, false));
            }
            ui.selectable_value(&mut self.tab, Tab::Output, theme::label(icon::TERMINAL, t.tab_output, false));
            ui.selectable_value(
                &mut self.tab,
                Tab::History,
                theme::label(icon::CLOCK_COUNTER_CLOCKWISE, t.tab_history, false),
            );
        });
        if self.tab == Tab::History && before != Tab::History {
            self.reload_history();
        }
    }

    fn param_fields(&mut self, ui: &mut egui::Ui, entry: &ScriptEntry) {
        let t = self.tr();
        ui.label(RichText::new(t.params_title).small().strong());
        egui::Grid::new("params").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            for p in &entry.params {
                ui.label(&p.label).on_hover_text(&p.name);
                let value = self.params.entry(p.name.clone()).or_insert_with(|| p.default.clone());
                let invalid = value.chars().any(|c| scripts::FORBIDDEN_ARG_CHARS.contains(&c));
                let mut edit = egui::TextEdit::singleline(value)
                    .id(egui::Id::new(("param", &p.name)))
                    .desired_width(260.0);
                if !p.default.is_empty() {
                    edit = edit.hint_text(&p.default);
                }
                if invalid {
                    edit = edit.text_color(theme::ERROR);
                }
                ui.add(edit);
                ui.end_row();
            }
        });
    }

    /// Returns true when the run button was clicked.
    fn run_controls(&mut self, ui: &mut egui::Ui, needs_admin: bool) -> bool {
        let t = self.tr();
        let running = self.run.as_ref().is_some_and(|r| r.finished.is_none());
        let mut start = false;
        let mut cancel = false;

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
                && ui.button(theme::label(icon::STOP, t.cancel, false)).clicked()
            {
                cancel = true;
            }
            ui.add_space(8.0);
            if needs_admin {
                ui.label(
                    RichText::new(format!("{}  {}", icon::SHIELD_WARNING, t.needs_admin_note))
                        .small()
                        .color(theme::WARN),
                );
            } else {
                ui.checkbox(&mut self.elevated, t.run_elevated);
            }
        });
        if self.dirty() {
            ui.label(RichText::new(format!("{}  {}", icon::INFO, t.edited_run_note)).small().weak());
        }
        if cancel {
            let history_dir = self.library.as_ref().map(Library::history_dir);
            if let Some(run) = self.run.as_mut() {
                if let Some(ActiveRun::Streamed(h)) = run.active.as_mut() {
                    h.cancel();
                }
                run.output.push_str(&format!("\n{}\n", t.exit_cancelled));
                run.elapsed_ms = run.started.elapsed().as_millis();
                finish(run, None, history_dir.as_deref());
            }
        }
        start
    }

    fn output_console(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        if self.run.is_none() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(t.select_hint).weak()));
            return;
        }
        let mut clear = false;
        let mut save = false;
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

        let dark_console = Color32::from_rgb(20, 20, 26);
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
                    if run.output.is_empty() && run.finished.is_none() && run.active.is_some() {
                        let elevated = matches!(run.active, Some(ActiveRun::Elevated { .. }));
                        ui.label(
                            RichText::new(if elevated { t.uac_hint } else { t.running })
                                .small()
                                .color(Color32::from_rgb(150, 150, 160)),
                        );
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(&run.output)
                                .size(12.0)
                                .family(egui::FontFamily::Monospace)
                                .color(Color32::from_rgb(200, 205, 210)),
                        )
                        .wrap(),
                    );
                });
        });
        let footer = self.run.as_ref().and_then(|run| {
            if let Some(note) = &run.note {
                return Some(note.clone());
            }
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
        // Closing the window with unsaved edits asks first.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.save_dialog.is_none() {
                self.request(After::Close);
            }
        }
        self.poll_syntax(&ctx);
        self.poll_run(&ctx);
        self.idle_check(&ctx);
        self.header(ui);
        if !self.login.unlocked {
            egui::CentralPanel::default().show(ui, |ui| self.login_screen(ui));
            return;
        }
        if self.save_dialog.is_none() && self.new_dialog.is_none() {
            self.keyboard(&ctx);
        }
        self.browser(ui);
        self.detail(ui);
        self.save_dialog_ui(&ctx);
        self.new_dialog_ui(&ctx);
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

    /// Ctrl+S saves. Arrow keys move the selection, Enter starts the
    /// selected item — unless a text field (search, editor) owns the keys.
    fn keyboard(&mut self, ctx: &egui::Context) {
        let save = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S);
        if self.editor.is_some() && ctx.input_mut(|i| i.consume_shortcut(&save)) {
            self.open_save_dialog();
            return;
        }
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
            self.select(items.get(p).cloned());
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Enter))
            && self.selection.is_some()
            && self.run.as_ref().is_none_or(|r| r.finished.is_some())
        {
            self.start_selected();
        }
    }
}

/// Ends a run and writes it to the history (once).
fn finish(run: &mut RunState, code: Option<i32>, history_dir: Option<&std::path::Path>) {
    run.finished = Some(code);
    run.active = None;
    if let (Some(mut rec), Some(dir)) = (run.record.take(), history_dir) {
        rec.exit_code = code;
        rec.elapsed_ms = run.elapsed_ms as u64;
        if let Err(e) = history::record(dir, &rec, &run.output) {
            settings::log(&format!("history write failed: {e:#}"));
        }
    }
}

fn now_id() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default()
        .to_string()
}

fn running(title: String, active: ActiveRun, record: RunRecord) -> RunState {
    RunState {
        title,
        output: String::new(),
        started: Instant::now(),
        finished: None,
        elapsed_ms: 0,
        active: Some(active),
        record: Some(record),
        note: None,
    }
}

fn origin_badge(t: &Tr, s: &ScriptEntry) -> String {
    match (s.origin, s.overridden) {
        (Origin::Bundled, true) => format!("{} · {}", t.badge_hema, t.badge_modified),
        (Origin::Bundled, false) => t.badge_hema.to_string(),
        (Origin::User, _) => t.badge_own.to_string(),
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
        record: None,
        note: None,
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
    modified: bool,
    path: Option<&PathBuf>,
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(20.0).strong());
                theme::pill(ui, badge, theme::ACCENT.gamma_multiply(0.15), theme::ACCENT);
                if modified {
                    theme::pill(ui, t.badge_modified, theme::WARN.gamma_multiply(0.15), theme::WARN);
                }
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
        Color32::TRANSPARENT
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

