//! Server Monitor: process list (kill), server variables and status with a
//! live queries-per-second chart.

use crate::app::{Cx, Tab};
use crate::db::Db;
use crate::model::*;
use crate::theme::{self, Icon};
use crate::worker::{self, Pending};
use eframe::egui::{self, Color32, RichText, Ui};

pub struct MonitorTab {
    db: Db,
    sub: u8,
    procs: Vec<ProcessInfo>,
    plist: Option<Pending<Vec<ProcessInfo>>>,
    vars: Option<QueryResult>,
    vload: Option<Pending<QueryResult>>,
    status: Option<QueryResult>,
    sload: Option<Pending<QueryResult>>,
    filter: String,
    auto: bool,
    interval: f32,
    last: f64,
    sel: Option<String>,
    qps: Vec<f64>,
    last_q: Option<(f64, f64)>,
    qload: Option<Pending<f64>>,
    hide_sleep: bool,
    kill: Option<Pending<()>>,
}

impl MonitorTab {
    pub fn new(db: Db) -> Self {
        MonitorTab {
            db,
            sub: 0,
            procs: vec![],
            plist: None,
            vars: None,
            vload: None,
            status: None,
            sload: None,
            filter: String::new(),
            auto: true,
            interval: 3.0,
            last: -100.0,
            sel: None,
            qps: vec![],
            last_q: None,
            qload: None,
            hide_sleep: true,
            kill: None,
        }
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        let d = self.db.dialect();
        if self.plist.is_none() {
            let db = self.db.clone();
            self.plist = Some(worker::spawn(ctx, move || db.processes()));
        }
        if self.qload.is_none() && d != Dialect::Sqlite {
            let db = self.db.clone();
            self.qload = Some(worker::spawn(ctx, move || {
                let v = match d {
                    Dialect::MySql => db.query("SHOW GLOBAL STATUS LIKE 'Questions'")?.str_at(0, 1),
                    _ => db.scalar("SELECT SUM(xact_commit + xact_rollback) FROM pg_stat_database")?.unwrap_or_default(),
                };
                Ok(v.parse().unwrap_or(0.0))
            }));
        }
    }
}

impl Tab for MonitorTab {
    fn title(&self) -> String {
        format!("Monitor - {}", self.db.cfg.name)
    }
    fn icon(&self) -> Icon {
        Icon::Monitor
    }
    fn conn_id(&self) -> Option<String> {
        Some(self.db.cfg.id.clone())
    }
    fn key(&self) -> Option<String> {
        Some(format!("monitor:{}", self.db.cfg.id))
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let ctx = cx.egui.clone();
        let now = ctx.input(|i| i.time);
        if (self.auto && now - self.last > self.interval as f64) || self.last < 0.0 {
            self.last = now;
            self.refresh(&ctx);
        }
        if self.auto {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        if let Some(r) = worker::take(&mut self.plist) {
            match r {
                Ok(p) => self.procs = p,
                Err(e) => cx.toast(e, true),
            }
        }
        if let Some(Ok(q)) = worker::take(&mut self.qload) {
            if let Some((t0, q0)) = self.last_q {
                let dt = now - t0;
                if dt > 0.1 && q >= q0 {
                    self.qps.push((q - q0) / dt);
                    if self.qps.len() > 120 {
                        self.qps.remove(0);
                    }
                }
            }
            self.last_q = Some((now, q));
        }
        if let Some(r) = worker::take(&mut self.vload) {
            self.vars = r.ok();
        }
        if let Some(r) = worker::take(&mut self.sload) {
            self.status = r.ok();
        }
        if let Some(r) = worker::take(&mut self.kill) {
            match r {
                Ok(_) => cx.toast("Killed", false),
                Err(e) => cx.toast(e, true),
            }
            self.refresh(&ctx);
        }
        egui::Frame::new().fill(theme::toolbar_bg(ui)).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.sub, 0, "Process List");
                ui.selectable_value(&mut self.sub, 1, "Variables");
                ui.selectable_value(&mut self.sub, 2, "Status");
                theme::separator_v(ui);
                if theme::tool_button(ui, Icon::Refresh, "Refresh").clicked() {
                    self.refresh(&ctx);
                    self.vars = None;
                    self.status = None;
                }
                ui.checkbox(&mut self.auto, "Auto refresh");
                ui.add(egui::Slider::new(&mut self.interval, 1.0..=30.0).suffix(" s"));
                if self.sub == 0 {
                    ui.checkbox(&mut self.hide_sleep, "Hide idle");
                    let has = self.sel.is_some();
                    if theme::tool_button_enabled(ui, Icon::Stop, "Kill Query", has).clicked() {
                        let (db, id) = (self.db.clone(), self.sel.clone().unwrap());
                        self.kill = Some(worker::spawn(&ctx, move || db.kill(&id, true)));
                    }
                    if theme::tool_button_enabled(ui, Icon::Close, "Kill Connection", has).clicked() {
                        let (db, id) = (self.db.clone(), self.sel.clone().unwrap());
                        self.kill = Some(worker::spawn(&ctx, move || db.kill(&id, false)));
                    }
                } else {
                    ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("🔍 filter").desired_width(180.0));
                }
            });
        });
        let d = self.db.dialect();
        if d == Dialect::Sqlite {
            ui.label("SQLite is an embedded database: there is no server process list.");
        }
        match self.sub {
            0 => {
                // QPS sparkline
                if !self.qps.is_empty() {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 60.0), egui::Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
                    let max = self.qps.iter().cloned().fold(1.0, f64::max);
                    let n = self.qps.len();
                    let pts: Vec<egui::Pos2> = self
                        .qps
                        .iter()
                        .enumerate()
                        .map(|(i, v)| egui::pos2(rect.min.x + rect.width() * i as f32 / 119.0f32.max((n - 1) as f32).max(1.0), rect.max.y - 4.0 - (rect.height() - 8.0) * (*v / max) as f32))
                        .collect();
                    p.add(egui::Shape::line(pts, egui::Stroke::new(1.8_f32, theme::ACCENT)));
                    p.text(rect.min + egui::vec2(8.0, 6.0), egui::Align2::LEFT_TOP, format!("{} per second: {:.1}   (peak {:.1})", if d == Dialect::MySql { "Queries" } else { "Transactions" }, self.qps.last().unwrap_or(&0.0), max), egui::FontId::proportional(12.0), ui.visuals().text_color());
                }
                use egui_extras::{Column, TableBuilder};
                let list: Vec<&ProcessInfo> = self.procs.iter().filter(|p| !self.hide_sleep || !(p.command.eq_ignore_ascii_case("sleep") || p.state == "idle" || p.info.is_empty() && d == Dialect::Postgres)).collect();
                let mut clicked = None;
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .sense(egui::Sense::click())
                    .column(Column::initial(70.0))
                    .column(Column::initial(100.0))
                    .column(Column::initial(130.0))
                    .column(Column::initial(100.0))
                    .column(Column::initial(100.0))
                    .column(Column::initial(60.0))
                    .column(Column::initial(120.0))
                    .column(Column::remainder().clip(true))
                    .header(24.0, |mut h| {
                        for t in ["ID", "User", "Host", "Database", "Command", "Time", "State", "Info"] {
                            h.col(|ui| {
                                ui.strong(t);
                            });
                        }
                    })
                    .body(|b| {
                        b.rows(22.0, list.len(), |mut row| {
                            let p = list[row.index()];
                            row.set_selected(self.sel.as_deref() == Some(p.id.as_str()));
                            for v in [&p.id, &p.user, &p.host, &p.db, &p.command, &p.time, &p.state, &p.info] {
                                row.col(|ui| {
                                    ui.label(v.replace('\n', " "));
                                });
                            }
                            if row.response().clicked() {
                                clicked = Some(p.id.clone());
                            }
                        });
                    });
                if let Some(c) = clicked {
                    self.sel = Some(c);
                }
            }
            n => {
                let (slot, load) = if n == 1 { (&mut self.vars, &mut self.vload) } else { (&mut self.status, &mut self.sload) };
                if slot.is_none() && load.is_none() {
                    let db = self.db.clone();
                    let sql = match (d, n) {
                        (Dialect::MySql, 1) => "SHOW GLOBAL VARIABLES",
                        (Dialect::MySql, _) => "SHOW GLOBAL STATUS",
                        (Dialect::Postgres, 1) => "SELECT name, setting, unit, short_desc FROM pg_settings ORDER BY name",
                        (Dialect::Postgres, _) => "SELECT datname, numbackends, xact_commit, xact_rollback, blks_read, blks_hit, tup_returned, tup_fetched, tup_inserted, tup_updated, tup_deleted, deadlocks FROM pg_stat_database ORDER BY datname",
                        (Dialect::Sqlite, 1) => "SELECT name FROM pragma_pragma_list ORDER BY name",
                        (Dialect::Sqlite, _) => "SELECT * FROM pragma_database_list",
                    }
                    .to_string();
                    *load = Some(worker::spawn(&ctx, move || db.query(&sql)));
                }
                match slot {
                    None => {
                        ui.spinner();
                    }
                    Some(r) => {
                        let f = self.filter.to_lowercase();
                        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                            egui::Grid::new(("mv", n)).striped(true).show(ui, |ui| {
                                for c in &r.columns {
                                    ui.strong(&c.name);
                                }
                                ui.end_row();
                                for row in &r.rows {
                                    if !f.is_empty() && !row.iter().any(|c| c.as_text().to_lowercase().contains(&f)) {
                                        continue;
                                    }
                                    for c in row {
                                        ui.label(RichText::new(c.display().chars().take(120).collect::<String>()).color(if c.is_null() { Color32::GRAY } else { ui.visuals().text_color() }));
                                    }
                                    ui.end_row();
                                }
                            });
                        });
                    }
                }
            }
        }
    }
}
