//! Data Dictionary: HTML / Markdown documentation of every table.

use super::{progress_ui, running, DbPicker, TableList};
use crate::app::{Cx, Tool};
use crate::model::*;
use crate::tools::export::html_esc;
use crate::worker::Progress;
use eframe::egui::{self, RichText, Ui};

pub struct DictTool {
    picker: DbPicker,
    tables: TableList,
    markdown: bool,
    path: String,
    progress: Option<Progress>,
    open_after: bool,
}

impl DictTool {
    pub fn new(conn: Option<String>, db: Option<String>) -> Self {
        DictTool {
            picker: DbPicker::new(conn, db),
            tables: TableList::default(),
            markdown: false,
            path: dirs::document_dir().unwrap_or_default().join("data_dictionary.html").to_string_lossy().to_string(),
            progress: None,
            open_after: true,
        }
    }
}

impl Tool for DictTool {
    fn title(&self) -> String {
        "Data Dictionary".into()
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let busy = running(&self.progress);
        self.picker.ui(ui, cx, "dict");
        self.tables.sync(cx, &self.picker, &[], true);
        self.tables.ui(ui, 180.0);
        ui.horizontal(|ui| {
            if ui.radio(!self.markdown, "HTML").clicked() {
                self.markdown = false;
                self.path = std::path::Path::new(&self.path).with_extension("html").to_string_lossy().to_string();
            }
            if ui.radio(self.markdown, "Markdown").clicked() {
                self.markdown = true;
                self.path = std::path::Path::new(&self.path).with_extension("md").to_string_lossy().to_string();
            }
            ui.checkbox(&mut self.open_after, "Open when done");
        });
        crate::files::path_field(ui, &mut self.path, true, "data_dictionary.html", "Document", &["html", "md"]);
        let can = !busy && self.picker.loc(cx).is_some() && !self.tables.selected().is_empty();
        if ui.add_enabled(can, egui::Button::new(RichText::new("  Generate  ").strong())).clicked() {
            if let Some(db) = self.picker.session(cx) {
                let p = Progress::new(&cx.egui);
                self.progress = Some(p.clone());
                let (tables, schema, md, path, open) = (self.tables.selected(), self.picker.table_schema(cx), self.markdown, self.path.clone(), self.open_after);
                let title = format!("{} — {}", db.cfg.name, self.picker.db.clone().unwrap_or_default());
                std::thread::spawn(move || {
                    let mut out = String::new();
                    if md {
                        out.push_str(&format!("# Data dictionary: {}\n\nGenerated {}\n\n", title, now_str()));
                    } else {
                        out.push_str(&format!(
                            "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{t}</title><style>\
                            body{{font-family:Segoe UI,Arial,sans-serif;margin:0;color:#222}}nav{{position:fixed;top:0;left:0;bottom:0;width:240px;overflow:auto;background:#f4f6fa;border-right:1px solid #dde;padding:16px}}\
                            nav a{{display:block;color:#2f6fed;text-decoration:none;padding:2px 0;font-size:13px}}main{{margin-left:280px;padding:24px 32px}}\
                            table{{border-collapse:collapse;width:100%;margin:8px 0 28px}}th,td{{border:1px solid #dfe3ea;padding:5px 8px;font-size:13px;text-align:left;vertical-align:top}}\
                            th{{background:#eef2fa}}h2{{border-bottom:2px solid #2f6fed;padding-bottom:4px;margin-top:36px}}.pk{{color:#c9a000;font-weight:bold}}.muted{{color:#777}}</style></head><body>\
                            <nav><b>{t}</b><br><span class=\"muted\">{n}</span><hr>",
                            t = html_esc(&title),
                            n = now_str()
                        ));
                        for t in &tables {
                            out.push_str(&format!("<a href=\"#t_{0}\">{0}</a>", html_esc(t)));
                        }
                        out.push_str(&format!("</nav><main><h1>{}</h1>", html_esc(&title)));
                    }
                    let n = tables.len().max(1);
                    for (i, t) in tables.iter().enumerate() {
                        match db.table_def(&TableRef::new(schema.clone(), t)) {
                            Ok(td) => {
                                if md {
                                    out.push_str(&format!("## {}\n\n{}\n\n| Field | Type | Null | Key | Default | Comment |\n|---|---|---|---|---|---|\n", t, td.comment));
                                    for c in &td.columns {
                                        out.push_str(&format!(
                                            "| {} | {} | {} | {} | {} | {} |\n",
                                            c.name,
                                            c.full_type(),
                                            if c.not_null { "NO" } else { "YES" },
                                            if c.pk { "PK" } else { "" },
                                            c.default.clone().unwrap_or_default().replace('|', "\\|"),
                                            c.comment.replace('|', "\\|")
                                        ));
                                    }
                                    let ix: Vec<_> = td.indexes.iter().filter(|x| !x.primary).collect();
                                    if !ix.is_empty() {
                                        out.push_str("\n**Indexes:** ");
                                        out.push_str(&ix.iter().map(|x| format!("`{}` ({}){}", x.name, x.columns.join(", "), if x.unique { " unique" } else { "" })).collect::<Vec<_>>().join(", "));
                                        out.push('\n');
                                    }
                                    for f in &td.fks {
                                        out.push_str(&format!("\n**FK** `{}`: ({}) → {}({})", f.name, f.columns.join(", "), f.ref_table, f.ref_columns.join(", ")));
                                    }
                                    out.push_str("\n\n");
                                } else {
                                    out.push_str(&format!("<h2 id=\"t_{0}\">{0}</h2>", html_esc(t)));
                                    if !td.comment.is_empty() {
                                        out.push_str(&format!("<p>{}</p>", html_esc(&td.comment)));
                                    }
                                    out.push_str("<table><tr><th>#</th><th>Field</th><th>Type</th><th>Null</th><th>Key</th><th>Default</th><th>Extra</th><th>Comment</th></tr>");
                                    for (j, c) in td.columns.iter().enumerate() {
                                        let fk = td.fks.iter().find(|f| f.columns.contains(&c.name)).map(|f| format!("FK → {}.{}", f.ref_table, f.ref_columns.join(","))).unwrap_or_default();
                                        out.push_str(&format!(
                                            "<tr><td class=\"muted\">{}</td><td>{}</td><td>{}</td><td>{}</td><td class=\"pk\">{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                                            j + 1,
                                            html_esc(&c.name),
                                            html_esc(&c.full_type()),
                                            if c.not_null { "NO" } else { "YES" },
                                            if c.pk { "PK" } else { "" },
                                            html_esc(&c.default.clone().unwrap_or_default()),
                                            html_esc(&format!("{} {}", if c.auto_inc { "auto increment" } else { "" }, fk).trim().to_string()),
                                            html_esc(&c.comment)
                                        ));
                                    }
                                    out.push_str("</table>");
                                    let ix: Vec<_> = td.indexes.iter().filter(|x| !x.primary).collect();
                                    if !ix.is_empty() {
                                        out.push_str("<b>Indexes</b><table><tr><th>Name</th><th>Fields</th><th>Unique</th></tr>");
                                        for x in ix {
                                            out.push_str(&format!("<tr><td>{}</td><td>{}</td><td>{}</td></tr>", html_esc(&x.name), html_esc(&x.columns.join(", ")), if x.unique { "yes" } else { "" }));
                                        }
                                        out.push_str("</table>");
                                    }
                                }
                                p.log(format!("{}: {} fields", t, td.columns.len()));
                            }
                            Err(e) => p.log(format!("ERROR {}: {}", t, e)),
                        }
                        p.set((i + 1) as f32 / n as f32);
                    }
                    if !md {
                        out.push_str("</main></body></html>");
                    }
                    match std::fs::write(&path, out) {
                        Ok(_) => {
                            p.log(format!("Written {}", path));
                            if open {
                                crate::files::open_external(&path);
                            }
                        }
                        Err(e) => p.log(format!("ERROR: {}", e)),
                    }
                    db.close();
                    p.finish();
                });
            }
        }
        progress_ui(ui, &self.progress, 120.0);
    }
}
