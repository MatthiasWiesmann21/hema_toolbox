//! Log-Sammler UI: choose sources → collect (in parallel) → review files →
//! save as ZIP. Idle unless a collection or export runs.

use crate::collect::{self, Item, Source};
use crate::i18n::{self, fmt, Tr};
use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icon;
use hema_ui::jobs::{self, Job};
use hema_ui::shell::{self, Shell};
use hema_ui::theme;
use std::collections::BTreeSet;
use std::path::PathBuf;

const PREVIEW_LINES: usize = 400;

enum SourceState {
    Running(Job<Result<Vec<Item>, String>>),
    Done,
    Failed(String),
}

pub struct LogApp {
    shell: Shell,
    chosen: BTreeSet<usize>,
    stage: Option<PathBuf>,
    states: Vec<(Source, SourceState)>,
    items: Vec<Item>,
    preview: Option<(String, String)>,
    export_job: Option<Job<Result<PathBuf, String>>>,
    notice: Option<(Color32, String)>,
    redact_on: bool,
}

impl LogApp {
    pub fn new(shell: Shell) -> Self {
        // Our own scratch folder: leftovers of earlier runs can go.
        let _ = std::fs::remove_dir_all(shell.temp_dir());
        Self {
            shell,
            chosen: (0..Source::ALL.len()).collect(),
            stage: None,
            states: Vec::new(),
            items: Vec::new(),
            preview: None,
            export_job: None,
            notice: None,
            redact_on: true,
        }
    }

    fn tr(&self) -> &'static Tr {
        i18n::tr(self.shell.lang())
    }

    fn running(&self) -> bool {
        self.states.iter().any(|(_, s)| matches!(s, SourceState::Running(_))) || self.export_job.is_some()
    }

    fn start(&mut self) {
        let stage = self.shell.temp_dir().join(hema_ui::time::file_stamp(hema_ui::time::now_unix()));
        let _ = std::fs::remove_dir_all(&stage);
        self.items.clear();
        self.preview = None;
        self.notice = None;
        self.states = Source::ALL
            .iter()
            .enumerate()
            .filter(|(i, _)| self.chosen.contains(i))
            .map(|(_, &src)| {
                let dir = stage.clone();
                let job = Job::spawn(move || collect::collect(src, &dir).map_err(|e| format!("{e:#}")));
                (src, SourceState::Running(job))
            })
            .collect();
        self.shell.log(&format!("collect started: {} sources", self.states.len()));
        self.stage = Some(stage);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let mut finished = false;
        for (src, state) in &mut self.states {
            if let SourceState::Running(job) = state
                && let Some(result) = job.poll(ctx)
            {
                *state = match result {
                    Ok(items) => {
                        self.items.extend(items);
                        SourceState::Done
                    }
                    Err(e) => {
                        crate::log(&format!("source {} failed: {e}", src.id()));
                        SourceState::Failed(e)
                    }
                };
                finished = true;
            }
        }
        if finished {
            // Keep the package order stable regardless of finish order.
            let order = |s: Source| Source::ALL.iter().position(|&x| x == s).unwrap_or(0);
            self.items.sort_by(|a, b| order(a.source).cmp(&order(b.source)).then(a.rel.cmp(&b.rel)));
        }
        if let Some(done) = jobs::take(&mut self.export_job, ctx) {
            let s = self.shell.s();
            self.notice = Some(match done {
                Ok(path) => (theme::OK, fmt(s.saved_to, &[("path", &path.display())])),
                Err(e) => (theme::ERROR, fmt(s.failed, &[("err", &e)])),
            });
        }
    }

    fn manifest(&self) -> String {
        let t = self.tr();
        let mut m = format!("hema Log-Sammler v{}\n\n", env!("CARGO_PKG_VERSION"));
        m.push_str(&format!("{}: {}\n", t.m_created, hema_ui::time::format_local(hema_ui::time::now_unix())));
        m.push_str(&format!("{}: {}\n", t.m_device, collect::computer_name()));
        let redact_state = if self.redact_on { t.m_on } else { t.m_off };
        m.push_str(&format!("{}: {}\n", t.m_redact, redact_state));
        m.push_str(&format!("{}: {}\n\n{}:\n", t.m_user, std::env::var("USERNAME").unwrap_or_default(), t.m_contents));
        for i in self.items.iter().filter(|i| i.selected) {
            let cut = if i.truncated { format!(" ({})", t.truncated) } else { String::new() };
            m.push_str(&format!("  {}  {}{cut}\n", i.rel, human_size(i.size)));
        }
        for (src, state) in &self.states {
            if let SourceState::Failed(e) = state {
                m.push_str(&format!("  [{}] {}\n", src.id(), fmt(t.source_failed, &[("err", e)])));
            }
        }
        m
    }

    fn export(&mut self) {
        let Some(stage) = self.stage.clone() else { return };
        let stamp = hema_ui::time::file_stamp(hema_ui::time::now_unix());
        let name = format!("hema-support_{}_{stamp}.zip", collect::computer_name());
        let Some(dest) = rfd::FileDialog::new().set_file_name(&name).add_filter("ZIP", &["zip"]).save_file() else {
            return;
        };
        let items = self.items.clone();
        let manifest = self.manifest();
        let redact = self.redact_on;
        self.shell.log(&format!("export: {} (redact {redact})", dest.display()));
        self.export_job = Some(Job::spawn(move || {
            collect::export_zip(&items, &stage, &manifest, &dest, redact).map(|()| dest).map_err(|e| format!("{e:#}"))
        }));
    }

    fn show_preview(&mut self, item: &Item) {
        let mut text = std::fs::read(&item.path).map(|b| hema_ui::process::decode_console(&b)).unwrap_or_default();
        if self.redact_on {
            let (user, computer) = (std::env::var("USERNAME").unwrap_or_default(), collect::computer_name());
            text = crate::redact::redact(&text, &user, &computer);
        }
        let total = text.lines().count();
        let mut shown: String = text.lines().take(PREVIEW_LINES).collect::<Vec<_>>().join("\n");
        if total > PREVIEW_LINES {
            shown.push_str(&format!("\n\n{}", fmt(self.tr().preview_more, &[("n", &(total - PREVIEW_LINES))])));
        }
        self.preview = Some((item.rel.clone(), shown));
    }

    // -------------------------------------------------------------- page

    fn page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let s = self.shell.s();
        let running = self.running();

        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::PACKAGE, t.intro_title);
            ui.label(t.intro);
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(theme::ACCENT.gamma_multiply(0.10))
                .corner_radius(8)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("{}  {}", icon::SHIELD_CHECK, t.privacy)).small());
                });
            ui.add_space(10.0);
            ui.label(RichText::new(t.sources_title).strong());
            egui::Grid::new("sources").num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
                for (i, src) in Source::ALL.iter().enumerate() {
                    let (title, desc) = source_text(t, *src);
                    let mut on = self.chosen.contains(&i);
                    if ui.add_enabled(!running, egui::Checkbox::new(&mut on, title)).changed() {
                        if on {
                            self.chosen.insert(i);
                        } else {
                            self.chosen.remove(&i);
                        }
                    }
                    ui.label(RichText::new(desc).small().weak());
                    match self.states.iter().find(|(s, _)| s == src).map(|(_, st)| st) {
                        Some(SourceState::Running(_)) => {
                            ui.spinner();
                        }
                        Some(SourceState::Done) => {
                            ui.label(RichText::new(icon::CHECK_CIRCLE).color(theme::OK));
                        }
                        Some(SourceState::Failed(e)) => {
                            ui.label(RichText::new(icon::X_CIRCLE).color(theme::ERROR))
                                .on_hover_text(fmt(t.source_failed, &[("err", e)]));
                        }
                        None => {
                            ui.label("");
                        }
                    }
                    ui.end_row();
                }
            });
            ui.add_space(10.0);
            let label = if running {
                t.collecting
            } else if self.stage.is_some() {
                t.collect_again
            } else {
                t.collect
            };
            let button = theme::primary(theme::label(icon::ARCHIVE, label, false)).min_size(egui::vec2(160.0, 34.0));
            if ui.add_enabled(!running && !self.chosen.is_empty(), button).clicked() {
                self.start();
            }
        });

        if self.items.is_empty() {
            return;
        }
        ui.add_space(10.0);
        let mut view: Option<Item> = None;
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::FILES, t.files_title);
            ui.label(RichText::new(t.files_hint).small().weak());
            ui.add_space(6.0);
            egui::Grid::new("files").num_columns(4).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                for item in &mut self.items {
                    ui.checkbox(&mut item.selected, &item.rel);
                    ui.label(RichText::new(human_size(item.size)).weak());
                    if item.truncated {
                        theme::pill(ui, t.truncated, theme::WARN.gamma_multiply(0.15), theme::WARN);
                    } else {
                        ui.label("");
                    }
                    if ui.small_button(theme::label(icon::EYE, t.view, false)).clicked() {
                        view = Some(item.clone());
                    }
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            let count = self.items.iter().filter(|i| i.selected).count();
            let size: u64 = self.items.iter().filter(|i| i.selected).map(|i| i.size).sum();
            ui.label(fmt(t.selection, &[("n", &count), ("size", &human_size(size))]));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let exporting = self.export_job.is_some();
                let label = if exporting { t.saving_zip } else { t.save_zip };
                let zip = theme::primary(theme::label(icon::FILE_ZIP, label, false)).min_size(egui::vec2(170.0, 34.0));
                if ui.add_enabled(!running && count > 0, zip).clicked() {
                    self.export();
                }
                ui.add_space(8.0);
                ui.checkbox(&mut self.redact_on, t.redact).on_hover_text(t.redact_tip);
                if ui.button(theme::label(icon::FOLDER_OPEN, t.open_folder, false)).clicked()
                    && let Some(stage) = &self.stage
                {
                    let _ = hema_ui::process::open_folder(stage);
                }
            });
            if let Some((color, text)) = &self.notice {
                ui.add_space(4.0);
                ui.label(RichText::new(text).color(*color));
            }
        });
        if let Some(item) = view {
            self.show_preview(&item);
        }
        if let Some((name, text)) = &self.preview {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(fmt(t.preview_title, &[("name", name)])).strong());
                if self.redact_on {
                    ui.label(RichText::new(format!("({})", t.redact_preview_note)).small().weak());
                }
            });
            shell::console(ui, "preview", text, 320.0, s);
        }
    }
}

impl eframe::App for LogApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.shell.header(ui, |_| {});
        if !self.shell.unlocked() {
            egui::CentralPanel::default().show(ui, |ui| {
                self.shell.login_screen(ui);
            });
            return;
        }
        self.poll(&ctx);
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let width = ui.available_width().min(980.0);
                ui.horizontal_top(|ui| {
                    ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        self.page(ui);
                    });
                });
            });
        });
    }
}

fn source_text(t: &Tr, s: Source) -> (&'static str, &'static str) {
    match s {
        Source::SystemEvents => (t.s_system_events, t.d_system_events),
        Source::ApplicationEvents => (t.s_app_events, t.d_app_events),
        Source::Network => (t.s_network, t.d_network),
        Source::SystemInfo => (t.s_systeminfo, t.d_systeminfo),
        Source::Programs => (t.s_programs, t.d_programs),
        Source::Drivers => (t.s_drivers, t.d_drivers),
        Source::Disks => (t.s_disks, t.d_disks),
        Source::HemaLogs => (t.s_hema, t.d_hema),
    }
}

pub fn human_size(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / 1024.0 / 1024.0),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn human_sizes() {
        assert_eq!(super::human_size(512), "512 B");
        assert_eq!(super::human_size(2048), "2.0 KB");
        assert_eq!(super::human_size(3 * 1024 * 1024), "3.0 MB");
    }
}
