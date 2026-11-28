//! Support guide: 1. call hema, 2. describe the problem, 3. start pcvisit.

use super::{centered_column, ToolboxApp};
use hema_ui::theme;
use crate::contact::{self, Location, LOCATIONS};
use crate::i18n::fmt;
use crate::i18n::Tr;
use crate::launcher::PCVISIT;
use eframe::egui::{self, RichText};
use egui_phosphor::regular as icon;

enum Action {
    Open(&'static str),
    Copy(&'static str),
    Remote,
}

impl ToolboxApp {
    pub(super) fn support(&mut self, ui: &mut egui::Ui) {
        let t = self.tr();
        let remote_ready = self.pcvisit.ready_exe().is_some();
        let mut action = None;

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            centered_column(ui, 760.0, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::LIFEBUOY).size(34.0).color(theme::WARN));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(t.guide_title).size(24.0).strong());
                        ui.label(RichText::new(t.guide_subtitle).weak());
                    });
                });
                ui.add_space(10.0);

                step(ui, 1, icon::PHONE, t.step1_title, t.step1_text, |ui| {
                    ui.add_space(8.0);
                    let gap = 10.0;
                    let cols = if ui.available_width() > 560.0 { LOCATIONS.len() } else { 1 };
                    let w = (ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32;
                    for (i, row) in LOCATIONS.chunks(cols).enumerate() {
                        if i > 0 {
                            ui.add_space(gap);
                        }
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for loc in row {
                                ui.vertical(|ui| {
                                    ui.set_width(w);
                                    if let Some(a) = location_tile(ui, t, loc) {
                                        action = Some(a);
                                    }
                                });
                            }
                        });
                    }
                });

                let step2 = |ui: &mut egui::Ui, action: &mut Option<Action>| {
                    step(ui, 2, icon::CHAT_TEXT, t.step2_title, t.step2_text, |ui| {
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(icon::ENVELOPE_SIMPLE).color(theme::ACCENT));
                            ui.label(RichText::new(t.email_hint).weak());
                            if ui.link(contact::EMAIL).clicked() {
                                *action = Some(Action::Open(contact::EMAIL_HREF));
                            }
                        });
                    });
                };
                let step3 = |ui: &mut egui::Ui, action: &mut Option<Action>| {
                    step(ui, 3, icon::DESKTOP_TOWER, t.step3_title, t.step3_text, |ui| {
                        ui.add_space(10.0);
                        let (label, tip) = if remote_ready {
                            (theme::label(icon::PLAY, t.remote_start, false), t.remote_tip_bundled)
                        } else {
                            (theme::label(icon::DOWNLOAD_SIMPLE, t.remote_download, false), t.remote_tip_download)
                        };
                        let button = theme::primary(label).min_size(egui::vec2(240.0, 40.0));
                        if ui.add(button).on_hover_text(tip).clicked() {
                            *action = Some(Action::Remote);
                        }
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("{}  {}", icon::SHIELD_CHECK, t.remote_privacy))
                                .small()
                                .weak(),
                        );
                    });
                };
                if ui.available_width() > 640.0 {
                    let gap = 12.0;
                    let w = (ui.available_width() - gap) / 2.0;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            step2(ui, &mut action);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            step3(ui, &mut action);
                        });
                    });
                } else {
                    step2(ui, &mut action);
                    step3(ui, &mut action);
                }
            });
        });

        match action {
            Some(Action::Copy(text)) => {
                ui.ctx().copy_text(text.to_string());
                self.status = Some(fmt(t.msg_copied, &[("text", &text)]));
            }
            Some(Action::Open(url)) => {
                self.open_url(url);
            }
            Some(Action::Remote) => match self.pcvisit.ready_exe().map(|p| p.to_path_buf()) {
                Some(exe) => {
                    if self.launch(&PCVISIT, &exe) {
                        self.status = Some(t.msg_remote_started.into());
                    }
                }
                None => {
                    if self.open_url(contact::PCVISIT_DOWNLOAD) {
                        self.status = Some(t.msg_download_opened.into());
                    }
                }
            },
            None => {}
        }
    }
}

fn location_tile(ui: &mut egui::Ui, t: &Tr, loc: &'static Location) -> Option<Action> {
    let mut action = None;
    let v = ui.visuals();
    egui::Frame::new()
        .fill(v.extreme_bg_color)
        .corner_radius(10)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(loc.city).strong()).on_hover_text(loc.address);
                if loc.headquarters {
                    theme::pill(ui, t.headquarters, theme::ACCENT.gamma_multiply(0.15), theme::ACCENT);
                }
            });
            ui.label(RichText::new(loc.phone).size(17.0).strong().monospace());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .button(theme::label(icon::PHONE_CALL, t.call, false))
                    .on_hover_text(t.call_tip)
                    .clicked()
                {
                    action = Some(Action::Open(loc.phone_href));
                }
                if ui.add(theme::icon_button(icon::COPY)).on_hover_text(t.copy_tip).clicked() {
                    action = Some(Action::Copy(loc.phone));
                }
            });
        });
    action
}

fn step(
    ui: &mut egui::Ui,
    n: usize,
    glyph: &str,
    title: &str,
    text: &str,
    body: impl FnOnce(&mut egui::Ui),
) {
    theme::card(ui).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            theme::step_badge(ui, n);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(glyph).size(18.0).color(theme::ACCENT));
                    ui.label(RichText::new(title).size(17.0).strong());
                });
                ui.label(RichText::new(text).weak());
                body(ui);
            });
        });
    });
    ui.add_space(10.0);
}
