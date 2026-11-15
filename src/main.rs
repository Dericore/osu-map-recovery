#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod control;
mod download;
mod history;
mod library;
mod model;
mod sorting;
mod ui;
fn main() {
    if let Err(e) = ui::run() {
        eprintln!("{e:#}");
    }
}
