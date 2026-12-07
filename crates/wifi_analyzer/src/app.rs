//! WLAN Analyzer UI. Polling only happens while the page that shows the
//! data is open and the window is not minimized — otherwise 0% CPU.

use crate::advice::{self, Finding, Level};
use crate::i18n::{self, fmt, Tr};
use crate::netsh::{self, Band, Bss, Interface, Scan, Status};
use crate::ping::{self, PingResult, QuickTests};
use crate::survey::{self, Point};
use eframe::egui::{self, Color32, RichText, Stroke};
use egui_phosphor::regular as icon;
use hema_ui::jobs::{self, Job};
use hema_ui::shell::{self, Shell};
use hema_ui::theme;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const STATUS_EVERY: Duration = Duration::from_secs(2);
const SCAN_EVERY: Duration = Duration::from_secs(10);
/// 2 minutes at one sample per 2 s.
const HISTORY_LEN: usize = 60;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Connection,
    Environment,
    Tests,
    Survey,
}

pub struct WifiApp {
    shell: Shell,
    page: Page,
    status: Option<Status>,
    status_job: Option<Job<Status>>,
    status_at: Option<Instant>,
    /// Signal samples (seconds since start, percent; `None` = disconnected).
    history: VecDeque<(f32, Option<u8>)>,
    started: Instant,
    scan: Option<Scan>,
    scan_job: Option<Job<Scan>>,
    scan_at: Option<Instant>,
    tests: Option<QuickTests>,
    tests_job: Option<Job<QuickTests>>,
    notice: Option<(Color32, String)>,
    // walk-around survey
    points: Vec<Point>,
    point_name: String,
    survey_job: Option<Job<Result<Point, String>>>,
    survey_tick: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl WifiApp {
    pub fn new(shell: Shell) -> Self {
        let saved_points = shell.data_dir().map(|d| survey::load(&d.join("surveys.json"))).unwrap_or_default();
        Self {
            shell,
            page: Page::Connection,
            status: None,
            status_job: None,
            status_at: None,
            history: VecDeque::new(),
            started: Instant::now(),
            scan: None,
            scan_job: None,
            scan_at: None,
            tests: None,
            tests_job: None,
            notice: None,
            points: saved_points,
            point_name: String::new(),
            survey_job: None,
            survey_tick: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }

    fn tr(&self) -> &'static Tr {
        i18n::tr(self.shell.lang())
    }

    fn connected(&self) -> Option<&Interface> {
        match &self.status {
            Some(Status::Ok(list)) => list.iter().find(|i| i.ssid.is_some()).or(list.first()),
            _ => None,
        }
    }

    fn bss_list(&self) -> &[Bss] {
        match &self.scan {
            Some(Scan::Ok(list)) => list,
            _ => &[],
        }
    }

    // ------------------------------------------------------------ polling

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(st) = jobs::take(&mut self.status_job, ctx) {
            let signal = match &st {
                Status::Ok(list) => list.iter().find(|i| i.ssid.is_some()).and_then(|i| i.signal),
                _ => None,
            };
            self.history.push_back((self.started.elapsed().as_secs_f32(), signal));
            while self.history.len() > HISTORY_LEN {
                self.history.pop_front();
            }
            self.status = Some(st);
            self.status_at = Some(Instant::now());
        }
        if let Some(sc) = jobs::take(&mut self.scan_job, ctx) {
            self.scan = Some(sc);
            self.scan_at = Some(Instant::now());
        }
        if let Some(t) = jobs::take(&mut self.tests_job, ctx) {
            self.tests = Some(t);
        }
        if let Some(r) = jobs::take(&mut self.survey_job, ctx) {
            let t = self.tr();
            match r {
                Ok(mut point) => {
                    point.name = self.point_name.trim().to_string();
                    self.shell.log(&format!("survey point measured: {} ({}%)", point.name, point.signal_avg));
                    self.points.push(point);
                    self.persist_points();
                    self.point_name.clear();
                }
                Err(e) => self.notice = Some((theme::ERROR, fmt(t.survey_failed, &[("err", &e)]))),
            }
        }
        // Progress of a running measurement.
        if self.survey_job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(300));
        }

        if ctx.input(|i| i.viewport().minimized == Some(true)) {
            return;
        }
        // Live status only on the connection page; one read for the others.
        let status_due = match self.page {
            Page::Connection => self.status_at.is_none_or(|t| t.elapsed() >= STATUS_EVERY),
            _ => self.status.is_none(),
        };
        if status_due && self.status_job.is_none() {
            self.status_job = Some(Job::spawn(netsh::read_status));
        }
        let scan_due = match self.page {
            Page::Environment => self.scan_at.is_none_or(|t| t.elapsed() >= SCAN_EVERY),
            _ => self.scan.is_none(),
        };
        if scan_due && self.scan_job.is_none() {
            self.scan_job = Some(Job::spawn(netsh::read_scan));
        }
        // Wake up for the next sample of the open page.
        match self.page {
            Page::Connection => ctx.request_repaint_after(STATUS_EVERY),
            Page::Environment => ctx.request_repaint_after(SCAN_EVERY),
            Page::Tests | Page::Survey => {}
        }
    }

    fn refresh(&mut self) {
        self.status_at = None;
        self.scan_at = None;
        if self.page != Page::Connection {
            self.status = None;
        }
        if self.page != Page::Environment {
            self.scan = None;
        }
    }

    // ------------------------------------------------------------- pages

    fn nav(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let frame = egui::Frame::new().fill(theme::bar_fill(ui.visuals())).inner_margin(egui::Margin::symmetric(10, 10));
        egui::Panel::left("nav").resizable(false).exact_size(190.0).frame(frame).show(ui, |ui| {
            for (page, glyph, title) in [
                (Page::Connection, icon::WIFI_HIGH, t.nav_connection),
                (Page::Environment, icon::BROADCAST, t.nav_environment),
                (Page::Tests, icon::PULSE, t.nav_tests),
                (Page::Survey, icon::MAP_TRIFOLD, t.nav_survey),
            ] {
                if shell::nav_item(ui, glyph, title, self.page == page) {
                    self.page = page;
                }
            }
        });
    }

    /// Location permission / no adapter banners. Returns true if shown.
    fn unavailable_banner(&self, ui: &mut egui::Ui) -> bool {
        let t = self.tr();
        let denied = matches!(self.status, Some(Status::LocationDenied)) || matches!(self.scan, Some(Scan::LocationDenied));
        let unavailable = match &self.status {
            Some(Status::Unavailable(msg)) => Some(msg.clone()),
            _ => None,
        };
        if !denied && unavailable.is_none() {
            return false;
        }
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if denied {
                ui.label(RichText::new(format!("{}  {}", icon::MAP_PIN, t.location_denied)).color(theme::WARN));
                ui.add_space(6.0);
                if ui.button(theme::label(icon::GEAR, t.open_location, false)).clicked() {
                    let _ = hema_ui::process::open_url("ms-settings:privacy-location");
                }
            } else if let Some(msg) = unavailable {
                ui.label(RichText::new(format!("{}  {}", icon::WIFI_SLASH, t.no_wifi)).color(theme::WARN));
                if !msg.is_empty() {
                    ui.label(RichText::new(msg).small().weak());
                }
            }
        });
        true
    }

    fn connection_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        if self.unavailable_banner(ui) && !matches!(self.status, Some(Status::Ok(_))) {
            return;
        }
        let Some(iface) = self.connected().cloned() else {
            ui.label(RichText::new(self.shell.s().running).weak());
            return;
        };
        let connected = iface.ssid.is_some();

        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (color, glyph) = signal_style(iface.signal.filter(|_| connected));
                ui.label(RichText::new(glyph).size(44.0).color(color));
                ui.vertical(|ui| {
                    let title = iface.ssid.clone().unwrap_or_else(|| t.not_connected.to_string());
                    ui.label(RichText::new(title).size(22.0).strong());
                    if let Some(s) = iface.signal.filter(|_| connected) {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{s} %")).size(18.0).color(color).strong());
                            if let Some(r) = iface.rssi {
                                ui.label(RichText::new(format!("{r} dBm")).weak());
                            }
                            signal_bar(ui, s, color);
                        });
                    }
                });
            });
            if connected {
                ui.add_space(8.0);
                egui::Grid::new("conn").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                    let band = iface.band.map(Band::label).unwrap_or("–");
                    shell::kv(ui, t.f_band, band);
                    shell::kv(ui, t.f_channel, &iface.channel.map(|c| c.to_string()).unwrap_or("–".into()));
                    shell::kv(ui, t.f_radio, &iface.radio);
                    let rates = match (iface.rx_mbps, iface.tx_mbps) {
                        (Some(rx), Some(tx)) => fmt(t.rates_fmt, &[("rx", &rx), ("tx", &tx)]),
                        _ => "–".into(),
                    };
                    shell::kv(ui, t.f_rates, &rates);
                    shell::kv(ui, t.f_security, &format!("{} · {}", iface.auth, iface.cipher));
                    shell::kv(ui, t.f_bssid, &iface.bssid);
                    shell::kv(ui, t.f_adapter, &format!("{} ({})", iface.name, iface.description));
                });
            }
        });
        ui.add_space(10.0);

        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::CHART_LINE, t.history_title);
            ui.label(RichText::new(t.history_hint).small().weak());
            ui.add_space(4.0);
            history_graph(ui, &self.history);
        });
        ui.add_space(10.0);

        let findings = advice::analyze(self.connected(), self.bss_list());
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::LIGHTBULB, t.advice_title);
            for f in &findings {
                let (color, glyph) = level_style(f.level());
                ui.label(RichText::new(format!("{glyph}  {}", finding_text(t, f))).color(color));
            }
        });
    }

    fn environment_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        if self.unavailable_banner(ui) && !matches!(self.scan, Some(Scan::Ok(_))) {
            return;
        }
        let own = self.connected().map(|i| i.bssid.to_lowercase()).unwrap_or_default();
        let mut list = self.bss_list().to_vec();
        if self.scan.is_none() {
            ui.label(RichText::new(self.shell.s().running).weak());
            return;
        }
        if list.is_empty() {
            ui.label(RichText::new(t.no_networks).weak());
            return;
        }
        list.sort_by_key(|b| std::cmp::Reverse(b.signal));

        for band in [Band::G24, Band::G5, Band::G6] {
            let on_band: Vec<&Bss> = list.iter().filter(|b| b.band == Some(band)).collect();
            if on_band.is_empty() {
                continue;
            }
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                shell::section(ui, icon::CHART_BAR, &fmt(t.chart_title, &[("band", &band.label())]));
                channel_chart(ui, band, &on_band, &own);
            });
            ui.add_space(10.0);
        }

        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                shell::section(ui, icon::LIST, t.scan_title);
                ui.label(RichText::new(fmt(t.scan_count, &[("n", &list.len())])).weak());
            });
            ui.label(RichText::new(t.scan_hint).small().weak());
            ui.add_space(6.0);
            egui::Grid::new("scan").num_columns(7).striped(true).spacing([18.0, 6.0]).show(ui, |ui| {
                for h in ["SSID", t.f_signal, t.f_channel, t.f_band, t.f_security, t.col_load, t.col_stations] {
                    ui.label(RichText::new(h).small().strong());
                }
                ui.end_row();
                for b in &list {
                    let mine = b.bssid.to_lowercase() == own;
                    let name = if b.ssid.is_empty() { t.hidden.to_string() } else { b.ssid.clone() };
                    let name = if mine { format!("{name}  ({})", t.own) } else { name };
                    let mut text = RichText::new(name);
                    if mine {
                        text = text.strong().color(theme::ACCENT);
                    }
                    ui.label(text).on_hover_text(&b.bssid);
                    let (color, _) = signal_style(Some(b.signal));
                    ui.label(RichText::new(format!("{} %", b.signal)).color(color));
                    ui.label(b.channel.to_string());
                    ui.label(b.band.map(Band::label).unwrap_or("–"));
                    ui.label(format!("{} · {}", b.auth, b.encryption));
                    ui.label(b.utilization.map(|u| format!("{u} %")).unwrap_or("–".into()));
                    ui.label(b.stations.map(|s| s.to_string()).unwrap_or("–".into()));
                    ui.end_row();
                }
            });
        });
    }

    fn tests_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let s = self.shell.s();
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::PULSE, t.nav_tests);
            ui.label(RichText::new(t.tests_hint).weak());
            ui.add_space(8.0);
            let running = self.tests_job.is_some();
            let label = if running { s.running } else { t.tests_run };
            if ui.add_enabled(!running, theme::primary(theme::label(icon::PLAY, label, false))).clicked() {
                let alias = self.connected().map(|i| i.name.clone());
                self.tests_job = Some(Job::spawn(move || ping::run_all(alias)));
            }
            if let Some(r) = &self.tests {
                ui.add_space(10.0);
                egui::Grid::new("tests").num_columns(3).spacing([18.0, 8.0]).show(ui, |ui| {
                    ping_row(ui, t, t.t_gateway, r.gateway.as_ref());
                    if r.dns_servers.is_empty() {
                        dns_row(ui, t, t.t_dns_server, None);
                    }
                    for d in &r.dns_servers {
                        dns_row(ui, t, t.t_dns_server, Some(d));
                    }
                    ping_row(ui, t, &fmt(t.t_internet, &[("ip", &ping::INTERNET_IP)]), Some(&r.internet));
                    dns_row(ui, t, &fmt(t.t_dns, &[("host", &ping::DNS_TEST_HOST)]), Some(&r.dns));
                });
            }
        });
    }

    // ------------------------------------------------------------ export

    fn report(&self) -> String {
        let t = self.tr();
        let mut r = format!("{}\n{}\n\n", t.report_title, "=".repeat(t.report_title.chars().count()));
        r.push_str(&format!("{}: {}\n\n", "hema WLAN Analyzer", env!("CARGO_PKG_VERSION")));
        match self.connected() {
            Some(i) if i.ssid.is_some() => {
                r.push_str(&format!("[{}]\n", t.nav_connection));
                let line = |k: &str, v: String| format!("  {k:<24} {v}\n");
                r.push_str(&line(t.f_ssid, i.ssid.clone().unwrap_or_default()));
                r.push_str(&line(t.f_signal, format!("{} % ({} dBm)", i.signal.unwrap_or(0), i.rssi.unwrap_or(0))));
                r.push_str(&line(t.f_band, i.band.map(Band::label).unwrap_or("-").into()));
                r.push_str(&line(t.f_channel, i.channel.map(|c| c.to_string()).unwrap_or_default()));
                r.push_str(&line(t.f_radio, i.radio.clone()));
                r.push_str(&line(t.f_rates, format!("{:?} / {:?} Mbit/s", i.rx_mbps.unwrap_or(0.0), i.tx_mbps.unwrap_or(0.0))));
                r.push_str(&line(t.f_security, format!("{} / {}", i.auth, i.cipher)));
                r.push_str(&line(t.f_bssid, i.bssid.clone()));
                r.push_str(&line(t.f_adapter, format!("{} ({})", i.name, i.description)));
            }
            _ => r.push_str(&format!("{}\n", t.not_connected)),
        }
        let samples: Vec<u8> = self.history.iter().filter_map(|(_, s)| *s).collect();
        if let (Some(min), Some(max)) = (samples.iter().min(), samples.iter().max()) {
            r.push_str(&format!("  {:<24} {min}–{max} % ({} samples)\n", t.history_title, samples.len()));
        }
        r.push_str(&format!("\n[{}]\n", t.advice_title));
        for f in advice::analyze(self.connected(), self.bss_list()) {
            r.push_str(&format!("  - {}\n", finding_text(t, &f)));
        }
        r.push_str(&format!("\n[{}]\n", t.scan_title));
        let mut list = self.bss_list().to_vec();
        list.sort_by_key(|b| std::cmp::Reverse(b.signal));
        for b in &list {
            let name = if b.ssid.is_empty() { t.hidden } else { &b.ssid };
            r.push_str(&format!(
                "  {:<28} {:>4} %  ch {:<4} {:<8} {:<24} {} {}\n",
                name,
                b.signal,
                b.channel,
                b.band.map(Band::label).unwrap_or("-"),
                format!("{}/{}", b.auth, b.encryption),
                b.bssid,
                b.utilization.map(|u| format!("load {u}%")).unwrap_or_default()
            ));
        }
        if let Some(tests) = &self.tests {
            r.push_str(&format!("\n[{}]\n", t.nav_tests));
            for (label, res) in [(t.t_gateway, tests.gateway.as_ref()), ("Internet", Some(&tests.internet))] {
                let target = res.map(|r| r.target.as_str()).unwrap_or("-");
                r.push_str(&format!("  {label:<24} {target:<16} {}\n", ping_text(t, res)));
            }
            for (label, res) in tests.dns_servers.iter().map(|d| (t.t_dns_server, Some(d))).chain([(ping::DNS_TEST_HOST, Some(&tests.dns))]) {
                let target = res.map(|r| r.host.as_str()).unwrap_or("-");
                r.push_str(&format!("  {label:<24} {target:<16} {}\n", dns_text(t, res)));
            }
        }
        r
    }

    fn export(&mut self) {
        let s = self.shell.s();
        let Some(path) = rfd::FileDialog::new().set_file_name("wlan-diagnose.txt").add_filter("Text", &["txt"]).save_file() else {
            return;
        };
        match std::fs::write(&path, self.report()) {
            Ok(()) => self.notice = Some((theme::OK, fmt(s.saved_to, &[("path", &path.display())]))),
            Err(e) => self.notice = Some((theme::ERROR, fmt(s.failed, &[("err", &e)]))),
        }
    }
}

impl eframe::App for WifiApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let t = self.tr();
        let s = self.shell.s();
        let mut refresh = false;
        let mut export = false;
        self.shell.header(ui, |ui| {
            export = ui.add(theme::icon_button(icon::EXPORT)).on_hover_text(t.export_tip).clicked();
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
        if export {
            self.export();
        }
        self.poll(&ctx);
        self.nav(ui);
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some((color, text)) = &self.notice {
                ui.label(RichText::new(text).small().color(*color));
            }
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.page {
                Page::Connection => self.connection_page(ui),
                Page::Environment => self.environment_page(ui),
                Page::Tests => self.tests_page(ui),
                Page::Survey => self.survey_page(ui),
            });
        });
    }
}

impl WifiApp {
    // ------------------------------------------------------------- survey

    fn persist_points(&self) {
        if let Some(dir) = self.shell.data_dir()
            && let Err(e) = survey::save(&dir.join("surveys.json"), &self.points)
        {
            self.shell.log(&format!("survey save failed: {e:#}"));
        }
    }

    fn survey_page(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let measuring = self.survey_job.is_some();
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            shell::section(ui, icon::MAP_TRIFOLD, t.survey_title);
            ui.label(RichText::new(t.survey_hint).weak());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let name_ok = !self.point_name.trim().is_empty();
                ui.add_enabled(!measuring, egui::TextEdit::singleline(&mut self.point_name).id(egui::Id::new("survey_name")).desired_width(200.0).hint_text(t.survey_name));
                let label = if measuring {
                    fmt(t.survey_measuring, &[("n", &self.survey_tick.load(std::sync::atomic::Ordering::SeqCst))])
                } else {
                    t.survey_measure.to_string()
                };
                if ui.add_enabled(!measuring && name_ok, theme::primary(theme::label(icon::RULER, &label, false))).clicked() {
                    let tick = std::sync::Arc::clone(&self.survey_tick);
                    tick.store(0, std::sync::atomic::Ordering::SeqCst);
                    self.survey_job = Some(Job::spawn(move || survey::measure(|n| tick.store(n, std::sync::atomic::Ordering::SeqCst))));
                }
                if measuring {
                    ui.spinner();
                }
                if self.connected().is_none() {
                    ui.label(RichText::new(t.no_connection).small().color(theme::WARN));
                }
            });
        });
        if self.points.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(t.survey_empty).weak());
            return;
        }
        ui.add_space(10.0);
        let weakest = self.points.iter().map(|p| p.signal_avg).min().unwrap_or(0);
        let mut delete: Option<usize> = None;
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (i, point) in self.points.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&point.name).size(15.0).strong());
                    ui.label(RichText::new(hema_ui::time::format_local(point.at_unix)).small().weak());
                    if point.signal_avg == weakest {
                        theme::pill(ui, t.survey_weakest, theme::ERROR.gamma_multiply(0.15), theme::ERROR);
                    }
                    let roaming = i > 0 && self.points[i - 1].bssid.is_some() && point.bssid.is_some() && point.bssid != self.points[i - 1].bssid;
                    if roaming {
                        theme::pill(ui, t.survey_roaming, theme::WARN.gamma_multiply(0.15), theme::WARN);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(t.survey_delete).clicked() {
                            delete = Some(i);
                        }
                    });
                });
                ui.horizontal(|ui| {
                    let (color, glyph) = signal_style(Some(point.signal_avg));
                    ui.label(RichText::new(glyph).color(color));
                    let bar_color = color;
                    ui.add(egui::ProgressBar::new(point.signal_avg as f32 / 100.0).desired_width(160.0).fill(bar_color));
                    ui.label(RichText::new(format!("{} %", point.signal_avg)).monospace());
                    ui.label(RichText::new(fmt(t.hist_minmax, &[("min", &point.signal_min), ("max", &point.signal_max)])).small().weak());
                });
                ui.horizontal(|ui| {
                    let ping = point.gw_ping_ms.map(|m| format!("{m} ms")).unwrap_or("–".into());
                    ui.label(RichText::new(format!("{}: {}", t.survey_ping, ping)).small());
                    ui.label(RichText::new(format!("{} · {} {}",
                        point.band.clone().unwrap_or_default(),
                        point.channel.map(|c| format!("ch {c}")).unwrap_or_default(),
                        point.bssid.clone().unwrap_or_default())).small().weak());
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(theme::label(icon::FILE_CSV, t.survey_export, false)).clicked() {
                    self.export_survey();
                }
                if ui.button(t.survey_clear).clicked() {
                    self.points.clear();
                    self.persist_points();
                }
            });
        });
        if let Some(i) = delete {
            self.points.remove(i);
            self.persist_points();
        }
    }

    fn export_survey(&self) {
        let Some(dest) = rfd::FileDialog::new().set_file_name("hema-wlan-rundgang.csv").add_filter("CSV", &["csv"]).save_file() else {
            return;
        };
        match std::fs::write(&dest, format!("{}{}", char::from_u32(0xfeff).unwrap_or_default(), survey::export_csv(&self.points))) {
            Ok(()) => self.shell.log(&format!("survey exported: {}", dest.display())),
            Err(e) => self.shell.log(&format!("survey export failed: {e:#}")),
        }
    }
}

// --------------------------------------------------------------- helpers

fn signal_style(signal: Option<u8>) -> (Color32, &'static str) {
    match signal {
        None => (Color32::GRAY, icon::WIFI_SLASH),
        Some(s) if s < 40 => (theme::ERROR, icon::WIFI_LOW),
        Some(s) if s < 65 => (theme::WARN, icon::WIFI_MEDIUM),
        Some(_) => (theme::OK, icon::WIFI_HIGH),
    }
}

fn level_style(level: Level) -> (Color32, &'static str) {
    match level {
        Level::Ok => (theme::OK, icon::CHECK_CIRCLE),
        Level::Info => (theme::ACCENT, icon::INFO),
        Level::Warn => (theme::WARN, icon::WARNING),
        Level::Bad => (theme::ERROR, icon::WARNING_OCTAGON),
    }
}

pub fn finding_text(t: &Tr, f: &Finding) -> String {
    match f {
        Finding::NotConnected => t.a_not_connected.into(),
        Finding::SignalBad(s) => fmt(t.a_signal_bad, &[("s", s)]),
        Finding::SignalFair(s) => fmt(t.a_signal_fair, &[("s", s)]),
        Finding::SignalGood(s) => fmt(t.a_signal_good, &[("s", s)]),
        Finding::BetterBand { band, signal } => fmt(t.a_better_band, &[("band", &band.label()), ("s", signal)]),
        Finding::Crowded24 { channel, others } => fmt(t.a_crowded, &[("ch", channel), ("n", others)]),
        Finding::OddChannel(ch) => fmt(t.a_odd_channel, &[("ch", ch)]),
        Finding::ChannelBusy { channel, percent } => fmt(t.a_busy, &[("ch", channel), ("p", percent)]),
        Finding::WeakSecurity(sec) => fmt(t.a_weak_security, &[("sec", sec)]),
        Finding::SlowLink(r) => fmt(t.a_slow, &[("r", r)]),
        Finding::AllGood => t.a_all_good.into(),
    }
}

fn ping_text(t: &Tr, r: Option<&PingResult>) -> String {
    match r {
        None => t.t_none.into(),
        Some(r) if r.received == 0 => t.t_unreachable.into(),
        Some(r) => fmt(
            t.t_result,
            &[("recv", &r.received), ("sent", &r.sent), ("ms", &format!("{:.0}", r.avg_ms.unwrap_or(0.0)))],
        ),
    }
}

fn ping_row(ui: &mut egui::Ui, t: &Tr, label: &str, r: Option<&PingResult>) {
    let (color, glyph) = match r {
        None => (Color32::GRAY, icon::MINUS_CIRCLE),
        Some(r) if r.received == 0 => (theme::ERROR, icon::X_CIRCLE),
        Some(r) if r.received < r.sent => (theme::WARN, icon::WARNING),
        Some(_) => (theme::OK, icon::CHECK_CIRCLE),
    };
    ui.label(RichText::new(glyph).color(color).size(18.0));
    let target = r.map(|r| format!("{label}  ·  {}", r.target)).unwrap_or(label.to_string());
    ui.label(target);
    ui.label(RichText::new(ping_text(t, r)).color(color));
    ui.end_row();
}

fn dns_text(t: &Tr, r: Option<&ping::DnsResult>) -> String {
    match r {
        None => t.t_none.into(),
        Some(r) if r.ok => fmt(t.t_dns_ok, &[("ms", &r.ms)]),
        Some(_) => t.t_dns_fail.into(),
    }
}

fn dns_row(ui: &mut egui::Ui, t: &Tr, label: &str, r: Option<&ping::DnsResult>) {
    let (color, glyph) = match r {
        None => (Color32::GRAY, icon::MINUS_CIRCLE),
        Some(r) if r.ok => (theme::OK, icon::CHECK_CIRCLE),
        Some(_) => (theme::ERROR, icon::X_CIRCLE),
    };
    ui.label(RichText::new(glyph).color(color).size(18.0));
    let server = r.filter(|r| r.host != ping::DNS_TEST_HOST).map(|r| format!("{label}  ·  {}", r.host));
    ui.label(server.unwrap_or(label.to_string()));
    ui.label(RichText::new(dns_text(t, r)).color(color));
    ui.end_row();
}

fn signal_bar(ui: &mut egui::Ui, signal: u8, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(160.0, 10.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 5.0, ui.visuals().extreme_bg_color);
    let mut fill = rect;
    fill.set_width(rect.width() * signal as f32 / 100.0);
    p.rect_filled(fill, 5.0, color);
}

fn history_graph(ui: &mut egui::Ui, history: &VecDeque<(f32, Option<u8>)>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 120.0), egui::Sense::hover());
    let p = ui.painter();
    let v = ui.visuals();
    p.rect_filled(rect, 6.0, v.extreme_bg_color);
    let y = |pct: f32| rect.bottom() - rect.height() * pct / 100.0;
    // Thresholds of the advice: < 40 bad, < 65 fair.
    for (pct, color) in [(40.0, theme::ERROR), (65.0, theme::WARN)] {
        p.hline(rect.x_range(), y(pct), Stroke::new(1.0, color.gamma_multiply(0.35)));
    }
    let n = HISTORY_LEN as f32;
    let x = |i: usize| rect.left() + rect.width() * (i as f32 + (n - history.len() as f32)) / (n - 1.0);
    let mut segment: Vec<egui::Pos2> = Vec::new();
    let flush = |seg: &mut Vec<egui::Pos2>| {
        if seg.len() > 1 {
            p.add(egui::Shape::line(std::mem::take(seg), Stroke::new(2.0, theme::ACCENT)));
        } else {
            seg.clear();
        }
    };
    for (i, (_, s)) in history.iter().enumerate() {
        match s {
            Some(s) => segment.push(egui::pos2(x(i), y(*s as f32))),
            None => flush(&mut segment),
        }
    }
    flush(&mut segment);
    if let Some((_, Some(last))) = history.back() {
        p.circle_filled(egui::pos2(x(history.len() - 1), y(*last as f32)), 4.0, theme::ACCENT);
    }
    for pct in [0, 50, 100] {
        p.text(
            egui::pos2(rect.left() + 4.0, y(pct as f32)),
            if pct == 0 { egui::Align2::LEFT_BOTTOM } else { egui::Align2::LEFT_TOP },
            format!("{pct}%"),
            egui::FontId::proportional(10.0),
            v.weak_text_color(),
        );
    }
}

/// Stable color per SSID.
fn ssid_color(ssid: &str) -> Color32 {
    const PALETTE: [Color32; 8] = [
        Color32::from_rgb(91, 141, 239),
        Color32::from_rgb(230, 126, 34),
        Color32::from_rgb(46, 204, 113),
        Color32::from_rgb(155, 89, 182),
        Color32::from_rgb(241, 196, 15),
        Color32::from_rgb(26, 188, 156),
        Color32::from_rgb(231, 76, 60),
        Color32::from_rgb(149, 165, 166),
    ];
    let h = ssid.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    PALETTE[(h % PALETTE.len() as u32) as usize]
}

/// 2.4 GHz: overlapping 20 MHz "hills" over channels 1–13 (shows overlap).
/// 5/6 GHz: one slot per used/standard channel, bars per network.
fn channel_chart(ui: &mut egui::Ui, band: Band, list: &[&Bss], own: &str) {
    let height = 170.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    let p = ui.painter();
    let v = ui.visuals();
    p.rect_filled(rect, 6.0, v.extreme_bg_color);
    let plot = rect.shrink2(egui::vec2(10.0, 0.0)).with_min_y(rect.top() + 18.0).with_max_y(rect.bottom() - 18.0);
    let y = |pct: f32| plot.bottom() - plot.height() * pct / 100.0;
    let font = egui::FontId::proportional(10.0);
    let mut hover: Option<String> = None;
    let pointer = resp.hover_pos();

    let draw = |points: Vec<egui::Pos2>, b: &Bss, label_at: egui::Pos2, hover: &mut Option<String>| {
        let mine = b.bssid.to_lowercase() == own;
        let color = if mine { theme::ACCENT } else { ssid_color(&b.ssid) };
        let stroke = Stroke::new(if mine { 2.5 } else { 1.2 }, color);
        let poly = egui::Shape::convex_polygon(points.clone(), color.gamma_multiply(if mine { 0.30 } else { 0.12 }), stroke);
        p.add(poly);
        let name = if b.ssid.is_empty() { "?" } else { &b.ssid };
        p.text(label_at, egui::Align2::CENTER_BOTTOM, name, font.clone(), color);
        if let Some(pos) = pointer {
            let xs = points.iter().map(|q| q.x);
            let (min, max) = xs.fold((f32::MAX, f32::MIN), |(a, z), x| (a.min(x), z.max(x)));
            if pos.x >= min && pos.x <= max && pos.y >= y(b.signal as f32) {
                *hover = Some(format!("{name} · {} % · ch {}", b.signal, b.channel));
            }
        }
    };

    if band == Band::G24 {
        let (lo, hi) = (-1.0f32, 15.0f32);
        let x = |ch: f32| plot.left() + plot.width() * (ch - lo) / (hi - lo);
        for ch in 1..=13 {
            p.text(egui::pos2(x(ch as f32), plot.bottom() + 2.0), egui::Align2::CENTER_TOP, ch.to_string(), font.clone(), v.weak_text_color());
        }
        for b in list.iter().rev() {
            let c = b.channel as f32;
            let top = y(b.signal as f32);
            let pts = vec![
                egui::pos2(x(c - 2.0), plot.bottom()),
                egui::pos2(x(c - 1.4), top),
                egui::pos2(x(c + 1.4), top),
                egui::pos2(x(c + 2.0), plot.bottom()),
            ];
            draw(pts, b, egui::pos2(x(c), top - 1.0), &mut hover);
        }
    } else {
        let mut channels: Vec<u32> = match band {
            Band::G5 => (36..=64).step_by(4).chain((100..=144).step_by(4)).chain((149..=165).step_by(4)).collect(),
            _ => Vec::new(),
        };
        channels.extend(list.iter().map(|b| b.channel));
        channels.sort_unstable();
        channels.dedup();
        let slot = plot.width() / channels.len().max(1) as f32;
        let x = |ch: u32| {
            let i = channels.iter().position(|&c| c == ch).unwrap_or(0);
            plot.left() + slot * (i as f32 + 0.5)
        };
        for &ch in &channels {
            if slot > 18.0 || list.iter().any(|b| b.channel == ch) {
                p.text(egui::pos2(x(ch), plot.bottom() + 2.0), egui::Align2::CENTER_TOP, ch.to_string(), font.clone(), v.weak_text_color());
            }
        }
        for b in list.iter().rev() {
            let cx = x(b.channel);
            let w = (slot * 0.42).max(4.0);
            let top = y(b.signal as f32);
            let pts = vec![
                egui::pos2(cx - w, plot.bottom()),
                egui::pos2(cx - w, top),
                egui::pos2(cx + w, top),
                egui::pos2(cx + w, plot.bottom()),
            ];
            draw(pts, b, egui::pos2(cx, top - 1.0), &mut hover);
        }
    }
    if let Some(text) = hover {
        resp.on_hover_text(text);
    }
}
