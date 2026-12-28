#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod ui;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    ui::run(path)
}
