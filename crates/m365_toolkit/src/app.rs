//! M365 Toolkit UI: overview (inventory), connectivity, diagnosis, repairs.
//! Every check runs once when its page opens (or on refresh); repairs only
//! after an explicit confirmation.

use crate::connect::{self, Check, Report};
use crate::diag::{self, Diagnosis};
use crate::i18n::{self, fmt, Tr};
use crate::inventory::{self, Inventory};
use crate::repair::{self, Action};
use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icon;
use hema_ui::jobs::{self, Job};
use hema_ui::shell::{self, Confirm, Shell};
use hema_ui::theme;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Overview,
    Connect,
    Diag,
    Repair,
}

pub struct M365App {
    shell: Shell,
    page: Page,
    inventory: Option<Result<Inventory, String>>,
    inventory_job: Option<Job<Result<Inventory, String>>>,
    report: Option<Report>,
    report_job: Option<Job<Report>>,
    diagnosis: Option<Diagnosis>,
    diag_job: Option<Job<Diagnosis>>,
    pending: Option<(Action, Confirm)>,
    action_job: Option<(Action, Job<Result<String, String>>)>,
    log: String,
    notice: Option<(Color32, String)>,
}

impl M365App {
    pub fn new(shell: Shell) -> Self {
        Self {
            shell,
            page: Page::Overview,
            inventory: None,
            inventory_job: None,
            report: None,
            report_job: None,
            diagnosis: None,
            diag_job: None,
            pending: None,
            action_job: None,
            log: String::new(),
            notice: None,
        }
    }

    fn tr(&self) -> &'static Tr {
        i18n::tr(self.shell.lang())
    }

    fn inv(&self) -> Option<&Inventory> {
        self.inventory.as_ref().and_then(|r| r.as_ref().ok())
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(r) = jobs::take(&mut self.inventory_job, ctx) {
            self.inventory = Some(r);
        }
        if let Some(r) = jobs::take(&mut self.report_job, ctx) {
            self.report = Some(r);
        }
        if let Some(r) = jobs::take(&mut self.diag_job, ctx) {
            self.diagnosis = Some(r);
        }
        if let Some((action, job)) = &self.action_job
            && let Some(result) = job.poll(ctx)
        {
            let t = self.tr();
            let name = action_text(t, *action).0;
            let (color, head, body) = match result {
                Ok(out) => (theme::OK, fmt(t.action_done, &[("name", &name)]), out),
                Err(e) => (theme::ERROR, fmt(t.action_failed, &[("name", &name)]), e),
            };
            self.shell.log(&format!("action {action:?}: {head}"));
            self.log = format!("{head}\n\n{}", body.trim());
            self.notice = Some((color, head));
            self.action_job = None;
            // State changed (processes, credentials): read again.
            self.inventory = None;
            self.diagnosis = None;
        }

        if self.inventory.is_none() && self.inventory_job.is_none() {
            self.inventory_job = Some(Job::spawn(inventory::read));
        }
        match self.page {
            Page::Connect if self.report.is_none() && self.report_job.is_none() => self.start_connect(),
            Page::Diag if self.diagnosis.is_none() && self.diag_job.is_none() => {
                self.diag_job = Some(Job::spawn(diag::run));
            }
            _ => {}
        }
    }

    fn start_connect(&mut self) {
        let domains = self.inv().map(inventory::domains).unwrap_or_default();
        self.report_job = Some(Job::spawn(move || connect::run(domains)));
    }

    fn refresh(&mut self) {
        self.inventory = None;
        match self.page {
            Page::Connect => self.report = None,
            Page::Diag => self.diagnosis = None,
            _ => {}
        }
    }

    fn nav(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let frame = egui::Frame::new().fill(theme::bar_fill(ui.visuals())).inner_margin(egui::Margin::symmetric(10, 10));
        egui::Panel::left("nav").resizable(false).exact_size(190.0).frame(frame).show(ui, |ui| {
            for (page, glyph, title) in [
                (Page::Overview, icon::SQUARES_FOUR, t.nav_overview),
                (Page::Connect, icon::GLOBE, t.nav_connect),
                (Page::Diag, icon::STETHOSCOPE, t.nav_diag),
                (Page::Repair, icon::WRENCH, t.nav_repair),
            ] {
                if shell::nav_item(ui, glyph, title, self.page == page) {
                    self.page = page;
                }
            }
        });
    }

    fn loading(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new(self.shell.s().running).weak());
        });
    }

    // ------------------------------------------------------------- pages

    fn overview(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let inv = match &self.inventory {
            None => return self.loading(ui),
            Some(Err(e)) => {
                ui.label(RichText::new(fmt(self.shell.s().failed, &[("err", e)])).color(theme::ERROR));
                return;
            }
            Some(Ok(inv)) => inv.clone(),
        };
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::MICROSOFT_OUTLOOK_LOGO, t.inv_title);
            if !inv.has_office() {
                ui.label(RichText::new(t.no_office).color(theme::WARN));
            }
            let na = t.not_installed;
            egui::Grid::new("inv").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                if inv.has_office() {
                    shell::kv(ui, t.f_version, inv.office_version.as_deref().unwrap_or("–"));
                    shell::kv(ui, t.f_channel, inv.channel.as_deref().unwrap_or("–"));
                    shell::kv(ui, t.f_products, &inv.products.join(", "));
                    let lang = format!("{} · {}", inv.culture.as_deref().unwrap_or("–"), inv.platform.as_deref().unwrap_or("–"));
                    shell::kv(ui, t.f_language, &lang);
                }
                shell::kv(ui, t.f_outlook_classic, inv.outlook_classic.as_deref().map(|_| "✔").unwrap_or(na));
                shell::kv(ui, t.f_outlook_new, inv.outlook_new.as_deref().unwrap_or(na));
                shell::kv(ui, t.f_teams_new, inv.teams_new.as_deref().unwrap_or(na));
                shell::kv(ui, t.f_teams_classic, inv.teams_classic.as_deref().unwrap_or(na));
                shell::kv(ui, "OneDrive", inv.onedrive.as_deref().unwrap_or(na));
            });
        });
        ui.add_space(10.0);
        ui.columns(2, |cols| {
            theme::card(&cols[0]).show(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                shell::section(ui, icon::USER_CIRCLE, t.accounts_title);
                if inv.accounts.is_empty() {
                    ui.label(RichText::new(t.no_accounts).weak());
                }
                for (mail, provider) in &inv.accounts {
                    ui.label(format!("{mail}  ({provider})"));
                }
                ui.add_space(8.0);
                shell::section(ui, icon::ADDRESS_BOOK, t.profiles_title);
                if inv.profiles.is_empty() {
                    ui.label(RichText::new(t.no_profiles).weak());
                }
                for p in &inv.profiles {
                    let default = inv.default_profile.as_deref() == Some(p.as_str());
                    ui.label(if default { format!("{p}  ({})", t.default_profile) } else { p.clone() });
                }
            });
            theme::card(&cols[1]).show(&mut cols[1], |ui| {
                ui.set_width(ui.available_width());
                shell::section(ui, icon::APP_WINDOW, t.running_title);
                if inv.processes.is_empty() {
                    ui.label(RichText::new(t.none_running).weak());
                }
                for (name, pid) in &inv.processes {
                    ui.label(format!("{name}  ·  PID {pid}"));
                }
            });
        });
    }

    fn connect_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::GLOBE, t.nav_connect);
            ui.label(RichText::new(t.connect_hint).weak());
            ui.add_space(6.0);
            let running = self.report_job.is_some();
            if ui.add_enabled(!running, theme::primary(theme::label(icon::PLAY, t.run_check, false))).clicked() {
                self.start_connect();
            }
        });
        ui.add_space(10.0);
        let Some(r) = self.report.clone() else {
            return self.loading(ui);
        };
        if !r.online() {
            ui.label(RichText::new(format!("{}  {}", icon::WIFI_SLASH, t.offline_hint)).color(theme::WARN));
            ui.add_space(6.0);
        }
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("endpoints").num_columns(3).spacing([16.0, 6.0]).show(ui, |ui| {
                for e in &r.endpoints {
                    let (color, glyph, text) = match e.check {
                        Check::Ok { ms } => (theme::OK, icon::CHECK_CIRCLE, fmt(t.c_ok, &[("ms", &ms)])),
                        Check::DnsFailed => (theme::ERROR, icon::X_CIRCLE, t.c_dns.to_string()),
                        Check::Unreachable => (theme::ERROR, icon::X_CIRCLE, t.c_unreachable.to_string()),
                    };
                    ui.label(RichText::new(glyph).color(color).size(17.0));
                    ui.label(&e.host);
                    ui.label(RichText::new(text).color(color));
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            match &r.https {
                Ok(ms) => ui.label(RichText::new(fmt(t.https_ok, &[("ms", ms)])).color(theme::OK)),
                Err(e) => ui.label(RichText::new(fmt(t.https_fail, &[("err", e)])).color(theme::ERROR)),
            };
        });
        ui.add_space(10.0);
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::SHUFFLE, t.proxy_title);
            if r.proxy.winhttp_direct {
                ui.label(t.proxy_direct);
            } else {
                ui.label(RichText::new(fmt(t.proxy_winhttp, &[("raw", &r.proxy.winhttp_raw)])).color(theme::WARN));
            }
            match (&r.proxy.user_proxy, &r.proxy.user_pac) {
                (None, None) => {
                    ui.label(t.proxy_none_user);
                }
                (p, pac) => {
                    if let Some(p) = p {
                        ui.label(RichText::new(fmt(t.proxy_user, &[("p", p)])).color(theme::WARN));
                    }
                    if let Some(pac) = pac {
                        ui.label(RichText::new(fmt(t.proxy_pac, &[("p", pac)])).color(theme::WARN));
                    }
                }
            }
            ui.add_space(8.0);
            shell::section(ui, icon::ENVELOPE_SIMPLE, t.ad_title);
            if r.autodiscover.is_empty() {
                ui.label(RichText::new(t.ad_none).weak());
            }
            for a in &r.autodiscover {
                match &a.target {
                    Some(target) => ui.label(RichText::new(fmt(t.ad_ok, &[("domain", &a.domain), ("target", target)])).color(theme::OK)),
                    None => ui.label(RichText::new(fmt(t.ad_fail, &[("domain", &a.domain)])).color(theme::WARN)),
                };
            }
        });
    }

    fn diag_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let s = self.shell.s();
        let Some(d) = self.diagnosis.clone() else {
            return self.loading(ui);
        };
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::KEY, t.creds_title);
            ui.label(RichText::new(t.creds_hint).small().weak());
            ui.add_space(4.0);
            match &d.credentials {
                Err(e) => {
                    ui.label(RichText::new(fmt(s.failed, &[("err", e)])).color(theme::ERROR));
                }
                Ok(list) if list.is_empty() => {
                    ui.label(RichText::new(t.no_creds).weak());
                }
                Ok(list) => {
                    for c in list {
                        let user = c.user.as_deref().map(|u| format!("  ·  {u}")).unwrap_or_default();
                        ui.label(RichText::new(format!("{}{user}", c.target)).monospace().size(12.0));
                    }
                }
            }
        });
        ui.add_space(10.0);
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::WARNING, t.events_title);
            match &d.events {
                Err(e) => {
                    ui.label(RichText::new(fmt(s.failed, &[("err", e)])).color(theme::ERROR));
                }
                Ok(list) if list.is_empty() => {
                    ui.label(RichText::new(t.no_events).color(theme::OK));
                }
                Ok(list) => {
                    egui::Grid::new("events").num_columns(3).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                        for e in list {
                            ui.label(RichText::new(&e.time).small());
                            ui.label(RichText::new(format!("{} · {}", e.source, e.id)).small().weak());
                            ui.add(egui::Label::new(RichText::new(&e.message).small()).wrap());
                            ui.end_row();
                        }
                    });
                }
            }
        });
    }

    fn repair_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let s = self.shell.s();
        let Some(inv) = self.inv().cloned() else {
            return self.loading(ui);
        };
        ui.label(RichText::new(t.repair_hint).weak());
        ui.add_space(6.0);
        let busy = self.action_job.is_some();
        for action in Action::ALL {
            let (title, desc, warn) = action_text(t, action);
            let available = action.available(&inv);
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 170.0).max(200.0));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(title).size(15.0).strong());
                            if action.needs_admin() {
                                theme::pill(ui, "Admin", theme::WARN.gamma_multiply(0.15), theme::WARN);
                            }
                            if action.destructive() {
                                theme::pill(ui, s.warning, theme::ERROR.gamma_multiply(0.15), theme::ERROR);
                            }
                        });
                        ui.label(RichText::new(desc).weak());
                        if !available {
                            ui.label(RichText::new(t.not_available).small().color(theme::WARN));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let running = matches!(&self.action_job, Some((a, _)) if *a == action);
                        let label = if running { s.running } else { s.confirm };
                        let button = if action.destructive() {
                            egui::Button::new(RichText::new(theme::label(icon::PLAY, label, false)).color(Color32::WHITE)).fill(theme::ERROR)
                        } else {
                            theme::primary(theme::label(icon::PLAY, label, false))
                        };
                        if ui.add_enabled(available && !busy, button).clicked() {
                            self.pending = Some((
                                action,
                                Confirm {
                                    title: title.to_string(),
                                    body: desc.to_string(),
                                    warning: Some(warn.to_string()),
                                    confirm_label: title.to_string(),
                                    danger: action.destructive(),
                                    needs_admin: action.needs_admin(),
                                },
                            ));
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }
        if busy && matches!(&self.action_job, Some((a, _)) if a.needs_admin()) {
            ui.label(RichText::new(format!("{}  {}", icon::SHIELD_WARNING, s.uac_hint)).color(theme::WARN));
        }
        if !self.log.is_empty() {
            ui.add_space(4.0);
            shell::console(ui, "repair_log", &self.log, 220.0, s);
        }
    }
}

impl eframe::App for M365App {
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
            self.refresh();
        }
        self.poll(&ctx);
        self.nav(ui);
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some((color, text)) = &self.notice {
                ui.label(RichText::new(text).small().color(*color));
            }
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.page {
                Page::Overview => self.overview(ui),
                Page::Connect => self.connect_page(ui),
                Page::Diag => self.diag_page(ui),
                Page::Repair => self.repair_page(ui),
            });
        });
        if let Some((action, confirm)) = &self.pending {
            match shell::confirm_modal(&ctx, confirm, s) {
                Some(true) => {
                    let action = *action;
                    let inv = self.inv().cloned().unwrap_or_default();
                    let dir = self.shell.temp_dir();
                    self.shell.log(&format!("action confirmed: {action:?}"));
                    self.log.clear();
                    self.notice = None;
                    self.action_job = Some((action, Job::spawn(move || repair::run(action, &inv, &dir))));
                    self.pending = None;
                }
                Some(false) => self.pending = None,
                None => {}
            }
        }
    }
}

fn action_text(t: &Tr, a: Action) -> (&'static str, &'static str, &'static str) {
    match a {
        Action::ClearTeamsCache => (t.r_teams_cache, t.r_teams_cache_desc, t.r_teams_warn),
        Action::RestartOutlook => (t.r_outlook, t.r_outlook_desc, t.r_outlook_warn),
        Action::RestartTeams => (t.r_teams, t.r_teams_desc, t.r_teams_warn),
        Action::QuickRepair => (t.r_repair, t.r_repair_desc, t.r_repair_warn),
        Action::RemoveCredentials => (t.r_creds, t.r_creds_desc, t.r_creds_warn),
    }
}
