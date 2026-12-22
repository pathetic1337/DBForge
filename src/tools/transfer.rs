//! Data Transfer: copy tables (structure and/or data) between any two
//! connections, including across MySQL / MariaDB / PostgreSQL / SQLite.

use super::{progress_ui, running, DbPicker, TableList};
use crate::app::{Action, Cx, Tool};
use crate::model::*;
use crate::worker::Progress;
use eframe::egui::{self, RichText, Ui};

pub struct TransferTool {
    src: DbPicker,
    dst: DbPicker,
    tables: TableList,
    create: bool,
    drop: bool,
    data: bool,
    truncate: bool,
    fks: bool,
    batch: usize,
    continue_on_error: bool,
    progress: Option<Progress>,
}

impl TransferTool {
    pub fn new(conn: Option<String>, db: Option<String>) -> Self {
        TransferTool {
            src: DbPicker::new(conn, db),
            dst: DbPicker::new(None, None),
            tables: TableList::default(),
            create: true,
            drop: false,
            data: true,
            truncate: false,
            fks: true,
            batch: 500,
            continue_on_error: true,
            progress: None,
        }
    }
}

impl Tool for TransferTool {
    fn title(&self) -> String {
        "Data Transfer".into()
    }
    fn size(&self) -> [f32; 2] {
        [780.0, 640.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let busy = running(&self.progress);
        ui.strong("Source");
        self.src.ui(ui, cx, "tr_src");
        self.tables.sync(cx, &self.src, &[], false);
        self.tables.ui(ui, 160.0);
        ui.separator();
        ui.strong("Target");
        self.dst.ui(ui, cx, "tr_dst");
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.create, "Create tables");
            ui.add_enabled(self.create, egui::Checkbox::new(&mut self.drop, "Drop target tables first"));
            ui.checkbox(&mut self.data, "Copy data");
            ui.add_enabled(self.data && !self.drop, egui::Checkbox::new(&mut self.truncate, "Empty target tables before copy"));
            ui.add_enabled(self.create, egui::Checkbox::new(&mut self.fks, "Create foreign keys"));
            ui.checkbox(&mut self.continue_on_error, "Continue on error");
            ui.label("Batch");
            ui.add(egui::DragValue::new(&mut self.batch).range(1..=10000));
        });
        if let (Some(a), Some(b)) = (self.src.kind(cx), self.dst.kind(cx)) {
            if a.dialect() != b.dialect() {
                ui.label(RichText::new(format!("Types will be converted from {} to {}.", a.label(), b.label())).small().color(crate::theme::weak(ui)));
            }
        }
        let can = !busy && self.src.loc(cx).is_some() && self.dst.loc(cx).is_some() && !self.tables.selected().is_empty() && self.src.loc(cx) != self.dst.loc(cx);
        ui.horizontal(|ui| {
            if ui.add_enabled(can, egui::Button::new(RichText::new("  Start transfer  ").strong())).clicked() {
                let (Some(sdb), Some(ddb)) = (self.src.session(cx), self.dst.session(cx)) else { return };
                if let Some(l) = self.dst.loc(cx) {
                    cx.actions.push(Action::RefreshObjects(l));
                }
                let p = Progress::new(&cx.egui);
                self.progress = Some(p.clone());
                let tables = self.tables.selected();
                let ss = self.src.table_schema(cx);
                let ds = self.dst.table_schema(cx);
                let (create, drop, data, truncate, fks, batch, coe) = (self.create, self.drop, self.data, self.truncate, self.fks, self.batch, self.continue_on_error);
                std::thread::spawn(move || {
                    let sd = sdb.dialect();
                    let dd = ddb.dialect();
                    let _ = ddb.ping();
                    match dd {
                        Dialect::MySql => {
                            let _ = ddb.exec("SET FOREIGN_KEY_CHECKS = 0");
                        }
                        Dialect::Sqlite => {
                            let _ = ddb.exec("PRAGMA foreign_keys = OFF");
                        }
                        Dialect::Postgres => {}
                    }
                    let mut later_fks: Vec<String> = vec![];
                    let n = tables.len().max(1);
                    for (i, t) in tables.iter().enumerate() {
                        if p.cancelled() {
                            p.log("Cancelled");
                            break;
                        }
                        let res = (|| -> Result<(), String> {
                            let st = TableRef::new(ss.clone(), t);
                            let dt = TableRef::new(ds.clone(), t);
                            let def = sdb.table_def(&st)?;
                            let mut mapped = crate::sqlgen::map_table(sd, dd, &def);
                            mapped.name = t.clone();
                            if create {
                                if drop {
                                    let _ = ddb.exec(&format!("DROP TABLE IF EXISTS {}{}", dt.sql(dd), if dd == Dialect::Postgres { " CASCADE" } else { "" }));
                                }
                                let fk_list = std::mem::take(&mut mapped.fks);
                                if dd == Dialect::Sqlite {
                                    mapped.fks = fk_list.clone();
                                }
                                let ddl = crate::sqlgen::create_table(dd, &dt, &mapped, true);
                                for s in crate::sqlutil::split_statements(&ddl) {
                                    if let Err(e) = ddb.exec(&s.sql) {
                                        if s.sql.starts_with("CREATE TABLE") {
                                            return Err(e);
                                        }
                                        p.log(format!("  warning: {}", e));
                                    }
                                }
                                if fks && dd != Dialect::Sqlite {
                                    let one = TableDef { name: t.clone(), fks: fk_list, ..Default::default() };
                                    later_fks.extend(crate::sqlgen::alter_table(dd, &dt, &TableDef { name: t.clone(), ..Default::default() }, &one, &[]));
                                }
                                p.log(format!("Created {}", t));
                            } else if truncate && data {
                                ddb.exec(&format!("DELETE FROM {}", dt.sql(dd)))?;
                            }
                            if data {
                                let cols: Vec<String> = def.columns.iter().map(|c| c.name.clone()).collect();
                                let mut copied = 0u64;
                                let pk = def.pk_columns();
                                super::for_each_page(&sdb, &st, 5000, &pk, |page| {
                                    let pcols: Vec<String> = page.columns.iter().map(|c| c.name.clone()).collect();
                                    let use_cols = if pcols.len() == cols.len() { &cols } else { &pcols };
                                    // convert booleans/bytes for target where needed
                                    let rows: Vec<Vec<Cell>> = page
                                        .rows
                                        .iter()
                                        .map(|r| {
                                            r.iter()
                                                .enumerate()
                                                .map(|(ci, c)| {
                                                    let mc = mapped.columns.get(ci);
                                                    match (c, mc.map(|m| m.data_type.as_str())) {
                                                        (Cell::Text(s), Some("boolean")) => Cell::Text(if s == "1" || s == "t" || s.eq_ignore_ascii_case("true") { "true".into() } else { "false".into() }),
                                                        (Cell::Text(s), Some("tinyint")) if s == "t" || s == "f" || s == "true" || s == "false" => Cell::Int((s == "t" || s == "true") as i64),
                                                        _ => c.clone(),
                                                    }
                                                })
                                                .collect()
                                        })
                                        .collect();
                                    let stmts = crate::sqlgen::insert_statements(dd, &dt, use_cols, &rows, batch);
                                    for s in stmts {
                                        if let Err(e) = ddb.exec(&s) {
                                            if !coe {
                                                return Err(e);
                                            }
                                            p.log(format!("  ERROR: {}", e));
                                        }
                                    }
                                    copied += page.rows.len() as u64;
                                    Ok(!p.cancelled())
                                })?;
                                p.log(format!("  {} rows copied into {}", copied, t));
                                // fix sequences in PostgreSQL targets
                                if dd == Dialect::Postgres {
                                    for c in mapped.columns.iter().filter(|c| c.auto_inc) {
                                        let _ = ddb.exec(&format!(
                                            "SELECT setval(pg_get_serial_sequence({}, {}), COALESCE((SELECT MAX({}) FROM {}), 1))",
                                            dd.lit(&dt.sql(dd)),
                                            dd.lit(&c.name),
                                            dd.q(&c.name),
                                            dt.sql(dd)
                                        ));
                                    }
                                }
                            }
                            Ok(())
                        })();
                        if let Err(e) = res {
                            p.log(format!("ERROR {}: {}", t, e));
                            if !coe {
                                break;
                            }
                        }
                        p.set((i + 1) as f32 / n as f32 * 0.95);
                    }
                    for s in later_fks {
                        if let Err(e) = ddb.exec(&s) {
                            p.log(format!("ERROR adding foreign key: {}", e));
                        }
                    }
                    match dd {
                        Dialect::MySql => {
                            let _ = ddb.exec("SET FOREIGN_KEY_CHECKS = 1");
                        }
                        Dialect::Sqlite => {
                            let _ = ddb.exec("PRAGMA foreign_keys = ON");
                        }
                        _ => {}
                    }
                    sdb.close();
                    ddb.close();
                    p.log("Finished");
                    p.finish();
                });
            }
            if busy && ui.button("Cancel").clicked() {
                if let Some(p) = &self.progress {
                    p.request_cancel();
                }
            }
        });
        progress_ui(ui, &self.progress, 150.0);
    }
}
