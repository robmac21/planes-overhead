//! Planes Overhead: live flights around your house on the M5Stack
//! CardputerZero running Gh0st OS.
//!
//! The same binary runs in two roles:
//!   * no helper flag  -> the Gh0st app (UI)
//!   * --planes / --route / --map / --geocode / --locate
//!     -> a short-lived helper that does the blocking network work and prints
//!     tab-separated lines, which the UI reads through `cx.spawn`.

mod app;
mod config;
mod draw;
mod geo;
mod helper;
#[allow(dead_code)]
mod json;
mod types;

const HELPER_FLAGS: [&str; 5] = ["--planes", "--route", "--map", "--geocode", "--locate"];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(flag) = args.get(1) {
        if HELPER_FLAGS.contains(&flag.as_str()) {
            std::process::exit(helper::main(&args[1..]));
        }
    }
    gh0st_app::run(app::App::new());
}

/// Path of this binary, so the UI can start it as a helper.
pub fn exe() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "/usr/bin/planes-overhead".to_string())
}
