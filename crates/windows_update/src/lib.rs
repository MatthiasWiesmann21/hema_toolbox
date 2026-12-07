pub mod actions;
pub mod app;
pub mod i18n;
pub mod probe;

use hema_ui::shell::AppInfo;

pub static INFO: AppInfo = AppInfo {
    title: "hema Windows-Update",
    data_dir: "hema_windowsUpdate",
    renderer_env: "HEMA_WU_RENDERER",
    icon: egui_phosphor::regular::ARROWS_CLOCKWISE,
    version: env!("CARGO_PKG_VERSION"),
    size: [1100.0, 780.0],
    min_size: [820.0, 560.0],
};
