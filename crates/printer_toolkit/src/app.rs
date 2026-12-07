//! Drucker-Toolkit UI: printer inventory with jobs, port tests, spooler actions.

use crate::actions::{self, Action};
use crate::i18n::{self, fmt, Tr};
use crate::printers::{self, Printer};
use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icon;
use hema_ui::jobs::{self, Job};
use hema_ui::shell::{self, Confirm, Shell};
use hema_ui::theme;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Printers,
    Actions,
}

#[derive(Debug)]
enum Running {
    Spooler(Action),
    DeleteJob { printer: String, job_id: u32 },
    SetDefault(String),
    TestPage(String),
}

pub struct PrinterApp {
    shell: Shell,
    page: Page,
    printers: Option<Result<Vec<Printer>, String>>,
    inventory_job: Option<Job<Result<Vec<Printer>, String>>>,
    run_job: Option<(Running, Job<Result<String, String>>)>,
    port_job: Option<(String, Job<Result<String, String>>)>,
    port_result: Option<(String, Result<String, String>)>,
    pending: Option<(Running, Confirm)>,
    notice: Option<(Color32, String)>,
    log: String,
}

impl PrinterApp {
    pub fn new(shell: Shell) -> Self {
        Self {
            shell,
            page: Page::Printers,
            printers: None,
            inventory_job: None,
            run_job: None,
            port_job: None,
            port_result: None,
            pending: None,
            notice: None,
            log: String::new(),
        }
    }

    fn tr(&self) -> &'static Tr {
        i18n::tr(self.shell.lang())
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(r) = jobs::take(&mut self.inventory_job, ctx) {
            self.printers = Some(r);
        }
        if let Some((running, job)) = &self.run_job
            && let Some(result) = job.poll(ctx)
        {
            let t = self.tr();
            let name = running_name(t, running);
            let (color, head, body) = match result {
                Ok(out) => (theme::OK, fmt(t.action_done, &[("name", &name)]), out),
                Err(e) => (theme::ERROR, fmt(t.action_failed, &[("err", &name)]), e),
            };
            self.shell.log(&format!("action: {head}"));
            self.log = format!("{head}\n\n{}", body.trim());
            self.notice = Some((color, head));
            self.run_job = None;
            self.printers = None; // state may have changed
        }
        if let Some((printer, job)) = &self.port_job
            && let Some(result) = job.poll(ctx)
        {
            self.port_result = Some((printer.clone(), result));
            self.port_job = None;
        }
        if self.printers.is_none() && self.inventory_job.is_none() {
            self.inventory_job = Some(Job::spawn(|| printers::read().map_err(|e| e.to_string())));
        }
    }

    fn nav(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let frame = egui::Frame::new().fill(theme::bar_fill(ui.visuals())).inner_margin(egui::Margin::symmetric(10, 10));
        egui::Panel::left("nav").resizable(false).exact_size(190.0).frame(frame).show(ui, |ui| {
            for (page, glyph, title) in [
                (Page::Printers, icon::PRINTER, t.nav_printers),
                (Page::Actions, icon::WRENCH, t.nav_actions),
            ] {
                if shell::nav_item(ui, glyph, title, self.page == page) {
                    self.page = page;
                }
            }
        });
    }

    // ------------------------------------------------------------ printers

    fn printers_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let list = match &self.printers {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(self.shell.s().running).weak());
                });
                return;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(fmt(self.shell.s().failed, &[("err", e)])).color(theme::ERROR));
                return;
            }
            Some(Ok(list)) => list.clone(),
        };
        if list.is_empty() {
            ui.label(RichText::new(t.no_printers).weak());
            return;
        }
        let busy = self.run_job.is_some();
        let mut pending_action: Option<(Running, Confirm)> = None;
        let mut plain_action: Option<Running> = None;
        for printer in &list {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (glyph, color) = if printer.problem() { (icon::WARNING, theme::ERROR) } else { (icon::PRINTER, theme::OK) };
                    ui.label(RichText::new(glyph).color(color).size(18.0));
                    ui.label(RichText::new(&printer.name).size(15.0).strong());
                    if printer.is_default {
                        theme::pill(ui, t.default_pill, theme::OK.gamma_multiply(0.15), theme::OK);
                    }
                    if printer.problem() {
                        theme::pill(ui, t.problem_pill, theme::ERROR.gamma_multiply(0.15), theme::ERROR);
                    }
                    if printer.network() {
                        theme::pill(ui, "TCP/IP", theme::WARN.gamma_multiply(0.15), ui.visuals().weak_text_color());
                    }
                });
                ui.add_space(4.0);
                egui::Grid::new(("prn", &printer.name)).num_columns(2).spacing([24.0, 5.0]).show(ui, |ui| {
                    shell::kv(ui, t.f_driver, &printer.driver);
                    let port_desc = match &printer.host {
                        Some(h) => format!("{} ({})", printer.port, h),
                        None => printer.port.clone(),
                    };
                    shell::kv(ui, t.f_port, &port_desc);
                    shell::kv(ui, t.f_status, if printer.problem() { t.status_problem } else { t.status_ready });
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if !printer.is_default && ui.add_enabled(!busy, egui::Button::new(theme::label(icon::STAR, t.set_default, false)).small()).clicked() {
                        plain_action = Some(Running::SetDefault(printer.name.clone()));
                    }
                    if ui.add_enabled(!busy, egui::Button::new(theme::label(icon::FILE_TEXT, t.test_page, false)).small()).clicked() {
                        plain_action = Some(Running::TestPage(printer.name.clone()));
                    }
                    if printer.network() {
                        let testing = matches!(&self.port_job, Some((p, _)) if p == &printer.name);
                        let label = if testing { t.port_testing } else { t.port_test };
                        if ui.add_enabled(self.port_job.is_none(), egui::Button::new(theme::label(icon::PLUGS, label, false)).small()).on_hover_text(t.port_test_hint).clicked() {
                            let host = printer.host.clone().unwrap_or_default();
                            self.port_job = Some((printer.name.clone(), Job::spawn(move || actions::test_port(&host).map_err(|e| e.to_string()))));
                        }
                    }
                });
                if let Some((name, result)) = &self.port_result
                    && name == &printer.name
                {
                    ui.add_space(4.0);
                    match result {
                        Ok(text) => {
                            ui.label(RichText::new(text).small().monospace());
                        }
                        Err(e) => {
                            ui.label(RichText::new(e).small().color(theme::ERROR));
                        }
                    }
                }
                // jobs
                ui.add_space(6.0);
                ui.label(RichText::new(format!("{} ({})", t.jobs_title, printer.jobs.len())).strong().small());
                if printer.jobs.is_empty() {
                    ui.label(RichText::new(t.jobs_none).weak().small());
                } else {
                    for job in &printer.jobs {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("#{} {}", job.id, job.document)).small().monospace());
                            ui.label(RichText::new(fmt(t.job_pages, &[("n", &job.pages)])).small().weak());
                            ui.label(RichText::new(&job.status).small().weak());
                            if ui.add_enabled(!busy, egui::Button::new(t.job_delete).small()).clicked() {
                                pending_action = Some((
                                    Running::DeleteJob { printer: printer.name.clone(), job_id: job.id },
                                    Confirm {
                                        title: fmt(t.confirm_job_delete, &[("doc", &job.document)]),
                                        body: t.confirm_job_delete_body.to_string(),
                                        warning: None,
                                        confirm_label: t.job_delete.to_string(),
                                        danger: true,
                                        needs_admin: true,
                                    },
                                ));
                            }
                        });
                    }
                }
            });
            ui.add_space(10.0);
        }
        if let Some(a) = plain_action {
            self.start_plain(a);
        }
        if let Some(p) = pending_action {
            self.pending = Some(p);
        }
    }

    fn start_plain(&mut self, running: Running) {
        self.notice = None;
        let job = match &running {
            Running::SetDefault(name) => {
                let n = name.clone();
                Job::spawn(move || actions::set_default(&n).map_err(|e| e.to_string()))
            }
            Running::TestPage(name) => {
                let n = name.clone();
                Job::spawn(move || actions::test_page(&n).map_err(|e| e.to_string()))
            }
            _ => return,
        };
        self.shell.log("plain action started");
        self.run_job = Some((running, job));
    }

    // ------------------------------------------------------------- actions

    fn actions_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let s = self.shell.s();
        let busy = self.run_job.is_some();
        ui.add_space(4.0);
        for action in Action::ALL {
            let (title, desc, warn) = action_text(t, action);
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 170.0).max(200.0));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(title).size(15.0).strong());
                            theme::pill(ui, "Admin", theme::WARN.gamma_multiply(0.15), theme::WARN);
                            if action == Action::ClearQueue {
                                theme::pill(ui, s.warning, theme::ERROR.gamma_multiply(0.15), theme::ERROR);
                            }
                        });
                        ui.label(RichText::new(desc).weak());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let running = matches!(&self.run_job, Some((Running::Spooler(a), _)) if *a == action);
                        let label = if running { s.running } else { s.confirm };
                        let button = if action == Action::ClearQueue {
                            egui::Button::new(RichText::new(theme::label(icon::PLAY, label, false)).color(Color32::WHITE)).fill(theme::ERROR)
                        } else {
                            theme::primary(theme::label(icon::PLAY, label, false))
                        };
                        if ui.add_enabled(!busy, button).clicked() {
                            self.pending = Some((
                                Running::Spooler(action),
                                Confirm {
                                    title: title.to_string(),
                                    body: desc.to_string(),
                                    warning: Some(warn.to_string()),
                                    confirm_label: title.to_string(),
                                    danger: action == Action::ClearQueue,
                                    needs_admin: true,
                                },
                            ));
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }
        if busy {
            ui.label(RichText::new(format!("{}  {}", icon::SHIELD_WARNING, s.uac_hint)).color(theme::WARN));
        }
        if !self.log.is_empty() {
            shell::console(ui, "action_log", &self.log, 200.0, s);
        }
    }
}

fn action_text(t: &Tr, a: Action) -> (&'static str, &'static str, &'static str) {
    match a {
        Action::RestartSpooler => (t.a_restart, t.a_restart_desc, t.a_restart_warn),
        Action::ClearQueue => (t.a_clear, t.a_clear_desc, t.a_clear_warn),
    }
}

fn running_name(t: &Tr, r: &Running) -> String {
    match r {
        Running::Spooler(a) => action_text(t, *a).0.to_string(),
        Running::DeleteJob { .. } => t.job_delete.to_string(),
        Running::SetDefault(_) => t.set_default.to_string(),
        Running::TestPage(_) => t.test_page.to_string(),
    }
}

impl eframe::App for PrinterApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let s = self.shell.s();
        let mut refresh = false;
        self.shell.header(ui, |ui| {
            refresh = ui.add(theme::icon_button(icon::ARROW_CLOCKWISE)).on_hover_text(s.refresh).clicked();
        });
        if !self.shell.unlocked() {
            egui::CentralPanel::default().show(ui, |ui| {
                self.shell.login_screen(ui);
            });
            return;
        }
        if refresh {
            self.printers = None;
            self.port_result = None;
        }
        self.poll(&ctx);
        self.nav(ui);
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some((color, text)) = &self.notice {
                ui.label(RichText::new(text).small().color(*color));
            }
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.page {
                Page::Printers => self.printers_page(ui),
                Page::Actions => self.actions_page(ui),
            });
        });
        if let Some((running, confirm)) = &self.pending {
            match shell::confirm_modal(&ctx, confirm, s) {
                Some(true) => {
                    let dir = self.shell.temp_dir();
                    self.shell.log("action confirmed");
                    self.log.clear();
                    self.notice = None;
                    let job = match running {
                        Running::Spooler(Action::RestartSpooler) => Job::spawn(move || actions::restart_spooler(&dir).map_err(|e| e.to_string())),
                        Running::Spooler(Action::ClearQueue) => Job::spawn(move || actions::clear_queue(&dir).map_err(|e| e.to_string())),
                        Running::DeleteJob { printer, job_id } => {
                            let p = printer.clone();
                            let id = *job_id;
                            Job::spawn(move || actions::delete_job(&p, id, &dir).map_err(|e| e.to_string()))
                        }
                        _ => unreachable!(),
                    };
                    let running = match running {
                        Running::Spooler(a) => Running::Spooler(*a),
                        Running::DeleteJob { printer, job_id } => Running::DeleteJob { printer: printer.clone(), job_id: *job_id },
                        _ => unreachable!(),
                    };
                    self.run_job = Some((running, job));
                    self.pending = None;
                }
                Some(false) => self.pending = None,
                None => {}
            }
        }
    }
}
