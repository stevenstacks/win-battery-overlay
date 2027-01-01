#![windows_subsystem = "windows"]

mod alerts;
mod config;
mod demo;
mod devices;
mod model;
mod ui;
mod worker;

use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};

fn main() -> windows::core::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--list") => {
            // A GUI exe has no console of its own.
            let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
            for device in devices::Scanner::default().poll() {
                println!("{device:?}");
            }
            Ok(())
        }
        Some("--demo") => ui::run(config::Config::default(), demo::spawn),
        _ => {
            let config = config::Config::load();
            let worker_config = config.clone();
            ui::run(config, move |notify| worker::spawn(&worker_config, notify))
        }
    }
}
