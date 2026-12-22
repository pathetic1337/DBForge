//! Export wizard: tables or query results to CSV, TXT, JSON, XML, HTML, SQL,
//! Excel (.xlsx) and Markdown.

use super::{progress_ui, running, DbPicker, TableList};
use crate::app::{Cx, Tool};
use crate::model::*;
use crate::worker::Progress;
use eframe::egui::{self, RichText, Ui};
use std::io::Write;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fmt {
    Csv,
    Txt,
    Json,
    Xml,
    Html,
    Sql,
    Xlsx,
    Markdown,
}

impl Fmt {
    pub const ALL: [Fmt; 8] = [Fmt::Csv, Fmt::Txt, Fmt::Json, Fmt::Xml, Fmt::Html, Fmt::Sql, Fmt::Xlsx, Fmt::Markdown];
    pub fn ext(self) -> &'static str {
        match self {
            Fmt::Csv => "csv",
            Fmt::Txt => "txt",
            Fmt::Json => "json",
            Fmt::Xml => "xml",
            Fmt::Html => "html",
            Fmt::Sql => "sql",
            Fmt::Xlsx => "xlsx",
            Fmt::Markdown => "md",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Fmt::Csv => "CSV file (*.csv)",
            Fmt::Txt => "Text file, tab separated (*.txt)",
            Fmt::Json => "JSON file (*.json)",
            Fmt::Xml => "XML file (*.xml)",
            Fmt::Html => "HTML file (*.html)",
            Fmt::Sql => "SQL INSERT script (*.sql)",
            Fmt::Xlsx => "Excel workbook (*.xlsx)",
            Fmt::Markdown => "Markdown table (*.md)",
        }
    }
}

#[derive(Clone)]
pub struct Opts {
    pub fmt: Fmt,
    pub header: bool,
    pub delimiter: String,
    pub null_text: String,
    pub dialect: Dialect,
    /// Comma separated column names whose values are masked in the output.
    pub mask: String,
}

/// Mask a value keeping a little of it visible: "alice@example.com" -> "al*************om".
pub fn mask_value(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    if n <= 4 {
        return "*".repeat(n);
    }
    let keep = (n / 6).clamp(1, 3);
    chars[..keep].iter().collect::<String>() + &"*".repeat(n - keep * 2) + &chars[n - keep..].iter().collect::<String>()
}

pub struct ExportTool {
    picker: DbPicker,
    tables: TableList,
    preselect: Vec<String>,
    result: Option<QueryResult>,
    opts: Opts,
    path: String,
    progress: Option<Progress>,
}

impl ExportTool {
    pub fn new(conn: Option<String>, db: Option<String>, tables: Vec<(Option<String>, String)>) -> Self {
        let mut picker = DbPicker::new(conn, db);
        if let Some((s, _)) = tables.first() {
            picker.schema = s.clone();
        }
        ExportTool {
            picker,
            tables: TableList::default(),
            preselect: tables.into_iter().map(|t| t.1).collect(),
            result: None,
            opts: Opts { fmt: Fmt::Csv, header: true, delimiter: ",".into(), null_text: String::new(), dialect: Dialect::MySql, mask: String::new() },
            path: default_backup_dir().parent().map(|p| p.join("Exports")).unwrap_or_default().to_string_lossy().to_string(),
            progress: None,
        }
    }
    pub fn from_result(r: QueryResult) -> Self {
        let mut t = Self::new(None, None, vec![]);
        t.path = dirs::document_dir().unwrap_or_default().join(format!("result.{}", t.opts.fmt.ext())).to_string_lossy().to_string();
        t.result = Some(r);
        t
    }
}

/// Streaming writer for one table.
pub struct Writer {
    fmt: Fmt,
    opts: Opts,
    table: String,
    cols: Vec<String>,
    out: Option<std::io::BufWriter<std::fs::File>>,
    csv: Option<csv::Writer<std::fs::File>>,
    wb: Option<(rust_xlsxwriter::Workbook, u32)>,
    path: std::path::PathBuf,
    first: bool,
    pub rows: u64,
}

impl Writer {
    pub fn create(path: &std::path::Path, opts: &Opts, table: &str, cols: &[ColMeta]) -> Result<Writer, String> {
        if let Some(p) = path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let mut w = Writer {
            fmt: opts.fmt,
            opts: opts.clone(),
            table: table.to_string(),
            cols: cols.iter().map(|c| c.name.clone()).collect(),
            out: None,
            csv: None,
            wb: None,
            path: path.to_path_buf(),
            first: true,
            rows: 0,
        };
        match opts.fmt {
            Fmt::Csv | Fmt::Txt => {
                let delim = if opts.fmt == Fmt::Txt { b'\t' } else { opts.delimiter.as_bytes().first().copied().unwrap_or(b',') };
                let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
                let mut c = csv::WriterBuilder::new().delimiter(delim).from_writer(f);
                if opts.header {
                    c.write_record(&w.cols).map_err(|e| e.to_string())?;
                }
                w.csv = Some(c);
            }
            Fmt::Xlsx => {
                let mut wb = rust_xlsxwriter::Workbook::new();
                let ws = wb.add_worksheet();
                let _ = ws.set_name(&table.chars().take(31).collect::<String>().replace(['[', ']', ':', '*', '?', '/', '\\'], "_"));
                let bold = rust_xlsxwriter::Format::new().set_bold().set_background_color(rust_xlsxwriter::Color::RGB(0xDDE7FF));
                let mut row = 0;
                if opts.header {
                    for (i, c) in w.cols.iter().enumerate() {
                        ws.write_string_with_format(0, i as u16, c, &bold).map_err(|e| e.to_string())?;
                    }
                    let _ = ws.set_freeze_panes(1, 0);
                    row = 1;
                }
                w.wb = Some((wb, row));
            }
            _ => {
                let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
                let mut o = std::io::BufWriter::new(f);
                let d = opts.dialect;
                let head = match opts.fmt {
                    Fmt::Json => "[\n".to_string(),
                    Fmt::Xml => format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<{}>\n", xml_name(table)),
                    Fmt::Html => format!(
                        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>{t}</title><style>body{{font-family:Segoe UI,Arial,sans-serif;margin:24px}}table{{border-collapse:collapse}}th,td{{border:1px solid #d0d4da;padding:4px 8px;font-size:13px}}th{{background:#eef2fa;text-align:left}}tr:nth-child(even){{background:#f7f9fc}}</style></head><body><h2>{t}</h2>\n<table>\n{h}",
                        t = html_esc(table),
                        h = if opts.header { format!("<tr>{}</tr>\n", w.cols.iter().map(|c| format!("<th>{}</th>", html_esc(c))).collect::<String>()) } else { String::new() }
                    ),
                    Fmt::Markdown => format!("| {} |\n|{}|\n", w.cols.join(" | "), w.cols.iter().map(|_| "---").collect::<Vec<_>>().join("|")),
                    Fmt::Sql => format!("-- Exported by DBForge {}\n-- Table: {}\n\n", now_str(), d.q(table)),
                    _ => String::new(),
                };
                o.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
                w.out = Some(o);
            }
        }
        Ok(w)
    }

    pub fn write_rows(&mut self, rows: &[Vec<Cell>]) -> Result<(), String> {
        let null = self.opts.null_text.clone();
        let masked: Vec<bool> = {
            let m: Vec<String> = self.opts.mask.split(',').map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect();
            self.cols.iter().map(|c| m.contains(&c.to_lowercase())).collect()
        };
        let masked_rows: Vec<Vec<Cell>>;
        let rows: &[Vec<Cell>] = if masked.iter().any(|m| *m) {
            masked_rows = rows
                .iter()
                .map(|r| r.iter().enumerate().map(|(i, c)| if masked.get(i).copied().unwrap_or(false) && !c.is_null() { Cell::Text(mask_value(&c.as_text())) } else { c.clone() }).collect())
                .collect();
            &masked_rows
        } else {
            rows
        };
        let txt = |c: &Cell| -> String {
            if c.is_null() {
                null.clone()
            } else {
                c.as_text().to_string()
            }
        };
        match self.fmt {
            Fmt::Csv | Fmt::Txt => {
                let c = self.csv.as_mut().unwrap();
                for r in rows {
                    c.write_record(r.iter().map(txt)).map_err(|e| e.to_string())?;
                }
            }
            Fmt::Xlsx => {
                let (wb, row) = self.wb.as_mut().unwrap();
                let ws = wb.worksheet_from_index(0).map_err(|e| e.to_string())?;
                for r in rows {
                    if *row >= 1_048_575 {
                        return Err("Excel row limit (1,048,576) reached".into());
                    }
                    for (i, c) in r.iter().enumerate() {
                        let col = i as u16;
                        match c {
                            Cell::Null => {}
                            Cell::Int(v) => {
                                ws.write_number(*row, col, *v as f64).map_err(|e| e.to_string())?;
                            }
                            Cell::Float(v) => {
                                ws.write_number(*row, col, *v).map_err(|e| e.to_string())?;
                            }
                            other => {
                                let s = other.as_text();
                                let s: String = s.chars().take(32000).collect();
                                ws.write_string(*row, col, &s).map_err(|e| e.to_string())?;
                            }
                        }
                    }
                    *row += 1;
                }
            }
            _ => {
                let o = self.out.as_mut().unwrap();
                let mut buf = String::new();
                for r in rows {
                    match self.fmt {
                        Fmt::Json => {
                            let mut m = serde_json::Map::new();
                            for (i, c) in r.iter().enumerate() {
                                m.insert(self.cols[i].clone(), c.to_json());
                            }
                            if !self.first {
                                buf.push_str(",\n");
                            }
                            buf.push_str("  ");
                            buf.push_str(&serde_json::to_string(&serde_json::Value::Object(m)).unwrap_or_default());
                        }
                        Fmt::Xml => {
                            buf.push_str("  <row>\n");
                            for (i, c) in r.iter().enumerate() {
                                let n = xml_name(&self.cols[i]);
                                if c.is_null() {
                                    buf.push_str(&format!("    <{} null=\"true\"/>\n", n));
                                } else {
                                    buf.push_str(&format!("    <{n}>{}</{n}>\n", html_esc(&c.as_text()), n = n));
                                }
                            }
                            buf.push_str("  </row>\n");
                        }
                        Fmt::Html => {
                            buf.push_str("<tr>");
                            for c in r {
                                buf.push_str(&format!("<td>{}</td>", html_esc(&txt(c))));
                            }
                            buf.push_str("</tr>\n");
                        }
                        Fmt::Markdown => {
                            buf.push_str(&format!("| {} |\n", r.iter().map(|c| txt(c).replace('|', "\\|").replace('\n', " ")).collect::<Vec<_>>().join(" | ")));
                        }
                        Fmt::Sql => {}
                        _ => {}
                    }
                    self.first = false;
                }
                if self.fmt == Fmt::Sql {
                    let d = self.opts.dialect;
                    let t = TableRef::new(None, &self.table);
                    for s in crate::sqlgen::insert_statements(d, &t, &self.cols, rows, 100) {
                        buf.push_str(&s);
                        buf.push_str(";\n");
                    }
                }
                o.write_all(buf.as_bytes()).map_err(|e| e.to_string())?;
            }
        }
        self.rows += rows.len() as u64;
        Ok(())
    }

    pub fn finish(mut self) -> Result<u64, String> {
        match self.fmt {
            Fmt::Csv | Fmt::Txt => {
                self.csv.take().unwrap().flush().map_err(|e| e.to_string())?;
            }
            Fmt::Xlsx => {
                let (mut wb, _) = self.wb.take().unwrap();
                if let Ok(ws) = wb.worksheet_from_index(0) {
                    let _ = ws.autofit();
                }
                wb.save(&self.path).map_err(|e| e.to_string())?;
            }
            _ => {
                let mut o = self.out.take().unwrap();
                let tail = match self.fmt {
                    Fmt::Json => "\n]\n".to_string(),
                    Fmt::Xml => format!("</{}>\n", xml_name(&self.table)),
                    Fmt::Html => "</table></body></html>\n".to_string(),
                    _ => String::new(),
                };
                o.write_all(tail.as_bytes()).map_err(|e| e.to_string())?;
                o.flush().map_err(|e| e.to_string())?;
            }
        }
        Ok(self.rows)
    }
}

pub fn html_esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn xml_name(s: &str) -> String {
    let mut o: String = s.chars().map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    if o.is_empty() || o.chars().next().map(|c| c.is_ascii_digit() || c == '-').unwrap_or(false) {
        o.insert(0, '_');
    }
    o
}

impl Tool for ExportTool {
    fn title(&self) -> String {
        "Export Wizard".into()
    }
    fn size(&self) -> [f32; 2] {
        [720.0, 600.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let busy = running(&self.progress);
        if self.result.is_none() {
            ui.strong("1. Source");
            if self.picker.ui(ui, cx, "exp") {
                self.preselect.clear();
            }
            self.tables.sync(cx, &self.picker, &self.preselect, true);
            self.tables.ui(ui, 150.0);
        } else {
            let r = self.result.as_ref().unwrap();
            ui.label(format!("Source: query result — {} rows, {} columns", r.rows.len(), r.columns.len()));
        }
        ui.separator();
        ui.strong("2. Format");
        let mut fmt = self.opts.fmt;
        egui::Grid::new("fmts").num_columns(2).show(ui, |ui| {
            for (i, f) in Fmt::ALL.iter().enumerate() {
                ui.radio_value(&mut fmt, *f, f.label());
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
        if fmt != self.opts.fmt {
            // keep extension in sync for single-file exports
            if let Some(p) = std::path::Path::new(&self.path).extension().map(|_| std::path::Path::new(&self.path).with_extension(fmt.ext())) {
                self.path = p.to_string_lossy().to_string();
            }
            self.opts.fmt = fmt;
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.opts.header, "Include column names");
            if self.opts.fmt == Fmt::Csv {
                ui.label("Delimiter");
                ui.add(egui::TextEdit::singleline(&mut self.opts.delimiter).desired_width(30.0));
            }
            ui.label("NULL as");
            ui.add(egui::TextEdit::singleline(&mut self.opts.null_text).desired_width(60.0).hint_text("empty"));
        });
        ui.horizontal(|ui| {
            ui.label("Mask columns");
            ui.add(egui::TextEdit::singleline(&mut self.opts.mask).desired_width(320.0).hint_text("e.g. email, phone, password  (data masking)"));
        });
        ui.separator();
        ui.strong("3. Output");
        let multi = self.result.is_none() && self.tables.selected().len() != 1;
        ui.label(if multi { "Folder (one file per table)" } else { "File or folder" });
        if multi {
            crate::files::folder_field(ui, &mut self.path);
        } else {
            let name = self.tables.selected().first().cloned().unwrap_or("result".into());
            crate::files::path_field(ui, &mut self.path, true, &format!("{}.{}", name, self.opts.fmt.ext()), self.opts.fmt.label(), &[self.opts.fmt.ext()]);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let can = !busy && (self.result.is_some() || !self.tables.selected().is_empty()) && !self.path.trim().is_empty();
            if ui.add_enabled(can, egui::Button::new(RichText::new("  Start  ").strong())).clicked() {
                let p = Progress::new(&cx.egui);
                self.progress = Some(p.clone());
                let mut opts = self.opts.clone();
                let path = std::path::PathBuf::from(self.path.trim());
                if let Some(r) = self.result.clone() {
                    let target = if path.is_dir() || path.extension().is_none() { path.join(format!("result.{}", opts.fmt.ext())) } else { path };
                    std::thread::spawn(move || {
                        let res = (|| -> Result<u64, String> {
                            let mut w = Writer::create(&target, &opts, "result", &r.columns)?;
                            w.write_rows(&r.rows)?;
                            w.finish()
                        })();
                        match res {
                            Ok(n) => p.log(format!("Exported {} rows to {}", n, target.display())),
                            Err(e) => p.log(format!("ERROR: {}", e)),
                        }
                        p.finish();
                    });
                } else if let Some(db) = self.picker.session(cx) {
                    opts.dialect = db.dialect();
                    let tables = self.tables.selected();
                    let schema = self.picker.table_schema(cx);
                    let single = tables.len() == 1 && path.extension().is_some();
                    std::thread::spawn(move || {
                        let n = tables.len();
                        for (i, t) in tables.iter().enumerate() {
                            if p.cancelled() {
                                p.log("Cancelled");
                                break;
                            }
                            let target = if single { path.clone() } else { path.join(format!("{}.{}", t, opts.fmt.ext())) };
                            p.log(format!("Exporting {} …", t));
                            let tref = TableRef::new(schema.clone(), t);
                            let res = (|| -> Result<u64, String> {
                                let mut w: Option<Writer> = None;
                                super::for_each_page(&db, &tref, 5000, &[], |page| {
                                    if w.is_none() {
                                        w = Some(Writer::create(&target, &opts, t, &page.columns)?);
                                    }
                                    w.as_mut().unwrap().write_rows(&page.rows)?;
                                    Ok(!p.cancelled())
                                })?;
                                match w {
                                    Some(w) => w.finish(),
                                    None => {
                                        // empty table: still write header
                                        let cols = db.query(&format!("SELECT * FROM {} WHERE 1=0", tref.sql(db.dialect())))?.columns;
                                        Writer::create(&target, &opts, t, &cols)?.finish()
                                    }
                                }
                            })();
                            match res {
                                Ok(rows) => p.log(format!("  {} rows → {}", rows, target.display())),
                                Err(e) => p.log(format!("  ERROR: {}", e)),
                            }
                            p.set((i + 1) as f32 / n as f32);
                        }
                        db.close();
                        p.log("Finished");
                        p.finish();
                    });
                }
            }
            if busy && ui.button("Cancel").clicked() {
                if let Some(p) = &self.progress {
                    p.request_cancel();
                }
            }
            if let Some(p) = &self.progress {
                if p.state().done && ui.button("Open folder").clicked() {
                    let pth = std::path::Path::new(&self.path);
                    let dir = if pth.extension().is_some() { pth.parent().map(|x| x.to_path_buf()).unwrap_or_default() } else { pth.to_path_buf() };
                    crate::files::open_external(&dir.to_string_lossy());
                }
            }
        });
        progress_ui(ui, &self.progress, 140.0);
    }
}
