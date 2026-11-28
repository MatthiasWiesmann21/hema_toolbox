//! Languages shared by all hema apps. Each app keeps its own `Tr` struct
//! with translated strings; this enum and the placeholder helper are common.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Lang {
    #[default]
    De,
    En,
    Fr,
    Es,
    It,
}

impl Lang {
    pub const ALL: [Lang; 5] = [Lang::De, Lang::En, Lang::Fr, Lang::Es, Lang::It];

    pub fn native_name(self) -> &'static str {
        match self {
            Lang::De => "Deutsch",
            Lang::En => "English",
            Lang::Fr => "Français",
            Lang::Es => "Español",
            Lang::It => "Italiano",
        }
    }
}

/// Replaces `{key}` placeholders in `template`.
pub fn fmt(template: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    args.iter().fold(template.to_string(), |s, (k, v)| {
        s.replace(&format!("{{{k}}}"), &v.to_string())
    })
}

/// Language + theme picker row for app headers, shared look across apps.
pub mod picker {
    use super::Lang;
    use crate::theme;
    use eframe::egui;
    use egui_phosphor::regular as icon;

    /// Returns the newly chosen language when it changed.
    pub fn language_picker(ui: &mut egui::Ui, current: Lang, tooltip: &str) -> Option<Lang> {
        let mut chosen = current;
        egui::ComboBox::from_id_salt("language")
            .selected_text(format!("{}  {}", icon::GLOBE, current.native_name()))
            .width(130.0)
            .show_ui(ui, |ui| {
                for lang in Lang::ALL {
                    ui.selectable_value(&mut chosen, lang, lang.native_name());
                }
            })
            .response
            .on_hover_text(tooltip);
        (chosen != current).then_some(chosen)
    }

    /// Theme cycle button. Returns the next mode when clicked.
    pub fn theme_button(
        ui: &mut egui::Ui,
        current: crate::ThemeMode,
        names: (&str, &str, &str),
        tip_template: &str,
    ) -> Option<crate::ThemeMode> {
        use crate::lang::fmt;
        let (glyph, name) = match current {
            crate::ThemeMode::System => (icon::CIRCLE_HALF, names.0),
            crate::ThemeMode::Light => (icon::SUN, names.1),
            crate::ThemeMode::Dark => (icon::MOON, names.2),
        };
        if ui
            .add(theme::icon_button(glyph))
            .on_hover_text(fmt(tip_template, &[("name", &name)]))
            .clicked()
        {
            return Some(current.next());
        }
        None
    }
}
