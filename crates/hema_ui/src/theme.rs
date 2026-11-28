//! Visual style shared by all hema apps: palette, light/dark visuals,
//! fonts, small styled widgets and the theme mode.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn next(self) -> Self {
        match self {
            ThemeMode::System => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::System,
        }
    }
}

/// Applies the theme mode to the egui context.
pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    ctx.set_theme(match mode {
        ThemeMode::System => egui::ThemePreference::System,
        ThemeMode::Light => egui::ThemePreference::Light,
        ThemeMode::Dark => egui::ThemePreference::Dark,
    });
}

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Shadow, Stroke, TextStyle,
    Theme, Visuals,
};

pub const ACCENT: Color32 = Color32::from_rgb(91, 91, 214);
pub const OK: Color32 = Color32::from_rgb(16, 163, 127);
pub const WARN: Color32 = Color32::from_rgb(214, 120, 20);
pub const ERROR: Color32 = Color32::from_rgb(210, 60, 80);

pub const CARD_RADIUS: u8 = 12;

/// Registers the icon font, both theme variants and spacing.
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);

    ctx.set_visuals_of(Theme::Light, light());
    ctx.set_visuals_of(Theme::Dark, dark());

    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(20.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(8.0, 6.0);
        s.button_padding = egui::vec2(10.0, 5.0);
        s.interact_size.y = 26.0;
        s.window_margin = Margin::same(16);
        s.menu_margin = Margin::same(8);
        s.combo_width = 120.0;
    });
}

fn common(v: &mut Visuals, dark: bool) {
    // Tinted selection (selected buttons, combo entries, text highlight):
    // the stroke color doubles as the text color on that tint.
    if dark {
        v.selection.bg_fill = Color32::from_rgb(72, 72, 160);
        v.selection.stroke = Stroke::new(1.0, Color32::from_rgb(228, 228, 255));
    } else {
        v.selection.bg_fill = Color32::from_rgb(224, 224, 250);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
    }
    v.hyperlink_color = ACCENT;
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 30,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 110 } else { 45 }),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 90 } else { 35 }),
    };
    let w = &mut v.widgets;
    for wv in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        wv.corner_radius = CornerRadius::same(8);
    }
    w.inactive.bg_stroke = Stroke::NONE;
    w.hovered.bg_stroke = Stroke::new(1.0, ACCENT.gamma_multiply(0.6));
    w.active.bg_stroke = Stroke::new(1.0, ACCENT);
    w.hovered.expansion = 0.0;
    w.active.expansion = 0.0;
}

fn light() -> Visuals {
    let mut v = Visuals::light();
    common(&mut v, false);
    v.panel_fill = Color32::from_rgb(244, 245, 250);
    v.window_fill = Color32::WHITE;
    v.faint_bg_color = Color32::WHITE;
    v.extreme_bg_color = Color32::from_rgb(236, 238, 245);
    v.window_stroke = Stroke::new(1.0, Color32::from_rgb(224, 227, 236));
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(226, 229, 238));
    w.noninteractive.bg_fill = Color32::WHITE;
    w.inactive.weak_bg_fill = Color32::from_rgb(234, 236, 244);
    w.inactive.bg_fill = Color32::from_rgb(226, 229, 240);
    w.hovered.weak_bg_fill = Color32::from_rgb(224, 227, 242);
    w.hovered.bg_fill = Color32::from_rgb(220, 223, 240);
    w.active.weak_bg_fill = Color32::from_rgb(210, 214, 238);
    w.active.bg_fill = Color32::from_rgb(210, 214, 238);
    w.open.weak_bg_fill = Color32::from_rgb(224, 227, 242);
    v
}

fn dark() -> Visuals {
    let mut v = Visuals::dark();
    common(&mut v, true);
    v.panel_fill = Color32::from_rgb(22, 24, 31);
    v.window_fill = Color32::from_rgb(32, 35, 45);
    v.faint_bg_color = Color32::from_rgb(33, 36, 47);
    v.extreme_bg_color = Color32::from_rgb(17, 19, 25);
    v.window_stroke = Stroke::new(1.0, Color32::from_rgb(50, 54, 68));
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(48, 52, 66));
    w.noninteractive.bg_fill = Color32::from_rgb(33, 36, 47);
    w.inactive.weak_bg_fill = Color32::from_rgb(44, 48, 62);
    w.inactive.bg_fill = Color32::from_rgb(52, 56, 72);
    w.hovered.weak_bg_fill = Color32::from_rgb(54, 58, 76);
    w.hovered.bg_fill = Color32::from_rgb(60, 64, 82);
    w.active.weak_bg_fill = Color32::from_rgb(66, 70, 92);
    w.active.bg_fill = Color32::from_rgb(66, 70, 92);
    w.open.weak_bg_fill = Color32::from_rgb(54, 58, 76);
    v
}

/// Background of the header bars (white in light mode, raised in dark mode).
pub fn bar_fill(v: &Visuals) -> Color32 {
    v.window_fill
}

/// "icon  label", or just the icon when `compact`.
pub fn label(icon: &str, text: &str, compact: bool) -> String {
    if compact {
        icon.to_string()
    } else {
        format!("{icon}  {text}")
    }
}

/// Filled accent button for the main action.
pub fn primary(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).color(Color32::WHITE).strong()).fill(ACCENT)
}

/// Borderless icon button that only shows a background on hover.
pub fn icon_button(icon: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(icon).size(16.0)).frame_when_inactive(false)
}

/// Small rounded badge with text.
pub fn pill(ui: &mut egui::Ui, text: impl Into<String>, fill: Color32, fg: Color32) -> egui::Response {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().color(fg));
        })
        .response
}

/// Large clickable tile: icon in a tinted circle, title and description.
pub fn big_choice(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    glyph: &str,
    title: &str,
    desc: &str,
    color: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let v = ui.visuals();
    let hot = resp.hovered() || resp.has_focus();
    let painter = ui.painter();
    let radius = CornerRadius::same(18);
    painter.rect_filled(rect, radius, v.window_fill);
    if hot {
        painter.rect_filled(rect, radius, color.gamma_multiply(0.07));
    }
    let stroke = if hot {
        Stroke::new(2.0, color)
    } else {
        v.widgets.noninteractive.bg_stroke
    };
    painter.rect_stroke(rect, radius, stroke, egui::StrokeKind::Inside);

    let wrap = size.x - 48.0;
    let centered = |text: &str, size: f32, color: Color32| {
        let mut job = egui::text::LayoutJob::simple(text.to_string(), FontId::proportional(size), color, wrap);
        job.halign = egui::Align::Center;
        painter.layout_job(job)
    };
    let title_g = centered(title, 20.0, v.strong_text_color());
    let desc_g = centered(desc, 13.5, v.weak_text_color());

    // Icon, title and description as one block, vertically centered.
    let icon_r = (size.y * 0.16).clamp(26.0, 40.0);
    let total = 2.0 * icon_r + 18.0 + title_g.size().y + 8.0 + desc_g.size().y;
    let top = rect.center().y - total / 2.0;
    let icon_center = egui::pos2(rect.center().x, top + icon_r);
    painter.circle_filled(icon_center, icon_r, color.gamma_multiply(if hot { 0.24 } else { 0.15 }));
    painter.text(
        icon_center,
        egui::Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(icon_r * 1.05),
        color,
    );
    let title_y = top + 2.0 * icon_r + 18.0;
    let desc_y = title_y + title_g.size().y + 8.0;
    painter.galley(egui::pos2(rect.center().x, title_y), title_g, v.strong_text_color());
    painter.galley(egui::pos2(rect.center().x, desc_y), desc_g, v.weak_text_color());
    resp
}

/// Rounded card frame used for sections.
pub fn card(ui: &egui::Ui) -> egui::Frame {
    let v = ui.visuals();
    egui::Frame::new()
        .fill(v.window_fill)
        .stroke(v.widgets.noninteractive.bg_stroke)
        .corner_radius(CARD_RADIUS)
        .inner_margin(Margin::same(18))
}

/// Filled circle with a step number.
pub fn step_badge(ui: &mut egui::Ui, n: usize) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 16.0, ACCENT);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        n.to_string(),
        FontId::proportional(15.0),
        Color32::WHITE,
    );
}
