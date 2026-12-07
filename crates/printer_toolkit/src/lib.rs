pub mod actions;
pub mod app;
pub mod i18n;
pub mod printers;

use hema_ui::shell::AppInfo;

pub static INFO: AppInfo = AppInfo {
    title: "hema Drucker-Toolkit",
    data_dir: "hema_printerToolkit",
    renderer_env: "HEMA_PRINTER_RENDERER",
    icon: egui_phosphor::regular::PRINTER,
    version: env!("CARGO_PKG_VERSION"),
    size: [1100.0, 780.0],
    min_size: [820.0, 560.0],
};
