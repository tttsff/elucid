#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--version" | "-V")) {
        println!("elucid {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.first().map(String::as_str) == Some("stories-mcp") {
        let result = engine::story_mcp_project(&args[1..]).and_then(|project| {
            let data_dir = engine::story_mcp_data_dir(&args[1..])?;
            engine::run_story_mcp_stdio(&project, &data_dir)
        });
        if let Err(error) = result {
            eprintln!("elucid stories-mcp: {error}");
            std::process::exit(1);
        }
        return;
    }
    if args.first().map(String::as_str) == Some("stories") {
        if let Err(error) = engine::run_story_cli(&args[1..]) {
            eprintln!("elucid stories: {error}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(error) = elucid::run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
