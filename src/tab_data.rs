//! Table data editor: paging, filter, sort, inline editing with explicit
//! Apply/Discard (Ctrl+S), form view, cell viewer and foreign-key picker.

use crate::app::{Action, Cx, Loc, Tab};
use crate::db::Db;
use crate::grid::{self, GridEvent, GridOpts, GridState, RowMark};
use crate::model::*;
use crate::theme::{self, Icon};
use crate::worker::{self, Pending};
use eframe::egui::{self, Color32, RichText, Ui};
use std::collections::HashSet;

struct Loaded {
    def: TableDef,
    res: QueryResult,
    sql: String,
}

struct FkPick {
    row: usize,
    col: usize,
    fk: FkDef,
    res: Option<QueryResult>,
    load: Option<Pending<QueryResult>>,
    search: String,
}

#[derive(PartialEq, Clone, Copy)]
enum ViewMode {
    Grid,
    Form,
}

#[derive(PartialEq, Clone, Copy)]
enum CellFmt {
    Text,
    Json,
    Hex,
}

pub struct DataTab {
    db: Db,
    loc: Loc,
    table: String,
    tref: TableRef,
    d: Dialect,
    def: Option<TableDef>,
    cols: Vec<ColMeta>,
    rows: Vec<Vec<Cell>>,
    orig: Vec<Option<Vec<Cell>>>,
    marks: Vec<RowMark>,
    modified: HashSet<(usize, usize)>,
    page: usize,
    page_size: usize,
    total: Option<i64>,
    filter: String,
    applied_filter: String,
    sort: Option<(String, bool)>,
    grid: GridState,
    load: Option<Pending<Loaded>>,
    count_load: Option<Pending<i64>>,
    apply: Option<Pending<u64>>,
    error: Option<String>,
    last_sql: String,
    elapsed: f64,
    mode: ViewMode,
    show_cell: bool,
    cell_fmt: CellFmt,
    cell_buf: Option<((usize, usize), String)>,
    show_pending: bool,
    fk_pick: Option<FkPick>,
    applied_log: Vec<String>,
    show_log: bool,
    started: std::time::Instant,
}

impl DataTab {
    pub fn new(db: Db, loc: Loc, table: String, page_size: usize) -> DataTab {
        let d = db.dialect();
        let tref = TableRef::new(db.default_schema(loc.schema.as_deref()), &table);
        DataTab {
            db,
            loc,
            table,
            tref,
            d,
            def: None,
            cols: vec![],
            rows: vec![],
            orig: vec![],
            marks: vec![],
            modified: HashSet::new(),
            page: 0,
            page_size: page_size.max(10),
            total: None,
            filter: String::new(),
            applied_filter: String::new(),
            sort: None,
            grid: GridState::default(),
            load: None,
            count_load: None,
            apply: None,
            error: None,
            last_sql: String::new(),
            elapsed: 0.0,
            mode: ViewMode::Grid,
            show_cell: false,
            cell_fmt: CellFmt::Text,
            cell_buf: None,
            show_pending: false,
            fk_pick: None,
            applied_log: vec![],
            show_log: false,
            started: std::time::Instant::now(),
        }
    }

    pub fn set_filter(&mut self, f: String) {
        self.filter = f.clone();
        self.applied_filter = f;
    }

    fn reload(&mut self, ctx: &egui::Context, recount: bool) {
        let db = self.db.clone();
        let tref = self.tref.clone();
        let have_def = self.def.clone();
        let d = self.d;
        let mut sql = format!("SELECT * FROM {}", tref.sql(d));
        if !self.applied_filter.trim().is_empty() {
            sql.push_str(&format!(" WHERE {}", self.applied_filter.trim()));
        }
        if let Some((c, asc)) = &self.sort {
            sql.push_str(&format!(" ORDER BY {} {}", d.q(c), if *asc { "ASC" } else { "DESC" }));
        }
        sql.push_str(&d.limit(self.page_size, self.page * self.page_size));
        let s2 = sql.clone();
        self.started = std::time::Instant::now();
        self.load = Some(worker::spawn(ctx, move || {
            let def = match have_def {
                Some(x) => x,
                None => db.table_def(&tref)?,
            };
            let res = db.query(&s2)?;
            Ok(Loaded { def, res, sql: s2 })
        }));
        if recount || self.total.is_none() {
            let db = self.db.clone();
            let mut csql = format!("SELECT COUNT(*) FROM {}", self.tref.sql(d));
            if !self.applied_filter.trim().is_empty() {
                csql.push_str(&format!(" WHERE {}", self.applied_filter.trim()));
            }
            self.count_load = Some(worker::spawn(ctx, move || Ok(db.scalar(&csql)?.and_then(|s| s.parse().ok()).unwrap_or(0))));
        }
    }

    fn pk_idx(&self) -> Vec<usize> {
        let Some(def) = &self.def else { return vec![] };
        let pks = def.pk_columns();
        if pks.is_empty() {
            // fall back to a unique index with NOT NULL columns
            if let Some(ix) = def.indexes.iter().find(|i| i.unique && i.columns.iter().all(|c| def.columns.iter().any(|dc| &dc.name == c && dc.not_null))) {
                return ix.columns.iter().filter_map(|c| self.cols.iter().position(|x| &x.name == c)).collect();
            }
            return vec![];
        }
        pks.iter().filter_map(|p| self.cols.iter().position(|c| &c.name == p)).collect()
    }

    pub fn has_changes(&self) -> bool {
        self.marks.iter().any(|m| *m != RowMark::Clean)
    }

    /// SQL literal for a cell, unquoted for numeric columns holding a number.
    fn lit(&self, c: usize, v: &Cell) -> String {
        if let Cell::Text(t) = v {
            if self.cols.get(c).map(|m| m.numeric).unwrap_or(false) && t.trim().parse::<f64>().is_ok() && !t.trim().is_empty() {
                return t.trim().to_string();
            }
        }
        self.d.cell_lit(v)
    }

    fn where_for(&self, orig: &[Cell]) -> String {
        let pk = self.pk_idx();
        let keys: Vec<usize> = if pk.is_empty() { (0..self.cols.len()).collect() } else { pk.clone() };
        let parts: Vec<String> = keys
            .iter()
            .map(|i| {
                let n = self.d.q(&self.cols[*i].name);
                match &orig[*i] {
                    Cell::Null => format!("{} IS NULL", n),
                    c => format!("{} = {}", n, self.lit(*i, c)),
                }
            })
            .collect();
        let mut w = parts.join(" AND ");
        if pk.is_empty() && self.d == Dialect::MySql {
            w.push_str(" LIMIT 1");
        }
        w
    }

    fn build_changes(&self) -> Vec<String> {
        let d = self.d;
        let t = self.tref.sql(d);
        let mut dels = vec![];
        let mut ups = vec![];
        let mut ins = vec![];
        for (r, m) in self.marks.iter().enumerate() {
            match m {
                RowMark::Deleted => {
                    if let Some(Some(o)) = self.orig.get(r) {
                        dels.push(format!("DELETE FROM {} WHERE {}", t, self.where_for(o)));
                    }
                }
                RowMark::Modified => {
                    if let Some(Some(o)) = self.orig.get(r) {
                        let sets: Vec<String> = (0..self.cols.len())
                            .filter(|c| self.modified.contains(&(r, *c)))
                            .map(|c| format!("{} = {}", d.q(&self.cols[c].name), self.lit(c, &self.rows[r][c])))
                            .collect();
                        if !sets.is_empty() {
                            ups.push(format!("UPDATE {} SET {} WHERE {}", t, sets.join(", "), self.where_for(o)));
                        }
                    }
                }
                RowMark::New => {
                    let idx: Vec<usize> = (0..self.cols.len()).filter(|c| !self.rows[r][*c].is_null() || self.modified.contains(&(r, *c))).collect();
                    if idx.is_empty() {
                        ins.push(match d {
                            Dialect::MySql => format!("INSERT INTO {} () VALUES ()", t),
                            _ => format!("INSERT INTO {} DEFAULT VALUES", t),
                        });
                    } else {
                        ins.push(format!(
                            "INSERT INTO {} ({}) VALUES ({})",
                            t,
                            idx.iter().map(|c| d.q(&self.cols[*c].name)).collect::<Vec<_>>().join(", "),
                            idx.iter().map(|c| self.lit(*c, &self.rows[r][*c])).collect::<Vec<_>>().join(", ")
                        ));
                    }
                }
                RowMark::Clean => {}
            }
        }
        dels.into_iter().chain(ups).chain(ins).collect()
    }

    fn apply_changes(&mut self, ctx: &egui::Context) {
        let stmts = self.build_changes();
        if stmts.is_empty() {
            self.discard();
            return;
        }
        let db = self.db.clone();
        self.applied_log.extend(stmts.iter().cloned());
        self.apply = Some(worker::spawn(ctx, move || db.exec_in_tx(&stmts)));
    }

    fn discard(&mut self) {
        let mut keep_rows = vec![];
        let mut keep_orig = vec![];
        for (i, o) in self.orig.iter().enumerate() {
            if let Some(o) = o {
                keep_rows.push(o.clone());
                keep_orig.push(Some(o.clone()));
            } else {
                let _ = i;
            }
        }
        self.rows = keep_rows;
        self.orig = keep_orig;
        self.marks = vec![RowMark::Clean; self.rows.len()];
        self.modified.clear();
        self.grid.editing = None;
        self.show_pending = false;
        if let Some((r, _)) = self.grid.cur {
            if r >= self.rows.len() {
                self.grid.cur = None;
            }
        }
    }

    fn set_cell(&mut self, r: usize, c: usize, v: Cell) {
        if r >= self.rows.len() || c >= self.cols.len() || self.marks[r] == RowMark::Deleted {
            return;
        }
        if self.def.as_ref().map(|_| self.is_view()).unwrap_or(false) {
            return;
        }
        let orig_v = self.orig[r].as_ref().map(|o| o[c].clone());
        let same = match &orig_v {
            Some(o) => cells_equal(o, &v),
            None => false,
        };
        self.rows[r][c] = v;
        if same {
            self.modified.remove(&(r, c));
        } else {
            self.modified.insert((r, c));
        }
        if self.marks[r] != RowMark::New {
            self.marks[r] = if (0..self.cols.len()).any(|cc| self.modified.contains(&(r, cc))) { RowMark::Modified } else { RowMark::Clean };
        }
    }

    fn is_view(&self) -> bool {
        false
    }

    fn add_row(&mut self, copy_from: Option<usize>) {
        let mut row: Vec<Cell> = vec![Cell::Null; self.cols.len()];
        if let Some(src) = copy_from {
            if let Some(s) = self.rows.get(src) {
                row = s.clone();
                // don't copy auto-increment keys
                if let Some(def) = &self.def {
                    for (i, c) in self.cols.iter().enumerate() {
                        if def.columns.iter().any(|dc| dc.name == c.name && dc.auto_inc) {
                            row[i] = Cell::Null;
                        }
                    }
                }
            }
        }
        let r = self.rows.len();
        self.rows.push(row);
        self.orig.push(None);
        self.marks.push(RowMark::New);
        for c in 0..self.cols.len() {
            if !self.rows[r][c].is_null() {
                self.modified.insert((r, c));
            }
        }
        // start editing the first editable column
        let first = self
            .def
            .as_ref()
            .and_then(|def| self.cols.iter().position(|c| !def.columns.iter().any(|dc| dc.name == c.name && dc.auto_inc)))
            .unwrap_or(0);
        self.grid.cur = Some((r, first));
        self.grid.sel_rows.clear();
        self.grid.scroll_to_row = Some(r);
        if !self.cols.is_empty() {
            self.grid.editing = Some((r, first, String::new(), true));
        }
    }

    fn delete_rows(&mut self, rows: Vec<usize>) {
        let mut to_remove = vec![];
        for r in rows {
            if r >= self.marks.len() {
                continue;
            }
            if self.marks[r] == RowMark::New {
                to_remove.push(r);
            } else {
                self.marks[r] = RowMark::Deleted;
            }
        }
        to_remove.sort_unstable();
        for r in to_remove.into_iter().rev() {
            self.rows.remove(r);
            self.orig.remove(r);
            self.marks.remove(r);
            self.modified = self.modified.iter().filter(|(rr, _)| *rr != r).map(|(rr, c)| if *rr > r { (rr - 1, *c) } else { (*rr, *c) }).collect();
        }
        self.grid.sel_rows.clear();
    }

    fn poll(&mut self, cx: &mut Cx) {
        if let Some(r) = worker::take(&mut self.load) {
            match r {
                Ok(l) => {
                    self.elapsed = self.started.elapsed().as_secs_f64();
                    let mut cols = l.res.columns.clone();
                    for c in cols.iter_mut() {
                        if let Some(dc) = l.def.columns.iter().find(|x| x.name == c.name) {
                            c.type_name = dc.full_type();
                            c.numeric = dc.is_numeric() && !dc.data_type.to_lowercase().contains("bool");
                        }
                    }
                    let same_shape = self.cols.len() == cols.len() && self.cols.iter().zip(&cols).all(|(a, b)| a.name == b.name);
                    self.cols = cols;
                    self.def = Some(l.def);
                    self.orig = l.res.rows.iter().map(|r| Some(r.clone())).collect();
                    self.marks = vec![RowMark::Clean; l.res.rows.len()];
                    self.rows = l.res.rows;
                    self.modified.clear();
                    self.last_sql = l.sql;
                    self.error = None;
                    if !same_shape {
                        self.grid.reset();
                    }
                    self.grid.editing = None;
                    if let Some((r, c)) = self.grid.cur {
                        if r >= self.rows.len() || c >= self.cols.len() {
                            self.grid.cur = None;
                        }
                    }
                    self.grid.sel_rows.retain(|r| *r < self.rows.len());
                }
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(r) = worker::take(&mut self.count_load) {
            self.total = r.ok();
        }
        if let Some(r) = worker::take(&mut self.apply) {
            match r {
                Ok(n) => {
                    cx.toast(format!("Saved — {} row(s) affected", n), false);
                    self.show_pending = false;
                    let ctx = cx.egui.clone();
                    self.reload(&ctx, true);
                }
                Err(e) => {
                    self.error = Some(e.clone());
                    cx.toast("Save failed — changes kept, nothing was written", true);
                }
            }
        }
        if let Some(fp) = &mut self.fk_pick {
            if let Some(r) = worker::take(&mut fp.load) {
                match r {
                    Ok(q) => fp.res = Some(q),
                    Err(e) => {
                        cx.toast(e, true);
                        self.fk_pick = None;
                    }
                }
            }
        }
    }

    fn fk_for_col(&self, c: usize) -> Option<FkDef> {
        let name = &self.cols.get(c)?.name;
        self.def.as_ref()?.fks.iter().find(|f| f.columns.len() == 1 && &f.columns[0] == name).cloned()
    }

    fn open_fk_pick(&mut self, ctx: &egui::Context, r: usize, c: usize) {
        let Some(fk) = self.fk_for_col(c) else { return };
        let db = self.db.clone();
        let schema = if fk.ref_schema.is_empty() { self.tref.schema.clone() } else { Some(fk.ref_schema.clone()) };
        let t = TableRef::new(if self.d == Dialect::Sqlite { None } else { schema }, &fk.ref_table);
        let d = self.d;
        self.fk_pick = Some(FkPick {
            row: r,
            col: c,
            fk,
            res: None,
            load: Some(worker::spawn(ctx, move || db.query(&format!("SELECT * FROM {}{}", t.sql(d), d.limit(1000, 0))))),
            search: String::new(),
        });
    }

    fn handle_events(&mut self, ev: Vec<GridEvent>, cx: &mut Cx) {
        let ctx = cx.egui.clone();
        for e in ev {
            match e {
                GridEvent::Sort(c, asc) => {
                    if self.has_changes() {
                        cx.toast("Apply or discard your changes first", true);
                        continue;
                    }
                    self.sort = Some((self.cols[c].name.clone(), asc));
                    self.page = 0;
                    self.reload(&ctx, false);
                }
                GridEvent::Commit(r, c, txt) => {
                    let cur = self.rows.get(r).and_then(|row| row.get(c)).cloned();
                    if let Some(cur) = cur {
                        if cur.as_text() != txt || (cur.is_null() && self.marks[r] == RowMark::New) {
                            let v = if cur.is_null() && txt.is_empty() && self.marks[r] != RowMark::New { Cell::Null } else { Cell::Text(txt) };
                            if !(cur.is_null() && v.is_null()) {
                                self.set_cell(r, c, v);
                            }
                        }
                    }
                }
                GridEvent::SetNull(r, c) => self.set_cell(r, c, Cell::Null),
                GridEvent::DeleteRows(rows) => self.delete_rows(rows),
                GridEvent::AddRow => self.add_row(None),
                GridEvent::DuplicateRow(r) => self.add_row(Some(r)),
                GridEvent::FilterBy(r, c, neg) => {
                    let cell = &self.rows[r][c];
                    let n = self.d.q(&self.cols[c].name);
                    let f = match (cell, neg) {
                        (Cell::Null, false) => format!("{} IS NULL", n),
                        (Cell::Null, true) => format!("{} IS NOT NULL", n),
                        (v, false) => format!("{} = {}", n, self.d.cell_lit(v)),
                        (v, true) => format!("{} <> {}", n, self.d.cell_lit(v)),
                    };
                    self.filter = if self.applied_filter.trim().is_empty() { f } else { format!("({}) AND {}", self.applied_filter.trim(), f) };
                    self.applied_filter = self.filter.clone();
                    self.page = 0;
                    self.reload(&ctx, true);
                }
                GridEvent::CopyAs(kind, rows) => {
                    let rr: Vec<&Vec<Cell>> = rows.iter().filter_map(|r| self.rows.get(*r)).collect();
                    let s = grid::format_rows(kind, self.d, &self.table, &self.cols, &rr, &self.pk_idx());
                    ctx.copy_text(s);
                    cx.toast(format!("Copied {} row(s)", rr.len()), false);
                }
                GridEvent::PickFk(r, c) => self.open_fk_pick(&ctx, r, c),
                GridEvent::RowDoubleClick(_) => {}
                GridEvent::Custom(k, r, c) => {
                    if k == "empty" {
                        self.set_cell(r, c, Cell::Text(String::new()));
                    } else if k == "cell_viewer" {
                        self.show_cell = true;
                        self.grid.cur = Some((r, c));
                    }
                }
            }
        }
    }

    fn bottom_bar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let editable = true;
            if theme::tool_button_enabled(ui, Icon::Add, "", editable).on_hover_text("Add record (Insert)").clicked() {
                self.add_row(None);
            }
            let has_sel = self.grid.cur.is_some() || !self.grid.sel_rows.is_empty();
            if theme::tool_button_enabled(ui, Icon::Remove, "", has_sel).on_hover_text("Delete selected record(s) (Ctrl+Delete)").clicked() {
                let s = self.grid.selected_rows();
                self.delete_rows(s);
            }
            let ch = self.has_changes();
            if theme::tool_button_enabled(ui, Icon::Check, if ch { "Apply" } else { "" }, ch).on_hover_text("Apply changes (Ctrl+S)").clicked() {
                self.apply_changes(ctx);
            }
            if theme::tool_button_enabled(ui, Icon::Close, if ch { "Discard" } else { "" }, ch).on_hover_text("Discard changes").clicked() {
                self.discard();
            }
            if theme::tool_button(ui, Icon::Refresh, "").on_hover_text("Refresh (F5)").clicked() {
                if self.has_changes() {
                    self.discard();
                }
                self.reload(ctx, true);
            }
            if self.load.is_some() || self.apply.is_some() {
                ui.spinner();
            }
            theme::separator_v(ui);
            let n_changes = self.marks.iter().filter(|m| **m != RowMark::Clean).count();
            if n_changes > 0 {
                let r = ui.add(egui::Label::new(RichText::new(format!("{} pending change(s) — click to preview SQL", n_changes)).color(Color32::from_rgb(220, 140, 20))).sense(egui::Sense::click()));
                if r.clicked() {
                    self.show_pending = !self.show_pending;
                }
            } else {
                ui.add(egui::Label::new(RichText::new(&self.last_sql).monospace().small().color(theme::weak(ui))).truncate());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let total = self.total.unwrap_or(0).max(0) as usize;
                let pages = if total == 0 { 1 } else { (total + self.page_size - 1) / self.page_size };
                let busy = self.has_changes();
                if theme::tool_button_enabled(ui, Icon::Last, "", !busy && self.page + 1 < pages).clicked() {
                    self.page = pages - 1;
                    self.reload(ctx, false);
                }
                if theme::tool_button_enabled(ui, Icon::Next, "", !busy && self.page + 1 < pages).clicked() {
                    self.page += 1;
                    self.reload(ctx, false);
                }
                let mut pg = self.page + 1;
                if ui.add_enabled(!busy, egui::DragValue::new(&mut pg).range(1..=pages.max(1))).changed() {
                    self.page = pg - 1;
                    self.reload(ctx, false);
                }
                if theme::tool_button_enabled(ui, Icon::Prev, "", !busy && self.page > 0).clicked() {
                    self.page -= 1;
                    self.reload(ctx, false);
                }
                if theme::tool_button_enabled(ui, Icon::First, "", !busy && self.page > 0).clicked() {
                    self.page = 0;
                    self.reload(ctx, false);
                }
                let start = self.page * self.page_size;
                let cur = self.grid.cur.map(|c| c.0 + 1 + start);
                ui.label(
                    RichText::new(format!(
                        "{}Records {}–{} of {}   ({:.3}s)",
                        cur.map(|c| format!("Row {}  ·  ", c)).unwrap_or_default(),
                        if self.rows.is_empty() { 0 } else { start + 1 },
                        start + self.rows.len(),
                        self.total.map(fmt_thousands).unwrap_or("…".into()),
                        self.elapsed
                    ))
                    .small(),
                );
            });
        });
    }

    fn form_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let Some((r, _)) = self.grid.cur.or(if self.rows.is_empty() { None } else { Some((0, 0)) }) else {
            ui.label("No record selected");
            return;
        };
        if r >= self.rows.len() {
            return;
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(r > 0, egui::Button::new("◀ Previous")).clicked() {
                self.grid.cur = Some((r - 1, 0));
            }
            ui.label(format!("Record {} of {}", r + 1, self.rows.len()));
            if ui.add_enabled(r + 1 < self.rows.len(), egui::Button::new("Next ▶")).clicked() {
                self.grid.cur = Some((r + 1, 0));
            }
        });
        ui.separator();
        let mut commits = vec![];
        let mut pick = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("form").num_columns(3).spacing([12.0, 6.0]).striped(true).show(ui, |ui| {
                for c in 0..self.cols.len() {
                    let col = &self.cols[c];
                    ui.vertical(|ui| {
                        ui.strong(&col.name);
                        ui.label(RichText::new(&col.type_name).small().color(theme::weak(ui)));
                    });
                    let cell = self.rows[r][c].clone();
                    let mut s = cell.as_text().to_string();
                    let multiline = s.len() > 60 || s.contains('\n');
                    let hint = if cell.is_null() { "(NULL)" } else { "" };
                    let te = if multiline {
                        egui::TextEdit::multiline(&mut s).desired_rows(3).desired_width(480.0).hint_text(hint)
                    } else {
                        egui::TextEdit::singleline(&mut s).desired_width(480.0).hint_text(hint)
                    };
                    let resp = ui.add(te);
                    if self.modified.contains(&(r, c)) {
                        ui.painter().rect_stroke(resp.rect, 3.0, egui::Stroke::new(1.5_f32, Color32::from_rgb(230, 170, 30)), egui::StrokeKind::Outside);
                    }
                    if resp.changed() {
                        commits.push((c, s.clone()));
                    }
                    ui.horizontal(|ui| {
                        if ui.small_button("NULL").on_hover_text("Set to NULL").clicked() {
                            commits.push((c, "\u{0}NULL".into()));
                        }
                        if self.fk_for_col(c).is_some() && ui.small_button("…").on_hover_text("Choose from referenced table").clicked() {
                            pick = Some(c);
                        }
                    });
                    ui.end_row();
                }
            });
        });
        for (c, s) in commits {
            if s == "\u{0}NULL" {
                self.set_cell(r, c, Cell::Null);
            } else {
                self.set_cell(r, c, Cell::Text(s));
            }
        }
        if let Some(c) = pick {
            self.open_fk_pick(ctx, r, c);
        }
    }

    fn cell_panel(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some((r, c)) = self.grid.cur else {
            ui.label(RichText::new("Select a cell").color(theme::weak(ui)));
            return;
        };
        if r >= self.rows.len() || c >= self.cols.len() {
            return;
        }
        let cell = self.rows[r][c].clone();
        if self.cell_buf.as_ref().map(|b| b.0 != (r, c)).unwrap_or(true) {
            let txt = match self.cell_fmt {
                CellFmt::Json => serde_json::from_str::<serde_json::Value>(&cell.as_text()).ok().and_then(|v| serde_json::to_string_pretty(&v).ok()).unwrap_or(cell.as_text().to_string()),
                CellFmt::Hex => match &cell {
                    Cell::Bytes(b) => hex_dump(b),
                    other => hex_dump(other.as_text().as_bytes()),
                },
                CellFmt::Text => cell.as_text().to_string(),
            };
            self.cell_buf = Some(((r, c), txt));
        }
        ui.horizontal(|ui| {
            ui.strong(&self.cols[c].name);
            ui.label(RichText::new(&self.cols[c].type_name).color(theme::weak(ui)));
            for (f, l) in [(CellFmt::Text, "Text"), (CellFmt::Json, "JSON"), (CellFmt::Hex, "Hex")] {
                if ui.selectable_label(self.cell_fmt == f, l).clicked() {
                    self.cell_fmt = f;
                    self.cell_buf = None;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Apply to cell").clicked() {
                    if let Some((_, t)) = &self.cell_buf {
                        let v = if self.cell_fmt == CellFmt::Json {
                            serde_json::from_str::<serde_json::Value>(t).ok().map(|v| v.to_string()).unwrap_or(t.clone())
                        } else {
                            t.clone()
                        };
                        if self.cell_fmt != CellFmt::Hex {
                            self.set_cell(r, c, Cell::Text(v));
                        }
                    }
                }
                if ui.button("Load file…").on_hover_text("Load a file into this cell (BLOB/TEXT)").clicked() {
                    if let Some(p) = crate::files::open("All", &[]) {
                        match std::fs::read(&p) {
                            Ok(b) => {
                                self.set_cell(r, c, Cell::Bytes(b));
                                self.cell_buf = None;
                            }
                            Err(e) => cx.toast(e.to_string(), true),
                        }
                    }
                }
                if ui.button("Save to file…").clicked() {
                    let ext = match &cell {
                        Cell::Bytes(b) => image_kind(b).map(|k| k.to_lowercase()).unwrap_or("bin".into()),
                        _ => "txt".into(),
                    };
                    if let Some(p) = crate::files::save(&format!("{}.{}", self.cols[c].name, ext), "File", &[]) {
                        let bytes = match &cell {
                            Cell::Bytes(b) => b.clone(),
                            o => o.as_text().as_bytes().to_vec(),
                        };
                        match std::fs::write(&p, bytes) {
                            Ok(_) => cx.toast(format!("Saved {}", p.display()), false),
                            Err(e) => cx.toast(e.to_string(), true),
                        }
                    }
                }
            });
        });
        if let Cell::Bytes(b) = &cell {
            ui.label(RichText::new(format!("{} bytes{}", b.len(), image_kind(b).map(|k| format!(" — {} image", k)).unwrap_or_default())).color(theme::weak(ui)));
        }
        if let Some((_, t)) = &mut self.cell_buf {
            egui::ScrollArea::vertical().id_salt("cellv").show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(t).code_editor().desired_width(f32::INFINITY).desired_rows(6).interactive(self.cell_fmt != CellFmt::Hex));
            });
        }
    }

    fn fk_window(&mut self, ctx: &egui::Context) {
        let mut close = false;
        let mut chosen: Option<(usize, usize, Cell)> = None;
        if let Some(fp) = &mut self.fk_pick {
            let mut open = true;
            egui::Window::new(format!("Choose {}.{}", fp.fk.ref_table, fp.fk.ref_columns.first().cloned().unwrap_or_default()))
                .open(&mut open)
                .default_size([640.0, 420.0])
                .show(ctx, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut fp.search).hint_text("🔍 Search").desired_width(f32::INFINITY));
                    match &fp.res {
                        None => {
                            ui.spinner();
                        }
                        Some(res) => {
                            let s = fp.search.to_lowercase();
                            let rc = fp.fk.ref_columns.first().and_then(|n| res.col_index(n)).unwrap_or(0);
                            let idx: Vec<usize> = (0..res.rows.len()).filter(|i| s.is_empty() || res.rows[*i].iter().any(|c| c.as_text().to_lowercase().contains(&s))).collect();
                            egui::ScrollArea::both().show(ui, |ui| {
                                egui::Grid::new("fkgrid").striped(true).show(ui, |ui| {
                                    for c in &res.columns {
                                        ui.strong(&c.name);
                                    }
                                    ui.end_row();
                                    for i in idx.iter().take(500) {
                                        for (ci, c) in res.rows[*i].iter().enumerate() {
                                            let txt: String = c.display().chars().take(40).collect();
                                            let r = if ci == rc { ui.add(egui::Button::new(RichText::new(txt).strong()).small()) } else { ui.add(egui::Label::new(txt).sense(egui::Sense::click())) };
                                            if r.double_clicked() || (ci == rc && r.clicked()) {
                                                chosen = Some((fp.row, fp.col, res.rows[*i][rc].clone()));
                                            }
                                        }
                                        ui.end_row();
                                    }
                                });
                            });
                            ui.label(RichText::new("Click the key value (or double-click a row) to choose it").small().color(theme::weak(ui)));
                        }
                    }
                });
            if !open {
                close = true;
            }
        }
        if let Some((r, c, v)) = chosen {
            let v = match v {
                Cell::Int(i) => Cell::Text(i.to_string()),
                o => o,
            };
            self.set_cell(r, c, v);
            close = true;
        }
        if close {
            self.fk_pick = None;
        }
    }
}

fn cells_equal(a: &Cell, b: &Cell) -> bool {
    match (a, b) {
        (Cell::Null, Cell::Null) => true,
        (Cell::Null, _) | (_, Cell::Null) => false,
        (Cell::Bytes(x), Cell::Bytes(y)) => x == y,
        (x, y) => x.as_text() == y.as_text(),
    }
}

fn hex_dump(b: &[u8]) -> String {
    let mut s = String::new();
    for (i, chunk) in b.chunks(16).take(4096).enumerate() {
        s.push_str(&format!("{:08X}  ", i * 16));
        for x in chunk {
            s.push_str(&format!("{:02X} ", x));
        }
        for _ in chunk.len()..16 {
            s.push_str("   ");
        }
        s.push(' ');
        for x in chunk {
            s.push(if x.is_ascii_graphic() || *x == b' ' { *x as char } else { '.' });
        }
        s.push('\n');
    }
    s
}

impl Tab for DataTab {
    fn title(&self) -> String {
        format!("{} @{}", self.table, self.loc.label())
    }
    fn icon(&self) -> Icon {
        Icon::Table
    }
    fn conn_id(&self) -> Option<String> {
        Some(self.loc.conn_id.clone())
    }
    fn dirty(&self) -> bool {
        self.has_changes()
    }
    fn key(&self) -> Option<String> {
        Some(format!("data:{}:{}:{:?}:{}", self.loc.conn_id, self.loc.db, self.loc.schema, self.table))
    }
    fn tooltip(&self) -> String {
        format!("{} — {}", self.table, self.db.cfg.name)
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let ctx = cx.egui.clone();
        if self.def.is_none() && self.load.is_none() && self.error.is_none() {
            self.reload(&ctx, true);
        }
        self.poll(cx);
        // shortcuts (only when this tab is visible)
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S))) && self.has_changes() {
            self.apply_changes(&ctx);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            if !self.has_changes() {
                self.reload(&ctx, true);
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Insert)) && self.grid.editing.is_none() {
            self.add_row(None);
        }
        // toolbar
        egui::Frame::new().fill(theme::toolbar_bg(ui)).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if theme::tool_button(ui, Icon::Grid, "Grid").clicked() {
                    self.mode = ViewMode::Grid;
                }
                if theme::tool_button(ui, Icon::Form, "Form").clicked() {
                    self.mode = ViewMode::Form;
                }
                if theme::tool_button(ui, Icon::Text, "Cell editor").clicked() {
                    self.show_cell = !self.show_cell;
                    self.cell_buf = None;
                }
                theme::separator_v(ui);
                if theme::tool_button(ui, Icon::Design, "Design").clicked() {
                    cx.actions.push(Action::OpenDesigner(self.loc.clone(), Some(self.table.clone())));
                }
                if theme::tool_button(ui, Icon::Import, "Import").clicked() {
                    cx.actions.push(Action::OpenTool(Box::new(crate::tools::import::ImportTool::new(Some(self.loc.conn_id.clone()), Some(self.loc.db.clone()), Some((self.loc.schema.clone(), self.table.clone()))))));
                }
                if theme::tool_button(ui, Icon::Export, "Export").clicked() {
                    cx.actions.push(Action::OpenTool(Box::new(crate::tools::export::ExportTool::new(Some(self.loc.conn_id.clone()), Some(self.loc.db.clone()), vec![(self.loc.schema.clone(), self.table.clone())]))));
                }
                if theme::tool_button(ui, Icon::History, "Log").on_hover_text("SQL applied from this tab").clicked() {
                    self.show_log = !self.show_log;
                }
            });
            ui.horizontal(|ui| {
                theme::icon(ui, Icon::Filter, 16.0);
                ui.label("WHERE");
                let r = ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("e.g. status = 'active' AND price > 10").desired_width(ui.available_width() - 260.0).font(egui::TextStyle::Monospace));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("Apply filter").clicked() || enter {
                    if self.has_changes() {
                        cx.toast("Apply or discard your changes first", true);
                    } else {
                        self.applied_filter = self.filter.clone();
                        self.page = 0;
                        self.reload(&ctx, true);
                    }
                }
                if ui.add_enabled(!self.applied_filter.is_empty() || self.sort.is_some(), egui::Button::new("Clear")).clicked() && !self.has_changes() {
                    self.filter.clear();
                    self.applied_filter.clear();
                    self.sort = None;
                    self.grid.sort = None;
                    self.page = 0;
                    self.reload(&ctx, true);
                }
                if let Some((c, asc)) = &self.sort {
                    theme::icon(ui, Icon::Sort, 16.0);
                    ui.label(RichText::new(format!("{} {}", c, if *asc { "ASC" } else { "DESC" })).small());
                }
            });
        });
        if let Some(e) = &self.error.clone() {
            egui::Frame::new().fill(Color32::from_rgb(253, 236, 234)).inner_margin(8).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(e).color(Color32::from_rgb(170, 30, 30)));
                    if ui.small_button("✖").clicked() {
                        self.error = None;
                    }
                });
            });
        }
        if self.show_pending {
            let sql = self.build_changes().join(";\n") + ";";
            egui::Frame::new().fill(theme::toolbar_bg(ui)).inner_margin(8).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Pending SQL (runs in one transaction on Apply)");
                    if ui.small_button("Copy").clicked() {
                        ui.ctx().copy_text(sql.clone());
                    }
                    if ui.small_button("Hide").clicked() {
                        self.show_pending = false;
                    }
                });
                egui::ScrollArea::vertical().max_height(140.0).id_salt("pending").show(ui, |ui| {
                    let mut s = sql.clone();
                    ui.add(egui::TextEdit::multiline(&mut s).code_editor().desired_width(f32::INFINITY).interactive(false));
                });
            });
        }
        if self.show_log {
            egui::Frame::new().fill(theme::toolbar_bg(ui)).inner_margin(8).show(ui, |ui| {
                ui.strong("Applied from this tab");
                egui::ScrollArea::vertical().max_height(120.0).id_salt("alog").show(ui, |ui| {
                    for s in self.applied_log.iter().rev() {
                        ui.label(RichText::new(s).monospace().small());
                    }
                    if self.applied_log.is_empty() {
                        ui.label(RichText::new("Nothing applied yet").color(theme::weak(ui)));
                    }
                });
            });
        }
        egui::TopBottomPanel::bottom(egui::Id::new(("databar", self.key()))).show_inside(ui, |ui| self.bottom_bar(ui, &ctx));
        if self.show_cell {
            egui::TopBottomPanel::bottom(egui::Id::new(("cellpanel", self.key()))).resizable(true).default_height(180.0).show_inside(ui, |ui| self.cell_panel(ui, cx));
        }
        egui::CentralPanel::default().frame(egui::Frame::new()).show_inside(ui, |ui| {
            if self.def.is_none() && self.load.is_some() {
                ui.centered_and_justified(|ui| ui.spinner());
                return;
            }
            match self.mode {
                ViewMode::Grid => {
                    let fk_cols: Vec<bool> = (0..self.cols.len()).map(|c| self.fk_for_col(c).is_some()).collect();
                    let pk = self.pk_idx();
                    let pk_cols: Vec<bool> = (0..self.cols.len()).map(|c| pk.contains(&c)).collect();
                    let modified = self.modified.clone();
                    let modf = move |r: usize, c: usize| modified.contains(&(r, c));
                    let marks = self.marks.clone();
                    let opts = GridOpts { editable: true, marks: Some(&marks), modified: &modf, fk_cols: &fk_cols, pk_cols: &pk_cols, row_offset: self.page * self.page_size };
                    let id = egui::Id::new(("datagrid", self.key()));
                    let ev = grid::show(ui, id, &mut self.grid, &self.cols, &self.rows, &opts);
                    self.handle_events(ev, cx);
                }
                ViewMode::Form => self.form_view(ui, &ctx),
            }
        });
        self.fk_window(&ctx);
    }
}
