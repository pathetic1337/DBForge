//! DBForge — a free, open-source database GUI for MySQL, MariaDB, PostgreSQL and SQLite.
#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(dead_code, deprecated)]

mod about;
mod app;
mod conn_dialog;
mod db;
mod explain;
mod files;
mod grid;
mod highlight;
mod model;
mod pgtls;
mod sqlgen;
mod sqlutil;
mod tab_data;
mod tab_designer;
mod tab_query;
mod theme;
mod tools;
mod worker;

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("DBForge")
            .with_inner_size([1360.0, 840.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(std::sync::Arc::new(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_else(|_| theme::app_icon()))),
        ..Default::default()
    };
    eframe::run_native("DBForge", opts, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
