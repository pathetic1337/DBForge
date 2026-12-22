//! Table designer: edit fields, indexes, foreign keys, checks and options with
//! a live SQL preview. Saving runs the generated ALTER/CREATE statements.

use crate::app::{Action, Cx, Loc, Tab};
use crate::db::Db;
use crate::model::*;
use crate::sqlgen;
use crate::theme::{self, Icon};
use crate::worker::{self, Pending};
use eframe::egui::{self, Color32, RichText, Ui};
use egui_extras::{Column, TableBuilder};

#[derive(PartialEq, Clone, Copy)]
enum Sub {
    Fields,
    Indexes,
    Fks,
    Checks,
    Options,
    Sql,
}

pub struct DesignerTab {
    db: Db,
    loc: Loc,
    schema: Option<String>,
    orig_name: Option<String>,
    orig: Option<TableDef>,
    def: TableDef,
    orig_names: Vec<Option<String>>,
    sel: Option<usize>,
    sub: Sub,
    load: Option<Pending<(TableDef, Vec<String>)>>,
    save: Option<Pending<()>>,
    ref_cols: std::collections::HashMap<String, Vec<String>>,
    ref_load: Option<Pending<(String, Vec<String>)>>,
    tables: Vec<String>,
    error: Option<String>,
    loaded: bool,
    tables_fetched: bool,
}

impl DesignerTab {
    pub fn new(db: Db, loc: Loc, table: Option<String>) -> DesignerTab {
        let schema = db.default_schema(loc.schema.as_deref());
        let d = db.dialect();
        let mut def = TableDef::default();
        let mut orig_names = vec![];
        if table.is_none() {
            let mut id = ColumnDef { name: "id".into(), not_null: true, pk: true, auto_inc: true, ..Default::default() };
            id.set_full_type(match d {
                Dialect::MySql => "int",
                Dialect::Postgres => "integer",
                Dialect::Sqlite => "INTEGER",
            });
            def.columns.push(id);
            orig_names.push(None);
            if d == Dialect::MySql {
                def.engine = "InnoDB".into();
            }
        }
        DesignerTab {
            db,
            loc,
            schema,
            loaded: table.is_none(),
            orig_name: table,
            orig: None,
            def,
            orig_names,
            sel: Some(0),
            sub: Sub::Fields,
            load: None,
            save: None,
            ref_cols: Default::default(),
            ref_load: None,
            tables: vec![],
            error: None,
            tables_fetched: false,
        }
    }

    fn d(&self) -> Dialect {
        self.db.dialect()
    }

    fn start_load(&mut self, ctx: &egui::Context) {
        let db = self.db.clone();
        let tref = self.orig_name.as_ref().map(|n| TableRef::new(self.schema.clone(), n));
        let schema = self.loc.schema.clone();
        self.load = Some(worker::spawn(ctx, move || {
            let def = match &tref {
                Some(t) => db.table_def(t)?,
                None => TableDef::default(),
            };
            let tables = db.list_objects(schema.as_deref())?.into_iter().filter(|o| o.kind == ObjKind::Table).map(|o| o.name).collect();
            Ok((def, tables))
        }));
    }

    fn normalized(&self) -> TableDef {
        let d = self.d();
        let mut t = self.def.clone();
        for c in &mut t.columns {
            c.default = norm_default(d, c);
            c.name = c.name.trim().to_string();
            c.data_type = c.data_type.trim().to_string();
            if d == Dialect::Sqlite {
                c.unsigned = false;
            }
        }
        t.name = t.name.trim().to_string();
        for ix in &mut t.indexes {
            ix.columns = ix.columns.iter().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
        }
        for f in &mut t.fks {
            f.columns = f.columns.iter().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
            f.ref_columns = f.ref_columns.iter().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
        }
        t
    }

    fn statements(&self) -> Result<Vec<String>, String> {
        let d = self.d();
        let t = self.normalized();
        if t.name.is_empty() {
            return Err("Enter a table name (Options tab).".into());
        }
        if t.columns.is_empty() {
            return Err("A table needs at least one field.".into());
        }
        let mut seen = std::collections::HashSet::new();
        for c in &t.columns {
            if c.name.is_empty() {
                return Err("Every field needs a name.".into());
            }
            if c.data_type.is_empty() {
                return Err(format!("Field '{}' needs a type.", c.name));
            }
            if !seen.insert(c.name.to_lowercase()) {
                return Err(format!("Duplicate field name '{}'.", c.name));
            }
        }
        match &self.orig {
            None => {
                let tref = TableRef::new(self.schema.clone(), &t.name);
                let sql = sqlgen::create_table(d, &tref, &t, true);
                Ok(crate::sqlutil::split_statements(&sql).into_iter().map(|s| s.sql).collect())
            }
            Some(o) => {
                let tref = TableRef::new(self.schema.clone(), &o.name);
                Ok(sqlgen::alter_table(d, &tref, o, &t, &self.orig_names))
            }
        }
    }

    fn do_save(&mut self, ctx: &egui::Context) {
        let stmts = match self.statements() {
            Ok(s) => s,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        if stmts.is_empty() {
            self.error = Some("No changes to save.".into());
            return;
        }
        self.error = None;
        let db = self.db.clone();
        let d = self.d();
        self.save = Some(worker::spawn(ctx, move || {
            match d {
                Dialect::Postgres => {
                    db.exec_in_tx(&stmts)?;
                }
                Dialect::Sqlite => {
                    for s in &stmts {
                        if let Err(e) = db.exec(s) {
                            let _ = db.exec("ROLLBACK");
                            let _ = db.exec("PRAGMA foreign_keys = ON");
                            return Err(format!("{}\n\nStatement:\n{}", e, s));
                        }
                    }
                }
                Dialect::MySql => {
                    for s in &stmts {
                        db.exec(s).map_err(|e| format!("{}\n\nStatement:\n{}", e, s))?;
                    }
                }
            }
            Ok(())
        }));
    }

    fn poll(&mut self, cx: &mut Cx) {
        if let Some(r) = worker::take(&mut self.load) {
            match r {
                Ok((def, tables)) => {
                    if self.orig_name.is_some() {
                        self.orig_names = def.columns.iter().map(|c| Some(c.name.clone())).collect();
                        self.orig = Some(def.clone());
                        self.def = def;
                    }
                    self.tables = tables;
                    self.loaded = true;
                }
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(r) = worker::take(&mut self.save) {
            match r {
                Ok(()) => {
                    cx.toast(format!("Table {} saved", self.def.name), false);
                    self.orig_name = Some(self.def.name.trim().to_string());
                    cx.actions.push(Action::RefreshObjects(self.loc.clone()));
                    let ctx = cx.egui.clone();
                    self.start_load(&ctx);
                }
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(r) = worker::take(&mut self.ref_load) {
            if let Ok((t, cols)) = r {
                self.ref_cols.insert(t, cols);
            }
        }
    }

    fn want_ref_cols(&mut self, ctx: &egui::Context, table: &str) {
        if table.is_empty() || self.ref_cols.contains_key(table) || self.ref_load.is_some() {
            return;
        }
        let db = self.db.clone();
        let t = TableRef::new(self.schema.clone(), table);
        let tn = table.to_string();
        self.ref_load = Some(worker::spawn(ctx, move || Ok((tn, db.table_def(&t)?.columns.into_iter().map(|c| c.name).collect()))));
    }

    fn fields_ui(&mut self, ui: &mut Ui) {
        let d = self.d();
        let types = sqlgen::type_list(d);
        let n = self.def.columns.len();
        let mut select = None;
        egui::TopBottomPanel::bottom(ui.id().with("field_detail")).resizable(true).default_height(150.0).show_inside(ui, |ui| {
            if let Some(i) = self.sel.filter(|i| *i < n) {
                let c = &mut self.def.columns[i];
                ui.add_space(4.0);
                egui::Grid::new("fdetail").num_columns(4).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label("Default");
                    ui.horizontal(|ui| {
                        let mut s = c.default.clone().unwrap_or_default();
                        if ui.add(egui::TextEdit::singleline(&mut s).desired_width(220.0).hint_text("none")).changed() {
                            c.default = if s.is_empty() { None } else { Some(s) };
                        }
                        ui.menu_button("▾", |ui| {
                            for (l, v) in [("No default", None), ("NULL", Some("NULL")), ("Empty string", Some("''")), ("CURRENT_TIMESTAMP", Some("CURRENT_TIMESTAMP")), ("0", Some("0"))] {
                                if ui.button(l).clicked() {
                                    c.default = v.map(|x| x.to_string());
                                    ui.close_menu();
                                }
                            }
                            if d == Dialect::Postgres {
                                for v in ["now()", "gen_random_uuid()", "true", "false"] {
                                    if ui.button(v).clicked() {
                                        c.default = Some(v.into());
                                        ui.close_menu();
                                    }
                                }
                            }
                        });
                    });
                    ui.label("Comment");
                    ui.add_enabled(d != Dialect::Sqlite, egui::TextEdit::singleline(&mut c.comment).desired_width(260.0));
                    ui.end_row();
                    if d == Dialect::MySql {
                        ui.label("On update");
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut c.on_update).desired_width(220.0).hint_text("e.g. CURRENT_TIMESTAMP"));
                        });
                        ui.label("Collation");
                        ui.add(egui::TextEdit::singleline(&mut c.collation).desired_width(260.0).hint_text("inherit table collation"));
                        ui.end_row();
                        ui.label("Unsigned");
                        ui.add_enabled(c.is_numeric(), egui::Checkbox::without_text(&mut c.unsigned));
                        let t = c.data_type.to_lowercase();
                        if t == "enum" || t == "set" {
                            ui.label("Values");
                            ui.add(egui::TextEdit::singleline(&mut c.length).desired_width(260.0).hint_text("'a','b','c'"));
                        }
                        ui.end_row();
                    }
                });
                ui.label(RichText::new("Defaults are SQL: quote text like 'abc'. Plain words are quoted automatically.").small().color(theme::weak(ui)));
            } else {
                ui.label(RichText::new("Select a field to edit its details").color(theme::weak(ui)));
            }
        });
        egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(ui, |ui| {
            egui::ScrollArea::horizontal().show(ui, |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::exact(26.0))
                    .column(Column::initial(170.0).at_least(80.0).resizable(true).clip(true))
                    .column(Column::initial(190.0).at_least(100.0).resizable(true).clip(true))
                    .column(Column::initial(70.0).resizable(true).clip(true))
                    .column(Column::initial(70.0).resizable(true).clip(true))
                    .column(Column::exact(66.0))
                    .column(Column::exact(40.0))
                    .column(Column::exact(70.0))
                    .column(Column::initial(150.0).resizable(true).clip(true))
                    .column(Column::remainder().at_least(120.0).clip(true))
                    .header(26.0, |mut h| {
                        for t in ["", "Name", "Type", "Length", "Decimals", "Not null", "Key", "Auto inc", "Default", "Comment"] {
                            h.col(|ui| {
                                ui.strong(t);
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(28.0, n, |mut row| {
                            let i = row.index();
                            let selected = self.sel == Some(i);
                            row.set_selected(selected);
                            let is_new = self.orig_names.get(i).map(|o| o.is_none()).unwrap_or(true);
                            let c = &mut self.def.columns[i];
                            row.col(|ui| {
                                let r = ui.add(egui::Label::new(if c.pk { "🔑" } else if is_new { "✚" } else { "  " }).sense(egui::Sense::click()));
                                if r.clicked() {
                                    select = Some(i);
                                }
                            });
                            row.col(|ui| {
                                let r = ui.add(egui::TextEdit::singleline(&mut c.name).desired_width(f32::INFINITY));
                                if r.gained_focus() {
                                    select = Some(i);
                                }
                            });
                            row.col(|ui| {
                                ui.horizontal(|ui| {
                                    let r = ui.add(egui::TextEdit::singleline(&mut c.data_type).desired_width((ui.available_width() - 34.0).max(40.0)));
                                    if r.gained_focus() {
                                        select = Some(i);
                                    }
                                    ui.menu_button("▾", |ui| {
                                        ui.set_min_width(170.0);
                                        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                                            for t in types {
                                                if ui.button(*t).clicked() {
                                                    c.data_type = t.to_string();
                                                    if matches!(*t, "varchar" | "character varying" | "VARCHAR") && c.length.is_empty() {
                                                        c.length = "255".into();
                                                    }
                                                    if matches!(*t, "decimal" | "numeric") && c.length.is_empty() {
                                                        c.length = "10".into();
                                                        c.scale = "2".into();
                                                    }
                                                    ui.close_menu();
                                                }
                                            }
                                        });
                                    });
                                });
                            });
                            row.col(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut c.length).desired_width(f32::INFINITY));
                            });
                            row.col(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut c.scale).desired_width(f32::INFINITY));
                            });
                            row.col(|ui| {
                                ui.add_enabled(!c.pk, egui::Checkbox::without_text(&mut c.not_null));
                            });
                            row.col(|ui| {
                                if ui.checkbox(&mut c.pk, "").changed() && c.pk {
                                    c.not_null = true;
                                }
                            });
                            row.col(|ui| {
                                ui.checkbox(&mut c.auto_inc, "");
                            });
                            row.col(|ui| {
                                let mut s = c.default.clone().unwrap_or_default();
                                if ui.add(egui::TextEdit::singleline(&mut s).desired_width(f32::INFINITY)).changed() {
                                    c.default = if s.is_empty() { None } else { Some(s) };
                                }
                            });
                            row.col(|ui| {
                                ui.add_enabled(d != Dialect::Sqlite, egui::TextEdit::singleline(&mut c.comment).desired_width(f32::INFINITY));
                            });
                            if row.response().clicked() {
                                select = Some(i);
                            }
                        });
                    });
            });
        });
        if let Some(s) = select {
            self.sel = Some(s);
        }
    }

    fn indexes_ui(&mut self, ui: &mut Ui) {
        let d = self.d();
        let cols: Vec<String> = self.def.columns.iter().map(|c| c.name.clone()).collect();
        ui.horizontal(|ui| {
            if theme::tool_button(ui, Icon::Add, "Add index").clicked() {
                let n = self.def.indexes.iter().filter(|i| !i.primary).count() + 1;
                self.def.indexes.push(IndexDef { name: format!("idx_{}_{}", self.def.name, n), ..Default::default() });
            }
            ui.label(RichText::new("Primary key is set with the Key column on the Fields tab.").small().color(theme::weak(ui)));
        });
        ui.separator();
        let mut remove = None;
        egui::Grid::new("idx").num_columns(5).striped(true).spacing([10.0, 6.0]).show(ui, |ui| {
            for h in ["Name", "Fields (comma separated)", "Type", "Method", ""] {
                ui.strong(h);
            }
            ui.end_row();
            for (i, ix) in self.def.indexes.iter_mut().enumerate() {
                if ix.primary {
                    continue;
                }
                ui.add(egui::TextEdit::singleline(&mut ix.name).desired_width(200.0));
                ui.horizontal(|ui| {
                    let mut s = ix.columns.join(", ");
                    if ui.add(egui::TextEdit::singleline(&mut s).desired_width(240.0)).changed() {
                        ix.columns = s.split(',').map(|x| x.trim().to_string()).collect();
                    }
                    ui.menu_button("+", |ui| {
                        for c in &cols {
                            if ui.button(c).clicked() {
                                ix.columns.retain(|x| !x.is_empty());
                                ix.columns.push(c.clone());
                                ui.close_menu();
                            }
                        }
                    });
                });
                let label = if ix.method.eq_ignore_ascii_case("FULLTEXT") {
                    "Fulltext"
                } else if ix.unique {
                    "Unique"
                } else {
                    "Normal"
                };
                egui::ComboBox::from_id_salt(("ixt", i)).selected_text(label).show_ui(ui, |ui| {
                    if ui.selectable_label(label == "Normal", "Normal").clicked() {
                        ix.unique = false;
                        if ix.method.eq_ignore_ascii_case("FULLTEXT") {
                            ix.method = String::new();
                        }
                    }
                    if ui.selectable_label(label == "Unique", "Unique").clicked() {
                        ix.unique = true;
                        if ix.method.eq_ignore_ascii_case("FULLTEXT") {
                            ix.method = String::new();
                        }
                    }
                    if d == Dialect::MySql && ui.selectable_label(label == "Fulltext", "Fulltext").clicked() {
                        ix.unique = false;
                        ix.method = "FULLTEXT".into();
                    }
                });
                ui.add_enabled(d == Dialect::Postgres, egui::TextEdit::singleline(&mut ix.method).desired_width(80.0).hint_text("btree"));
                if ui.button("🗑").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            self.def.indexes.remove(i);
        }
    }

    fn fks_ui(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let cols: Vec<String> = self.def.columns.iter().map(|c| c.name.clone()).collect();
        let actions = ["RESTRICT", "CASCADE", "SET NULL", "NO ACTION", "SET DEFAULT"];
        if theme::tool_button(ui, Icon::Add, "Add foreign key").clicked() {
            let n = self.def.fks.len() + 1;
            self.def.fks.push(FkDef { name: format!("fk_{}_{}", self.def.name, n), on_delete: "RESTRICT".into(), on_update: "RESTRICT".into(), ..Default::default() });
        }
        ui.separator();
        let mut remove = None;
        let tables = self.tables.clone();
        let mut want: Option<String> = None;
        egui::Grid::new("fks").num_columns(7).striped(true).spacing([8.0, 6.0]).show(ui, |ui| {
            for h in ["Name", "Fields", "Referenced table", "Referenced fields", "On delete", "On update", ""] {
                ui.strong(h);
            }
            ui.end_row();
            for (i, f) in self.def.fks.iter_mut().enumerate() {
                ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(160.0));
                ui.horizontal(|ui| {
                    let mut s = f.columns.join(", ");
                    if ui.add(egui::TextEdit::singleline(&mut s).desired_width(130.0)).changed() {
                        f.columns = s.split(',').map(|x| x.trim().to_string()).collect();
                    }
                    ui.menu_button("+", |ui| {
                        for c in &cols {
                            if ui.button(c).clicked() {
                                f.columns.retain(|x| !x.is_empty());
                                f.columns.push(c.clone());
                                ui.close_menu();
                            }
                        }
                    });
                });
                egui::ComboBox::from_id_salt(("fkt", i)).selected_text(&f.ref_table).width(150.0).show_ui(ui, |ui| {
                    for t in &tables {
                        if ui.selectable_label(&f.ref_table == t, t).clicked() {
                            f.ref_table = t.clone();
                            f.ref_columns.clear();
                        }
                    }
                });
                ui.horizontal(|ui| {
                    let mut s = f.ref_columns.join(", ");
                    if ui.add(egui::TextEdit::singleline(&mut s).desired_width(130.0)).changed() {
                        f.ref_columns = s.split(',').map(|x| x.trim().to_string()).collect();
                    }
                    let rc = self.ref_cols.get(&f.ref_table).cloned();
                    let r = ui.menu_button("+", |ui| match &rc {
                        Some(list) => {
                            for c in list {
                                if ui.button(c).clicked() {
                                    f.ref_columns.retain(|x| !x.is_empty());
                                    f.ref_columns.push(c.clone());
                                    ui.close_menu();
                                }
                            }
                        }
                        None => {
                            ui.spinner();
                        }
                    });
                    if r.response.clicked() {
                        want = Some(f.ref_table.clone());
                    }
                });
                for (k, target) in [("del", &mut f.on_delete), ("upd", &mut f.on_update)] {
                    egui::ComboBox::from_id_salt((k, i)).selected_text(target.as_str()).width(100.0).show_ui(ui, |ui| {
                        for a in actions {
                            ui.selectable_value(target, a.to_string(), a);
                        }
                    });
                }
                if ui.button("🗑").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(t) = want {
            self.want_ref_cols(ctx, &t);
        }
        if let Some(i) = remove {
            self.def.fks.remove(i);
        }
    }

    fn checks_ui(&mut self, ui: &mut Ui) {
        if theme::tool_button(ui, Icon::Add, "Add check").clicked() {
            let n = self.def.checks.len() + 1;
            self.def.checks.push((format!("chk_{}_{}", self.def.name, n), String::new()));
        }
        ui.separator();
        let mut remove = None;
        egui::Grid::new("checks").num_columns(3).striped(true).show(ui, |ui| {
            ui.strong("Name");
            ui.strong("Expression");
            ui.end_row();
            for (i, (n, e)) in self.def.checks.iter_mut().enumerate() {
                ui.add(egui::TextEdit::singleline(n).desired_width(180.0));
                ui.add(egui::TextEdit::singleline(e).desired_width(420.0).hint_text("price >= 0").font(egui::TextStyle::Monospace));
                if ui.button("🗑").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            self.def.checks.remove(i);
        }
        if !self.def.triggers.is_empty() {
            ui.add_space(12.0);
            ui.strong("Triggers on this table");
            for (n, info) in &self.def.triggers {
                ui.label(format!("{}  —  {}", n, info));
            }
        }
    }

    fn options_ui(&mut self, ui: &mut Ui) {
        let d = self.d();
        egui::Grid::new("opts").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label("Table name");
            ui.add(egui::TextEdit::singleline(&mut self.def.name).desired_width(300.0));
            ui.end_row();
            if d == Dialect::MySql {
                ui.label("Engine");
                egui::ComboBox::from_id_salt("engine").selected_text(&self.def.engine).show_ui(ui, |ui| {
                    for e in ["InnoDB", "MyISAM", "MEMORY", "ARCHIVE", "CSV", "Aria"] {
                        ui.selectable_value(&mut self.def.engine, e.to_string(), e);
                    }
                });
                ui.end_row();
                ui.label("Collation");
                ui.add(egui::TextEdit::singleline(&mut self.def.collation).desired_width(300.0).hint_text("utf8mb4_unicode_ci"));
                ui.end_row();
                ui.label("Auto increment");
                let mut s = self.def.auto_increment.map(|x| x.to_string()).unwrap_or_default();
                if ui.add(egui::TextEdit::singleline(&mut s).desired_width(120.0)).changed() {
                    self.def.auto_increment = s.trim().parse().ok();
                }
                ui.end_row();
            }
            if d != Dialect::Sqlite {
                ui.label("Comment");
                ui.add(egui::TextEdit::multiline(&mut self.def.comment).desired_width(420.0).desired_rows(3));
                ui.end_row();
            }
        });
    }
}

/// Turn what the user typed in a Default box into an SQL expression.
fn norm_default(d: Dialect, c: &ColumnDef) -> Option<String> {
    let raw = c.default.as_ref()?.trim().to_string();
    if raw.is_empty() {
        return None;
    }
    let up = raw.to_uppercase();
    if up == "NULL" {
        return if c.not_null { None } else { Some("NULL".into()) };
    }
    let is_num = raw.parse::<f64>().is_ok();
    let looks_expr = raw.starts_with('\'')
        || raw.starts_with('(')
        || raw.starts_with('"') && d != Dialect::MySql
        || up.starts_with("CURRENT_")
        || up.starts_with("LOCALTIME")
        || raw.contains('(')
        || raw.contains("::")
        || up == "TRUE"
        || up == "FALSE"
        || (raw.starts_with("b'") || raw.starts_with("B'"));
    if is_num && (c.is_numeric() || c.data_type.to_lowercase().contains("bool")) {
        return Some(raw);
    }
    if looks_expr {
        return Some(raw);
    }
    if is_num && !is_text_type(&c.data_type) {
        return Some(raw);
    }
    Some(d.lit(&raw))
}

impl Tab for DesignerTab {
    fn title(&self) -> String {
        match &self.orig_name {
            Some(n) => format!("{} - Design", n),
            None => format!("{} - New Table", if self.def.name.is_empty() { "Untitled" } else { &self.def.name }),
        }
    }
    fn icon(&self) -> Icon {
        Icon::Design
    }
    fn conn_id(&self) -> Option<String> {
        Some(self.loc.conn_id.clone())
    }
    fn dirty(&self) -> bool {
        match &self.orig {
            Some(o) => self.statements().map(|s| !s.is_empty()).unwrap_or(true) && self.loaded && &self.def != o,
            None => self.def.columns.len() > 1 || !self.def.name.is_empty(),
        }
    }
    fn key(&self) -> Option<String> {
        self.orig_name.as_ref().map(|n| format!("design:{}:{}:{:?}:{}", self.loc.conn_id, self.loc.db, self.loc.schema, n))
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let ctx = cx.egui.clone();
        if !self.loaded && self.load.is_none() && self.error.is_none() {
            self.start_load(&ctx);
        }
        if self.orig_name.is_none() && !self.tables_fetched && self.load.is_none() {
            // new table: fetch table list for the FK editor once
            self.tables_fetched = true;
            self.start_load(&ctx);
        }
        self.poll(cx);
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S))) {
            self.do_save(&ctx);
        }
        egui::Frame::new().fill(theme::toolbar_bg(ui)).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let saving = self.save.is_some();
                if theme::tool_button_enabled(ui, Icon::Save, "Save", !saving).on_hover_text("Save (Ctrl+S)").clicked() {
                    self.do_save(&ctx);
                }
                theme::separator_v(ui);
                if self.sub == Sub::Fields {
                    if theme::tool_button(ui, Icon::Add, "Add Field").clicked() {
                        let mut c = ColumnDef { name: format!("field_{}", self.def.columns.len() + 1), ..Default::default() };
                        c.set_full_type(match self.d() {
                            Dialect::MySql => "varchar(255)",
                            Dialect::Postgres => "character varying(255)",
                            Dialect::Sqlite => "TEXT",
                        });
                        self.def.columns.push(c);
                        self.orig_names.push(None);
                        self.sel = Some(self.def.columns.len() - 1);
                    }
                    if theme::tool_button(ui, Icon::Add, "Insert Field").clicked() {
                        let at = self.sel.map(|i| i.min(self.def.columns.len())).unwrap_or(0);
                        let mut c = ColumnDef { name: format!("field_{}", self.def.columns.len() + 1), ..Default::default() };
                        c.set_full_type(match self.d() {
                            Dialect::MySql => "varchar(255)",
                            Dialect::Postgres => "character varying(255)",
                            Dialect::Sqlite => "TEXT",
                        });
                        self.def.columns.insert(at, c);
                        self.orig_names.insert(at, None);
                        self.sel = Some(at);
                    }
                    let has = self.sel.map(|i| i < self.def.columns.len()).unwrap_or(false);
                    if theme::tool_button_enabled(ui, Icon::Remove, "Delete Field", has).clicked() {
                        let i = self.sel.unwrap();
                        self.def.columns.remove(i);
                        self.orig_names.remove(i);
                        self.sel = if self.def.columns.is_empty() { None } else { Some(i.min(self.def.columns.len() - 1)) };
                    }
                    if theme::tool_button_enabled(ui, Icon::Key, "Primary Key", has).clicked() {
                        let i = self.sel.unwrap();
                        let c = &mut self.def.columns[i];
                        c.pk = !c.pk;
                        if c.pk {
                            c.not_null = true;
                        }
                    }
                    if theme::tool_button_enabled(ui, Icon::ArrowUp, "Move Up", has && self.sel.unwrap() > 0).clicked() {
                        let i = self.sel.unwrap();
                        self.def.columns.swap(i, i - 1);
                        self.orig_names.swap(i, i - 1);
                        self.sel = Some(i - 1);
                    }
                    if theme::tool_button_enabled(ui, Icon::ArrowDown, "Move Down", has && self.sel.unwrap() + 1 < self.def.columns.len()).clicked() {
                        let i = self.sel.unwrap();
                        self.def.columns.swap(i, i + 1);
                        self.orig_names.swap(i, i + 1);
                        self.sel = Some(i + 1);
                    }
                }
                if saving {
                    ui.spinner();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.orig.is_some() && theme::tool_button(ui, Icon::Undo, "Revert").clicked() {
                        if let Some(o) = &self.orig {
                            self.def = o.clone();
                            self.orig_names = o.columns.iter().map(|c| Some(c.name.clone())).collect();
                        }
                    }
                    if let Some(o) = &self.orig_name {
                        if theme::tool_button(ui, Icon::Open, "Open Table").clicked() {
                            cx.actions.push(Action::OpenData(self.loc.clone(), o.clone()));
                        }
                    }
                });
            });
        });
        ui.horizontal(|ui| {
            for (s, l) in [(Sub::Fields, "Fields"), (Sub::Indexes, "Indexes"), (Sub::Fks, "Foreign Keys"), (Sub::Checks, "Checks"), (Sub::Options, "Options"), (Sub::Sql, "SQL Preview")] {
                if ui.selectable_label(self.sub == s, l).clicked() {
                    self.sub = s;
                }
            }
            if self.orig.is_none() {
                ui.label("   Table name:");
                ui.add(egui::TextEdit::singleline(&mut self.def.name).hint_text("new_table").desired_width(200.0));
            }
        });
        ui.separator();
        if let Some(e) = self.error.clone() {
            egui::Frame::new().fill(Color32::from_rgb(253, 236, 234)).inner_margin(8).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(e).color(Color32::from_rgb(170, 30, 30)));
                    if ui.small_button("✖").clicked() {
                        self.error = None;
                    }
                });
            });
        }
        if !self.loaded && self.orig_name.is_some() {
            ui.spinner();
            return;
        }
        match self.sub {
            Sub::Fields => self.fields_ui(ui),
            Sub::Indexes => self.indexes_ui(ui),
            Sub::Fks => self.fks_ui(ui, &ctx),
            Sub::Checks => self.checks_ui(ui),
            Sub::Options => self.options_ui(ui),
            Sub::Sql => {
                let txt = match self.statements() {
                    Ok(s) if s.is_empty() => "-- No changes".to_string(),
                    Ok(s) => s.iter().map(|x| format!("{};", x)).collect::<Vec<_>>().join("\n\n"),
                    Err(e) => format!("-- {}", e),
                };
                ui.horizontal(|ui| {
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(txt.clone());
                    }
                    if self.d() == Dialect::Postgres && self.orig.is_some() {
                        ui.label(RichText::new("PostgreSQL cannot reorder columns; moves are ignored.").small().color(theme::weak(ui)));
                    }
                    if self.d() == Dialect::Sqlite && txt.contains("_dbforge_new_") {
                        ui.label(RichText::new("SQLite can't alter columns in place, so the table is rebuilt (data is copied).").small().color(theme::weak(ui)));
                    }
                });
                egui::ScrollArea::both().show(ui, |ui| {
                    let mut t = txt.clone();
                    let d = self.d();
                    let mut layouter = |ui: &Ui, s: &str, w: f32| {
                        let mut job = crate::highlight::highlight(ui, s, d);
                        job.wrap.max_width = w;
                        ui.fonts(|f| f.layout_job(job))
                    };
                    ui.add(egui::TextEdit::multiline(&mut t).code_editor().desired_width(f32::INFINITY).layouter(&mut layouter));
                });
            }
        }
    }
}
