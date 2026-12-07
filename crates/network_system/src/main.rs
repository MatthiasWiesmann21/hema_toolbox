#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    hema_ui::shell::run(&hema_network_system::INFO, |shell| Box::new(hema_network_system::app::NetSysApp::new(shell)));
}
