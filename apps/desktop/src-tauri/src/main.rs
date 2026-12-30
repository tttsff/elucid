#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(error) = elucid::run() {
        eprintln!("elucid: {error}");
        std::process::exit(1);
    }
}
