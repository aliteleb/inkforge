#![windows_subsystem = "windows"]
//! InkForge: an endless whiteboard (a Rust port of DWS Whiteboard).

mod board;
mod files;
mod i18n;
mod log;
mod pen;
mod setup;
mod single_instance;
mod store;
mod ui;
mod update;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // "InkForge Setup.exe", `--setup` or `--remove`: install or remove.
    if let Some(mode) = setup::mode(&args) {
        setup::run(mode);
        return;
    }

    // `--shot <page> <out.png> [ar] [arg]`: draw one screen to a PNG and quit
    // (development: checking layouts without clicking through the app).
    if let Some(i) = args.iter().position(|a| a == "--shot") {
        let get = |n: usize| args.get(i + n).cloned().unwrap_or_default();
        ui::shot(&get(1), &get(4), &get(2), get(3) == "ar");
        return;
    }

    // `--bench [strokes]`: time drawing a big board (development).
    if let Some(i) = args.iter().position(|a| a == "--bench") {
        ui::bench(args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(3000));
        return;
    }

    log::catch_crashes();
    // A board file to open (double-clicked in Explorer).
    let file = args.iter().find(|a| !a.starts_with("--")).map(std::path::PathBuf::from);
    let _guard = match single_instance::acquire(file.as_deref()) {
        single_instance::Role::Primary(g) => g,
        single_instance::Role::HandedOff => return,
    };
    log::info(&format!("InkForge {} started", env!("CARGO_PKG_VERSION")));
    ui::run(file);
}
