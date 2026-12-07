//! Script tab: code editor, save dialog (replace / copy / discard),
//! versions menu and the "new script" dialog.

use super::{After, ScriptCenterApp, Selection, Tab};
use crate::history::format_local;
use crate::i18n::{fmt, Tr};
use crate::library::Encoding;
use crate::scripts::{Origin, ScriptKind};
use eframe::egui::{self, text::LayoutJob, Color32, FontId, RichText, TextFormat};
use egui_phosphor::regular as icon;
use hema_ui::theme;

pub(super) struct Editor {
    pub text: String,
    /// Text as last loaded/saved — `dirty` compares against it.
    pub saved: String,
    pub encoding: Encoding,
    /// Short feedback ("saved", "restored", errors).
    pub notice: Option<(Color32, String)>,
}

impl Editor {
    pub fn new(text: String, encoding: Encoding) -> Self {
        Self { saved: text.clone(), text, encoding, notice: None }
    }

    pub fn dirty(&self) -> bool {
        self.text != self.saved
    }
}

pub(super) struct SaveDialog {
    /// `None` = explicit save (no "don't save" option).
    after: Option<After>,
    copy_mode: bool,
    copy_name: String,
    error: Option<String>,
}

impl SaveDialog {
    pub fn new(after: Option<After>, title: &str, t: &Tr) -> Self {
        Self { after, copy_mode: false, copy_name: format!("{title}{}", t.dlg_copy_suffix), error: None }
    }
}

pub(super) struct NewDialog {
    name: String,
    kind: ScriptKind,
    error: Option<String>,
    focus_set: bool,
}

impl Default for NewDialog {
    fn default() -> Self {
        Self { name: String::new(), kind: ScriptKind::PowerShell, error: None, focus_set: false }
    }
}

enum SaveChoice {
    Replace,
    Copy,
    Discard,
    Cancel,
}

impl ScriptCenterApp {
    pub(super) fn open_save_dialog(&mut self) {
        let title = self.live_entry().map(|e| e.title).unwrap_or_default();
        self.save_dialog = Some(SaveDialog::new(None, &title, self.tr()));
    }

    pub(super) fn editor_tab(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        if let Some(err) = &self.editor_error {
            ui.label(RichText::new(err).color(theme::ERROR));
            return;
        }
        let Some(entry) = self.live_entry() else { return };
        let dirty = self.dirty();
        let checking = self.syntax.rx.is_some();

        // Toolbar
        let mut save = false;
        let mut check = false;
        let mut restore: Option<RestoreAction> = None;
        ui.horizontal(|ui| {
            save = ui
                .button(theme::label(icon::FLOPPY_DISK, t.save, false))
                .on_hover_text(t.save_tip)
                .clicked();
            let can_check = entry.kind == ScriptKind::PowerShell && !checking;
            check = ui
                .add_enabled(can_check, egui::Button::new(theme::label(icon::CHECK_CIRCLE, t.check_syntax, false)))
                .on_disabled_hover_text(if checking { t.syntax_checking } else { t.syntax_batch })
                .clicked();
            ui.add_enabled_ui(!dirty, |ui| {
                ui.menu_button(theme::label(icon::CLOCK_COUNTER_CLOCKWISE, t.versions, false), |ui| {
                    restore = self.versions_menu(ui, &entry);
                })
                .response
                .on_hover_text(t.versions_tip)
                .on_disabled_hover_text(t.unsaved);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if dirty {
                    theme::pill(ui, t.unsaved, theme::WARN.gamma_multiply(0.15), theme::WARN);
                } else if let Some((color, text)) = self.editor.as_ref().and_then(|e| e.notice.clone()) {
                    ui.label(RichText::new(text).small().color(color));
                }
            });
        });

        // Syntax result
        match &self.syntax.result {
            _ if checking => {
                ui.label(RichText::new(t.syntax_checking).small().weak());
            }
            Some(Ok(issues)) if issues.is_empty() => {
                ui.label(RichText::new(format!("{}  {}", icon::CHECK, t.syntax_ok)).small().color(theme::OK));
            }
            Some(Ok(issues)) => {
                for i in issues.iter().take(8) {
                    let text = fmt(t.syntax_issue, &[("line", &i.line), ("col", &i.column), ("msg", &i.message)]);
                    ui.label(RichText::new(format!("{}  {text}", icon::WARNING)).small().color(theme::ERROR));
                }
            }
            Some(Err(e)) => {
                ui.label(RichText::new(fmt(t.syntax_failed, &[("err", e)])).small().color(theme::WARN));
            }
            None => {}
        }
        ui.add_space(4.0);

        if let Some(ed) = self.editor.as_mut() {
            code_editor(ui, ed, entry.kind);
            if ed.dirty() {
                ed.notice = None;
            }
        }

        if save {
            self.open_save_dialog();
        }
        if check {
            self.check_syntax();
        }
        if let Some(action) = restore {
            self.restore(action);
        }
    }

    fn versions_menu(&self, ui: &mut egui::Ui, entry: &crate::scripts::ScriptEntry) -> Option<RestoreAction> {
        let t = self.tr();
        let lib = self.library.as_ref()?;
        let mut action = None;
        let backups = lib.backups(entry);
        if backups.is_empty() {
            ui.label(RichText::new(t.no_backups).weak());
        }
        for b in backups {
            let label = fmt(t.backup_entry, &[("time", &format_local((b.taken_ms / 1000) as u64))]);
            if ui.button(label).clicked() {
                action = Some(RestoreAction::Backup(b));
                ui.close();
            }
        }
        if entry.overridden {
            ui.separator();
            if ui.button(theme::label(icon::ARROW_COUNTER_CLOCKWISE, t.restore_original, false)).clicked() {
                action = Some(RestoreAction::Original);
                ui.close();
            }
        }
        action
    }

    fn restore(&mut self, action: RestoreAction) {
        let (Some(entry), Some(lib)) = (self.selected_script().cloned(), self.library.clone()) else { return };
        let result = match &action {
            RestoreAction::Backup(b) => lib.restore_backup(&entry, b),
            RestoreAction::Original => lib.restore_original(&entry),
        };
        let t = self.tr();
        match result {
            Ok(path) => {
                crate::settings::log(&format!("restored: {}", path.display()));
                self.reselect(path);
                if let Some(ed) = self.editor.as_mut() {
                    ed.notice = Some((theme::OK, t.restored.to_string()));
                }
            }
            Err(e) => {
                if let Some(ed) = self.editor.as_mut() {
                    ed.notice = Some((theme::ERROR, fmt(t.save_error, &[("err", &format!("{e:#}"))])));
                }
            }
        }
    }

    // ------------------------------------------------------------ dialogs

    pub(super) fn save_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(dlg) = self.save_dialog.as_mut() else { return };
        let t = super::i18n::tr(self.settings.language);
        let entry = self.selection.as_ref().and_then(|s| match s {
            Selection::Script(p) => self.scripts.iter().find(|e| &e.path == p).cloned(),
            Selection::Task(_) => None,
        });
        let Some(entry) = entry else {
            self.save_dialog = None;
            return;
        };
        let title = self
            .editor
            .as_ref()
            .and_then(|ed| crate::scripts::parse_text(&entry.path, entry.origin, &ed.text))
            .map(|e| e.title)
            .unwrap_or_else(|| entry.title.clone());
        let leaving = dlg.after.is_some();
        let mut choice = None;

        let modal = egui::Modal::new(egui::Id::new("save_dialog")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(RichText::new(t.dlg_title).size(18.0).strong());
            ui.add_space(4.0);
            let text = if leaving { t.dlg_text } else { t.dlg_save_text };
            ui.label(fmt(text, &[("name", &title)]));
            ui.add_space(12.0);

            let replace = theme::primary(theme::label(icon::FLOPPY_DISK, t.dlg_replace, false))
                .min_size(egui::vec2(ui.available_width(), 32.0));
            if ui.add(replace).clicked() {
                choice = Some(SaveChoice::Replace);
            }
            let note = match entry.origin {
                Origin::Bundled => t.dlg_replace_hema_note,
                Origin::User => t.dlg_replace_own_note,
            };
            ui.label(RichText::new(note).small().weak());
            ui.add_space(10.0);

            let copy = egui::Button::new(theme::label(icon::COPY, t.dlg_copy, false))
                .min_size(egui::vec2(ui.available_width(), 32.0))
                .selected(dlg.copy_mode);
            if ui.add(copy).clicked() {
                dlg.copy_mode = !dlg.copy_mode;
            }
            if dlg.copy_mode {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(t.dlg_copy_name);
                    let field = ui.add(egui::TextEdit::singleline(&mut dlg.copy_name).desired_width(f32::INFINITY));
                    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        choice = Some(SaveChoice::Copy);
                    }
                });
                let ok = theme::primary(theme::label(icon::CHECK, t.dlg_copy_confirm, false));
                if ui.add_enabled(!dlg.copy_name.trim().is_empty(), ok).clicked() {
                    choice = Some(SaveChoice::Copy);
                }
            }
            if let Some(err) = &dlg.error {
                ui.add_space(6.0);
                ui.label(RichText::new(err).color(theme::ERROR));
            }
            ui.add_space(12.0);
            ui.separator();
            ui.horizontal(|ui| {
                if leaving && ui.button(theme::label(icon::TRASH, t.dlg_discard, false)).clicked() {
                    choice = Some(SaveChoice::Discard);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(t.dlg_cancel).clicked() {
                        choice = Some(SaveChoice::Cancel);
                    }
                });
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(SaveChoice::Cancel);
        }
        let Some(choice) = choice else { return };
        self.apply_save_choice(choice, &entry, ctx);
    }

    fn apply_save_choice(&mut self, choice: SaveChoice, entry: &crate::scripts::ScriptEntry, ctx: &egui::Context) {
        let t = self.tr();
        let (Some(lib), Some(ed)) = (self.library.clone(), self.editor.as_ref()) else {
            self.save_dialog = None;
            return;
        };
        let (text, encoding) = (ed.text.clone(), ed.encoding);
        let saved_path = match choice {
            SaveChoice::Cancel => {
                self.save_dialog = None;
                return;
            }
            SaveChoice::Discard => None,
            SaveChoice::Replace => match lib.save_replace(entry, &text, encoding) {
                Ok(p) => Some(p),
                Err(e) => return self.save_failed(e),
            },
            SaveChoice::Copy => {
                let name = self.save_dialog.as_ref().map(|d| d.copy_name.trim().to_string()).unwrap_or_default();
                match lib.save_copy(entry.kind, &name, &text, encoding) {
                    Ok(p) => Some(p),
                    Err(e) => return self.save_failed(e),
                }
            }
        };
        let after = self.save_dialog.take().and_then(|d| d.after);
        if let Some(p) = &saved_path {
            crate::settings::log(&format!("saved: {}", p.display()));
        }
        match after {
            // Explicit save: stay on the saved script (the copy, if copied).
            None => {
                if let Some(p) = saved_path {
                    self.reselect(p);
                    if let Some(ed) = self.editor.as_mut() {
                        ed.notice = Some((theme::OK, t.saved.to_string()));
                    }
                }
            }
            Some(after) => {
                // Saved or discarded — the buffer may be dropped now.
                if let Some(ed) = self.editor.as_mut() {
                    ed.text = ed.saved.clone();
                }
                if saved_path.is_some() {
                    self.rescan();
                }
                self.proceed(after, Some(ctx));
            }
        }
    }

    fn save_failed(&mut self, e: anyhow::Error) {
        let msg = fmt(self.tr().save_error, &[("err", &format!("{e:#}"))]);
        if let Some(d) = self.save_dialog.as_mut() {
            d.error = Some(msg);
        }
    }

    pub(super) fn new_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(dlg) = self.new_dialog.as_mut() else { return };
        let t = super::i18n::tr(self.settings.language);
        let mut create = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("new_dialog")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(t.new_title).size(18.0).strong());
            ui.add_space(8.0);
            let field = ui.add(
                egui::TextEdit::singleline(&mut dlg.name)
                    .hint_text(t.new_name)
                    .desired_width(f32::INFINITY),
            );
            if !dlg.focus_set {
                field.request_focus();
                dlg.focus_set = true;
            }
            if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                create = true;
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.radio_value(&mut dlg.kind, ScriptKind::PowerShell, "PowerShell (.ps1)");
                ui.radio_value(&mut dlg.kind, ScriptKind::Batch, "Batch (.cmd)");
            });
            if let Some(err) = &dlg.error {
                ui.label(RichText::new(err).color(theme::ERROR));
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ok = theme::primary(theme::label(icon::PLUS, t.new_create, false));
                if ui.add_enabled(!dlg.name.trim().is_empty(), ok).clicked() {
                    create = true;
                }
                if ui.button(t.dlg_cancel).clicked() {
                    cancel = true;
                }
            });
        });
        if cancel || modal.should_close() {
            self.new_dialog = None;
            return;
        }
        if !create || dlg.name.trim().is_empty() {
            return;
        }
        let (name, kind) = (dlg.name.trim().to_string(), dlg.kind);
        let Some(lib) = self.library.clone() else { return };
        match lib.create(&name, kind) {
            Ok(path) => {
                crate::settings::log(&format!("created: {}", path.display()));
                self.new_dialog = None;
                self.rescan();
                self.request(After::Select(Some(Selection::Script(path))));
                self.tab = Tab::Script;
            }
            Err(e) => {
                if let Some(d) = self.new_dialog.as_mut() {
                    d.error = Some(fmt(t.save_error, &[("err", &format!("{e:#}"))]));
                }
            }
        }
    }
}

enum RestoreAction {
    Backup(crate::library::Backup),
    Original,
}

/// Monospace editor with line numbers and comment/metadata highlighting.
/// No soft wrap, so line numbers always line up with the text rows.
fn code_editor(ui: &mut egui::Ui, ed: &mut Editor, kind: ScriptKind) {
    let font = FontId::monospace(12.5);
    let visuals = ui.visuals().clone();
    let colors = Colors {
        text: visuals.text_color(),
        comment: if visuals.dark_mode { Color32::from_rgb(120, 160, 120) } else { Color32::from_rgb(60, 120, 60) },
        meta: theme::ACCENT,
    };
    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
        let job = highlight(buf.as_str(), kind, &font, &colors);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let lines = ed.text.lines().count().max(1) + usize::from(ed.text.ends_with('\n'));
    let numbers: String = (1..=lines).map(|n| format!("{n}\n")).collect();
    let height = ui.available_height().max(120.0);

    egui::Frame::new()
        .fill(visuals.extreme_bg_color)
        .corner_radius(egui::CornerRadius::same(8))
        .stroke(egui::Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            egui::ScrollArea::both()
                .id_salt("code_editor")
                .max_height(height - 14.0)
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.add_space(2.0);
                        ui.vertical(|ui| {
                            ui.add_space(2.0);
                            ui.label(RichText::new(numbers.trim_end()).font(FontId::monospace(12.5)).weak());
                        });
                        ui.add(
                            egui::TextEdit::multiline(&mut ed.text)
                                // Fixed id: the layout above changes while
                                // typing (dirty note), auto ids would shift
                                // and steal the focus.
                                .id(egui::Id::new("script_editor"))
                                .code_editor()
                                .frame(egui::Frame::NONE)
                                .margin(egui::Margin::symmetric(4, 2))
                                .desired_width(f32::INFINITY)
                                .desired_rows(20)
                                .layouter(&mut layouter),
                        );
                    });
                });
        });
}

struct Colors {
    text: Color32,
    comment: Color32,
    meta: Color32,
}

fn highlight(text: &str, kind: ScriptKind, font: &FontId, c: &Colors) -> LayoutJob {
    let mut job = LayoutJob::default();
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start().to_ascii_lowercase();
        let comment = match kind {
            ScriptKind::PowerShell => trimmed.starts_with('#'),
            ScriptKind::Batch => trimmed.starts_with("::") || trimmed.starts_with("rem ") || trimmed == "rem\n",
        };
        let color = match (comment, trimmed.contains("hema-")) {
            (true, true) => c.meta,
            (true, false) => c.comment,
            _ => c.text,
        };
        job.append(line, 0.0, TextFormat::simple(font.clone(), color));
    }
    job.wrap.max_width = f32::INFINITY;
    job
}
