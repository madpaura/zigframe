#![cfg_attr(windows, windows_subsystem = "windows")]
mod audio;
#[cfg(target_os = "linux")]
mod bundled;
mod captions;
mod capture;
mod effects;
mod export;
mod keys;
mod media;
mod mixer;
mod mouse;
mod paint;
mod person;
mod player;
mod project;
mod record;
mod render;
mod scale;
mod settings;
mod sounds;
mod speech;
mod text;
mod track;
mod ui;
mod wave;
mod cli;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = cli::run(&args) {
        std::process::exit(code);
    }
    #[cfg(target_os = "linux")]
    bundled::load();
    if let Err(e) = ui::run(args.first().map(Into::into)) {
        eprintln!("zipreel: {e}");
        rfd::MessageDialog::new().set_title("Zipreel").set_description(&e).set_level(rfd::MessageLevel::Error).show();
        std::process::exit(1);
    }
}
