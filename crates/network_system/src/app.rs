//! Netzwerk & System UI: adapter inventory, system info, repair actions.

use crate::actions::{self, Action, DnsTemplate};
use crate::i18n::{self, fmt, Tr};
use crate::netinfo::{self, Adapter, Inventory};
use crate::trace::{self, Hop};
use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icon;
use hema_ui::jobs::{self, Job};
use hema_ui::shell::{self, Confirm, Shell};
use hema_ui::theme;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Network,
    System,
    Actions,
    Diag,
}

enum Running {
    Simple(Action),
    Dns,
}

pub struct NetSysApp {
    shell: Shell,
    page: Page,
    inventory: Option<Result<Inventory, String>>,
    inventory_job: Option<Job<Result<Inventory, String>>>,
    pending: Option<(Running, Confirm)>,
    run_job: Option<(Running, Job<Result<String, String>>)>,
    log: String,
    notice: Option<(Color32, String)>,
    // DNS form state
    dns_adapter: usize,
    dns_template: usize,
    dns_primary: String,
    dns_secondary: String,
    // traceroute state
    trace_target: String,
    trace_rx: Option<std::sync::mpsc::Receiver<String>>,
    trace_lines: Vec<String>,
}

const TMPL_AUTOMATIC: usize = 0;
const TMPL_CLOUDFLARE: usize = 1;
const TMPL_GOOGLE: usize = 2;
const TMPL_MANUAL: usize = 3;

impl NetSysApp {
    pub fn new(shell: Shell) -> Self {
        Self {
            shell,
            page: Page::Network,
            inventory: None,
            inventory_job: None,
            pending: None,
            run_job: None,
            log: String::new(),
            notice: None,
            dns_adapter: 0,
            dns_template: TMPL_AUTOMATIC,
            dns_primary: String::new(),
            dns_secondary: String::new(),
            trace_target: "8.8.8.8".to_string(),
            trace_rx: None,
            trace_lines: Vec::new(),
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
        if let Some((running, job)) = &self.run_job
            && let Some(result) = job.poll(ctx)
        {
            let t = self.tr();
            let name = action_name(t, running);
            let (color, head, mut body) = match result {
                Ok(out) => (theme::OK, fmt(t.action_done, &[("name", &name)]), out),
                Err(e) => (theme::ERROR, fmt(t.action_failed, &[("name", &name)]), e),
            };
            if matches!(running, Running::Simple(Action::WinsockReset)) && color == theme::OK {
                body = format!("{}\n\n{}", t.reboot_required_note, body);
            }
            self.shell.log(&format!("action: {head}"));
            self.log = format!("{head}\n\n{}", body.trim());
            self.notice = Some((color, head));
            self.run_job = None;
            self.inventory = None; // addresses may have changed
        }
        // Drain streamed traceroute lines; the channel closing = process done.
        if let Some(rx) = &self.trace_rx {
            let mut disconnected = false;
            loop {
                match rx.try_recv() {
                    Ok(line) => self.trace_lines.push(line),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                self.trace_rx = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if self.inventory.is_none() && self.inventory_job.is_none() {
            self.inventory_job = Some(Job::spawn(|| netinfo::read().map_err(|e| e.to_string())));
        }
    }

    fn loading(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new(self.shell.s().running).weak());
        });
    }

    fn nav(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let frame = egui::Frame::new().fill(theme::bar_fill(ui.visuals())).inner_margin(egui::Margin::symmetric(10, 10));
        egui::Panel::left("nav").resizable(false).exact_size(190.0).frame(frame).show(ui, |ui| {
            for (page, glyph, title) in [
                (Page::Network, icon::NETWORK, t.nav_network),
                (Page::System, icon::DESKTOP, t.nav_system),
                (Page::Actions, icon::WRENCH, t.nav_actions),
                (Page::Diag, icon::SIGNPOST, t.nav_diag),
            ] {
                if shell::nav_item(ui, glyph, title, self.page == page) {
                    self.page = page;
                }
            }
        });
    }

    // ------------------------------------------------------------- network

    fn network_page(&mut self, ui: &mut egui::Ui) {
        let inv = match &self.inventory {
            None => return self.loading(ui),
            Some(Err(e)) => {
                ui.label(RichText::new(fmt(self.shell.s().failed, &[("err", e)])).color(theme::ERROR));
                return;
            }
            Some(Ok(inv)) => inv.clone(),
        };
        let mut first = true;
        for adapter in inv.adapters.iter().filter(|a| a.noteworthy()) {
            if !first {
                ui.add_space(10.0);
            }
            first = false;
            self.adapter_card(ui, adapter);
        }
    }

    fn adapter_card(&self, ui: &mut egui::Ui, adapter: &Adapter) {
        let t = self.tr();
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (glyph, color) = if adapter.up() { (icon::CHECK_CIRCLE, theme::OK) } else { (icon::X_CIRCLE, theme::ERROR) };
                ui.label(RichText::new(glyph).color(color).size(18.0));
                ui.label(RichText::new(&adapter.name).size(15.0).strong());
                ui.label(RichText::new(if adapter.up() { t.connected } else { t.disconnected }).weak());
                if let Some(p) = &adapter.profile {
                    let text = match p.as_str() {
                        "Public" => t.profile_public,
                        "DomainAuthenticated" => t.profile_domain,
                        _ => t.profile_private,
                    };
                    theme::pill(ui, text, theme::WARN.gamma_multiply(0.15), if p == "Public" { theme::WARN } else { ui.visuals().weak_text_color() });
                }
            });
            ui.label(RichText::new(&adapter.description).small().weak());
            ui.add_space(4.0);
            egui::Grid::new(("adapter", adapter.index)).num_columns(2).spacing([24.0, 5.0]).show(ui, |ui| {
                let ips = adapter.ipv4.iter().map(|(ip, p)| format!("{ip}/{p}")).collect::<Vec<_>>().join(", ");
                let gateways = adapter.gateways.join(", ");
                let dns = adapter.dns.join(", ");
                shell::kv(ui, t.f_ipv4, if ips.is_empty() { t.no_ip } else { &ips });
                shell::kv(ui, t.f_gateway, if gateways.is_empty() { "–" } else { &gateways });
                shell::kv(ui, t.f_dns, if dns.is_empty() { "–" } else { &dns });
                shell::kv(ui, t.f_addressing, match adapter.dhcp {
                    Some(true) => t.dhcp_on,
                    Some(false) => t.dhcp_off,
                    None => "–",
                });
                shell::kv(ui, t.f_speed, if adapter.link_speed.is_empty() { "–" } else { &adapter.link_speed });
                shell::kv(ui, t.f_mac, &adapter.mac);
            });
            if adapter.ipv4.iter().any(|(ip, _)| ip.starts_with("169.254.")) && adapter.up() {
                ui.add_space(4.0);
                ui.label(RichText::new(format!("{}  {}", icon::WARNING, t.apipa_hint)).color(theme::WARN).small());
            }
            if adapter.profile.as_deref() == Some("Public") && adapter.up() {
                ui.label(RichText::new(format!("{}  {}", icon::INFO, t.profile_hint_public)).weak().small());
            }
        });
    }

    // ------------------------------------------------------------- system

    fn system_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let Some(inv) = self.inv().cloned() else {
            return self.loading(ui);
        };
        let sys = &inv.sys;
        if !sys.reboot_pending.is_empty() {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::WARNING).color(theme::WARN).size(20.0));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(t.reboot_title).size(15.0).strong().color(theme::WARN));
                        ui.label(RichText::new(t.reboot_hint).weak());
                        for r in &sys.reboot_pending {
                            let text = match r.as_str() {
                                "cbs" => t.reboot_cbs,
                                "wu" => t.reboot_wu,
                                _ => t.reboot_fileops,
                            };
                            ui.label(format!("• {text}"));
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::DESKTOP, t.sys_title);
            egui::Grid::new("sys").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                shell::kv(ui, t.f_hostname, &sys.hostname);
                shell::kv(ui, t.f_os, &format!("{} ({})", sys.os_caption, sys.os_version));
                shell::kv(ui, t.f_uptime, &netinfo::format_uptime(sys.uptime_secs));
                shell::kv(ui, t.f_cpu, &sys.cpu);
                shell::kv(ui, t.f_domain, if sys.domain_joined { fmt(t.domain_yes, &[("d", &sys.domain)]) } else { t.domain_no.to_string() }.as_str());
            });
        });
        ui.add_space(10.0);
        ui.columns(2, |cols| {
            theme::card(&cols[0]).show(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                shell::section(ui, icon::MEMORY, t.f_ram);
                let frac = sys.used_mem_fraction();
                let bar = egui::ProgressBar::new(frac).desired_width(ui.available_width());
                ui.add(bar);
                let total = netinfo::format_size(sys.total_mem_bytes);
                let used = netinfo::format_size(sys.total_mem_bytes.saturating_sub(sys.free_mem_kb * 1024));
                ui.label(fmt(t.ram_used, &[("used", &used), ("total", &total)]));
            });
            theme::card(&cols[1]).show(&mut cols[1], |ui| {
                ui.set_width(ui.available_width());
                shell::section(ui, icon::HARD_DRIVES, t.f_disks);
                for (letter, size, free) in &sys.disks {
                    if *size == 0 {
                        continue;
                    }
                    let used_frac = (*size - *free) as f32 / *size as f32;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(letter).strong().monospace());
                        ui.add(egui::ProgressBar::new(used_frac).desired_width((ui.available_width() - 20.0).max(60.0)));
                    });
                    ui.label(RichText::new(format!("{} · {}", netinfo::format_size(*size), fmt(t.disk_free, &[("free", &netinfo::format_size(*free))]))).small().weak());
                }
            });
        });
    }

    // ------------------------------------------------------------- actions

    fn actions_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let s = self.shell.s();
        let Some(inv) = self.inv().cloned() else {
            return self.loading(ui);
        };
        ui.label(RichText::new(t.actions_hint).weak());
        ui.add_space(6.0);
        let busy = self.run_job.is_some();

        // -- DHCP renew + Winsock reset as simple cards
        let dhcp_useful = inv.adapters.iter().any(|a| a.up() && a.dhcp == Some(true));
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
                            if action == Action::WinsockReset {
                                theme::pill(ui, s.warning, theme::ERROR.gamma_multiply(0.15), theme::ERROR);
                            }
                        });
                        ui.label(RichText::new(desc).weak());
                        if action == Action::DhcpRenew && !dhcp_useful {
                            ui.label(RichText::new(t.no_dhcp_adapters).small().color(theme::WARN));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let running = matches!(&self.run_job, Some((Running::Simple(a), _)) if *a == action);
                        let label = if running { s.running } else { s.confirm };
                        let button = if action == Action::WinsockReset {
                            egui::Button::new(RichText::new(theme::label(icon::PLAY, label, false)).color(Color32::WHITE)).fill(theme::ERROR)
                        } else {
                            theme::primary(theme::label(icon::PLAY, label, false))
                        };
                        let enabled = !busy && (action != Action::DhcpRenew || dhcp_useful);
                        if ui.add_enabled(enabled, button).clicked() {
                            self.pending = Some((
                                Running::Simple(action),
                                Confirm {
                                    title: title.to_string(),
                                    body: desc.to_string(),
                                    warning: Some(warn.to_string()),
                                    confirm_label: title.to_string(),
                                    danger: action == Action::WinsockReset,
                                    needs_admin: true,
                                },
                            ));
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }

        // -- DNS card with form
        self.dns_card(ui, &inv, busy);

        if busy {
            ui.label(RichText::new(format!("{}  {}", icon::SHIELD_WARNING, s.uac_hint)).color(theme::WARN));
        }
        if !self.log.is_empty() {
            ui.add_space(4.0);
            shell::console(ui, "action_log", &self.log, 240.0, s);
        }
    }

    fn dns_card(&mut self, ui: &mut egui::Ui, inv: &Inventory, busy: bool) {
        let t = self.tr();
        let s = self.shell.s();
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(t.a_dns).size(15.0).strong());
                theme::pill(ui, "Admin", theme::WARN.gamma_multiply(0.15), theme::WARN);
            });
            ui.label(RichText::new(t.a_dns_desc).weak());
            ui.add_space(8.0);

            let adapters = dns_adapters(inv);
            if adapters.is_empty() {
                ui.label(RichText::new(t.not_available).small().color(theme::WARN));
                return;
            }
            if self.dns_adapter >= adapters.len() {
                self.dns_adapter = 0;
            }
            let chosen = adapters[self.dns_adapter];
            let templates = [t.tmpl_auto, "Cloudflare (1.1.1.1)", "Google (8.8.8.8)", t.tmpl_manual];

            egui::Grid::new("dns_form").num_columns(2).spacing([24.0, 8.0]).show(ui, |ui| {
                ui.label(t.dns_adapter);
                egui::ComboBox::from_id_salt("dns_adapter")
                    .selected_text(&chosen.name)
                    .show_ui(ui, |ui| {
                        for (i, a) in adapters.iter().enumerate() {
                            ui.selectable_value(&mut self.dns_adapter, i, &a.name);
                        }
                    });
                ui.end_row();
                ui.label(t.dns_template);
                egui::ComboBox::from_id_salt("dns_tmpl")
                    .selected_text(templates[self.dns_template])
                    .show_ui(ui, |ui| {
                        for (i, tmpl) in templates.iter().enumerate() {
                            ui.selectable_value(&mut self.dns_template, i, *tmpl);
                        }
                    });
                ui.end_row();
                if self.dns_template == TMPL_MANUAL {
                    ui.label(t.dns_primary);
                    ui.add(egui::TextEdit::singleline(&mut self.dns_primary).id(egui::Id::new("dns_primary")).desired_width(150.0).hint_text("1.1.1.1"));
                    ui.end_row();
                    ui.label(t.dns_secondary);
                    ui.add(egui::TextEdit::singleline(&mut self.dns_secondary).id(egui::Id::new("dns_secondary")).desired_width(150.0).hint_text("1.0.0.1"));
                    ui.end_row();
                }
            });

            // before/after preview
            let template = self.make_template();
            let valid = match &template {
                DnsTemplate::Manual { primary, secondary } => {
                    actions::valid_ipv4(primary) && (secondary.is_empty() || actions::valid_ipv4(secondary))
                }
                _ => true,
            };
            let current = if chosen.dns.is_empty() { "–".to_string() } else { chosen.dns.join(", ") };
            ui.label(RichText::new(fmt(t.dns_current, &[("list", &current)])).weak().small());
            let new_desc = match &template {
                DnsTemplate::Automatic => t.tmpl_auto.to_string(),
                DnsTemplate::Cloudflare => "1.1.1.1, 1.0.0.1".to_string(),
                DnsTemplate::Google => "8.8.8.8, 8.8.4.4".to_string(),
                DnsTemplate::Manual { primary, secondary } if secondary.is_empty() => primary.clone(),
                DnsTemplate::Manual { primary, secondary } => format!("{primary}, {secondary}"),
            };
            ui.label(RichText::new(fmt(t.dns_new, &[("list", &new_desc)])).weak().small());
            if !valid {
                ui.label(RichText::new(t.dns_invalid).small().color(theme::ERROR));
            }
            ui.add_space(6.0);
            let running = matches!(&self.run_job, Some((Running::Dns, _)));
            let label = if running { s.running } else { t.dns_apply };
            if ui.add_enabled(valid && !busy, theme::primary(theme::label(icon::PLAY, label, false))).clicked() {
                let warn = format!("{}\n\n{}\n{}", t.a_dns_warn, fmt(t.dns_current, &[("list", &current)]), fmt(t.dns_new, &[("list", &new_desc)]));
                self.pending = Some((
                    Running::Dns,
                    Confirm {
                        title: format!("{} — {}", t.a_dns, chosen.name),
                        body: t.a_dns_desc.to_string(),
                        warning: Some(warn),
                        confirm_label: t.dns_apply.to_string(),
                        danger: false,
                        needs_admin: true,
                    },
                ));
            }
        });
    }

    // ---------------------------------------------------------- diagnose

    fn diag_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let s = self.shell.s();
        let running = self.trace_rx.is_some();
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::SIGNPOST, t.nav_diag);
            ui.label(RichText::new(t.trace_hint).weak());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let valid = trace::valid_target(self.trace_target.trim());
                let edit = egui::TextEdit::singleline(&mut self.trace_target)
                    .id(egui::Id::new("trace_target"))
                    .desired_width(220.0)
                    .hint_text("8.8.8.8");
                ui.add_enabled(!running, edit);
                let label = if running { t.trace_running } else { t.trace_start };
                if ui.add_enabled(!running && valid, theme::primary(theme::label(icon::PLAY, label, false))).clicked() {
                    match trace::stream(self.trace_target.trim()) {
                        Ok(rx) => {
                            self.shell.log(&format!("traceroute started: {}", self.trace_target.trim()));
                            self.trace_lines.clear();
                            self.trace_rx = Some(rx);
                        }
                        Err(e) => self.shell.log(&format!("traceroute failed to start: {e:#}")),
                    }
                }
                if running {
                    ui.spinner();
                }
            });
            if !trace::valid_target(self.trace_target.trim()) {
                ui.label(RichText::new(t.trace_invalid).small().color(theme::ERROR));
            }
        });
        if self.trace_lines.is_empty() {
            return;
        }
        ui.add_space(10.0);
        let hops: Vec<Hop> = self.trace_lines.iter().filter_map(|l| trace::parse_hop(l)).collect();
        if !hops.is_empty() {
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let max_ms = hops.iter().filter_map(|h| h.avg_ms()).max().unwrap_or(1).max(1) as f32;
                egui::Grid::new("hops").num_columns(4).spacing([16.0, 5.0]).striped(true).show(ui, |ui| {
                    ui.label(RichText::new(t.trace_hop).weak().small());
                    ui.label(RichText::new("ms").weak().small());
                    ui.label("");
                    ui.label(RichText::new(t.trace_host).weak().small());
                    ui.end_row();
                    for hop in &hops {
                        ui.label(RichText::new(hop.number.to_string()).monospace());
                        match hop.avg_ms() {
                            Some(ms) => ui.label(RichText::new(ms.to_string()).monospace()),
                            None => ui.label(RichText::new("·").weak()),
                        };
                        if hop.timed_out() {
                            ui.label(RichText::new(format!("{}  {}", icon::WARNING, t.trace_timeout)).small().color(theme::WARN));
                        } else {
                            let frac = hop.avg_ms().unwrap_or(0) as f32 / max_ms;
                            ui.add(egui::ProgressBar::new(frac.max(0.02)).desired_width((ui.available_width() - 60.0).max(50.0)).desired_height(10.0));
                        }
                        ui.label(RichText::new(&hop.target).small().monospace());
                        ui.end_row();
                    }
                });
            });
            ui.add_space(10.0);
        }
        shell::console(ui, "trace_out", &self.trace_lines.join("\n"), 220.0, s);
    }

    fn make_template(&self) -> DnsTemplate {
        match self.dns_template {
            TMPL_CLOUDFLARE => DnsTemplate::Cloudflare,
            TMPL_GOOGLE => DnsTemplate::Google,
            TMPL_MANUAL => DnsTemplate::Manual {
                primary: self.dns_primary.trim().to_string(),
                secondary: self.dns_secondary.trim().to_string(),
            },
            _ => DnsTemplate::Automatic,
        }
    }
}

/// Active adapters for the DNS form. DHCP adapters first: DNS repair
/// scenarios concern them almost always, virtual/static adapters (VPNs)
/// rarely. One ordering for display and execution — they must not drift.
fn dns_adapters(inv: &Inventory) -> Vec<&Adapter> {
    let mut adapters: Vec<&Adapter> = inv.adapters.iter().filter(|a| a.up() && a.index != 1).collect();
    adapters.sort_by_key(|a| a.dhcp != Some(true));
    adapters
}

fn action_text(t: &Tr, a: Action) -> (&'static str, &'static str, &'static str) {
    match a {
        Action::DhcpRenew => (t.a_dhcp, t.a_dhcp_desc, t.a_dhcp_warn),
        Action::WinsockReset => (t.a_winsock, t.a_winsock_desc, t.a_winsock_warn),
    }
}

fn action_name(t: &Tr, r: &Running) -> String {
    match r {
        Running::Simple(a) => action_text(t, *a).0.to_string(),
        Running::Dns => t.a_dns.to_string(),
    }
}

impl eframe::App for NetSysApp {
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
            self.inventory = None;
        }
        self.poll(&ctx);
        self.nav(ui);
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some((color, text)) = &self.notice {
                ui.label(RichText::new(text).small().color(*color));
            }
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.page {
                Page::Network => self.network_page(ui),
                Page::System => self.system_page(ui),
                Page::Actions => self.actions_page(ui),
                Page::Diag => self.diag_page(ui),
            });
        });
        if let Some((running, confirm)) = &self.pending {
            match shell::confirm_modal(&ctx, confirm, s) {
                Some(true) => {
                    let running = match running {
                        Running::Simple(a) => Running::Simple(*a),
                        Running::Dns => Running::Dns,
                    };
                    let dir = self.shell.temp_dir();
                    self.shell.log("action confirmed");
                    self.log.clear();
                    self.notice = None;
                    let job = match running {
                        Running::Simple(action) => Job::spawn(move || {
                            actions::run(action, &dir).map_err(|e| e.to_string())
                        }),
                        Running::Dns => {
                            let template = self.make_template();
                            let adapter = self
                                .inv()
                                .and_then(|inv| dns_adapters(inv).get(self.dns_adapter).map(|a| a.name.clone()))
                                .unwrap_or_default();
                            Job::spawn(move || actions::run_dns(&adapter, &template, &dir).map_err(|e| e.to_string()))
                        }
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
