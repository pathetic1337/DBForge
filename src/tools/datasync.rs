//! Data Synchronization: make target table rows match the source, by primary key.

use super::{progress_ui, running, DbPicker, TableList};
use crate::app::{Cx, Tool};
use crate::model::*;
use crate::worker::{self, Pending, Progress};
use eframe::egui::{self, RichText, Ui};
use std::collections::HashMap;

struct TableDiff {
    table: String,
    inserts: Vec<String>,
    updates: Vec<String>,
    deletes: Vec<String>,
    note: String,
}

pub struct DataSyncTool {
    src: DbPicker,
    dst: DbPicker,
    tables: TableList,
    ins: bool,
    upd: bool,
    del: bool,
    compare: Option<Pending<Vec<TableDiff>>>,
    diffs: Vec<TableDiff>,
    progress: Option<Progress>,
    err: Option<String>,
}

impl DataSyncTool {
    pub fn new(conn: Option<String>, db: Option<String>) -> Self {
        DataSyncTool { src: DbPicker::new(conn, db), dst: DbPicker::new(None, None), tables: TableList::default(), ins: true, upd: true, del: false, compare: None, diffs: vec![], progress: None, err: None }
    }
}

fn key_of(row: &[Cell], idx: &[usize]) -> String {
    idx.iter().map(|i| format!("{}\u{1}", row[*i].as_text())).collect()
}

fn diff_table(sdb: &crate::db::Db, ss: Option<String>, ddb: &crate::db::Db, ds: Option<String>, t: &str) -> Result<TableDiff, String> {
    let dd = ddb.dialect();
    let st = TableRef::new(ss, t);
    let dt = TableRef::new(ds, t);
    let def = ddb.table_def(&dt)?;
    let pk = def.pk_columns();
    let mut td = TableDiff { table: t.into(), inserts: vec![], updates: vec![], deletes: vec![], note: String::new() };
    if pk.is_empty() {
        td.note = "skipped: target table has no primary key".into();
        return Ok(td);
    }
    let limit = 500_000;
    let s = sdb.execute_limited(&format!("SELECT * FROM {}", st.sql(sdb.dialect())), limit)?.remove(0);
    let d = ddb.execute_limited(&format!("SELECT * FROM {}", dt.sql(dd)), limit)?.remove(0);
    let cols: Vec<String> = d.columns.iter().map(|c| c.name.clone()).filter(|n| s.col_index(n).is_some()).collect();
    let sidx: Vec<usize> = cols.iter().map(|c| s.col_index(c).unwrap()).collect();
    let didx: Vec<usize> = cols.iter().map(|c| d.col_index(c).unwrap()).collect();
    let spk: Vec<usize> = pk.iter().filter_map(|c| s.col_index(c)).collect();
    let dpk: Vec<usize> = pk.iter().filter_map(|c| d.col_index(c)).collect();
    if spk.len() != pk.len() {
        td.note = "skipped: source is missing primary key columns".into();
        return Ok(td);
    }
    let dmap: HashMap<String, usize> = d.rows.iter().enumerate().map(|(i, r)| (key_of(r, &dpk), i)).collect();
    let mut seen = std::collections::HashSet::new();
    let where_pk = |row: &[Cell], idx: &[usize]| -> String { pk.iter().zip(idx).map(|(c, i)| format!("{} = {}", dd.q(c), dd.cell_lit(&row[*i]))).collect::<Vec<_>>().join(" AND ") };
    for r in &s.rows {
        let k = key_of(r, &spk);
        seen.insert(k.clone());
        match dmap.get(&k) {
            None => {
                let vals: Vec<Cell> = sidx.iter().map(|i| r[*i].clone()).collect();
                td.inserts.push(format!("INSERT INTO {} ({}) VALUES ({})", dt.sql(dd), cols.iter().map(|c| dd.q(c)).collect::<Vec<_>>().join(", "), vals.iter().map(|v| dd.cell_lit(v)).collect::<Vec<_>>().join(", ")));
            }
            Some(di) => {
                let drow = &d.rows[*di];
                let sets: Vec<String> = cols
                    .iter()
                    .enumerate()
                    .filter(|(ci, c)| !pk.contains(c) && {
                        let a = &r[sidx[*ci]];
                        let b = &drow[didx[*ci]];
                        !(a.is_null() && b.is_null()) && (a.is_null() != b.is_null() || a.as_text() != b.as_text())
                    })
                    .map(|(ci, c)| format!("{} = {}", dd.q(c), dd.cell_lit(&r[sidx[ci]])))
                    .collect();
                if !sets.is_empty() {
                    td.updates.push(format!("UPDATE {} SET {} WHERE {}", dt.sql(dd), sets.join(", "), where_pk(drow, &dpk)));
                }
            }
        }
    }
    for r in &d.rows {
        if !seen.contains(&key_of(r, &dpk)) {
            td.deletes.push(format!("DELETE FROM {} WHERE {}", dt.sql(dd), where_pk(r, &dpk)));
        }
    }
    if s.truncated || d.truncated {
        td.note = format!("only the first {} rows were compared", limit);
    }
    Ok(td)
}

impl Tool for DataSyncTool {
    fn title(&self) -> String {
        "Data Synchronization".into()
    }
    fn size(&self) -> [f32; 2] {
        [800.0, 640.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if let Some(r) = worker::take(&mut self.compare) {
            match r {
                Ok(d) => {
                    self.diffs = d;
                    self.err = None;
                }
                Err(e) => self.err = Some(e),
            }
        }
        let busy = running(&self.progress);
        ui.strong("Source");
        self.src.ui(ui, cx, "ds_src");
        self.tables.sync(cx, &self.src, &[], false);
        self.tables.ui(ui, 120.0);
        ui.strong("Target");
        self.dst.ui(ui, cx, "ds_dst");
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.ins, "Insert missing records");
            ui.checkbox(&mut self.upd, "Update different records");
            ui.checkbox(&mut self.del, "Delete records not in source");
        });
        ui.horizontal(|ui| {
            let can = self.compare.is_none() && self.src.loc(cx).is_some() && self.dst.loc(cx).is_some() && !self.tables.selected().is_empty();
            if ui.add_enabled(can, egui::Button::new(RichText::new("  Compare  ").strong())).clicked() {
                if let (Some(a), Some(b)) = (self.src.session(cx), self.dst.session(cx)) {
                    let (ss, ds, tables) = (self.src.table_schema(cx), self.dst.table_schema(cx), self.tables.selected());
                    self.compare = Some(worker::spawn(&cx.egui, move || {
                        let mut out = vec![];
                        for t in tables {
                            match diff_table(&a, ss.clone(), &b, ds.clone(), &t) {
                                Ok(d) => out.push(d),
                                Err(e) => out.push(TableDiff { table: t, inserts: vec![], updates: vec![], deletes: vec![], note: format!("error: {}", e) }),
                            }
                        }
                        a.close();
                        b.close();
                        Ok(out)
                    }));
                }
            }
            if self.compare.is_some() {
                ui.spinner();
            }
            let total: usize = self.diffs.iter().map(|d| (if self.ins { d.inserts.len() } else { 0 }) + (if self.upd { d.updates.len() } else { 0 }) + (if self.del { d.deletes.len() } else { 0 })).sum();
            if ui.add_enabled(!busy && total > 0, egui::Button::new(format!("Deploy {} change(s)", total))).clicked() {
                if let Some(db) = self.dst.session(cx) {
                    let p = Progress::new(&cx.egui);
                    self.progress = Some(p.clone());
                    let per: Vec<(String, Vec<String>)> = self
                        .diffs
                        .iter()
                        .map(|d| {
                            let mut v = vec![];
                            if self.del {
                                v.extend(d.deletes.clone());
                            }
                            if self.upd {
                                v.extend(d.updates.clone());
                            }
                            if self.ins {
                                v.extend(d.inserts.clone());
                            }
                            (d.table.clone(), v)
                        })
                        .collect();
                    std::thread::spawn(move || {
                        let n = per.len().max(1);
                        for (i, (t, stmts)) in per.iter().enumerate() {
                            if stmts.is_empty() {
                                continue;
                            }
                            match db.exec_in_tx(stmts) {
                                Ok(_) => p.log(format!("{}: {} statement(s) applied", t, stmts.len())),
                                Err(e) => p.log(format!("ERROR {} (rolled back): {}", t, e)),
                            }
                            p.set((i + 1) as f32 / n as f32);
                        }
                        db.close();
                        p.log("Finished");
                        p.finish();
                    });
                }
            }
        });
        if let Some(e) = &self.err {
            ui.colored_label(egui::Color32::from_rgb(200, 60, 50), e);
        }
        egui::Grid::new("dsres").striped(true).num_columns(5).show(ui, |ui| {
            for h in ["Table", "Insert", "Update", "Delete", "Note"] {
                ui.strong(h);
            }
            ui.end_row();
            for d in &self.diffs {
                ui.label(&d.table);
                ui.label(d.inserts.len().to_string());
                ui.label(d.updates.len().to_string());
                ui.label(d.deletes.len().to_string());
                ui.label(RichText::new(&d.note).small());
                ui.end_row();
            }
        });
        progress_ui(ui, &self.progress, 120.0);
    }
}
