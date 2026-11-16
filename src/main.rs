#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod collection_ui;
mod collections;
mod control;
mod download;
mod history;
mod library;
mod model;
mod progress;
mod sorting;
mod ui;
fn main() {
    if let Err(e) = ui::run() {
        eprintln!("{e:#}");
    }
}
