#![cfg_attr(windows, windows_subsystem = "windows")]
mod audio;
mod capture;
mod export;
mod media;
mod mixer;
mod project;
mod record;
mod render;
mod scale;
mod text;
mod wave;
mod cli;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = cli::run(&args) {
        std::process::exit(code);
    }
}
