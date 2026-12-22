//! Import wizard: CSV / TXT / JSON / Excel into a new or existing table with
//! field mapping, append / replace / upsert modes and batching.

use super::{progress_ui, running, DbPicker, TableList};
use crate::app::{Action, Cx, Tool};
use crate::model::*;
use crate::worker::{self, Pending, Progress};
use eframe::egui::{self, RichText, Ui};

#[derive(Clone, Copy, PartialEq)]
enum SrcFmt {
    Csv,
    Json,
    Excel,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Append,
    Replace,
    Upsert,
}

#[derive(Clone)]
struct SrcOpts {
    fmt: SrcFmt,
    delimiter: String,
    header: bool,
    skip: usize,
    sheet: String,
}

type Parsed = (Vec<String>, Vec<Vec<Cell>>);

pub struct ImportTool {
    path: String,
    src: SrcOpts,
    preview: Option<Parsed>,
    preview_load: Option<Pending<Parsed>>,
    preview_err: Option<String>,
    picker: DbPicker,
    tables: TableList,
    target: String,
    new_table: bool,
    target_cols: Vec<ColumnDef>,
    tcols_load: Option<Pending<Vec<ColumnDef>>>,
    tcols_for: String,
    mapping: Vec<Option<String>>,
    mode: Mode,
    batch: usize,
    empty_null: bool,
    continue_on_error: bool,
    progress: Option<Progress>,
}

impl ImportTool {
    pub fn new(conn: Option<String>, db: Option<String>, table: Option<(Option<String>, String)>) -> Self {
        let mut picker = DbPicker::new(conn, db);
        let (target, new_table) = match &table {
            Some((s, t)) => {
                picker.schema = s.clone();
                (t.clone(), false)
            }
            None => (String::new(), false),
        };
        ImportTool {
            path: String::new(),
            src: SrcOpts { fmt: SrcFmt::Csv, delimiter: ",".into(), header: true, skip: 0, sheet: String::new() },
            preview: None,
            preview_load: None,
            preview_err: None,
            picker,
            tables: TableList::default(),
            target,
            new_table,
            target_cols: vec![],
            tcols_load: None,
            tcols_for: String::new(),
            mapping: vec![],
            mode: Mode::Append,
            batch: 500,
            empty_null: true,
            continue_on_error: false,
            progress: None,
        }
    }
}

fn read_source(path: &str, o: &SrcOpts, limit: Option<usize>) -> Result<Parsed, String> {
    match o.fmt {
        SrcFmt::Csv => {
            let delim = match o.delimiter.as_str() {
                "\\t" | "tab" | "TAB" => b'\t',
                s => s.as_bytes().first().copied().unwrap_or(b','),
            };
            let mut rdr = csv::ReaderBuilder::new().delimiter(delim).has_headers(false).flexible(true).from_path(path).map_err(|e| e.to_string())?;
            let mut rows: Vec<Vec<String>> = vec![];
            for (i, rec) in rdr.byte_records().enumerate() {
                let rec = rec.map_err(|e| e.to_string())?;
                if i < o.skip {
                    continue;
                }
                let mut row: Vec<String> = rec.iter().map(|f| String::from_utf8_lossy(f).to_string()).collect();
                if rows.is_empty() && !row.is_empty() {
                    // strip UTF-8 BOM
                    row[0] = row[0].trim_start_matches('\u{feff}').to_string();
                }
                rows.push(row);
                if let Some(l) = limit {
                    if rows.len() > l {
                        break;
                    }
                }
            }
            let ncol = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            let headers: Vec<String> = if o.header && !rows.is_empty() {
                let h = rows.remove(0);
                (0..ncol).map(|i| h.get(i).cloned().filter(|s| !s.trim().is_empty()).unwrap_or(format!("column_{}", i + 1))).collect()
            } else {
                (0..ncol).map(|i| format!("column_{}", i + 1)).collect()
            };
            let data = rows.into_iter().map(|r| (0..ncol).map(|i| r.get(i).map(|s| Cell::Text(s.clone())).unwrap_or(Cell::Null)).collect()).collect();
            Ok((headers, data))
        }
        SrcFmt::Json => {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let arr = match v {
                serde_json::Value::Array(a) => a,
                serde_json::Value::Object(mut m) => {
                    // { "data": [...] } style
                    let key = m.iter().find(|(_, v)| v.is_array()).map(|(k, _)| k.clone());
                    match key.and_then(|k| m.remove(&k)) {
                        Some(serde_json::Value::Array(a)) => a,
                        _ => return Err("JSON must be an array of objects".into()),
                    }
                }
                _ => return Err("JSON must be an array of objects".into()),
            };
            let mut headers: Vec<String> = vec![];
            for it in arr.iter().take(1000) {
                if let Some(o) = it.as_object() {
                    for k in o.keys() {
                        if !headers.contains(k) {
                            headers.push(k.clone());
                        }
                    }
                }
            }
            let rows = arr
                .iter()
                .take(limit.unwrap_or(usize::MAX))
                .map(|it| {
                    headers
                        .iter()
                        .map(|h| match it.get(h) {
                            None | Some(serde_json::Value::Null) => Cell::Null,
                            Some(serde_json::Value::String(s)) => Cell::Text(s.clone()),
                            Some(serde_json::Value::Number(n)) => n.as_i64().map(Cell::Int).unwrap_or(Cell::Float(n.as_f64().unwrap_or(0.0))),
                            Some(serde_json::Value::Bool(b)) => Cell::Int(*b as i64),
                            Some(other) => Cell::Text(other.to_string()),
                        })
                        .collect()
                })
                .collect();
            Ok((headers, rows))
        }
        SrcFmt::Excel => {
            use calamine::{open_workbook_auto, Data, Reader};
            let mut wb = open_workbook_auto(path).map_err(|e| e.to_string())?;
            let names = wb.sheet_names().to_vec();
            let sheet = if o.sheet.is_empty() { names.first().cloned().ok_or("Workbook has no sheets")? } else { o.sheet.clone() };
            let range = wb.worksheet_range(&sheet).map_err(|e| e.to_string())?;
            let mut rows: Vec<Vec<Cell>> = range
                .rows()
                .skip(o.skip)
                .take(limit.map(|l| l + 1).unwrap_or(usize::MAX))
                .map(|r| {
                    r.iter()
                        .map(|c| match c {
                            Data::Empty => Cell::Null,
                            Data::String(s) => Cell::Text(s.clone()),
                            Data::Int(i) => Cell::Int(*i),
                            Data::Float(f) => {
                                if f.fract() == 0.0 && f.abs() < 1e15 {
                                    Cell::Int(*f as i64)
                                } else {
                                    Cell::Float(*f)
                                }
                            }
                            Data::Bool(b) => Cell::Int(*b as i64),
                            Data::DateTime(d) => d.as_datetime().map(|x| Cell::Text(x.format("%Y-%m-%d %H:%M:%S").to_string())).unwrap_or(Cell::Null),
                            Data::DateTimeIso(s) | Data::DurationIso(s) => Cell::Text(s.clone()),
                            Data::Error(_) => Cell::Null,
                        })
                        .collect()
                })
                .collect();
            let ncol = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            let headers = if o.header && !rows.is_empty() {
                let h = rows.remove(0);
                (0..ncol).map(|i| h.get(i).map(|c| c.as_text().to_string()).filter(|s| !s.is_empty()).unwrap_or(format!("column_{}", i + 1))).collect()
            } else {
                (0..ncol).map(|i| format!("column_{}", i + 1)).collect()
            };
            Ok((headers, rows))
        }
    }
}

fn infer_type(d: Dialect, vals: &[&Cell]) -> String {
    let non_null: Vec<String> = vals.iter().filter(|c| !c.is_null()).map(|c| c.as_text().trim().to_string()).filter(|s| !s.is_empty()).collect();
    if non_null.is_empty() {
        return match d {
            Dialect::MySql => "varchar(255)".into(),
            Dialect::Postgres => "text".into(),
            Dialect::Sqlite => "TEXT".into(),
        };
    }
    let all_int = non_null.iter().all(|s| s.parse::<i64>().is_ok() && !(s.len() > 1 && s.starts_with('0')));
    let all_num = non_null.iter().all(|s| s.parse::<f64>().is_ok());
    let all_date = non_null.iter().all(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());
    let all_dt = non_null.iter().all(|s| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").is_ok());
    let maxlen = non_null.iter().map(|s| s.chars().count()).max().unwrap_or(0);
    match d {
        Dialect::Sqlite => {
            if all_int {
                "INTEGER".into()
            } else if all_num {
                "REAL".into()
            } else {
                "TEXT".into()
            }
        }
        Dialect::MySql => {
            if all_int {
                "bigint".into()
            } else if all_num {
                "double".into()
            } else if all_date {
                "date".into()
            } else if all_dt {
                "datetime".into()
            } else if maxlen <= 255 {
                "varchar(255)".into()
            } else {
                "text".into()
            }
        }
        Dialect::Postgres => {
            if all_int {
                "bigint".into()
            } else if all_num {
                "double precision".into()
            } else if all_date {
                "date".into()
            } else if all_dt {
                "timestamp".into()
            } else {
                "text".into()
            }
        }
    }
}

impl Tool for ImportTool {
    fn title(&self) -> String {
        "Import Wizard".into()
    }
    fn size(&self) -> [f32; 2] {
        [820.0, 680.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let busy = running(&self.progress);
        if let Some(r) = worker::take(&mut self.preview_load) {
            match r {
                Ok(p) => {
                    self.preview_err = None;
                    self.preview = Some(p);
                    self.mapping.clear();
                }
                Err(e) => {
                    self.preview_err = Some(e);
                    self.preview = None;
                }
            }
        }
        if let Some(r) = worker::take(&mut self.tcols_load) {
            self.target_cols = r.unwrap_or_default();
            self.mapping.clear();
        }
        ui.scope(|ui| {
            ui.strong("1. Source file");
            let before = self.path.clone();
            crate::files::path_field(ui, &mut self.path, false, "", "Data files", &["csv", "txt", "tsv", "json", "xlsx", "xls", "ods"]);
            if self.path != before {
                let ext = std::path::Path::new(&self.path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                self.src.fmt = match ext.as_str() {
                    "json" => SrcFmt::Json,
                    "xlsx" | "xls" | "xlsm" | "ods" => SrcFmt::Excel,
                    _ => SrcFmt::Csv,
                };
                if ext == "tsv" || ext == "txt" {
                    self.src.delimiter = "\\t".into();
                }
            }
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.src.fmt, SrcFmt::Csv, "CSV / TXT");
                ui.radio_value(&mut self.src.fmt, SrcFmt::Json, "JSON");
                ui.radio_value(&mut self.src.fmt, SrcFmt::Excel, "Excel");
                if self.src.fmt == SrcFmt::Csv {
                    ui.label("Delimiter");
                    ui.add(egui::TextEdit::singleline(&mut self.src.delimiter).desired_width(30.0)).on_hover_text("Use \\t for tab");
                }
                if self.src.fmt == SrcFmt::Excel {
                    ui.label("Sheet");
                    ui.add(egui::TextEdit::singleline(&mut self.src.sheet).desired_width(90.0).hint_text("first"));
                }
                if self.src.fmt != SrcFmt::Json {
                    ui.checkbox(&mut self.src.header, "First row is header");
                    ui.label("Skip rows");
                    ui.add(egui::DragValue::new(&mut self.src.skip).range(0..=1000));
                }
                if ui.add_enabled(!self.path.is_empty(), egui::Button::new("Load preview")).clicked() {
                    let (p, o) = (self.path.clone(), self.src.clone());
                    self.preview_load = Some(worker::spawn(&cx.egui, move || read_source(&p, &o, Some(200))));
                }
                if self.preview_load.is_some() {
                    ui.spinner();
                }
            });
            if let Some(e) = &self.preview_err {
                ui.colored_label(egui::Color32::from_rgb(200, 60, 50), e);
            }
            if let Some((h, rows)) = &self.preview {
                egui::ScrollArea::both().id_salt("ipreview").max_height(130.0).show(ui, |ui| {
                    egui::Grid::new("iprev").striped(true).show(ui, |ui| {
                        for c in h {
                            ui.strong(c);
                        }
                        ui.end_row();
                        for r in rows.iter().take(8) {
                            for c in r {
                                ui.label(c.display().chars().take(30).collect::<String>());
                            }
                            ui.end_row();
                        }
                    });
                });
            }
            ui.separator();
            ui.strong("2. Target");
            self.picker.ui(ui, cx, "imp");
            self.tables.sync(cx, &self.picker, &[], false);
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.new_table, false, "Existing table");
                ui.radio_value(&mut self.new_table, true, "New table");
                if self.new_table {
                    ui.add(egui::TextEdit::singleline(&mut self.target).hint_text("new_table_name").desired_width(200.0));
                } else {
                    egui::ComboBox::from_id_salt("imptable").selected_text(if self.target.is_empty() { "Select table…" } else { &self.target }).width(220.0).show_ui(ui, |ui| {
                        for (t, _, _) in &self.tables.items {
                            ui.selectable_value(&mut self.target, t.clone(), t);
                        }
                    });
                }
            });
            if !self.new_table && !self.target.is_empty() && self.tcols_for != self.target {
                self.tcols_for = self.target.clone();
                if let Some(db) = self.picker.session(cx) {
                    let t = TableRef::new(self.picker.table_schema(cx), &self.target);
                    self.tcols_load = Some(worker::spawn(&cx.egui, move || {
                        let r = db.table_def(&t).map(|d| d.columns);
                        db.close();
                        r
                    }));
                }
            }
            ui.separator();
            ui.strong("3. Field mapping");
            if let Some((h, rows)) = &self.preview {
                if self.mapping.len() != h.len() {
                    self.mapping = h
                        .iter()
                        .map(|s| {
                            if self.new_table {
                                Some(s.clone())
                            } else {
                                self.target_cols.iter().find(|c| c.name.eq_ignore_ascii_case(s.trim())).map(|c| c.name.clone())
                            }
                        })
                        .collect();
                }
                let d = self.picker.kind(cx).map(|k| k.dialect()).unwrap_or(Dialect::MySql);
                egui::Grid::new("imap").num_columns(3).striped(true).show(ui, |ui| {
                    ui.strong("Source field");
                    ui.strong("Target field");
                    ui.strong(if self.new_table { "Type (inferred)" } else { "" });
                    ui.end_row();
                    for (i, src) in h.iter().enumerate() {
                        ui.label(src);
                        if self.new_table {
                            let mut s = self.mapping[i].clone().unwrap_or_default();
                            if ui.add(egui::TextEdit::singleline(&mut s).desired_width(200.0).hint_text("(skip)")).changed() {
                                self.mapping[i] = if s.trim().is_empty() { None } else { Some(s) };
                            }
                            let col: Vec<&Cell> = rows.iter().map(|r| &r[i]).collect();
                            ui.label(RichText::new(infer_type(d, &col)).small());
                        } else {
                            egui::ComboBox::from_id_salt(("map", i)).selected_text(self.mapping[i].clone().unwrap_or("(skip)".into())).width(200.0).show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.mapping[i], None, "(skip)");
                                for c in &self.target_cols {
                                    ui.selectable_value(&mut self.mapping[i], Some(c.name.clone()), format!("{}  {}", c.name, c.full_type()));
                                }
                            });
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
            } else {
                ui.label(RichText::new("Load a preview first").color(crate::theme::weak(ui)));
            }
            ui.separator();
            ui.strong("4. Options");
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.mode, Mode::Append, "Append");
                ui.radio_value(&mut self.mode, Mode::Replace, "Delete existing rows first");
                ui.add_enabled_ui(!self.new_table, |ui| {
                    ui.radio_value(&mut self.mode, Mode::Upsert, "Update existing by primary key (upsert)");
                });
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.empty_null, "Empty values as NULL");
                ui.checkbox(&mut self.continue_on_error, "Continue on error");
                ui.label("Batch size");
                ui.add(egui::DragValue::new(&mut self.batch).range(1..=10000));
            });
            ui.add_space(6.0);
            let can = !busy && self.preview.is_some() && !self.target.trim().is_empty() && self.mapping.iter().any(|m| m.is_some()) && self.picker.loc(cx).is_some();
            ui.horizontal(|ui| {
                if ui.add_enabled(can, egui::Button::new(RichText::new("  Start import  ").strong())).clicked() {
                    self.start(cx);
                }
                if busy && ui.button("Cancel").clicked() {
                    if let Some(p) = &self.progress {
                        p.request_cancel();
                    }
                }
            });
            progress_ui(ui, &self.progress, 140.0);
        });
    }
}

impl ImportTool {
    fn start(&mut self, cx: &mut Cx) {
        let Some(db) = self.picker.session(cx) else { return };
        let Some(loc) = self.picker.loc(cx) else { return };
        let p = Progress::new(&cx.egui);
        self.progress = Some(p.clone());
        let (path, src) = (self.path.clone(), self.src.clone());
        let schema = self.picker.table_schema(cx);
        let table = self.target.trim().to_string();
        let new_table = self.new_table;
        let mapping = self.mapping.clone();
        let (mode, batch, empty_null, coe) = (self.mode, self.batch, self.empty_null, self.continue_on_error);
        cx.actions.push(Action::RefreshObjects(loc));
        std::thread::spawn(move || {
            let d = db.dialect();
            let run = || -> Result<(), String> {
                p.log(format!("Reading {} …", path));
                let (_h, rows) = read_source(&path, &src, None)?;
                p.log(format!("{} rows read", rows.len()));
                let tref = TableRef::new(schema.clone(), &table);
                let idx: Vec<usize> = (0..mapping.len()).filter(|i| mapping[*i].is_some()).collect();
                let cols: Vec<String> = idx.iter().map(|i| mapping[*i].clone().unwrap()).collect();
                if new_table {
                    let mut td = TableDef { name: table.clone(), ..Default::default() };
                    for i in &idx {
                        let vals: Vec<&Cell> = rows.iter().take(2000).map(|r| &r[*i]).collect();
                        let mut c = ColumnDef { name: mapping[*i].clone().unwrap(), ..Default::default() };
                        c.set_full_type(&infer_type(d, &vals));
                        td.columns.push(c);
                    }
                    let ddl = crate::sqlgen::create_table(d, &tref, &td, false);
                    db.exec(ddl.trim_end_matches(';'))?;
                    p.log(format!("Created table {}", table));
                }
                if mode == Mode::Replace {
                    let n = db.exec(&format!("DELETE FROM {}", tref.sql(d)))?;
                    p.log(format!("Deleted {} existing rows", n));
                }
                let pk: Vec<String> = if mode == Mode::Upsert { db.table_def(&tref)?.pk_columns() } else { vec![] };
                if mode == Mode::Upsert && pk.is_empty() {
                    return Err("Upsert needs a primary key on the target table".into());
                }
                let total = rows.len().max(1);
                let (mut ok, mut bad) = (0usize, 0usize);
                for (bi, chunk) in rows.chunks(batch.max(1)).enumerate() {
                    if p.cancelled() {
                        p.log("Cancelled");
                        break;
                    }
                    let data: Vec<Vec<Cell>> = chunk
                        .iter()
                        .map(|r| {
                            idx.iter()
                                .map(|i| match &r[*i] {
                                    Cell::Text(s) if empty_null && s.is_empty() => Cell::Null,
                                    c => c.clone(),
                                })
                                .collect()
                        })
                        .collect();
                    let mut stmt = crate::sqlgen::insert_statements(d, &tref, &cols, &data, data.len()).remove(0);
                    if mode == Mode::Upsert {
                        let non_pk: Vec<&String> = cols.iter().filter(|c| !pk.contains(c)).collect();
                        match d {
                            Dialect::MySql => {
                                if !non_pk.is_empty() {
                                    stmt.push_str(&format!(" ON DUPLICATE KEY UPDATE {}", non_pk.iter().map(|c| format!("{0} = VALUES({0})", d.q(c))).collect::<Vec<_>>().join(", ")));
                                }
                            }
                            _ => {
                                stmt.push_str(&format!(
                                    " ON CONFLICT ({}) DO {}",
                                    pk.iter().map(|c| d.q(c)).collect::<Vec<_>>().join(", "),
                                    if non_pk.is_empty() { "NOTHING".to_string() } else { format!("UPDATE SET {}", non_pk.iter().map(|c| format!("{0} = excluded.{0}", d.q(c))).collect::<Vec<_>>().join(", ")) }
                                ));
                            }
                        }
                    }
                    match db.exec(&stmt) {
                        Ok(_) => ok += chunk.len(),
                        Err(e) => {
                            bad += chunk.len();
                            p.log(format!("ERROR in batch {}: {}", bi + 1, e));
                            if !coe {
                                return Err("Stopped on error".into());
                            }
                        }
                    }
                    p.set((ok + bad) as f32 / total as f32);
                }
                p.log(format!("Imported {} rows, {} failed", ok, bad));
                Ok(())
            };
            if let Err(e) = run() {
                p.log(format!("ERROR: {}", e));
            }
            db.close();
            p.finish();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::export::{Fmt, Opts, Writer};
    #[test]
    fn export_import_roundtrip() {
        let cols = vec![ColMeta { name: "id".into(), ..Default::default() }, ColMeta { name: "name".into(), ..Default::default() }, ColMeta { name: "email".into(), ..Default::default() }];
        let rows = vec![
            vec![Cell::Int(1), Cell::Text("Zoë, \"quoted\"".into()), Cell::Text("z@x.io".into())],
            vec![Cell::Int(2), Cell::Null, Cell::Text("line\nbreak".into())],
        ];
        for (fmt, src) in [(Fmt::Csv, SrcFmt::Csv), (Fmt::Xlsx, SrcFmt::Excel), (Fmt::Json, SrcFmt::Json)] {
            let path = std::env::temp_dir().join(format!("dbforge_rt.{}", fmt.ext()));
            let o = Opts { fmt, header: true, delimiter: ",".into(), null_text: String::new(), dialect: Dialect::MySql, mask: String::new() };
            let mut w = Writer::create(&path, &o, "t", &cols).unwrap();
            w.write_rows(&rows).unwrap();
            assert_eq!(w.finish().unwrap(), 2);
            let so = SrcOpts { fmt: src, delimiter: ",".into(), header: true, skip: 0, sheet: String::new() };
            let (h, data) = read_source(path.to_str().unwrap(), &so, None).unwrap();
            assert_eq!(h, vec!["id", "name", "email"], "{:?}", fmt);
            assert_eq!(data.len(), 2, "{:?}", fmt);
            assert_eq!(data[0][1].as_text(), "Zoë, \"quoted\"", "{:?}", fmt);
            assert_eq!(data[1][2].as_text(), "line\nbreak", "{:?}", fmt);
        }
        // masking
        let path = std::env::temp_dir().join("dbforge_mask.csv");
        let o = Opts { fmt: Fmt::Csv, header: true, delimiter: ",".into(), null_text: String::new(), dialect: Dialect::MySql, mask: "email".into() };
        let mut w = Writer::create(&path, &o, "t", &cols).unwrap();
        w.write_rows(&rows).unwrap();
        w.finish().unwrap();
        let s = std::fs::read_to_string(&path).unwrap();
        assert!(!s.contains("z@x.io") && s.contains("z****o"), "{}", s);
    }
}
