//! SQL query editor: highlighting, line numbers, code completion, run all /
//! current / selection, stop, beautify, find & replace, multiple result tabs,
//! visual EXPLAIN, snippets and saved queries.

use crate::app::{Action, Cx, Tab};
use crate::db::Db;
use crate::explain::{self, ExplainView};
use crate::grid::{self, GridEvent, GridOpts, GridState};
use crate::model::*;
use crate::sqlutil;
use crate::theme::{self, Icon};
use crate::worker::{self, Pending};
use eframe::egui::{self, text::CCursor, text::CCursorRange, vec2, Color32, Key, Modifiers, RichText, Ui};

struct Outcome {
    sql: String,
    res: Result<Vec<QueryResult>, String>,
    ms: f64,
}

#[derive(Default)]
struct Completion {
    navigated: bool,
    items: Vec<(String, &'static str)>,
    sel: usize,
    start_byte: usize,
    visible: bool,
    pos: egui::Pos2,
}

pub struct QueryTab {
    conn: ConnConfig,
    db_name: String,
    session: Db,
    sql: String,
    saved: Option<(String, String)>,
    file: Option<String>,
    clean_sql: String,
    results: Vec<QueryResult>,
    grids: Vec<GridState>,
    messages: String,
    active: usize,
    run: Option<Pending<Vec<Outcome>>>,
    run_started: std::time::Instant,
    explain: Option<ExplainView>,
    explain_raw: Option<QueryResult>,
    explain_load: Option<Pending<(Option<explain::PlanNode>, QueryResult)>>,
    explain_analyze: bool,
    comp: Completion,
    schema_cols: Option<Vec<(String, Vec<ColumnDef>)>>,
    cols_load: Option<Pending<Vec<(String, Vec<ColumnDef>)>>>,
    editor_id: egui::Id,
    cursor: usize,
    sel_range: Option<(usize, usize)>,
    find_open: bool,
    find: String,
    replace: String,
    continue_on_error: bool,
    name_prompt: Option<String>,
    pending_insert: Option<String>,
    pending_select: Option<(usize, usize)>,
    upper_kw: bool,
    own_dbs: Vec<String>,
    dbs_load: Option<Pending<Vec<String>>>,
}

impl QueryTab {
    pub fn new(conn: &ConnConfig, db: &str, sql: String, saved: Option<(String, String)>) -> QueryTab {
        let id = egui::Id::new(("qeditor", new_id()));
        QueryTab {
            conn: conn.clone(),
            db_name: db.to_string(),
            session: Db::new(conn, db),
            clean_sql: sql.clone(),
            sql,
            saved,
            file: None,
            results: vec![],
            grids: vec![],
            messages: String::new(),
            active: 0,
            run: None,
            run_started: std::time::Instant::now(),
            explain: None,
            explain_raw: None,
            explain_load: None,
            explain_analyze: false,
            comp: Completion::default(),
            schema_cols: None,
            cols_load: None,
            editor_id: id,
            cursor: 0,
            sel_range: None,
            find_open: false,
            find: String::new(),
            replace: String::new(),
            continue_on_error: false,
            name_prompt: None,
            pending_insert: None,
            pending_select: None,
            upper_kw: true,
            own_dbs: vec![],
            dbs_load: None,
        }
    }

    fn d(&self) -> Dialect {
        self.conn.kind.dialect()
    }

    fn run_stmts(&mut self, ctx: &egui::Context, stmts: Vec<String>, cx: &mut Cx) {
        if stmts.is_empty() || self.run.is_some() {
            return;
        }
        let db = self.session.clone();
        let coe = self.continue_on_error;
        self.run_started = std::time::Instant::now();
        let _ = cx;
        self.run = Some(worker::spawn(ctx, move || {
            let mut out = vec![];
            for s in stmts {
                let t = std::time::Instant::now();
                let r = db.execute(&s);
                let failed = r.is_err();
                out.push(Outcome { sql: s, res: r, ms: t.elapsed().as_secs_f64() * 1000.0 });
                if failed && !coe {
                    break;
                }
            }
            Ok(out)
        }));
    }

    fn run_all(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        let stmts: Vec<String> = sqlutil::split_statements(&self.sql).into_iter().map(|s| s.sql).collect();
        self.run_stmts(ctx, stmts, cx);
    }

    fn run_current(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        if let Some((a, b)) = self.sel_range.filter(|(a, b)| a != b) {
            let text = self.sql.get(a.min(b)..a.max(b)).unwrap_or("").to_string();
            let stmts: Vec<String> = sqlutil::split_statements(&text).into_iter().map(|s| s.sql).collect();
            self.run_stmts(ctx, stmts, cx);
        } else if let Some(s) = sqlutil::statement_at(&self.sql, self.cursor) {
            self.run_stmts(ctx, vec![s.sql], cx);
        }
    }

    fn current_stmt(&self) -> Option<String> {
        if let Some((a, b)) = self.sel_range.filter(|(a, b)| a != b) {
            return self.sql.get(a.min(b)..a.max(b)).map(|s| s.trim().trim_end_matches(';').to_string());
        }
        sqlutil::statement_at(&self.sql, self.cursor).map(|s| s.sql)
    }

    fn explain(&mut self, ctx: &egui::Context) {
        let Some(stmt) = self.current_stmt() else { return };
        let db = self.session.clone();
        let d = self.d();
        let analyze = self.explain_analyze;
        self.explain_load = Some(worker::spawn(ctx, move || match d {
            Dialect::MySql => {
                let raw = db.query(&format!("EXPLAIN {}", stmt))?;
                let plan = db.query(&format!("EXPLAIN FORMAT=JSON {}", stmt)).ok().and_then(|r| explain::from_mysql(&r.str_at(0, 0)));
                Ok((plan, raw))
            }
            Dialect::Postgres => {
                let opts = if analyze { "FORMAT JSON, ANALYZE, BUFFERS" } else { "FORMAT JSON" };
                let r = db.query(&format!("EXPLAIN ({}) {}", opts, stmt))?;
                let plan = explain::from_pg(&r.str_at(0, 0));
                let raw = db.query(&format!("EXPLAIN {}{}", if analyze { "ANALYZE " } else { "" }, stmt))?;
                Ok((plan, raw))
            }
            Dialect::Sqlite => {
                let r = db.query(&format!("EXPLAIN QUERY PLAN {}", stmt))?;
                let rows: Vec<(i64, i64, String)> = (0..r.rows.len()).map(|i| (r.i64_at(i, 0).unwrap_or(0), r.i64_at(i, 1).unwrap_or(0), r.str_at(i, 3))).collect();
                Ok((Some(explain::from_sqlite(&rows)), r))
            }
        }));
    }

    fn poll(&mut self, cx: &mut Cx) {
        if let Some(r) = worker::take(&mut self.run) {
            match r {
                Ok(outs) => {
                    self.results.clear();
                    self.grids.clear();
                    self.messages.clear();
                    let mut first_result = None;
                    let mut had_err = false;
                    for o in outs {
                        self.messages.push_str(&format!("{}\n", o.sql.trim()));
                        let ok = o.res.is_ok();
                        match o.res {
                            Ok(rs) => {
                                for r in rs {
                                    if r.has_rows {
                                        self.messages.push_str(&format!("> OK, {} row(s) returned{}\n", r.rows.len(), if r.truncated { " (truncated)" } else { "" }));
                                        if first_result.is_none() {
                                            first_result = Some(self.results.len());
                                        }
                                        self.results.push(r);
                                        self.grids.push(GridState::default());
                                    } else {
                                        self.messages.push_str(&format!("> Affected rows: {}{}\n", r.affected, if r.info.is_empty() { String::new() } else { format!("  ({})", r.info) }));
                                    }
                                }
                            }
                            Err(e) => {
                                had_err = true;
                                self.messages.push_str(&format!("> Error: {}\n", e));
                            }
                        }
                        self.messages.push_str(&format!("> Time: {:.3}s\n\n", o.ms / 1000.0));
                        cx.actions.push(Action::History(HistoryEntry { time: now_str(), conn: self.conn.name.clone(), db: self.db_name.clone(), sql: o.sql.clone(), ok, ms: o.ms }));
                    }
                    self.active = if had_err { 0 } else { first_result.map(|i| i + 1).unwrap_or(0) };
                    // DDL may have changed the schema: invalidate completion cache
                    if self.messages.contains("CREATE") || self.messages.contains("ALTER") || self.messages.contains("DROP") {
                        self.schema_cols = None;
                    }
                }
                Err(e) => {
                    self.messages = format!("> Error: {}\n", e);
                    self.active = 0;
                }
            }
        }
        if let Some(r) = worker::take(&mut self.explain_load) {
            match r {
                Ok((plan, raw)) => {
                    self.explain = plan.map(ExplainView::new);
                    self.explain_raw = Some(raw);
                    self.active = usize::MAX;
                }
                Err(e) => {
                    self.messages = format!("> EXPLAIN failed: {}\n", e);
                    self.active = 0;
                }
            }
        }
        if let Some(r) = worker::take(&mut self.cols_load) {
            self.schema_cols = Some(r.unwrap_or_default());
        }
    }

    fn ensure_cols(&mut self, ctx: &egui::Context) {
        if self.schema_cols.is_none() && self.cols_load.is_none() {
            let db = self.session.clone();
            let schema = if self.d() == Dialect::Postgres { Some("public".to_string()) } else { None };
            self.cols_load = Some(worker::spawn(ctx, move || db.schema_columns(schema.as_deref())));
        }
    }

    fn compute_completion(&mut self, byte_cursor: usize) {
        let s = &self.sql;
        let before = &s[..byte_cursor.min(s.len())];
        let start = before.rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map(|i| i + before[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1)).unwrap_or(0);
        let prefix = &before[start..];
        let qualifier = if start > 0 && before[..start].ends_with('.') {
            let q_end = start - 1;
            let q = &before[..q_end];
            let qs = q.rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '`' || c == '"')).map(|i| i + 1).unwrap_or(0);
            Some(sqlutil::unquote(&q[qs..]))
        } else {
            None
        };
        self.comp.items.clear();
        if prefix.is_empty() && qualifier.is_none() {
            self.comp.visible = false;
            return;
        }
        if prefix.len() < 2 && qualifier.is_none() {
            self.comp.visible = false;
            return;
        }
        let pl = prefix.to_lowercase();
        let stmt = sqlutil::statement_at(s, byte_cursor).map(|x| x.sql).unwrap_or_default();
        let refs = sqlutil::referenced_tables(&stmt);
        let mut items: Vec<(String, &'static str)> = vec![];
        if let Some(cols) = &self.schema_cols {
            if let Some(q) = &qualifier {
                let table = refs.iter().find(|(t, a)| a.as_deref().map(|a| a.eq_ignore_ascii_case(q)).unwrap_or(false) || t.eq_ignore_ascii_case(q)).map(|(t, _)| t.clone()).unwrap_or(q.clone());
                if let Some((_, cs)) = cols.iter().find(|(t, _)| t.eq_ignore_ascii_case(&table)) {
                    for c in cs {
                        if c.name.to_lowercase().starts_with(&pl) {
                            items.push((c.name.clone(), "column"));
                        }
                    }
                } else {
                    // alias not known yet (FROM not written): offer columns of all tables
                    for (_, cs) in cols {
                        for c in cs {
                            if c.name.to_lowercase().starts_with(&pl) && !items.iter().any(|i| i.0 == c.name) {
                                items.push((c.name.clone(), "column"));
                            }
                        }
                    }
                }
            } else {
                for (t, cs) in cols {
                    if refs.iter().any(|(rt, _)| rt.eq_ignore_ascii_case(t)) {
                        for c in cs {
                            if c.name.to_lowercase().starts_with(&pl) && !items.iter().any(|i| i.0 == c.name) {
                                items.push((c.name.clone(), "column"));
                            }
                        }
                    }
                }
                for (t, _) in cols {
                    if t.to_lowercase().starts_with(&pl) {
                        items.push((t.clone(), "table"));
                    }
                }
            }
        }
        if qualifier.is_none() {
            for k in sqlutil::KEYWORDS {
                if k.to_lowercase().starts_with(&pl) && !items.iter().any(|i| i.0.eq_ignore_ascii_case(k)) {
                    items.push((if prefix.chars().next().map(|c| c.is_lowercase()).unwrap_or(false) && !self.upper_kw { k.to_lowercase() } else { k.to_string() }, "keyword"));
                }
            }
            for f in sqlutil::FUNCTIONS {
                if f.to_lowercase().starts_with(&pl) && !items.iter().any(|i| i.0.eq_ignore_ascii_case(f)) {
                    items.push((f.to_string(), "function"));
                }
            }
            for sn in &[] as &[&str] {
                let _ = sn;
            }
        }
        items.truncate(40);
        let exact = items.len() == 1 && items[0].0.eq_ignore_ascii_case(prefix);
        self.comp.visible = !items.is_empty() && !exact;
        self.comp.items = items;
        self.comp.sel = 0;
        self.comp.navigated = false;
        self.comp.start_byte = start;
    }

    fn accept_completion(&mut self, ctx: &egui::Context) {
        let Some((item, kind)) = self.comp.items.get(self.comp.sel).cloned() else { return };
        let end = self.cursor.min(self.sql.len());
        let start = self.comp.start_byte.min(end);
        let mut ins = item.clone();
        if kind == "function" {
            ins.push('(');
        }
        // quote identifiers that need it
        if (kind == "table" || kind == "column") && !item.chars().all(|c| c.is_alphanumeric() || c == '_') {
            ins = self.d().q(&item);
        }
        self.sql.replace_range(start..end, &ins);
        let new_byte = start + ins.len();
        let ci = self.sql[..new_byte].chars().count();
        if let Some(mut st) = egui::TextEdit::load_state(ctx, self.editor_id) {
            st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(ci))));
            st.store(ctx, self.editor_id);
        }
        self.cursor = new_byte;
        self.comp.visible = false;
    }

    fn toggle_comment(&mut self, ctx: &egui::Context) {
        let (a, b) = self.sel_range.unwrap_or((self.cursor, self.cursor));
        let (a, b) = (a.min(b), a.max(b));
        let ls = self.sql[..a.min(self.sql.len())].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let le = self.sql[b.min(self.sql.len())..].find('\n').map(|i| b + i).unwrap_or(self.sql.len());
        let block = &self.sql[ls..le];
        let all_commented = block.lines().filter(|l| !l.trim().is_empty()).all(|l| l.trim_start().starts_with("--"));
        let new: Vec<String> = block
            .lines()
            .map(|l| {
                if all_commented {
                    if let Some(p) = l.find("--") {
                        let rest = &l[p + 2..];
                        format!("{}{}", &l[..p], rest.strip_prefix(' ').unwrap_or(rest))
                    } else {
                        l.to_string()
                    }
                } else if l.trim().is_empty() {
                    l.to_string()
                } else {
                    format!("-- {}", l)
                }
            })
            .collect();
        self.sql.replace_range(ls..le, &new.join("\n"));
        let _ = ctx;
    }

    fn find_next(&mut self, ctx: &egui::Context) {
        if self.find.is_empty() {
            return;
        }
        let hay = self.sql.to_lowercase();
        let needle = self.find.to_lowercase();
        let from = self.sel_range.map(|(a, b)| a.max(b)).unwrap_or(self.cursor).min(hay.len());
        let pos = hay[from..].find(&needle).map(|p| p + from).or_else(|| hay.find(&needle));
        if let Some(p) = pos {
            let a = self.sql[..p].chars().count();
            let b = a + self.find.chars().count();
            self.pending_select = Some((a, b));
            ctx.memory_mut(|m| m.request_focus(self.editor_id));
        }
    }

    fn save_query(&mut self, cx: &mut Cx, name: Option<String>) {
        match (&self.saved, name) {
            (Some((id, _)), None) => {
                if let Some(q) = cx.cfg.saved_queries.iter_mut().find(|q| &q.id == id) {
                    q.sql = self.sql.clone();
                    q.db = self.db_name.clone();
                }
                cx.cfg.save();
                self.clean_sql = self.sql.clone();
                cx.toast("Query saved", false);
            }
            (_, Some(n)) => {
                let id = new_id();
                cx.cfg.saved_queries.push(SavedQuery { id: id.clone(), name: n.clone(), conn_id: self.conn.id.clone(), db: self.db_name.clone(), sql: self.sql.clone() });
                cx.cfg.save();
                self.saved = Some((id, n));
                self.clean_sql = self.sql.clone();
                cx.toast("Query saved", false);
            }
            (None, None) => self.name_prompt = Some("New Query".into()),
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let ctx = cx.egui.clone();
        egui::Frame::new().fill(theme::toolbar_bg(ui)).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if theme::tool_button(ui, Icon::Save, "Save").on_hover_text("Save query (Ctrl+S)").clicked() {
                    self.save_query(cx, None);
                }
                ui.menu_button("📁", |ui| {
                    if ui.button("Open .sql file…").clicked() {
                        if let Some(p) = crate::files::open("SQL", &["sql", "txt"]) {
                            match std::fs::read_to_string(&p) {
                                Ok(s) => {
                                    self.clean_sql = s.clone();
                                    self.sql = s;
                                    self.file = Some(p.to_string_lossy().to_string());
                                }
                                Err(e) => cx.toast(e.to_string(), true),
                            }
                        }
                        ui.close_menu();
                    }
                    if ui.button("Save to .sql file…").clicked() {
                        let name = self.file.clone().unwrap_or("query.sql".into());
                        if let Some(p) = crate::files::save(&name, "SQL", &["sql"]) {
                            match std::fs::write(&p, &self.sql) {
                                Ok(_) => {
                                    cx.toast(format!("Saved {}", p.display()), false);
                                    self.file = Some(p.to_string_lossy().to_string());
                                    self.clean_sql = self.sql.clone();
                                }
                                Err(e) => cx.toast(e.to_string(), true),
                            }
                        }
                        ui.close_menu();
                    }
                    if ui.button("Save as new query…").clicked() {
                        self.name_prompt = Some(self.saved.as_ref().map(|s| format!("{} copy", s.1)).unwrap_or("New Query".into()));
                        ui.close_menu();
                    }
                });
                theme::separator_v(ui);
                // database selector
                let mut dbs = cx.databases(&self.conn.id);
                if let Some(r) = worker::take(&mut self.dbs_load) {
                    self.own_dbs = r.unwrap_or_default();
                }
                if dbs.is_empty() {
                    if self.own_dbs.is_empty() && self.dbs_load.is_none() && self.conn.kind != DbKind::Sqlite {
                        let db = Db::new(&self.conn, "");
                        self.dbs_load = Some(worker::spawn(&ctx, move || {
                            let r = db.list_databases();
                            db.close();
                            r
                        }));
                    }
                    dbs = self.own_dbs.clone();
                }
                let mut chosen = None;
                egui::ComboBox::from_id_salt(("qdb", self.editor_id)).selected_text(if self.db_name.is_empty() { "(default)".to_string() } else { self.db_name.clone() }).width(150.0).show_ui(ui, |ui| {
                    for d in &dbs {
                        if ui.selectable_label(*d == self.db_name, d).clicked() {
                            chosen = Some(d.clone());
                        }
                    }
                    if dbs.is_empty() {
                        ui.spinner();
                    }
                });
                if let Some(d) = chosen {
                    if d != self.db_name {
                        self.session.close();
                        self.db_name = d.clone();
                        self.session = Db::new(&self.conn, &d);
                        self.schema_cols = None;
                    }
                }
                theme::separator_v(ui);
                let running = self.run.is_some();
                if theme::tool_button_enabled(ui, Icon::Run, "Run", !running).on_hover_text("Run all (F9 / Ctrl+R)").clicked() {
                    self.run_all(&ctx, cx);
                }
                if theme::tool_button_enabled(ui, Icon::RunOne, "Run current", !running).on_hover_text("Run statement at cursor or selection (Ctrl+Enter)").clicked() {
                    self.run_current(&ctx, cx);
                }
                if theme::tool_button_enabled(ui, Icon::Stop, "Stop", running).clicked() {
                    let db = self.session.clone();
                    std::thread::spawn(move || {
                        let _ = db.cancel();
                    });
                }
                if theme::tool_button_enabled(ui, Icon::Explain, "Explain", !running).on_hover_text("Visual EXPLAIN of current statement").clicked() {
                    self.explain(&ctx);
                }
                if self.d() == Dialect::Postgres {
                    ui.checkbox(&mut self.explain_analyze, "Analyze");
                }
                theme::separator_v(ui);
                if theme::tool_button(ui, Icon::Beautify, "Beautify").on_hover_text("Format SQL (Ctrl+Shift+F)").clicked() {
                    self.sql = sqlutil::beautify(&self.sql, self.upper_kw);
                }
                if theme::tool_button(ui, Icon::Text, "Minify").clicked() {
                    self.sql = sqlutil::split_statements(&self.sql).iter().map(|s| sqlutil::minify(&s.sql) + ";").collect::<Vec<_>>().join("\n");
                }
                let snip = ui.menu_button("{ } Snippets", |ui| {
                    ui.set_min_width(220.0);
                    for s in cx.cfg.snippets.clone() {
                        if ui.button(&s.name).on_hover_text(&s.sql).clicked() {
                            self.pending_insert = Some(s.sql.clone());
                            ui.close_menu();
                        }
                    }
                    ui.separator();
                    if ui.button("Manage snippets…").clicked() {
                        cx.actions.push(Action::OpenTool(Box::new(crate::tools::history::SnippetTool::default())));
                        ui.close_menu();
                    }
                });
                let _ = snip;
                if theme::tool_button(ui, Icon::Search, "").on_hover_text("Find / replace (Ctrl+F)").clicked() {
                    self.find_open = !self.find_open;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.checkbox(&mut self.continue_on_error, "Continue on error");
                    if running {
                        ui.label(format!("{:.1}s", self.run_started.elapsed().as_secs_f32()));
                        ui.spinner();
                        ctx.request_repaint_after(std::time::Duration::from_millis(200));
                    }
                });
            });
            if self.find_open {
                ui.horizontal(|ui| {
                    ui.label("Find");
                    let r = ui.add(egui::TextEdit::singleline(&mut self.find).desired_width(200.0));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.find_next(&ctx);
                    }
                    if ui.button("Next").clicked() {
                        self.find_next(&ctx);
                    }
                    ui.label("Replace");
                    ui.add(egui::TextEdit::singleline(&mut self.replace).desired_width(200.0));
                    if ui.button("Replace all").clicked() && !self.find.is_empty() {
                        let n = self.sql.matches(&self.find).count();
                        self.sql = self.sql.replace(&self.find, &self.replace);
                        cx.toast(format!("Replaced {} occurrence(s)", n), false);
                    }
                    if ui.button("✖").clicked() {
                        self.find_open = false;
                    }
                });
            }
        });
    }

    fn editor(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let ctx = cx.egui.clone();
        let d = self.d();
        // completion key handling (before the editor consumes keys)
        let mut accept = false;
        if self.comp.visible {
            ui.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    self.comp.sel = (self.comp.sel + 1).min(self.comp.items.len().saturating_sub(1));
                    self.comp.navigated = true;
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    self.comp.sel = self.comp.sel.saturating_sub(1);
                    self.comp.navigated = true;
                }
                // Tab always accepts; Enter only after choosing with the arrow keys,
                // otherwise it inserts a new line as usual.
                if i.consume_key(Modifiers::NONE, Key::Tab) || (self.comp.navigated && i.consume_key(Modifiers::NONE, Key::Enter)) {
                    accept = true;
                } else if i.key_pressed(Key::Enter) {
                    self.comp.visible = false;
                }
                if i.consume_key(Modifiers::NONE, Key::Escape) {
                    self.comp.visible = false;
                }
            });
        }
        if accept {
            self.accept_completion(&ctx);
        }
        if let Some(ins) = self.pending_insert.take() {
            let at = self.cursor.min(self.sql.len());
            self.sql.insert_str(at, &ins);
            let ci = self.sql[..at + ins.len()].chars().count();
            if let Some(mut st) = egui::TextEdit::load_state(&ctx, self.editor_id) {
                st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(ci))));
                st.store(&ctx, self.editor_id);
            }
        }
        if let Some((a, b)) = self.pending_select.take() {
            let mut st = egui::TextEdit::load_state(&ctx, self.editor_id).unwrap_or_default();
            st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
            st.store(&ctx, self.editor_id);
        }
        let mut layouter = |ui: &Ui, s: &str, w: f32| {
            let mut job = crate::highlight::highlight(ui, s, d);
            job.wrap.max_width = w;
            ui.fonts(|f| f.layout_job(job))
        };
        let lines = self.sql.split('\n').count().max(1);
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let row_h = ui.fonts(|f| f.row_height(&font));
        let gutter_w = ui.fonts(|f| f.layout_no_wrap(lines.to_string(), font.clone(), Color32::WHITE).size().x) + 14.0;
        let avail = ui.available_size();
        let mut out_opt = None;
        egui::ScrollArea::both().id_salt(("qscroll", self.editor_id)).auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let nums: String = (1..=lines).map(|i| i.to_string()).collect::<Vec<_>>().join("\n");
                let (r, _) = ui.allocate_exact_size(vec2(gutter_w, (lines as f32 * row_h + 8.0).max(avail.y)), egui::Sense::hover());
                ui.painter().rect_filled(r, 0.0, if ui.visuals().dark_mode { Color32::from_rgb(33, 35, 38) } else { Color32::from_rgb(246, 247, 249) });
                let g = ui.fonts(|f| f.layout(nums, font.clone(), ui.visuals().weak_text_color(), f32::INFINITY));
                // right-align each number by painting line-by-line
                for (i, row) in g.rows.iter().enumerate() {
                    let txt: String = row.glyphs.iter().map(|gl| gl.chr).collect();
                    ui.painter().text(egui::pos2(r.max.x - 6.0, r.min.y + 4.0 + i as f32 * row_h), egui::Align2::RIGHT_TOP, txt, font.clone(), ui.visuals().weak_text_color());
                }
                let te = egui::TextEdit::multiline(&mut self.sql)
                    .id(self.editor_id)
                    .code_editor()
                    .frame(false)
                    .margin(vec2(8.0, 4.0))
                    .desired_width(f32::INFINITY)
                    .min_size(vec2(avail.x - gutter_w - 10.0, avail.y - 4.0))
                    .lock_focus(true)
                    .hint_text("-- Type SQL here.  Ctrl+Enter runs the statement at the cursor, F9 runs everything.")
                    .layouter(&mut layouter);
                let out = te.show(ui);
                out_opt = Some(out);
            });
        });
        let Some(out) = out_opt else { return };
        if let Some(cr) = out.state.cursor.char_range() {
            let to_byte = |ci: usize| self.sql.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(self.sql.len());
            self.cursor = to_byte(cr.primary.index);
            let (a, b) = (to_byte(cr.primary.index), to_byte(cr.secondary.index));
            self.sel_range = Some((a.min(b), a.max(b)));
            if out.response.changed() {
                self.ensure_cols(&ctx);
                self.compute_completion(self.cursor);
                let cur = out.galley.from_ccursor(cr.primary);
                let p = out.galley.pos_from_cursor(&cur);
                self.comp.pos = out.galley_pos + p.left_bottom().to_vec2() + vec2(0.0, 2.0);
            }
            // Ctrl+Space forces completion
            if out.response.has_focus() && ui.input(|i| i.modifiers.command && i.key_pressed(Key::Space)) {
                self.ensure_cols(&ctx);
                self.compute_completion(self.cursor);
                self.comp.visible = !self.comp.items.is_empty();
                let cur = out.galley.from_ccursor(cr.primary);
                let p = out.galley.pos_from_cursor(&cur);
                self.comp.pos = out.galley_pos + p.left_bottom().to_vec2() + vec2(0.0, 2.0);
            }
        }
        if !out.response.has_focus() {
            self.comp.visible = false;
        }
        if self.comp.visible {
            let mut clicked = None;
            egui::Area::new(egui::Id::new(("comp", self.editor_id))).order(egui::Order::Foreground).fixed_pos(self.comp.pos).show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(240.0);
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for (i, (item, kind)) in self.comp.items.iter().enumerate() {
                            let ic = match *kind {
                                "table" => Icon::Table,
                                "column" => Icon::Key,
                                "function" => Icon::Function,
                                _ => Icon::Text,
                            };
                            ui.horizontal(|ui| {
                                theme::icon(ui, ic, 14.0);
                                let r = ui.selectable_label(i == self.comp.sel, RichText::new(item).monospace());
                                ui.label(RichText::new(*kind).small().color(theme::weak(ui)));
                                if i == self.comp.sel {
                                    r.scroll_to_me(None);
                                }
                                if r.clicked() {
                                    clicked = Some(i);
                                }
                            });
                        }
                    });
                });
            });
            if let Some(i) = clicked {
                self.comp.sel = i;
                self.accept_completion(&ctx);
                ctx.memory_mut(|m| m.request_focus(self.editor_id));
            }
        }
    }

    fn results_ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui.horizontal(|ui| {
            if ui.selectable_label(self.active == 0, "Message").clicked() {
                self.active = 0;
            }
            for i in 0..self.results.len() {
                if ui.selectable_label(self.active == i + 1, format!("Result {}", i + 1)).clicked() {
                    self.active = i + 1;
                }
            }
            if self.explain_raw.is_some() && ui.selectable_label(self.active == usize::MAX, "Explain").clicked() {
                self.active = usize::MAX;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.active >= 1 && self.active <= self.results.len() {
                    let r = &self.results[self.active - 1];
                    if ui.button("Export…").clicked() {
                        cx.actions.push(Action::OpenTool(Box::new(crate::tools::export::ExportTool::from_result(r.clone()))));
                    }
                    ui.label(RichText::new(format!("{} rows · {} cols · {:.3}s{}", r.rows.len(), r.columns.len(), r.elapsed_ms / 1000.0, if r.truncated { " · truncated" } else { "" })).small().color(theme::weak(ui)));
                }
            });
        });
        ui.separator();
        if self.active == 0 {
            egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("msg", self.editor_id)).show(ui, |ui| {
                if self.messages.is_empty() {
                    ui.label(RichText::new("Run a query to see results here.").color(theme::weak(ui)));
                }
                for line in self.messages.lines() {
                    let col = if line.starts_with("> Error") {
                        Color32::from_rgb(210, 60, 50)
                    } else if line.starts_with("> ") {
                        Color32::from_rgb(40, 150, 80)
                    } else {
                        ui.visuals().text_color()
                    };
                    ui.label(RichText::new(line).monospace().color(col));
                }
            });
        } else if self.active == usize::MAX {
            if let Some(ev) = &mut self.explain {
                egui::TopBottomPanel::bottom(egui::Id::new(("explain_raw", self.editor_id))).resizable(true).default_height(120.0).show_inside(ui, |ui| {
                    if let Some(raw) = &self.explain_raw {
                        let mut st = GridState::default();
                        let none = |_: usize, _: usize| false;
                        let opts = GridOpts { editable: false, marks: None, modified: &none, fk_cols: &[], pk_cols: &[], row_offset: 0 };
                        grid::show(ui, egui::Id::new(("exraw", self.editor_id)), &mut st, &raw.columns, &raw.rows, &opts);
                    }
                });
                ev.ui(ui);
            } else if let Some(raw) = &self.explain_raw {
                let mut st = GridState::default();
                let none = |_: usize, _: usize| false;
                let opts = GridOpts { editable: false, marks: None, modified: &none, fk_cols: &[], pk_cols: &[], row_offset: 0 };
                grid::show(ui, egui::Id::new(("exraw", self.editor_id)), &mut st, &raw.columns, &raw.rows, &opts);
            }
        } else if let Some(r) = self.results.get(self.active - 1) {
            let none = |_: usize, _: usize| false;
            let opts = GridOpts { editable: false, marks: None, modified: &none, fk_cols: &[], pk_cols: &[], row_offset: 0 };
            let st = &mut self.grids[self.active - 1];
            let ev = grid::show(ui, egui::Id::new(("qres", self.editor_id, self.active)), st, &r.columns, &r.rows, &opts);
            for e in ev {
                match e {
                    GridEvent::CopyAs(kind, rows) => {
                        let rr: Vec<&Vec<Cell>> = rows.iter().filter_map(|i| r.rows.get(*i)).collect();
                        cx.egui.copy_text(grid::format_rows(kind, self.conn.kind.dialect(), "table_name", &r.columns, &rr, &[]));
                    }
                    GridEvent::Sort(c, asc) => {
                        // client-side sort of the result set
                        let mut rows = r.rows.clone();
                        rows.sort_by(|a, b| {
                            let o = match (a[c].as_f64(), b[c].as_f64()) {
                                (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
                                _ => a[c].as_text().cmp(&b[c].as_text()),
                            };
                            if asc {
                                o
                            } else {
                                o.reverse()
                            }
                        });
                        self.results[self.active - 1].rows = rows;
                        break;
                    }
                    _ => {}
                }
            }
        }
    }
}

impl Tab for QueryTab {
    fn title(&self) -> String {
        let base = self.saved.as_ref().map(|s| s.1.clone()).or_else(|| self.file.as_ref().map(|f| std::path::Path::new(f).file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default())).unwrap_or("Untitled".into());
        format!("{} - Query", base)
    }
    fn icon(&self) -> Icon {
        Icon::Query
    }
    fn conn_id(&self) -> Option<String> {
        Some(self.conn.id.clone())
    }
    fn dirty(&self) -> bool {
        self.sql.trim() != self.clean_sql.trim()
    }
    fn key(&self) -> Option<String> {
        self.saved.as_ref().map(|s| format!("query:{}", s.0))
    }
    fn tooltip(&self) -> String {
        format!("{} — {} › {}", self.title(), self.conn.name, self.db_name)
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let ctx = cx.egui.clone();
        self.poll(cx);
        // shortcuts
        let cmd_enter = ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::Enter)));
        let run_all = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F9) || i.consume_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::R)));
        if cmd_enter {
            self.run_current(&ctx, cx);
        }
        if run_all {
            self.run_all(&ctx, cx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::F))) {
            self.sql = sqlutil::beautify(&self.sql, self.upper_kw);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::S))) {
            self.save_query(cx, None);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::F))) {
            self.find_open = true;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::Slash))) {
            self.toggle_comment(&ctx);
        }
        self.toolbar(ui, cx);
        egui::TopBottomPanel::bottom(egui::Id::new(("qresults", self.editor_id))).resizable(true).default_height(ui.available_height() * 0.45).min_height(80.0).show_inside(ui, |ui| self.results_ui(ui, cx));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(ui.visuals().extreme_bg_color)).show_inside(ui, |ui| self.editor(ui, cx));
        // name prompt for saving
        let mut done = None;
        if let Some(name) = &mut self.name_prompt {
            egui::Modal::new(egui::Id::new(("qname", self.editor_id))).show(&ctx, |ui| {
                ui.heading("Save query");
                ui.label("Query name");
                let r = ui.text_edit_singleline(name);
                r.request_focus();
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                        done = Some(Some(name.clone()));
                    }
                    if ui.button("Cancel").clicked() {
                        done = Some(None);
                    }
                });
            });
        }
        if let Some(d) = done {
            self.name_prompt = None;
            if let Some(n) = d {
                if !n.trim().is_empty() {
                    self.save_query(cx, Some(n.trim().to_string()));
                }
            }
        }
    }
}
