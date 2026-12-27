#![cfg_attr(windows, windows_subsystem = "windows")]
mod audio;
mod board;
#[cfg(target_os = "linux")]
mod bundled;
mod canvas;
mod card;
mod captions;
mod capture;
mod effects;
mod export;
mod film;
mod gpu;
mod joins;
mod keys;
mod log;
#[cfg(target_os = "macos")]
mod mac;
mod media;
mod mixer;
mod mouse;
mod names;
mod notes;
mod paint;
mod person;
mod player;
mod project;
mod record;
mod render;
mod scale;
mod scenes;
mod settings;
mod sounds;
mod speech;
mod styles;
mod text;
mod track;
mod ui;
mod wave;
mod window;
mod cli;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--test-card") {
        return card::test(&args[1..]);
    }
    if let Some(code) = cli::run(&args) {
        std::process::exit(code);
    }
    #[cfg(target_os = "linux")]
    bundled::load();
    #[cfg(target_os = "macos")]
    mac::start(args.first().is_some_and(|a| a == "--board" || a == "--notes"));
    let r = match args.first().map(|a| a.as_str()) {
        Some("--board") => board::run(&args[1..]),
        Some("--notes") => notes::run(),
        _ => ui::run(args.first().map(Into::into)),
    };
    if let Err(e) = r {
        eprintln!("zigframe: {e}");
        rfd::MessageDialog::new().set_title("Zigframe").set_description(&e).set_level(rfd::MessageLevel::Error).show();
        std::process::exit(1);
    }
}
