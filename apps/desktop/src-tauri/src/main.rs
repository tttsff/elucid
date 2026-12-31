#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--version" | "-V")) {
        println!("elucid {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if let Err(error) = elucid::run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
