//! Find in Database: search text across all tables (data, column names, object names).

use super::{DbPicker, TableList};
use crate::app::{Action, Cx, Tool};
use crate::model::*;
use crate::worker::{self, Pending, Progress};
use eframe::egui::{self, RichText, Ui};

#[derive(Clone)]
struct Hit {
    table: String,
    column: String,
    count: i64,
    filter: String,
}

pub struct SearchTool {
    picker: DbPicker,
    tables: TableList,
    text: String,
    exact: bool,
    scope_data: bool,
    scope_names: bool,
    job: Option<Pending<Vec<Hit>>>,
    progress: Option<Progress>,
    hits: Vec<Hit>,
}

impl SearchTool {
    pub fn new(conn: Option<String>, db: Option<String>) -> Self {
        SearchTool { picker: DbPicker::new(conn, db), tables: TableList::default(), text: String::new(), exact: false, scope_data: true, scope_names: true, job: None, progress: None, hits: vec![] }
    }
}

impl Tool for SearchTool {
    fn title(&self) -> String {
        "Find in Database".into()
    }
    fn size(&self) -> [f32; 2] {
        [760.0, 580.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if let Some(r) = worker::take(&mut self.job) {
            match r {
                Ok(h) => self.hits = h,
                Err(e) => cx.toast(e, true),
            }
        }
        self.picker.ui(ui, cx, "search");
        self.tables.sync(cx, &self.picker, &[], false);
        egui::CollapsingHeader::new("Tables to search").default_open(false).show(ui, |ui| self.tables.ui(ui, 120.0));
        ui.horizontal(|ui| {
            ui.label("Find");
            let r = ui.add(egui::TextEdit::singleline(&mut self.text).desired_width(260.0).hint_text("text to search"));
            ui.checkbox(&mut self.exact, "Whole value");
            ui.checkbox(&mut self.scope_data, "Data");
            ui.checkbox(&mut self.scope_names, "Table / column names");
            let go = ui.add_enabled(self.job.is_none() && !self.text.is_empty() && self.picker.loc(cx).is_some(), egui::Button::new(RichText::new("Find").strong())).clicked()
                || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if go && self.job.is_none() {
                if let Some(db) = self.picker.session(cx) {
                    let p = Progress::new(&cx.egui);
                    self.progress = Some(p.clone());
                    let (text, exact, data, names, tables, schema) = (self.text.clone(), self.exact, self.scope_data, self.scope_names, self.tables.selected(), self.picker.table_schema(cx));
                    let pg_schema = self.picker.loc(cx).and_then(|l| l.schema);
                    self.job = Some(worker::spawn(&cx.egui, move || {
                        let d = db.dialect();
                        let mut hits = vec![];
                        let cols = db.schema_columns(pg_schema.as_deref())?;
                        let tl = text.to_lowercase();
                        let n = cols.len().max(1);
                        for (i, (t, cs)) in cols.iter().enumerate() {
                            if !tables.contains(t) {
                                continue;
                            }
                            if names {
                                if t.to_lowercase().contains(&tl) {
                                    hits.push(Hit { table: t.clone(), column: "(table name)".into(), count: 1, filter: String::new() });
                                }
                                for c in cs {
                                    if c.name.to_lowercase().contains(&tl) {
                                        hits.push(Hit { table: t.clone(), column: format!("{} (column name)", c.name), count: 1, filter: String::new() });
                                    }
                                }
                            }
                            if data {
                                let tref = TableRef::new(schema.clone(), t);
                                for c in cs.iter().filter(|c| is_text_type(&c.data_type) && !c.data_type.to_lowercase().contains("enum")) {
                                    let col = d.q(&c.name);
                                    let cond = if exact {
                                        format!("{} = {}", col, d.lit(&text))
                                    } else {
                                        let pat = d.lit(&format!("%{}%", text.replace('%', "\\%").replace('_', "\\_")));
                                        match d {
                                            Dialect::Postgres => format!("CAST({} AS TEXT) ILIKE {}", col, pat),
                                            Dialect::MySql => format!("{} LIKE {}", col, pat),
                                            Dialect::Sqlite => format!("{} LIKE {} ESCAPE '\\'", col, pat),
                                        }
                                    };
                                    match db.scalar(&format!("SELECT COUNT(*) FROM {} WHERE {}", tref.sql(d), cond)) {
                                        Ok(Some(n)) => {
                                            let n: i64 = n.parse().unwrap_or(0);
                                            if n > 0 {
                                                hits.push(Hit { table: t.clone(), column: c.name.clone(), count: n, filter: cond });
                                            }
                                        }
                                        Ok(None) => {}
                                        Err(e) => p.log(format!("{}.{}: {}", t, c.name, e)),
                                    }
                                }
                            }
                            p.set((i + 1) as f32 / n as f32);
                        }
                        db.close();
                        p.finish();
                        Ok(hits)
                    }));
                }
            }
            if self.job.is_some() {
                ui.spinner();
            }
        });
        if let Some(p) = &self.progress {
            if self.job.is_some() {
                ui.add(egui::ProgressBar::new(p.state().frac).show_percentage());
            }
        }
        ui.separator();
        ui.label(format!("{} result(s) — double-click a data result to open the matching rows", self.hits.len()));
        let loc = self.picker.loc(cx);
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("hits").striped(true).num_columns(3).show(ui, |ui| {
                ui.strong("Table");
                ui.strong("Column");
                ui.strong("Matches");
                ui.end_row();
                for h in &self.hits {
                    let r = ui.add(egui::Label::new(&h.table).sense(egui::Sense::click()));
                    ui.label(&h.column);
                    ui.label(h.count.to_string());
                    ui.end_row();
                    if r.double_clicked() {
                        if let Some(l) = &loc {
                            if h.filter.is_empty() {
                                cx.actions.push(Action::OpenData(l.clone(), h.table.clone()));
                            } else {
                                cx.actions.push(Action::OpenDataWhere(l.clone(), h.table.clone(), h.filter.clone()));
                            }
                        }
                    }
                }
            });
        });
    }
}
