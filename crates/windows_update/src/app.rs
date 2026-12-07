//! Windows-Update-Reparatur UI: status, pending updates, history, repair actions.

use crate::actions::{self, Action};
use crate::i18n::{self, fmt, Tr};
use crate::probe::{self, Status, UpdateEntry};
use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icon;
use hema_ui::jobs::{self, Job};
use hema_ui::shell::{self, Confirm, Shell};
use hema_ui::theme;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Status,
    Updates,
    Repair,
}

pub struct WuApp {
    shell: Shell,
    page: Page,
    status: Option<Result<Status, String>>,
    status_job: Option<Job<Result<Status, String>>>,
    pending: Option<Result<Vec<UpdateEntry>, String>>,
    pending_job: Option<Job<Result<Vec<UpdateEntry>, String>>>,
    history: Option<Result<Vec<UpdateEntry>, String>>,
    history_job: Option<Job<Result<Vec<UpdateEntry>, String>>>,
    confirm: Option<(Action, Confirm)>,
    /// Running repair action: receiver of streamed lines.
    repair_rx: Option<std::sync::mpsc::Receiver<String>>,
    repair_action: Option<Action>,
    repair_lines: Vec<String>,
    repair_done: Option<String>,
    notice: Option<(Color32, String)>,
}

impl WuApp {
    pub fn new(shell: Shell) -> Self {
        Self {
            shell,
            page: Page::Status,
            status: None,
            status_job: None,
            pending: None,
            pending_job: None,
            history: None,
            history_job: None,
            confirm: None,
            repair_rx: None,
            repair_action: None,
            repair_lines: Vec::new(),
            repair_done: None,
            notice: None,
        }
    }

    fn tr(&self) -> &'static Tr {
        i18n::tr(self.shell.lang())
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(r) = jobs::take(&mut self.status_job, ctx) {
            self.status = Some(r);
        }
        if let Some(r) = jobs::take(&mut self.pending_job, ctx) {
            self.pending = Some(r);
        }
        if let Some(r) = jobs::take(&mut self.history_job, ctx) {
            self.history = Some(r);
        }
        if let Some(rx) = &self.repair_rx {
            let mut disconnected = false;
            loop {
                match rx.try_recv() {
                    Ok(line) => {
                        if let Some(code) = line.strip_prefix("DONE=") {
                            self.repair_done = Some(code.trim().to_string());
                        } else {
                            self.repair_lines.push(line);
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected || self.repair_done.is_some() {
                self.repair_rx = None;
                if self.repair_done.as_deref() == Some("declined") {
                    self.notice = Some((theme::WARN, self.tr().uac_declined.to_string()));
                } else {
                    let ok = self.repair_done.as_deref() == Some("0");
                    let t = self.tr();
                    self.notice = Some((
                        if ok { theme::OK } else { theme::ERROR },
                        if ok { t.finished_ok.to_string() } else { fmt(t.finished_err, &[("code", &self.repair_done.clone().unwrap_or_default())]) },
                    ));
                }
                self.shell.log("repair action finished");
                self.status = None; // services may have changed
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        if self.status.is_none() && self.status_job.is_none() {
            self.status_job = Some(Job::spawn(|| probe::read_status().map_err(|e| e.to_string())));
        }
    }

    fn nav(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let frame = egui::Frame::new().fill(theme::bar_fill(ui.visuals())).inner_margin(egui::Margin::symmetric(10, 10));
        egui::Panel::left("nav").resizable(false).exact_size(190.0).frame(frame).show(ui, |ui| {
            for (page, glyph, title) in [
                (Page::Status, icon::GAUGE, t.nav_status),
                (Page::Updates, icon::ARROWS_CLOCKWISE, t.nav_updates),
                (Page::Repair, icon::WRENCH, t.nav_repair),
            ] {
                if shell::nav_item(ui, glyph, title, self.page == page) {
                    self.page = page;
                }
            }
        });
    }

    // -------------------------------------------------------------- status

    fn status_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let st = match &self.status {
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
            Some(Ok(st)) => st.clone(),
        };
        if st.reboot_pending {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::WARNING).color(theme::WARN).size(20.0));
                    ui.label(RichText::new(t.reboot_yes).color(theme::WARN));
                });
            });
            ui.add_space(10.0);
        }
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::GEAR, t.svc_title);
            ui.label(RichText::new(t.svc_hint).weak().small());
            ui.add_space(6.0);
            egui::Grid::new("svc").num_columns(3).spacing([24.0, 5.0]).show(ui, |ui| {
                for svc in &st.services {
                    // Trigger-started services (wuauserv on Win10/11) are
                    // stopped when idle — that is normal. Broken means
                    // disabled, so they cannot start on demand.
                    let important = matches!(svc.name.as_str(), "wuauserv" | "bits");
                    let broken = important && svc.start_type == 4;
                    ui.label(RichText::new(&svc.name).monospace());
                    let (txt, color) = if svc.running() { (t.svc_running, theme::OK) } else { (t.svc_stopped, if broken { theme::ERROR } else { ui.visuals().weak_text_color() }) };
                    ui.label(RichText::new(txt).color(color));
                    if broken {
                        ui.label(RichText::new(format!("{}!", icon::WARNING)).color(theme::ERROR));
                    } else {
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            egui::Grid::new("svc_extra").num_columns(2).spacing([24.0, 5.0]).show(ui, |ui| {
                shell::kv(ui, t.last_install, if st.last_install.is_empty() { t.last_unknown } else { &st.last_install });
            });
            if !st.reboot_pending {
                ui.label(RichText::new(t.reboot_no).weak().small());
            }
        });
    }

    // ------------------------------------------------------------- updates

    fn updates_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        // pending updates
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::ARROWS_CLOCKWISE, t.pending_title);
            let searching = self.pending_job.is_some();
            match &self.pending {
                None if !searching => {
                    ui.label(RichText::new(t.pending_not_searched).weak());
                    ui.add_space(6.0);
                    if ui.button(theme::label(icon::MAGNIFYING_GLASS, t.pending_search, false)).clicked() {
                        self.pending_job = Some(Job::spawn(|| probe::search_pending().map_err(|e| e.to_string())));
                        self.shell.log("pending update search started");
                    }
                }
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(t.pending_searching).weak());
                    });
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(fmt(t.pending_error, &[("err", e)])).color(theme::WARN));
                }
                Some(Ok(list)) if list.is_empty() => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon::CHECK_CIRCLE).color(theme::OK));
                        ui.label(RichText::new(t.pending_none).color(theme::OK));
                    });
                }
                Some(Ok(list)) => {
                    for u in list {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(icon::DOWNLOAD_SIMPLE).weak());
                            ui.label(RichText::new(&u.title).small());
                            if !u.kb.is_empty() {
                                theme::pill(ui, format!("KB{}", u.kb), theme::WARN.gamma_multiply(0.15), ui.visuals().weak_text_color());
                            }
                        });
                    }
                }
            }
        });
        ui.add_space(10.0);
        // history
        if self.history.is_none() && self.history_job.is_none() {
            self.history_job = Some(Job::spawn(|| probe::read_history().map_err(|e| e.to_string())));
        }
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::CLOCK_COUNTER_CLOCKWISE, t.history_title);
            match &self.history {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(self.shell.s().running).weak());
                    });
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(fmt(t.pending_error, &[("err", e)])).color(theme::WARN));
                }
                Some(Ok(list)) if list.is_empty() => {
                    ui.label(RichText::new(t.history_empty).weak());
                }
                Some(Ok(list)) => {
                    for u in list.iter().take(30) {
                        ui.horizontal(|ui| {
                            let ok = u.result_code.as_deref() == Some("0x00000000");
                            let (glyph, color) = if ok { (icon::CHECK_CIRCLE, theme::OK) } else { (icon::X_CIRCLE, theme::ERROR) };
                            ui.label(RichText::new(glyph).color(color));
                            ui.label(RichText::new(&u.title).small());
                            if !ok && let Some(code) = &u.result_code {
                                ui.label(RichText::new(code).small().monospace().color(theme::ERROR));
                            }
                        });
                        if let Some(code) = &u.result_code
                            && let Some(key) = probe::explain_hresult(code)
                        {
                            let text = match key {
                                "xlate_server" => t.xlate_server,
                                "xlate_reset" => t.xlate_reset,
                                "xlate_dism" => t.xlate_dism,
                                "xlate_busy" => t.xlate_busy,
                                _ => t.xlate_generic,
                            };
                            ui.label(RichText::new(format!("   » {text}")).small().weak());
                        }
                    }
                }
            }
        });
    }

    // -------------------------------------------------------------- repair

    fn repair_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let s = self.shell.s();
        let busy = self.repair_rx.is_some();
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
                        });
                        ui.label(RichText::new(desc).weak());
                        ui.label(RichText::new(format!("{}  {}", icon::CLOCK, warn)).small().weak());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let running = busy && self.repair_action == Some(action);
                        let label = if running { s.running } else { s.confirm };
                        if ui.add_enabled(!busy, theme::primary(theme::label(icon::PLAY, label, false))).clicked() {
                            self.confirm = Some((
                                action,
                                Confirm {
                                    title: title.to_string(),
                                    body: desc.to_string(),
                                    warning: Some(warn.to_string()),
                                    confirm_label: title.to_string(),
                                    danger: action == Action::ResetComponents,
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
            ui.label(RichText::new(format!("{}  {}", icon::INFO, t.long_running)).weak());
        }
        if !self.repair_lines.is_empty() {
            shell::console(ui, "repair_out", &self.repair_lines.join("\n"), 260.0, s);
        }
    }
}

fn action_text(t: &Tr, a: Action) -> (&'static str, &'static str, &'static str) {
    match a {
        Action::ResetComponents => (t.a_reset, t.a_reset_desc, t.a_reset_warn),
        Action::Sfc => (t.a_sfc, t.a_sfc_desc, t.a_sfc_warn),
        Action::Dism => (t.a_dism, t.a_dism_desc, t.a_dism_warn),
    }
}

impl eframe::App for WuApp {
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
            self.status = None;
            self.pending = None;
            self.history = None;
        }
        self.poll(&ctx);
        self.nav(ui);
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some((color, text)) = &self.notice {
                ui.label(RichText::new(text).small().color(*color));
            }
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.page {
                Page::Status => self.status_page(ui),
                Page::Updates => self.updates_page(ui),
                Page::Repair => self.repair_page(ui),
            });
        });
        if let Some((action, confirm)) = &self.confirm {
            match shell::confirm_modal(&ctx, confirm, s) {
                Some(true) => {
                    let action = *action;
                    self.shell.log("repair action confirmed");
                    self.repair_lines.clear();
                    self.repair_done = None;
                    self.notice = None;
                    let dir = self.shell.temp_dir();
                    match actions::stream(action, &dir) {
                        Ok(rx) => {
                            self.repair_rx = Some(rx);
                            self.repair_action = Some(action);
                        }
                        Err(e) => {
                            self.notice = Some((theme::ERROR, format!("{e:#}")));
                        }
                    }
                    self.confirm = None;
                }
                Some(false) => self.confirm = None,
                None => {}
            }
        }
    }
}
