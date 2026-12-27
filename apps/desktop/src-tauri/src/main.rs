#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(error) = avy_mic_desktop_lib::run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
