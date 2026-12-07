#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    hema_ui::shell::run(&hema_m365_toolkit::INFO, |shell| Box::new(hema_m365_toolkit::app::M365App::new(shell)));
}
