//! Wizards and tool windows.

pub mod automation;
pub mod backup;
pub mod datagen;
pub mod datasync;
pub mod dict;
pub mod er;
pub mod export;
pub mod history;
pub mod import;
pub mod monitor;
pub mod search;
pub mod sync;
pub mod templates;
pub mod transfer;
pub mod users;

use crate::app::{Cx, Loc};
use crate::db::Db;
use crate::model::*;
use crate::worker::{self, Pending, Progress};
use eframe::egui::{self, RichText, Ui};

/// Connection + database (+ schema for PostgreSQL) selector with lazy loading.
pub struct DbPicker {
    pub conn: Option<String>,
    pub db: Option<String>,
    pub schema: Option<String>,
    dbs: Vec<String>,
    schemas: Vec<String>,
    dload: Option<Pending<Vec<String>>>,
    sload: Option<Pending<Vec<String>>>,
    loaded_for: Option<String>,
    sloaded_for: Option<(String, String)>,
    pub err: Option<String>,
}

impl DbPicker {
    pub fn new(conn: Option<String>, db: Option<String>) -> Self {
        DbPicker { conn, db, schema: None, dbs: vec![], schemas: vec![], dload: None, sload: None, loaded_for: None, sloaded_for: None, err: None }
    }

    pub fn kind(&self, cx: &Cx) -> Option<DbKind> {
        self.conn.as_ref().and_then(|c| cx.conn(c)).map(|c| c.kind)
    }

    pub fn loc(&self, cx: &Cx) -> Option<Loc> {
        let c = self.conn.clone()?;
        let kind = self.kind(cx)?;
        let db = match kind {
            DbKind::Sqlite => self.db.clone().unwrap_or("main".into()),
            _ => self.db.clone()?,
        };
        let schema = if kind == DbKind::Postgres { Some(self.schema.clone().unwrap_or("public".into())) } else { None };
        Some(Loc::new(&c, &db, schema))
    }

    /// A fresh session (own connection) for background work.
    pub fn session(&self, cx: &Cx) -> Option<Db> {
        let loc = self.loc(cx)?;
        let cfg = cx.conn(&loc.conn_id)?;
        Some(Db::new(cfg, &loc.db))
    }

    /// Schema qualifier for TableRef.
    pub fn table_schema(&self, cx: &Cx) -> Option<String> {
        let loc = self.loc(cx)?;
        match self.kind(cx)? {
            DbKind::MySql | DbKind::MariaDb => Some(loc.db),
            DbKind::Postgres => loc.schema,
            DbKind::Sqlite => None,
        }
    }

    /// Returns true when the selection changed.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, salt: &str) -> bool {
        let mut changed = false;
        if let Some(r) = worker::take(&mut self.dload) {
            match r {
                Ok(v) => {
                    self.dbs = v;
                    self.err = None;
                }
                Err(e) => self.err = Some(e),
            }
        }
        if let Some(r) = worker::take(&mut self.sload) {
            self.schemas = r.unwrap_or_default();
        }
        // load db list when connection changes
        if self.conn != self.loaded_for {
            self.loaded_for = self.conn.clone();
            self.dbs.clear();
            if let Some(c) = self.conn.clone() {
                let known = cx.databases(&c);
                if !known.is_empty() {
                    self.dbs = known;
                } else if let Some(cfg) = cx.conn(&c).cloned() {
                    let root = if cfg.kind == DbKind::Sqlite { "main".to_string() } else { String::new() };
                    let db = Db::new(&cfg, &root);
                    self.dload = Some(worker::spawn(&cx.egui, move || {
                        let r = db.list_databases();
                        db.close();
                        r
                    }));
                }
            }
        }
        ui.horizontal(|ui| {
            ui.label("Connection");
            let name = self.conn.as_ref().and_then(|c| cx.conn(c)).map(|c| c.name.clone()).unwrap_or("Select…".into());
            egui::ComboBox::from_id_salt((salt, "conn")).selected_text(name).width(180.0).show_ui(ui, |ui| {
                for c in cx.cfg.connections.clone() {
                    if ui.selectable_label(self.conn.as_deref() == Some(c.id.as_str()), format!("{}  ({})", c.name, c.kind.label())).clicked() {
                        self.conn = Some(c.id.clone());
                        self.db = if c.kind == DbKind::Sqlite { Some("main".into()) } else { None };
                        self.schema = None;
                        changed = true;
                    }
                }
            });
            ui.label("Database");
            egui::ComboBox::from_id_salt((salt, "db")).selected_text(self.db.clone().unwrap_or("Select…".into())).width(160.0).show_ui(ui, |ui| {
                for d in &self.dbs {
                    if ui.selectable_label(self.db.as_deref() == Some(d.as_str()), d).clicked() {
                        self.db = Some(d.clone());
                        self.schema = None;
                        changed = true;
                    }
                }
            });
            if self.dload.is_some() {
                ui.spinner();
            }
            if self.kind(cx) == Some(DbKind::Postgres) {
                if let (Some(c), Some(d)) = (self.conn.clone(), self.db.clone()) {
                    if self.sloaded_for.as_ref() != Some(&(c.clone(), d.clone())) {
                        self.sloaded_for = Some((c.clone(), d.clone()));
                        if let Some(cfg) = cx.conn(&c).cloned() {
                            let db = Db::new(&cfg, &d);
                            self.sload = Some(worker::spawn(&cx.egui, move || {
                                let r = db.list_schemas();
                                db.close();
                                r
                            }));
                        }
                    }
                    ui.label("Schema");
                    egui::ComboBox::from_id_salt((salt, "schema")).selected_text(self.schema.clone().unwrap_or("public".into())).width(120.0).show_ui(ui, |ui| {
                        for s in &self.schemas {
                            if ui.selectable_label(self.schema.as_deref().unwrap_or("public") == s, s).clicked() {
                                self.schema = Some(s.clone());
                                changed = true;
                            }
                        }
                    });
                }
            }
        });
        if let Some(e) = &self.err {
            ui.colored_label(egui::Color32::from_rgb(200, 60, 50), e);
        }
        changed
    }
}

/// Checklist of tables loaded for a picker selection.
#[derive(Default)]
pub struct TableList {
    pub items: Vec<(String, ObjKind, bool)>,
    load: Option<Pending<Vec<ObjInfo>>>,
    for_loc: Option<Loc>,
    pub filter: String,
}

impl TableList {
    pub fn sync(&mut self, cx: &Cx, picker: &DbPicker, preselect: &[String], include_views: bool) {
        if let Some(r) = worker::take(&mut self.load) {
            if let Ok(v) = r {
                self.items = v
                    .into_iter()
                    .filter(|o| o.kind == ObjKind::Table || (include_views && o.kind == ObjKind::View))
                    .map(|o| {
                        let sel = preselect.is_empty() || preselect.contains(&o.name);
                        (o.name, o.kind, sel)
                    })
                    .collect();
            }
        }
        let loc = picker.loc(cx);
        if loc != self.for_loc {
            self.for_loc = loc.clone();
            self.items.clear();
            if let (Some(l), Some(db)) = (loc, picker.session(cx)) {
                let schema = l.schema.clone();
                self.load = Some(worker::spawn(&cx.egui, move || {
                    let r = db.list_objects(schema.as_deref());
                    db.close();
                    r
                }));
            }
        }
    }
    pub fn loading(&self) -> bool {
        self.load.is_some()
    }
    pub fn selected(&self) -> Vec<String> {
        self.items.iter().filter(|i| i.2).map(|i| i.0.clone()).collect()
    }
    pub fn ui(&mut self, ui: &mut Ui, height: f32) {
        ui.horizontal(|ui| {
            if ui.small_button("Select all").clicked() {
                self.items.iter_mut().for_each(|i| i.2 = true);
            }
            if ui.small_button("None").clicked() {
                self.items.iter_mut().for_each(|i| i.2 = false);
            }
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("filter").desired_width(140.0));
            ui.label(RichText::new(format!("{} of {} selected", self.items.iter().filter(|i| i.2).count(), self.items.len())).small());
            if self.load.is_some() {
                ui.spinner();
            }
        });
        let f = self.filter.to_lowercase();
        egui::ScrollArea::vertical().id_salt(ui.id().with("tlist")).max_height(height).show(ui, |ui| {
            for (name, kind, sel) in self.items.iter_mut() {
                if !f.is_empty() && !name.to_lowercase().contains(&f) {
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.checkbox(sel, "");
                    crate::theme::icon(ui, crate::app::obj_icon(*kind), 14.0);
                    ui.label(name.as_str());
                });
            }
        });
    }
}

/// Shows a progress bar + log for a running job.
pub fn progress_ui(ui: &mut Ui, p: &Option<Progress>, height: f32) {
    if let Some(p) = p {
        let st = p.state();
        ui.add(egui::ProgressBar::new(st.frac).show_percentage().animate(!st.done));
        egui::ScrollArea::vertical().id_salt(ui.id().with("plog")).max_height(height).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| {
            for l in &st.log {
                let col = if l.contains("ERROR") { egui::Color32::from_rgb(200, 60, 50) } else { ui.visuals().text_color() };
                ui.label(RichText::new(l).monospace().small().color(col));
            }
        });
    }
}

pub fn running(p: &Option<Progress>) -> bool {
    p.as_ref().map(|p| !p.state().done).unwrap_or(false)
}

/// Fetch all rows of a table in pages, calling `f` for every page.
pub fn for_each_page(db: &Db, t: &TableRef, page: usize, order_by: &[String], mut f: impl FnMut(&QueryResult) -> Result<bool, String>) -> Result<(), String> {
    let d = db.dialect();
    let order = if order_by.is_empty() { String::new() } else { format!(" ORDER BY {}", order_by.iter().map(|c| d.q(c)).collect::<Vec<_>>().join(", ")) };
    let mut off = 0;
    loop {
        let r = db.query(&format!("SELECT * FROM {}{}{}", t.sql(d), order, d.limit(page, off)))?;
        let n = r.rows.len();
        if n > 0 && !f(&r)? {
            break;
        }
        if n < page {
            break;
        }
        off += page;
    }
    Ok(())
}
