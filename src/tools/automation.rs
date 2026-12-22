//! Automation: scheduled backups, SQL jobs and CSV exports that run while
//! DBForge is open.

use crate::app::{Cx, Tool};
use crate::db::Db;
use crate::model::*;
use crate::worker::{self, Pending};
use eframe::egui::{self, RichText, Ui};
use std::collections::HashMap;

#[derive(Default)]
pub struct Runner {
    last_check: f64,
    running: HashMap<String, Pending<String>>,
    pub log: Vec<String>,
}

fn due(job: &AutomationJob) -> bool {
    if !job.enabled || job.conn_id.is_empty() {
        return false;
    }
    let now = chrono::Local::now().naive_local();
    let last = chrono::NaiveDateTime::parse_from_str(&job.last_run, "%Y-%m-%d %H:%M:%S").ok();
    if job.every_minutes > 0 {
        match last {
            None => true,
            Some(l) => (now - l).num_minutes() >= job.every_minutes as i64,
        }
    } else {
        let Ok(t) = chrono::NaiveTime::parse_from_str(job.daily_at.trim(), "%H:%M") else { return false };
        let today_at = now.date().and_time(t);
        now >= today_at && last.map(|l| l < today_at).unwrap_or(true)
    }
}

pub fn run_job(job: &AutomationJob, cfg: &ConnConfig) -> Result<String, String> {
    let dbname = if cfg.kind == DbKind::Sqlite { "main".to_string() } else { job.db.clone() };
    let db = Db::new(cfg, &dbname);
    let r = (|| -> Result<String, String> {
        match job.kind {
            JobKind::Backup => {
                let name = format!("{}_{}.sql.gz", if dbname.is_empty() { "backup" } else { &dbname }, chrono::Local::now().format("%Y%m%d_%H%M%S"));
                let path = std::path::PathBuf::from(&job.out_dir).join(name);
                let schema = if cfg.kind == DbKind::Postgres { Some("public") } else { None };
                let size = crate::tools::backup::dump_to_file(&db, schema, None, &Default::default(), &path, None)?;
                Ok(format!("backup {} ({})", path.display(), fmt_size(size as i64)))
            }
            JobKind::RunSql => {
                let mut errs = vec![];
                let (ok, bad) = db.exec_script(&job.payload, true, |_, _, s, r| {
                    if let Err(e) = r {
                        errs.push(format!("{} — {}", s.chars().take(60).collect::<String>(), e));
                    }
                });
                if bad > 0 {
                    Err(format!("{} ok, {} failed: {}", ok, bad, errs.join("; ")))
                } else {
                    Ok(format!("{} statement(s) executed", ok))
                }
            }
            JobKind::ExportCsv => {
                let t = TableRef::new(db.default_schema(None), job.payload.trim());
                let path = std::path::PathBuf::from(&job.out_dir).join(format!("{}_{}.csv", job.payload.trim(), chrono::Local::now().format("%Y%m%d_%H%M%S")));
                let opts = crate::tools::export::Opts { fmt: crate::tools::export::Fmt::Csv, header: true, delimiter: ",".into(), null_text: String::new(), dialect: db.dialect(), mask: String::new() };
                let mut w: Option<crate::tools::export::Writer> = None;
                crate::tools::for_each_page(&db, &t, 5000, &[], |page| {
                    if w.is_none() {
                        w = Some(crate::tools::export::Writer::create(&path, &opts, &t.name, &page.columns)?);
                    }
                    w.as_mut().unwrap().write_rows(&page.rows)?;
                    Ok(true)
                })?;
                let n = match w {
                    Some(w) => w.finish()?,
                    None => 0,
                };
                Ok(format!("exported {} rows to {}", n, path.display()))
            }
        }
    })();
    db.close();
    r
}

impl Runner {
    /// Called every frame; returns toast messages.
    pub fn tick(&mut self, ctx: &egui::Context, cfg: &mut AppConfig) -> Vec<(String, bool)> {
        let mut msgs = vec![];
        let ids: Vec<String> = self.running.keys().cloned().collect();
        for id in ids {
            if let Some(r) = self.running.get_mut(&id).and_then(|p| p.poll()) {
                self.running.remove(&id);
                if let Some(j) = cfg.jobs.iter_mut().find(|j| j.id == id) {
                    let (status, err) = match r {
                        Ok(m) => (format!("OK — {}", m), false),
                        Err(e) => (format!("FAILED — {}", e), true),
                    };
                    j.last_status = status.clone();
                    self.log.push(format!("[{}] {}: {}", now_str(), j.name, status));
                    msgs.push((format!("Automation '{}': {}", j.name, status), err));
                }
                cfg.save();
            }
        }
        let now = ctx.input(|i| i.time);
        if now - self.last_check < 15.0 && self.last_check > 0.0 {
            if cfg.jobs.iter().any(|j| j.enabled) {
                ctx.request_repaint_after(std::time::Duration::from_secs(15));
            }
            return msgs;
        }
        self.last_check = now.max(0.001);
        let mut changed = false;
        for j in cfg.jobs.iter_mut() {
            if self.running.contains_key(&j.id) || !due(j) {
                continue;
            }
            if let Some(c) = cfg.connections.iter().find(|c| c.id == j.conn_id).cloned() {
                let job = j.clone();
                j.last_run = now_str();
                changed = true;
                self.running.insert(j.id.clone(), worker::spawn(ctx, move || run_job(&job, &c)));
            }
        }
        if changed {
            cfg.save();
        }
        msgs
    }
}

#[derive(Default)]
pub struct AutomationTool {
    sel: Option<usize>,
    run_now: Option<Pending<String>>,
    last_msg: String,
}

impl Tool for AutomationTool {
    fn scroll(&self) -> bool {
        false
    }
    fn title(&self) -> String {
        "Automation".into()
    }
    fn size(&self) -> [f32; 2] {
        [820.0, 560.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if let Some(r) = worker::take(&mut self.run_now) {
            self.last_msg = match r {
                Ok(m) => format!("OK — {}", m),
                Err(e) => format!("FAILED — {}", e),
            };
        }
        ui.label(RichText::new("Jobs run in the background while DBForge is open. Times use this computer's clock.").color(crate::theme::weak(ui)));
        ui.horizontal(|ui| {
            if ui.button("➕ New job").clicked() {
                let mut j = AutomationJob::default();
                j.conn_id = cx.cfg.connections.first().map(|c| c.id.clone()).unwrap_or_default();
                cx.cfg.jobs.push(j);
                self.sel = Some(cx.cfg.jobs.len() - 1);
                cx.cfg.save();
            }
            if let Some(i) = self.sel {
                if ui.button("🗑 Delete").clicked() && i < cx.cfg.jobs.len() {
                    cx.cfg.jobs.remove(i);
                    self.sel = None;
                    cx.cfg.save();
                }
            }
        });
        ui.separator();
        egui::SidePanel::left(ui.id().with("jobs")).resizable(true).default_width(260.0).show_inside(ui, |ui| {
            for (i, j) in cx.cfg.jobs.iter().enumerate() {
                let label = format!("{} {}", if j.enabled { "●" } else { "○" }, j.name);
                if ui.selectable_label(self.sel == Some(i), label).clicked() {
                    self.sel = Some(i);
                }
                if !j.last_status.is_empty() {
                    ui.label(RichText::new(format!("   {} {}", j.last_run, j.last_status.chars().take(40).collect::<String>())).small().color(crate::theme::weak(ui)));
                }
            }
            if cx.cfg.jobs.is_empty() {
                ui.label(RichText::new("No jobs yet").color(crate::theme::weak(ui)));
            }
        });
        let Some(i) = self.sel.filter(|i| *i < cx.cfg.jobs.len()) else {
            ui.label("Select or create a job");
            return;
        };
        let conns = cx.cfg.connections.clone();
        let mut changed = false;
        let mut run = false;
        {
            let j = &mut cx.cfg.jobs[i];
            egui::Grid::new("job").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Name");
                changed |= ui.text_edit_singleline(&mut j.name).changed();
                ui.end_row();
                ui.label("Enabled");
                changed |= ui.checkbox(&mut j.enabled, "").changed();
                ui.end_row();
                ui.label("Task");
                ui.horizontal(|ui| {
                    changed |= ui.radio_value(&mut j.kind, JobKind::Backup, "Backup database").changed();
                    changed |= ui.radio_value(&mut j.kind, JobKind::RunSql, "Run SQL").changed();
                    changed |= ui.radio_value(&mut j.kind, JobKind::ExportCsv, "Export table to CSV").changed();
                });
                ui.end_row();
                ui.label("Connection");
                egui::ComboBox::from_id_salt("jobconn").selected_text(conns.iter().find(|c| c.id == j.conn_id).map(|c| c.name.clone()).unwrap_or("Select…".into())).show_ui(ui, |ui| {
                    for c in &conns {
                        changed |= ui.selectable_value(&mut j.conn_id, c.id.clone(), &c.name).changed();
                    }
                });
                ui.end_row();
                ui.label("Database");
                changed |= ui.text_edit_singleline(&mut j.db).changed();
                ui.end_row();
                match j.kind {
                    JobKind::RunSql => {
                        ui.label("SQL");
                        changed |= ui.add(egui::TextEdit::multiline(&mut j.payload).code_editor().desired_rows(5).desired_width(420.0)).changed();
                        ui.end_row();
                    }
                    JobKind::ExportCsv => {
                        ui.label("Table");
                        changed |= ui.text_edit_singleline(&mut j.payload).changed();
                        ui.end_row();
                    }
                    JobKind::Backup => {}
                }
                if j.kind != JobKind::RunSql {
                    ui.label("Output folder");
                    ui.vertical(|ui| {
                        ui.set_width(420.0);
                        let before = j.out_dir.clone();
                        crate::files::folder_field(ui, &mut j.out_dir);
                        changed |= before != j.out_dir;
                    });
                    ui.end_row();
                }
                ui.label("Schedule");
                ui.horizontal(|ui| {
                    let mut every = j.every_minutes > 0;
                    if ui.radio(every, "Every").clicked() {
                        every = true;
                        if j.every_minutes == 0 {
                            j.every_minutes = 60;
                        }
                        changed = true;
                    }
                    ui.add_enabled(every, egui::DragValue::new(&mut j.every_minutes).range(1..=10080).suffix(" min"));
                    if ui.radio(!every, "Daily at").clicked() {
                        j.every_minutes = 0;
                        changed = true;
                    }
                    changed |= ui.add_enabled(!every, egui::TextEdit::singleline(&mut j.daily_at).desired_width(60.0)).changed();
                });
                ui.end_row();
                ui.label("Last run");
                ui.label(format!("{}  {}", j.last_run, j.last_status));
                ui.end_row();
            });
            if ui.button("▶ Run now").clicked() {
                run = true;
            }
        }
        if run {
            let job = cx.cfg.jobs[i].clone();
            if let Some(c) = conns.iter().find(|c| c.id == job.conn_id).cloned() {
                self.last_msg = "Running…".into();
                self.run_now = Some(worker::spawn(&cx.egui, move || run_job(&job, &c)));
            }
        }
        if !self.last_msg.is_empty() {
            ui.label(&self.last_msg);
        }
        if changed {
            cx.cfg.save();
        }
    }
}
