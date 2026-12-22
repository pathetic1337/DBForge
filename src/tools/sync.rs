//! Structure Synchronization: compare two schemas and generate/execute the
//! script that makes the target match the source.

use super::{progress_ui, running, DbPicker};
use crate::app::{Action, Cx, Tool};
use crate::model::*;
use crate::worker::{self, Pending, Progress};
use eframe::egui::{self, Color32, RichText, Ui};

#[derive(Clone)]
pub struct Diff {
    pub table: String,
    pub kind: &'static str,
    pub stmts: Vec<String>,
    pub selected: bool,
}

pub struct StructSyncTool {
    src: DbPicker,
    dst: DbPicker,
    compare: Option<Pending<Vec<Diff>>>,
    diffs: Vec<Diff>,
    sel: Option<usize>,
    progress: Option<Progress>,
    drop_extra: bool,
    err: Option<String>,
}

impl StructSyncTool {
    pub fn new(conn: Option<String>, db: Option<String>) -> Self {
        StructSyncTool { src: DbPicker::new(conn, db), dst: DbPicker::new(None, None), compare: None, diffs: vec![], sel: None, progress: None, drop_extra: false, err: None }
    }
}

pub fn compare(sdb: &crate::db::Db, ss: Option<String>, ddb: &crate::db::Db, ds: Option<String>, drop_extra: bool) -> Result<Vec<Diff>, String> {
    let sd = sdb.dialect();
    let dd = ddb.dialect();
    let s_schema = if sd == Dialect::Postgres { ss.clone() } else { None };
    let d_schema = if dd == Dialect::Postgres { ds.clone() } else { None };
    let stables: Vec<String> = sdb.list_objects(s_schema.as_deref())?.into_iter().filter(|o| o.kind == ObjKind::Table).map(|o| o.name).collect();
    let dtables: Vec<String> = ddb.list_objects(d_schema.as_deref())?.into_iter().filter(|o| o.kind == ObjKind::Table).map(|o| o.name).collect();
    let mut out = vec![];
    for t in &stables {
        let sdef = sdb.table_def(&TableRef::new(ss.clone(), t))?;
        let mut mapped = crate::sqlgen::map_table(sd, dd, &sdef);
        // FKs pointing inside the source schema should point inside the target schema
        for f in &mut mapped.fks {
            if f.ref_schema.is_empty() || Some(&f.ref_schema) == ss.as_ref() {
                f.ref_schema = if dd == Dialect::Sqlite { String::new() } else { ds.clone().unwrap_or_default() };
            }
        }
        let dt = TableRef::new(ds.clone(), t);
        if let Some(dname) = dtables.iter().find(|x| x.eq_ignore_ascii_case(t)) {
            let ddef = ddb.table_def(&TableRef::new(ds.clone(), dname))?;
            mapped.name = ddef.name.clone();
            // keep target-only properties we don't want to churn
            if sd != dd {
                mapped.engine = ddef.engine.clone();
                mapped.collation = ddef.collation.clone();
                mapped.pk_name = ddef.pk_name.clone();
            }
            // auto-generated FK / index names differ between servers: match by definition
            for f in &mut mapped.fks {
                if let Some(df) = ddef.fks.iter().find(|x| x.columns == f.columns && x.ref_table.eq_ignore_ascii_case(&f.ref_table) && x.ref_columns == f.ref_columns) {
                    f.name = df.name.clone();
                    if dd == Dialect::Sqlite || sd != dd {
                        f.ref_schema = df.ref_schema.clone();
                    }
                }
            }
            for ix in &mut mapped.indexes {
                if let Some(di) = ddef.indexes.iter().find(|x| x.columns == ix.columns && x.unique == ix.unique && x.primary == ix.primary) {
                    ix.name = di.name.clone();
                    ix.method = di.method.clone();
                }
            }
            if sd != dd {
                // comments / checks may not exist on the target side
                if dd == Dialect::Sqlite {
                    mapped.comment = ddef.comment.clone();
                    for c in &mut mapped.columns {
                        c.comment.clear();
                    }
                }
            }
            if mapped.auto_increment.is_some() {
                mapped.auto_increment = ddef.auto_increment;
            }
            mapped.charset = ddef.charset.clone();
            // map target columns by name (case-insensitive)
            let mut orig: Vec<Option<String>> = mapped.columns.iter().map(|c| ddef.columns.iter().find(|x| x.name.eq_ignore_ascii_case(&c.name)).map(|x| x.name.clone())).collect();
            // align collations so they don't show up as differences
            for c in mapped.columns.iter_mut() {
                if let Some(dc) = ddef.columns.iter().find(|x| x.name.eq_ignore_ascii_case(&c.name)) {
                    if c.collation.is_empty() || sd != dd {
                        c.collation = dc.collation.clone();
                    }
                }
            }
            if !drop_extra {
                // keep target-only columns in place so they aren't dropped
                for (j, dc) in ddef.columns.iter().enumerate() {
                    if mapped.columns.iter().any(|c| c.name.eq_ignore_ascii_case(&dc.name)) {
                        continue;
                    }
                    let at = if j == 0 {
                        0
                    } else {
                        let prev = &ddef.columns[j - 1].name;
                        mapped.columns.iter().position(|c| c.name.eq_ignore_ascii_case(prev)).map(|p| p + 1).unwrap_or(mapped.columns.len())
                    };
                    mapped.columns.insert(at, dc.clone());
                    orig.insert(at, Some(dc.name.clone()));
                }
            }
            let stmts = crate::sqlgen::alter_table(dd, &dt, &ddef, &mapped, &orig);
            if !stmts.is_empty() {
                out.push(Diff { table: t.clone(), kind: "Modify", stmts, selected: true });
            }
        } else {
            mapped.name = t.clone();
            let ddl = crate::sqlgen::create_table(dd, &dt, &mapped, true);
            out.push(Diff { table: t.clone(), kind: "Create", stmts: crate::sqlutil::split_statements(&ddl).into_iter().map(|s| s.sql).collect(), selected: true });
        }
    }
    for t in &dtables {
        if !stables.iter().any(|s| s.eq_ignore_ascii_case(t)) {
            out.push(Diff { table: t.clone(), kind: "Drop", stmts: vec![format!("DROP TABLE {}", TableRef::new(ds.clone(), t).sql(dd))], selected: false });
        }
    }
    Ok(out)
}

impl Tool for StructSyncTool {
    fn scroll(&self) -> bool {
        false
    }
    fn title(&self) -> String {
        "Structure Synchronization".into()
    }
    fn size(&self) -> [f32; 2] {
        [860.0, 640.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if let Some(r) = worker::take(&mut self.compare) {
            match r {
                Ok(d) => {
                    self.diffs = d;
                    self.err = None;
                    self.sel = None;
                }
                Err(e) => self.err = Some(e),
            }
        }
        let busy = running(&self.progress);
        ui.strong("Source");
        self.src.ui(ui, cx, "ss_src");
        ui.strong("Target");
        self.dst.ui(ui, cx, "ss_dst");
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.drop_extra, "Drop columns that only exist in the target");
            let can = self.compare.is_none() && self.src.loc(cx).is_some() && self.dst.loc(cx).is_some();
            if ui.add_enabled(can, egui::Button::new(RichText::new("  Compare  ").strong())).clicked() {
                if let (Some(a), Some(b)) = (self.src.session(cx), self.dst.session(cx)) {
                    let (ss, ds, de) = (self.src.table_schema(cx), self.dst.table_schema(cx), self.drop_extra);
                    self.compare = Some(worker::spawn(&cx.egui, move || {
                        let r = compare(&a, ss, &b, ds, de);
                        a.close();
                        b.close();
                        r
                    }));
                }
            }
            if self.compare.is_some() {
                ui.spinner();
            }
        });
        if let Some(e) = &self.err {
            ui.colored_label(Color32::from_rgb(200, 60, 50), e);
        }
        ui.separator();
        if self.diffs.is_empty() && self.compare.is_none() {
            ui.label(RichText::new("Pick source and target, then Compare. Identical schemas produce no differences.").color(crate::theme::weak(ui)));
        }
        egui::SidePanel::left(ui.id().with("difflist")).resizable(true).default_width(300.0).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (i, d) in self.diffs.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut d.selected, "");
                        let col = match d.kind {
                            "Create" => Color32::from_rgb(40, 150, 80),
                            "Drop" => Color32::from_rgb(200, 60, 50),
                            _ => Color32::from_rgb(220, 140, 20),
                        };
                        ui.label(RichText::new(d.kind).color(col).strong());
                        if ui.selectable_label(self.sel == Some(i), &d.table).clicked() {
                            self.sel = Some(i);
                        }
                    });
                }
            });
        });
        let script: String = match self.sel {
            Some(i) => self.diffs.get(i).map(|d| d.stmts.iter().map(|s| format!("{};", s)).collect::<Vec<_>>().join("\n\n")).unwrap_or_default(),
            None => self.diffs.iter().filter(|d| d.selected).flat_map(|d| d.stmts.iter().map(|s| format!("{};", s))).collect::<Vec<_>>().join("\n\n"),
        };
        ui.horizontal(|ui| {
            ui.strong(if self.sel.is_some() { "Script for selected table" } else { "Deployment script (checked items)" });
            if self.sel.is_some() && ui.small_button("Show all").clicked() {
                self.sel = None;
            }
            if ui.small_button("Copy").clicked() {
                ui.ctx().copy_text(script.clone());
            }
            let can = !busy && self.diffs.iter().any(|d| d.selected);
            if ui.add_enabled(can, egui::Button::new(RichText::new("Execute").strong())).clicked() {
                if let (Some(db), Some(loc)) = (self.dst.session(cx), self.dst.loc(cx)) {
                    let p = Progress::new(&cx.egui);
                    self.progress = Some(p.clone());
                    let stmts: Vec<String> = self.diffs.iter().filter(|d| d.selected).flat_map(|d| d.stmts.clone()).collect();
                    cx.actions.push(Action::RefreshObjects(loc));
                    std::thread::spawn(move || {
                        if db.dialect() == Dialect::MySql {
                            let _ = db.exec("SET FOREIGN_KEY_CHECKS = 0");
                        }
                        let n = stmts.len().max(1);
                        let mut bad = 0;
                        for (i, s) in stmts.iter().enumerate() {
                            match db.exec(s) {
                                Ok(_) => p.log(format!("OK  {}", s.lines().next().unwrap_or(""))),
                                Err(e) => {
                                    bad += 1;
                                    p.log(format!("ERROR {}\n    {}", e, s.lines().next().unwrap_or("")));
                                }
                            }
                            p.set((i + 1) as f32 / n as f32);
                        }
                        if db.dialect() == Dialect::MySql {
                            let _ = db.exec("SET FOREIGN_KEY_CHECKS = 1");
                        }
                        p.log(format!("Finished, {} error(s)", bad));
                        db.close();
                        p.finish();
                    });
                }
            }
        });
        progress_ui(ui, &self.progress, 80.0);
        egui::ScrollArea::both().id_salt("syncscript").show(ui, |ui| {
            let mut s = script.clone();
            ui.add(egui::TextEdit::multiline(&mut s).code_editor().desired_width(f32::INFINITY));
        });
    }
}
