#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    hema_ui::shell::run(&hema_printer_toolkit::INFO, |shell| Box::new(hema_printer_toolkit::app::PrinterApp::new(shell)));
}
