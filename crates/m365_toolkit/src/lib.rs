pub mod app;
pub mod connect;
pub mod diag;
pub mod i18n;
pub mod inventory;
pub mod repair;

use hema_ui::shell::AppInfo;

pub static INFO: AppInfo = AppInfo {
    title: "hema M365 Toolkit",
    data_dir: "hema_m365Toolkit",
    renderer_env: "HEMA_M365_RENDERER",
    icon: egui_phosphor::regular::MICROSOFT_OUTLOOK_LOGO,
    version: env!("CARGO_PKG_VERSION"),
    size: [1100.0, 780.0],
    min_size: [820.0, 560.0],
};
