#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use hema_script_center::{app, i18n, settings};
use hema_ui::renderer;

/// Env var that pins a child process to one renderer.
const RENDERER_ENV: &str = "HEMA_SCRIPTCENTER_RENDERER";

fn main() {
    std::panic::set_hook(Box::new(|info| settings::log(&format!("panic: {info}"))));
    settings::log(&format!("start (v{})", env!("CARGO_PKG_VERSION")));

    let renderer = match renderer::role(RENDERER_ENV) {
        renderer::Role::Child(r) => r,
        renderer::Role::Parent => {
            let order = renderer::fallback_order(settings::load().renderer.as_deref());
            let ran = renderer::run_parent(
                RENDERER_ENV,
                order,
                settings::log,
                |name| {
                    let mut s = settings::load();
                    if s.renderer.as_deref() != Some(name) {
                        s.renderer = Some(name.to_string());
                        settings::save(&s);
                    }
                },
                |details| {
                    let log = settings::log_path().map(|p| p.display().to_string()).unwrap_or_default();
                    rfd::MessageDialog::new()
                        .set_title("hema Script Center")
                        .set_description(format!("{}\n\n{details}\n\n{log}", i18n::tr(settings::load().language).spawn_error))
                        .set_level(rfd::MessageLevel::Error)
                        .show();
                },
            );
            match ran {
                None => eframe::Renderer::Glow,
                Some(()) => unreachable!("run_parent exits the process"),
            }
        }
    };
    std::process::exit(run_child(renderer));
}

fn run_child(renderer: eframe::Renderer) -> i32 {
    settings::log(&format!("child renderer {renderer}"));
    let options = eframe::NativeOptions {
        renderer,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("hema Script Center")
            .with_inner_size([1100.0, 700.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "hema Script Center",
        options,
        Box::new(|cc| Ok(Box::new(app::ScriptCenterApp::new(settings::load(), &cc.egui_ctx)))),
    );
    match result {
        Ok(()) => 0,
        Err(e) => {
            settings::log(&format!("renderer {renderer} failed: {e}"));
            1
        }
    }
}
