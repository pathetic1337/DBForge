//! Backup (SQL dump written in pure Rust — no mysqldump/pg_dump needed) and
//! restore / execute SQL file.

use super::{progress_ui, running, DbPicker, TableList};
use crate::app::{Action, Cx, Tool};
use crate::db::Db;
use crate::model::*;
use crate::worker::Progress;
use eframe::egui::{self, RichText, Ui};
use std::io::{Read, Write};

#[derive(Clone)]
pub struct DumpOpts {
    pub structure: bool,
    pub data: bool,
    pub drop: bool,
    pub views: bool,
    pub routines: bool,
    pub triggers: bool,
    pub batch: usize,
}

impl Default for DumpOpts {
    fn default() -> Self {
        DumpOpts { structure: true, data: true, drop: true, views: true, routines: true, triggers: true, batch: 200 }
    }
}

fn strip_definer(s: &str) -> String {
    // remove DEFINER=`user`@`host` so dumps restore on other servers
    let mut out = s.to_string();
    while let Some(p) = out.find("DEFINER=") {
        let rest = &out[p..];
        let end = rest.find(' ').unwrap_or(rest.len());
        out.replace_range(p..p + end + if end < rest.len() { 1 } else { 0 }, "");
    }
    out
}

/// Write a full SQL dump of a database/schema.
pub fn dump(db: &Db, schema: Option<&str>, only: Option<&[String]>, o: &DumpOpts, w: &mut dyn Write, p: Option<&Progress>) -> Result<(), String> {
    let d = db.dialect();
    let log = |s: String| {
        if let Some(p) = p {
            p.log(s);
        }
    };
    let wr = |w: &mut dyn Write, s: &str| w.write_all(s.as_bytes()).map_err(|e| e.to_string());
    let objs = db.list_objects(schema)?;
    let tables: Vec<&ObjInfo> = objs.iter().filter(|x| x.kind == ObjKind::Table && only.map(|l| l.contains(&x.name)).unwrap_or(true)).collect();
    let views: Vec<&ObjInfo> = objs.iter().filter(|x| x.kind == ObjKind::View && o.views && only.map(|l| l.contains(&x.name)).unwrap_or(true)).collect();
    let tq = |n: &str| TableRef::new(db.default_schema(schema), n);
    wr(w, &format!("-- DBForge SQL dump\n-- Server: {}\n-- Database: {}{}\n-- Date: {}\n\n", db.version.lock().unwrap(), db.database, schema.map(|s| format!(" / {}", s)).unwrap_or_default(), now_str()))?;
    match d {
        Dialect::MySql => wr(w, "SET NAMES utf8mb4;\nSET FOREIGN_KEY_CHECKS = 0;\nSET SQL_MODE = 'NO_AUTO_VALUE_ON_ZERO';\n\n")?,
        Dialect::Postgres => {
            let s = schema.unwrap_or("public");
            wr(w, &format!("SET client_encoding = 'UTF8';\nCREATE SCHEMA IF NOT EXISTS {};\nSET search_path TO {};\n\n", d.q(s), d.q(s)))?
        }
        Dialect::Sqlite => wr(w, "PRAGMA foreign_keys = OFF;\nBEGIN TRANSACTION;\n\n")?,
    }
    let n = tables.len().max(1);
    let mut pg_fks: Vec<String> = vec![];
    let mut pg_seq_fix: Vec<String> = vec![];
    for (i, t) in tables.iter().enumerate() {
        if p.map(|p| p.cancelled()).unwrap_or(false) {
            return Err("Cancelled".into());
        }
        log(format!("Table {} …", t.name));
        let tref = tq(&t.name);
        let local = TableRef::new(None, &t.name);
        let def = db.table_def(&tref)?;
        if o.structure {
            wr(w, &format!("-- ----------------------------\n-- Table structure for {}\n-- ----------------------------\n", t.name))?;
            if o.drop {
                wr(w, &format!("DROP TABLE IF EXISTS {}{};\n", d.q(&t.name), if d == Dialect::Postgres { " CASCADE" } else { "" }))?;
            }
            match d {
                Dialect::MySql => {
                    let r = db.query(&format!("SHOW CREATE TABLE {}", tref.sql(d)))?;
                    wr(w, &format!("{};\n\n", r.str_at(0, 1)))?;
                }
                Dialect::Postgres => {
                    let mut nd = def.clone();
                    for c in &nd.columns {
                        if let Some(df) = &c.default {
                            if let Some(seq) = df.strip_prefix("nextval('").and_then(|x| x.split('\'').next()) {
                                wr(w, &format!("CREATE SEQUENCE IF NOT EXISTS {};\n", seq))?;
                                pg_seq_fix.push(format!("SELECT setval('{}', COALESCE((SELECT MAX({}) FROM {}), 1));", seq, d.q(&c.name), d.q(&t.name)));
                            } else if c.auto_inc {
                                pg_seq_fix.push(format!(
                                    "SELECT setval(pg_get_serial_sequence('{}', '{}'), COALESCE((SELECT MAX({}) FROM {}), 1));",
                                    d.q(&t.name).replace('\'', "''"),
                                    c.name.replace('\'', "''"),
                                    d.q(&c.name),
                                    d.q(&t.name)
                                ));
                            }
                        } else if c.auto_inc {
                            pg_seq_fix.push(format!(
                                "SELECT setval(pg_get_serial_sequence('{}', '{}'), COALESCE((SELECT MAX({}) FROM {}), 1));",
                                d.q(&t.name).replace('\'', "''"),
                                c.name.replace('\'', "''"),
                                d.q(&c.name),
                                d.q(&t.name)
                            ));
                        }
                    }
                    for f in &nd.fks {
                        let mut f2 = f.clone();
                        if f2.ref_schema == schema.unwrap_or("public") {
                            f2.ref_schema.clear();
                        }
                        let mut one = TableDef { fks: vec![f2], ..Default::default() };
                        one.name = t.name.clone();
                        let add = crate::sqlgen::alter_table(d, &local, &TableDef { name: t.name.clone(), ..Default::default() }, &one, &[]);
                        pg_fks.extend(add);
                    }
                    nd.fks.clear();
                    wr(w, &format!("{}\n\n", crate::sqlgen::create_table(d, &local, &nd, true)))?;
                }
                Dialect::Sqlite => {
                    let r = db.scalar(&format!("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = {}", d.lit(&t.name)))?.unwrap_or_default();
                    wr(w, &format!("{};\n\n", r))?;
                }
            }
        }
        if o.data {
            let cols: Vec<String> = def.columns.iter().map(|c| c.name.clone()).collect();
            let order = def.pk_columns();
            let mut count = 0u64;
            let mut wrote_header = false;
            super::for_each_page(db, &tref, 5000, &order, |page| {
                if !wrote_header {
                    wr(w, &format!("-- Records of {}\n", t.name))?;
                    wrote_header = true;
                }
                // page columns may include generated cols; use page column names
                let pcols: Vec<String> = page.columns.iter().map(|c| c.name.clone()).collect();
                let use_cols = if pcols.len() == cols.len() { &cols } else { &pcols };
                for s in crate::sqlgen::insert_statements(d, &local, use_cols, &page.rows, o.batch) {
                    wr(w, &s)?;
                    wr(w, ";\n")?;
                }
                count += page.rows.len() as u64;
                Ok(!p.map(|p| p.cancelled()).unwrap_or(false))
            })?;
            if wrote_header {
                wr(w, "\n")?;
            }
            log(format!("  {} rows", count));
        }
        if d == Dialect::Sqlite && o.structure {
            let r = db.query(&format!("SELECT sql FROM sqlite_master WHERE type = 'index' AND tbl_name = {} AND sql IS NOT NULL", d.lit(&t.name)))?;
            for j in 0..r.rows.len() {
                wr(w, &format!("{};\n", r.str_at(j, 0)))?;
            }
        }
        if let Some(p) = p {
            p.set((i + 1) as f32 / n as f32 * 0.9);
        }
    }
    if d == Dialect::Postgres {
        if o.data && !pg_seq_fix.is_empty() {
            wr(w, "-- Sequences\n")?;
            for s in &pg_seq_fix {
                wr(w, &format!("{}\n", s))?;
            }
            wr(w, "\n")?;
        }
        if o.structure && !pg_fks.is_empty() {
            wr(w, "-- Foreign keys\n")?;
            for s in &pg_fks {
                wr(w, &format!("{};\n", s))?;
            }
            wr(w, "\n")?;
        }
    }
    if o.structure {
        for v in &views {
            log(format!("View {}", v.name));
            wr(w, &format!("-- View {}\n", v.name))?;
            match d {
                Dialect::MySql => {
                    if o.drop {
                        wr(w, &format!("DROP VIEW IF EXISTS {};\n", d.q(&v.name)))?;
                    }
                    let r = db.query(&format!("SHOW CREATE VIEW {}", tq(&v.name).sql(d)))?;
                    let mut s = strip_definer(&r.str_at(0, 1));
                    if let Some(db_name) = db.default_schema(schema) {
                        s = s.replace(&format!("{}.", d.q(&db_name)), "");
                    }
                    wr(w, &format!("{};\n\n", s))?;
                }
                Dialect::Postgres => {
                    if o.drop {
                        wr(w, &format!("DROP VIEW IF EXISTS {} CASCADE;\n", d.q(&v.name)))?;
                    }
                    let def = db.scalar(&format!("SELECT pg_get_viewdef({}::regclass, true)", d.lit(&tq(&v.name).sql(d))))?.unwrap_or_default();
                    wr(w, &format!("CREATE VIEW {} AS\n{}\n\n", d.q(&v.name), def.trim().trim_end_matches(';').to_string() + ";"))?;
                }
                Dialect::Sqlite => {
                    if o.drop {
                        wr(w, &format!("DROP VIEW IF EXISTS {};\n", d.q(&v.name)))?;
                    }
                    let s = db.scalar(&format!("SELECT sql FROM sqlite_master WHERE type = 'view' AND name = {}", d.lit(&v.name)))?.unwrap_or_default();
                    wr(w, &format!("{};\n\n", s))?;
                }
            }
        }
        if o.routines && only.is_none() {
            for r in objs.iter().filter(|x| matches!(x.kind, ObjKind::Function | ObjKind::Procedure)) {
                log(format!("{} {}", r.kind.label(), r.name));
                let ddl = db.ddl(schema, &r.name, r.kind, &r.extra)?;
                match d {
                    Dialect::MySql => {
                        wr(w, &format!("DROP {} IF EXISTS {};\nDELIMITER $$\n{}$$\nDELIMITER ;\n\n", r.kind.label().to_uppercase(), d.q(&r.name), strip_definer(&ddl)))?;
                    }
                    Dialect::Postgres => wr(w, &format!("{};\n\n", ddl.trim().trim_end_matches(';')))?,
                    Dialect::Sqlite => {}
                }
            }
        }
        if o.triggers {
            for t in objs.iter().filter(|x| x.kind == ObjKind::Trigger && only.map(|l| l.contains(&x.extra)).unwrap_or(true)) {
                log(format!("Trigger {}", t.name));
                let ddl = db.ddl(schema, &t.name, ObjKind::Trigger, &t.extra)?;
                match d {
                    Dialect::MySql => wr(w, &format!("DROP TRIGGER IF EXISTS {};\nDELIMITER $$\n{}$$\nDELIMITER ;\n\n", d.q(&t.name), strip_definer(&ddl)))?,
                    Dialect::Postgres => wr(w, &format!("{};\n\n", ddl.trim().trim_end_matches(';')))?,
                    Dialect::Sqlite => wr(w, &format!("{}\n\n", ddl))?,
                }
            }
        }
    }
    match d {
        Dialect::MySql => wr(w, "SET FOREIGN_KEY_CHECKS = 1;\n")?,
        Dialect::Sqlite => wr(w, "COMMIT;\nPRAGMA foreign_keys = ON;\n")?,
        Dialect::Postgres => {}
    }
    if let Some(p) = p {
        p.set(1.0);
    }
    Ok(())
}

/// Dump to a file path (gzip when it ends with .gz).
pub fn dump_to_file(db: &Db, schema: Option<&str>, only: Option<&[String]>, o: &DumpOpts, path: &std::path::Path, p: Option<&Progress>) -> Result<u64, String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let f = std::fs::File::create(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    let gz = path.extension().map(|e| e == "gz").unwrap_or(false);
    if gz {
        let mut enc = flate2::write::GzEncoder::new(std::io::BufWriter::new(f), flate2::Compression::default());
        dump(db, schema, only, o, &mut enc, p)?;
        enc.finish().map_err(|e| e.to_string())?;
    } else {
        let mut bw = std::io::BufWriter::new(f);
        dump(db, schema, only, o, &mut bw, p)?;
        bw.flush().map_err(|e| e.to_string())?;
    }
    Ok(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0))
}

pub fn read_sql_file(path: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if path.ends_with(".gz") || bytes.starts_with(&[0x1f, 0x8b]) {
        let mut s = String::new();
        flate2::read::GzDecoder::new(&bytes[..]).read_to_string(&mut s).map_err(|e| e.to_string())?;
        Ok(s)
    } else {
        Ok(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string())
    }
}

pub struct BackupTool {
    restore: bool,
    picker: DbPicker,
    tables: TableList,
    pub only_tables: Option<Vec<String>>,
    pub schema: Option<String>,
    opts: DumpOpts,
    out_dir: String,
    pattern: String,
    compress: bool,
    file: String,
    continue_on_error: bool,
    progress: Option<Progress>,
    backups: Vec<(String, u64, String)>,
    backups_for: Option<String>,
    was_running: bool,
}

impl BackupTool {
    pub fn new(conn: Option<String>, db: Option<String>, restore: bool) -> Self {
        BackupTool {
            restore,
            picker: DbPicker::new(conn, db),
            tables: TableList::default(),
            only_tables: None,
            schema: None,
            opts: DumpOpts::default(),
            out_dir: default_backup_dir().to_string_lossy().to_string(),
            pattern: "{db}_%Y%m%d_%H%M%S".into(),
            compress: false,
            file: String::new(),
            continue_on_error: true,
            progress: None,
            backups: vec![],
            backups_for: None,
            was_running: false,
        }
    }

    fn refresh_backups(&mut self, db: &str) {
        self.backups.clear();
        if let Ok(rd) = std::fs::read_dir(&self.out_dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if (name.ends_with(".sql") || name.ends_with(".sql.gz")) && (db.is_empty() || name.starts_with(db)) {
                    let md = e.metadata().ok();
                    let size = md.as_ref().map(|m| m.len()).unwrap_or(0);
                    let modified = md
                        .and_then(|m| m.modified().ok())
                        .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string())
                        .unwrap_or_default();
                    self.backups.push((name, size, modified));
                }
            }
        }
        self.backups.sort_by(|a, b| b.2.cmp(&a.2));
    }
}

impl Tool for BackupTool {
    fn title(&self) -> String {
        if self.restore {
            "Restore / Execute SQL File".into()
        } else {
            "Backup".into()
        }
    }
    fn size(&self) -> [f32; 2] {
        [760.0, 640.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if self.schema.is_some() && self.picker.schema.is_none() {
            self.picker.schema = self.schema.clone();
        }
        let busy = running(&self.progress);
        if self.was_running && !busy {
            self.backups_for = None; // refresh the list after a job finishes
        }
        self.was_running = busy;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.restore, false, "Backup");
            ui.selectable_value(&mut self.restore, true, "Restore / Execute SQL");
        });
        ui.separator();
        self.picker.ui(ui, cx, "bk");
        let dbname = self.picker.db.clone().unwrap_or_default();
        if self.backups_for.as_deref() != Some(dbname.as_str()) {
            self.backups_for = Some(dbname.clone());
            self.refresh_backups(&dbname);
        }
        if !self.restore {
            let pre = self.only_tables.clone().unwrap_or_default();
            self.tables.sync(cx, &self.picker, &pre, true);
            ui.label("Objects");
            self.tables.ui(ui, 140.0);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.opts.structure, "Structure");
                ui.checkbox(&mut self.opts.data, "Data");
                ui.checkbox(&mut self.opts.drop, "Add DROP statements");
                ui.checkbox(&mut self.opts.routines, "Functions & procedures");
                ui.checkbox(&mut self.opts.triggers, "Triggers");
                ui.checkbox(&mut self.compress, "Compress (.gz)");
                ui.label("Rows per INSERT");
                ui.add(egui::DragValue::new(&mut self.opts.batch).range(1..=5000));
            });
            ui.horizontal(|ui| {
                ui.label("Folder");
            });
            crate::files::folder_field(ui, &mut self.out_dir);
            ui.horizontal(|ui| {
                ui.label("File name");
                ui.add(egui::TextEdit::singleline(&mut self.pattern).desired_width(260.0));
                ui.label(RichText::new(if self.compress { ".sql.gz" } else { ".sql" }).color(crate::theme::weak(ui)));
                ui.label(RichText::new("{db} %Y %m %d %H %M %S").small().color(crate::theme::weak(ui)));
            });
            let can = !busy && self.picker.loc(cx).is_some() && !self.tables.selected().is_empty();
            ui.horizontal(|ui| {
                if ui.add_enabled(can, egui::Button::new(RichText::new("  Start backup  ").strong())).clicked() {
                    if let Some(db) = self.picker.session(cx) {
                        let p = Progress::new(&cx.egui);
                        self.progress = Some(p.clone());
                        let schema = self.picker.loc(cx).and_then(|l| l.schema);
                        let all = self.tables.selected().len() == self.tables.items.len();
                        let only = if all { None } else { Some(self.tables.selected()) };
                        let o = self.opts.clone();
                        let name = crate::sqlutil::expand_pattern(&self.pattern.replace("{db}", &dbname)) + if self.compress { ".sql.gz" } else { ".sql" };
                        let path = std::path::PathBuf::from(&self.out_dir).join(name);
                        std::thread::spawn(move || {
                            p.log(format!("Backing up to {}", path.display()));
                            match dump_to_file(&db, schema.as_deref(), only.as_deref(), &o, &path, Some(&p)) {
                                Ok(sz) => p.log(format!("Backup finished — {}", fmt_size(sz as i64))),
                                Err(e) => p.log(format!("ERROR: {}", e)),
                            }
                            db.close();
                            p.finish();
                        });
                    }
                }
                if busy && ui.button("Cancel").clicked() {
                    if let Some(p) = &self.progress {
                        p.request_cancel();
                    }
                }
                if ui.button("Open folder").clicked() {
                    crate::files::open_external(&self.out_dir);
                }
                if ui.button("Refresh list").clicked() {
                    self.refresh_backups(&dbname);
                }
            });
        } else {
            ui.label("SQL file (.sql or .sql.gz)");
            crate::files::path_field(ui, &mut self.file, false, "", "SQL", &["sql", "gz"]);
            ui.checkbox(&mut self.continue_on_error, "Continue on error");
            let can = !busy && !self.file.is_empty() && self.picker.loc(cx).is_some();
            ui.horizontal(|ui| {
                if ui.add_enabled(can, egui::Button::new(RichText::new("  Start  ").strong())).clicked() {
                    if let (Some(db), Some(loc)) = (self.picker.session(cx), self.picker.loc(cx)) {
                        let p = Progress::new(&cx.egui);
                        self.progress = Some(p.clone());
                        let file = self.file.clone();
                        let coe = self.continue_on_error;
                        cx.actions.push(Action::RefreshObjects(loc));
                        std::thread::spawn(move || {
                            match read_sql_file(&file) {
                                Ok(sql) => {
                                    p.log(format!("Executing {} ({})", file, fmt_size(sql.len() as i64)));
                                    let pp = p.clone();
                                    let (ok, bad) = db.exec_script(&sql, coe, |i, n, s, r| {
                                        if let Err(e) = r {
                                            pp.log(format!("ERROR at statement {}: {}\n    {}", i + 1, e, s.chars().take(200).collect::<String>()));
                                        }
                                        if i % 20 == 0 {
                                            pp.set((i + 1) as f32 / n.max(1) as f32);
                                        }
                                    });
                                    p.log(format!("Finished: {} statements OK, {} failed", ok, bad));
                                }
                                Err(e) => p.log(format!("ERROR: {}", e)),
                            }
                            db.close();
                            p.finish();
                        });
                    }
                }
                if busy && ui.button("Cancel").clicked() {
                    if let Some(p) = &self.progress {
                        p.request_cancel();
                    }
                }
            });
        }
        progress_ui(ui, &self.progress, 120.0);
        ui.separator();
        ui.strong(format!("Backups in {}", self.out_dir));
        let mut restore_file = None;
        egui::ScrollArea::vertical().id_salt("bklist").max_height(140.0).show(ui, |ui| {
            if self.backups.is_empty() {
                ui.label(RichText::new("No backups found for this database").color(crate::theme::weak(ui)));
            }
            egui::Grid::new("bkgrid").striped(true).num_columns(4).show(ui, |ui| {
                for (n, s, m) in &self.backups {
                    ui.label(n);
                    ui.label(fmt_size(*s as i64));
                    ui.label(m);
                    if ui.small_button("Restore…").clicked() {
                        restore_file = Some(std::path::Path::new(&self.out_dir).join(n).to_string_lossy().to_string());
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(f) = restore_file {
            self.file = f;
            self.restore = true;
        }
    }
}

#[cfg(test)]
mod itest {
    use super::*;
    #[test]
    fn itest_dump_restore() {
        if std::env::var("DBFORGE_IT").is_err() {
            return;
        }
        // MariaDB: dump shop, restore into shop_copy, compare counts
        let my = ConnConfig { kind: DbKind::MariaDb, host: "127.0.0.1".into(), port: 3306, user: "test".into(), password: "test".into(), ..Default::default() };
        let src = Db::new(&my, "shop");
        let path = std::path::PathBuf::from("/tmp/dbforge_it_my.sql.gz");
        dump_to_file(&src, None, None, &DumpOpts::default(), &path, None).unwrap();
        let root = Db::new(&my, "");
        root.exec("DROP DATABASE IF EXISTS shop_copy").unwrap();
        root.exec("CREATE DATABASE shop_copy").unwrap();
        let dst = Db::new(&my, "shop_copy");
        let sql = read_sql_file(path.to_str().unwrap()).unwrap();
        let mut errs = vec![];
        let (ok, bad) = dst.exec_script(&sql, true, |_, _, s, r| {
            if let Err(e) = r {
                errs.push(format!("{} :: {}", e, s.chars().take(120).collect::<String>()));
            }
        });
        println!("my restore ok={} bad={} {:?}", ok, bad, errs);
        assert_eq!(bad, 0);
        for t in ["customers", "orders", "order_items", "products"] {
            let a = src.scalar(&format!("SELECT COUNT(*) FROM {}", t)).unwrap();
            let b = dst.scalar(&format!("SELECT COUNT(*) FROM {}", t)).unwrap();
            assert_eq!(a, b, "{}", t);
        }
        // structure sync: identical schemas -> no diffs
        let diffs = crate::tools::sync::compare(&src, Some("shop".into()), &dst, Some("shop_copy".into()), false).unwrap();
        println!("my sync diffs: {:?}", diffs.iter().map(|d| (&d.table, d.kind, &d.stmts)).collect::<Vec<_>>());
        assert!(diffs.is_empty());

        // PostgreSQL
        let pg = ConnConfig { kind: DbKind::Postgres, host: "127.0.0.1".into(), port: 5432, user: "test".into(), password: "test".into(), ..Default::default() };
        let psrc = Db::new(&pg, "shop");
        let ppath = std::path::PathBuf::from("/tmp/dbforge_it_pg.sql");
        dump_to_file(&psrc, Some("public"), None, &DumpOpts::default(), &ppath, None).unwrap();
        let proot = Db::new(&pg, "postgres");
        proot.exec("DROP DATABASE IF EXISTS shop_copy").unwrap();
        proot.exec("CREATE DATABASE shop_copy").unwrap();
        let pdst = Db::new(&pg, "shop_copy");
        let sql = read_sql_file(ppath.to_str().unwrap()).unwrap();
        let mut errs = vec![];
        let (ok, bad) = pdst.exec_script(&sql, true, |_, _, s, r| {
            if let Err(e) = r {
                errs.push(format!("{} :: {}", e, s.chars().take(160).collect::<String>()));
            }
        });
        println!("pg restore ok={} bad={} {:#?}", ok, bad, errs);
        assert_eq!(bad, 0);
        for t in ["customers", "orders", "products"] {
            assert_eq!(psrc.scalar(&format!("SELECT COUNT(*) FROM {}", t)).unwrap(), pdst.scalar(&format!("SELECT COUNT(*) FROM {}", t)).unwrap());
        }
        // sequences continue after restore
        pdst.exec("INSERT INTO customers(name) VALUES ('after restore')").unwrap();
        let diffs = crate::tools::sync::compare(&psrc, Some("public".into()), &pdst, Some("public".into()), false).unwrap();
        println!("pg sync diffs: {:?}", diffs.iter().map(|d| (&d.table, d.kind, &d.stmts)).collect::<Vec<_>>());

        // cross-dialect: MariaDB shop -> SQLite via structure sync create
        let _ = std::fs::remove_file("/tmp/dbforge_it_x.db");
        let lite = Db::new(&ConnConfig { kind: DbKind::Sqlite, file: "/tmp/dbforge_it_x.db".into(), ..Default::default() }, "main");
        let diffs = crate::tools::sync::compare(&src, Some("shop".into()), &lite, None, false).unwrap();
        for d in &diffs {
            for s in &d.stmts {
                lite.exec(s).unwrap_or_else(|e| panic!("{} :: {}", e, s));
            }
        }
        let again = crate::tools::sync::compare(&src, Some("shop".into()), &lite, None, false).unwrap();
        println!("my->sqlite second pass diffs: {:?}", again.iter().map(|d| (&d.table, d.kind, &d.stmts)).collect::<Vec<_>>());
        // MariaDB -> PostgreSQL create
        let diffs = crate::tools::sync::compare(&src, Some("shop".into()), &pdst, Some("public".into()), true).unwrap();
        println!("my->pg: {:?}", diffs.iter().map(|d| (&d.table, d.kind)).collect::<Vec<_>>());
        for d in diffs.iter().filter(|d| d.kind == "Create") {
            for s in &d.stmts {
                pdst.exec(s).unwrap_or_else(|e| panic!("{} :: {}", e, s));
            }
        }
    }
}
