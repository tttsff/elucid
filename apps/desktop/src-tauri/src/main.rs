#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(error) = engine_desktop::run() {
        eprintln!("engine-desktop: {error}");
        std::process::exit(1);
    }
}
