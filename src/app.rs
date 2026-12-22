//! Main window: menu, toolbar, connection tree, objects pane, tabs and dialogs.

use crate::db::Db;
use crate::model::*;
use crate::theme::{self, Icon};
use crate::worker::{self, Pending};
use eframe::egui::{self, vec2, Color32, RichText, Ui};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

// ---------------------------------------------------------------------------
// Shared types
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Loc {
    pub conn_id: String,
    pub db: String,
    pub schema: Option<String>,
}

impl Loc {
    pub fn new(conn_id: &str, db: &str, schema: Option<String>) -> Loc {
        Loc { conn_id: conn_id.to_string(), db: db.to_string(), schema }
    }
    pub fn label(&self) -> String {
        match &self.schema {
            Some(s) => format!("{}.{}", self.db, s),
            None => self.db.clone(),
        }
    }
}

pub enum Action {
    OpenData(Loc, String),
    OpenDataWhere(Loc, String, String),
    OpenDesigner(Loc, Option<String>),
    OpenQuery(String, String, String),
    OpenSavedQuery(String),
    RefreshObjects(Loc),
    RefreshConn(String),
    Toast(String, bool),
    History(HistoryEntry),
    OpenTool(Box<dyn Tool>),
    OpenTab(Box<dyn Tab>),
    OpenEr(Loc),
    OpenMonitor(String),
    OpenUsers(String),
    EditConn(Option<String>),
    SaveConfig,
    Confirm(String, String, ConfirmAction),
    Prompt(String, String, String, PromptAction),
    SelectObject(Loc, String, ObjKind),
}

pub enum ConfirmAction {
    Sql(Loc, Vec<String>),
    DeleteConn(String),
}

#[derive(Clone)]
pub enum PromptAction {
    NewDatabase(String),
    RenameTable(Loc, String),
    DuplicateTable(Loc, String, bool),
    NewSchema(String, String),
    RenameConn(String),
}

pub trait Tab {
    fn title(&self) -> String;
    fn icon(&self) -> Icon;
    fn conn_id(&self) -> Option<String> {
        None
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx);
    fn dirty(&self) -> bool {
        false
    }
    fn key(&self) -> Option<String> {
        None
    }
    fn tooltip(&self) -> String {
        self.title()
    }
}

pub trait Tool {
    fn title(&self) -> String;
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx);
    fn size(&self) -> [f32; 2] {
        [760.0, 540.0]
    }
    /// Return false to close the window.
    fn keep_open(&self) -> bool {
        true
    }
    /// Wrap the tool in a scroll area (tools that use side panels opt out).
    fn scroll(&self) -> bool {
        true
    }
}

/// Context handed to tabs and tools.
pub struct Cx<'a> {
    pub cfg: &'a mut AppConfig,
    pub actions: &'a mut Vec<Action>,
    pub sessions: &'a mut HashMap<(String, String), Db>,
    pub dbs: &'a HashMap<String, Vec<String>>,
    pub egui: egui::Context,
}

impl<'a> Cx<'a> {
    /// Shared metadata session for a connection/database (cheap clone).
    pub fn db(&mut self, conn_id: &str, db: &str) -> Option<Db> {
        let cfg = self.cfg.conn(conn_id)?.clone();
        Some(self.sessions.entry((conn_id.to_string(), db.to_string())).or_insert_with(|| Db::new(&cfg, db)).clone())
    }
    pub fn conn(&self, id: &str) -> Option<&ConnConfig> {
        self.cfg.conn(id)
    }
    pub fn toast(&mut self, msg: impl Into<String>, err: bool) {
        self.actions.push(Action::Toast(msg.into(), err));
    }
    pub fn databases(&self, conn_id: &str) -> Vec<String> {
        self.dbs.get(conn_id).cloned().unwrap_or_default()
    }
}

// ---------------------------------------------------------------------------
// App state
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ConnState {
    version: String,
    error: Option<String>,
    open: bool,
}

#[derive(Clone, PartialEq)]
enum Sel {
    None,
    Conn(String),
    Db(Loc),
    Cat(Loc, ObjKind),
    Obj(Loc, String, ObjKind),
    Query(String),
}

pub struct App {
    pub cfg: AppConfig,
    sessions: HashMap<(String, String), Db>,
    conns: HashMap<String, ConnState>,
    dbs: HashMap<String, Vec<String>>,
    schemas: HashMap<(String, String), Vec<String>>,
    objects: HashMap<Loc, Vec<ObjInfo>>,
    conn_load: HashMap<String, Pending<(String, Vec<String>)>>,
    schema_load: HashMap<(String, String), Pending<Vec<String>>>,
    obj_load: HashMap<Loc, Pending<Vec<ObjInfo>>>,
    obj_err: HashMap<Loc, String>,
    sel: Sel,
    obj_loc: Option<Loc>,
    obj_kind: ObjKind,
    obj_filter: String,
    obj_sel: Option<String>,
    tree_filter: String,
    tabs: Vec<Box<dyn Tab>>,
    active: usize,
    tools: Vec<(u64, Box<dyn Tool>, bool)>,
    next_tool_id: u64,
    actions: Vec<Action>,
    toasts: Vec<(String, bool, Instant)>,
    confirm: Option<(String, String, ConfirmAction)>,
    prompt: Option<(String, String, String, PromptAction)>,
    confirm_close: Option<usize>,
    ddl: Option<(Loc, String, ObjKind, Option<Pending<String>>, String)>,
    info_tab: u8,
    style_applied: Option<(bool, f32)>,
    auto: crate::tools::automation::Runner,
    expand_req: HashSet<String>,
    pub show_about: bool,
    run_busy: HashMap<String, Pending<String>>,
    update_state: crate::about::UpdateState,
    update_job: Option<Pending<crate::about::UpdateInfo>>,
    update_silent: bool,
    startup_checked: bool,
    update_available: Option<crate::about::UpdateInfo>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> App {
        theme::setup_fonts(&cc.egui_ctx);
        let cfg = AppConfig::load();
        App {
            cfg,
            sessions: HashMap::new(),
            conns: HashMap::new(),
            dbs: HashMap::new(),
            schemas: HashMap::new(),
            objects: HashMap::new(),
            conn_load: HashMap::new(),
            schema_load: HashMap::new(),
            obj_load: HashMap::new(),
            obj_err: HashMap::new(),
            sel: Sel::None,
            obj_loc: None,
            obj_kind: ObjKind::Table,
            obj_filter: String::new(),
            obj_sel: None,
            tree_filter: String::new(),
            tabs: Vec::new(),
            active: 0,
            tools: Vec::new(),
            next_tool_id: 1,
            actions: Vec::new(),
            toasts: Vec::new(),
            confirm: None,
            prompt: None,
            confirm_close: None,
            ddl: None,
            info_tab: 0,
            style_applied: None,
            auto: Default::default(),
            expand_req: HashSet::new(),
            show_about: false,
            run_busy: HashMap::new(),
            update_state: crate::about::UpdateState::Idle,
            update_job: None,
            update_silent: false,
            startup_checked: false,
            update_available: None,
        }
    }

    fn check_updates(&mut self, ctx: &egui::Context, silent: bool) {
        if self.update_job.is_some() {
            return;
        }
        self.update_silent = silent;
        self.update_state = crate::about::UpdateState::Checking;
        self.update_job = Some(worker::spawn(ctx, crate::about::check_latest));
    }

    fn poll_updates(&mut self) {
        if let Some(r) = worker::take(&mut self.update_job) {
            match r {
                Ok(info) => {
                    if info.newer {
                        self.update_available = Some(info.clone());
                        if self.update_silent {
                            self.toasts.push((format!("DBForge {} is available! Open Help → Check for updates.", info.latest), false, Instant::now()));
                        }
                    }
                    self.update_state = crate::about::UpdateState::Done(info);
                }
                Err(e) => {
                    // stay quiet on startup failures (offline, no releases yet)
                    self.update_state = if self.update_silent { crate::about::UpdateState::Idle } else { crate::about::UpdateState::Error(e) };
                }
            }
        }
    }

    fn session(&mut self, conn_id: &str, db: &str) -> Option<Db> {
        let cfg = self.cfg.conn(conn_id)?.clone();
        Some(self.sessions.entry((conn_id.to_string(), db.to_string())).or_insert_with(|| Db::new(&cfg, db)).clone())
    }

    fn root_db_name(&self, conn_id: &str) -> String {
        match self.cfg.conn(conn_id) {
            Some(c) if c.kind == DbKind::Sqlite => "main".into(),
            Some(c) if c.kind == DbKind::Postgres => String::new(),
            _ => String::new(),
        }
    }

    fn connect(&mut self, ctx: &egui::Context, conn_id: &str) {
        if self.conn_load.contains_key(conn_id) {
            return;
        }
        let root = self.root_db_name(conn_id);
        let Some(db) = self.session(conn_id, &root) else { return };
        let p = worker::spawn(ctx, move || {
            let v = db.ping()?;
            let dbs = db.list_databases()?;
            Ok((v, dbs))
        });
        self.conn_load.insert(conn_id.to_string(), p);
    }

    fn disconnect(&mut self, conn_id: &str) {
        self.sessions.retain(|(c, _), db| {
            if c == conn_id {
                db.close();
                false
            } else {
                true
            }
        });
        self.conns.remove(conn_id);
        self.dbs.remove(conn_id);
        self.schemas.retain(|(c, _), _| c != conn_id);
        self.objects.retain(|l, _| l.conn_id != conn_id);
    }

    fn load_schemas(&mut self, ctx: &egui::Context, conn_id: &str, db: &str) {
        let key = (conn_id.to_string(), db.to_string());
        if self.schema_load.contains_key(&key) {
            return;
        }
        let Some(s) = self.session(conn_id, db) else { return };
        self.schema_load.insert(key, worker::spawn(ctx, move || s.list_schemas()));
    }

    fn load_objects(&mut self, ctx: &egui::Context, loc: &Loc) {
        if self.obj_load.contains_key(loc) {
            return;
        }
        let Some(s) = self.session(&loc.conn_id, &loc.db) else { return };
        let schema = loc.schema.clone();
        self.obj_err.remove(loc);
        self.obj_load.insert(loc.clone(), worker::spawn(ctx, move || s.list_objects(schema.as_deref())));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let keys: Vec<String> = self.conn_load.keys().cloned().collect();
        for k in keys {
            if let Some(r) = self.conn_load.get_mut(&k).and_then(|p| p.poll()) {
                self.conn_load.remove(&k);
                let st = self.conns.entry(k.clone()).or_default();
                match r {
                    Ok((v, dbs)) => {
                        st.version = v;
                        st.error = None;
                        st.open = true;
                        self.dbs.insert(k.clone(), dbs);
                    }
                    Err(e) => {
                        st.error = Some(e.clone());
                        st.open = false;
                        let name = self.cfg.conn(&k).map(|c| c.name.clone()).unwrap_or_default();
                        self.toasts.push((format!("{}: {}", name, e), true, Instant::now()));
                    }
                }
            }
        }
        let keys: Vec<(String, String)> = self.schema_load.keys().cloned().collect();
        for k in keys {
            if let Some(r) = self.schema_load.get_mut(&k).and_then(|p| p.poll()) {
                self.schema_load.remove(&k);
                match r {
                    Ok(v) => {
                        self.schemas.insert(k, v);
                    }
                    Err(e) => self.toasts.push((e, true, Instant::now())),
                }
            }
        }
        let keys: Vec<Loc> = self.obj_load.keys().cloned().collect();
        for k in keys {
            if let Some(r) = self.obj_load.get_mut(&k).and_then(|p| p.poll()) {
                self.obj_load.remove(&k);
                match r {
                    Ok(v) => {
                        self.objects.insert(k, v);
                    }
                    Err(e) => {
                        self.obj_err.insert(k, e.clone());
                        self.toasts.push((e, true, Instant::now()));
                    }
                }
            }
        }
        let keys: Vec<String> = self.run_busy.keys().cloned().collect();
        for k in keys {
            if let Some(r) = self.run_busy.get_mut(&k).and_then(|p| p.poll()) {
                self.run_busy.remove(&k);
                match r {
                    Ok(m) => self.toasts.push((m, false, Instant::now())),
                    Err(e) => self.toasts.push((e, true, Instant::now())),
                }
            }
        }
        if let Some((_, _, _, p, text)) = &mut self.ddl {
            if let Some(pp) = p {
                if let Some(r) = pp.poll() {
                    *text = r.unwrap_or_else(|e| format!("-- {}", e));
                    *p = None;
                }
            }
        }
        let _ = ctx;
    }

    fn open_tab(&mut self, t: Box<dyn Tab>) {
        if let Some(k) = t.key() {
            if let Some(i) = self.tabs.iter().position(|x| x.key().as_deref() == Some(k.as_str())) {
                self.active = i + 1;
                return;
            }
        }
        self.tabs.push(t);
        self.active = self.tabs.len();
    }

    fn open_tool(&mut self, t: Box<dyn Tool>) {
        self.tools.push((self.next_tool_id, t, true));
        self.next_tool_id += 1;
    }

    fn process_actions(&mut self, ctx: &egui::Context) {
        let actions = std::mem::take(&mut self.actions);
        for a in actions {
            match a {
                Action::OpenData(loc, table) => {
                    if let Some(db) = self.session(&loc.conn_id, &loc.db) {
                        let t = crate::tab_data::DataTab::new(db.fork(&loc.db), loc, table, self.cfg.page_size);
                        self.open_tab(Box::new(t));
                    }
                }
                Action::OpenDataWhere(loc, table, filter) => {
                    if let Some(db) = self.session(&loc.conn_id, &loc.db) {
                        let mut t = crate::tab_data::DataTab::new(db.fork(&loc.db), loc, table, self.cfg.page_size);
                        t.set_filter(filter);
                        self.open_tab(Box::new(t));
                    }
                }
                Action::OpenDesigner(loc, table) => {
                    if let Some(db) = self.session(&loc.conn_id, &loc.db) {
                        let t = crate::tab_designer::DesignerTab::new(db, loc, table);
                        self.open_tab(Box::new(t));
                    }
                }
                Action::OpenQuery(conn_id, db, sql) => {
                    if let Some(c) = self.cfg.conn(&conn_id).cloned() {
                        let t = crate::tab_query::QueryTab::new(&c, &db, sql, None);
                        self.open_tab(Box::new(t));
                    }
                }
                Action::OpenSavedQuery(id) => {
                    if let Some(q) = self.cfg.saved_queries.iter().find(|q| q.id == id).cloned() {
                        if let Some(c) = self.cfg.conn(&q.conn_id).cloned() {
                            let t = crate::tab_query::QueryTab::new(&c, &q.db, q.sql.clone(), Some((q.id.clone(), q.name.clone())));
                            self.open_tab(Box::new(t));
                        }
                    }
                }
                Action::RefreshObjects(loc) => {
                    self.objects.remove(&loc);
                    self.load_objects(ctx, &loc);
                }
                Action::RefreshConn(id) => {
                    self.dbs.remove(&id);
                    self.schemas.retain(|(c, _), _| *c != id);
                    self.objects.retain(|l, _| l.conn_id != id);
                    self.connect(ctx, &id);
                }
                Action::Toast(m, e) => self.toasts.push((m, e, Instant::now())),
                Action::History(h) => {
                    self.cfg.history.push(h);
                    if self.cfg.history.len() > 2000 {
                        self.cfg.history.remove(0);
                    }
                }
                Action::OpenTool(t) => self.open_tool(t),
                Action::OpenTab(t) => self.open_tab(t),
                Action::OpenEr(loc) => {
                    if let Some(db) = self.session(&loc.conn_id, &loc.db) {
                        self.open_tab(Box::new(crate::tools::er::ErTab::new(db, loc)));
                    }
                }
                Action::OpenMonitor(id) => {
                    let root = self.root_db_name(&id);
                    if let Some(db) = self.session(&id, &root) {
                        self.open_tab(Box::new(crate::tools::monitor::MonitorTab::new(db.fork(&root))));
                    }
                }
                Action::OpenUsers(id) => {
                    let root = self.root_db_name(&id);
                    if let Some(db) = self.session(&id, &root) {
                        self.open_tab(Box::new(crate::tools::users::UsersTab::new(db.fork(&root))));
                    }
                }
                Action::EditConn(id) => {
                    let c = id.and_then(|i| self.cfg.conn(&i).cloned());
                    self.open_tool(Box::new(crate::conn_dialog::ConnDialog::new(c)));
                }
                Action::SaveConfig => self.cfg.save(),
                Action::Confirm(t, m, a) => self.confirm = Some((t, m, a)),
                Action::Prompt(t, l, v, a) => self.prompt = Some((t, l, v, a)),
                Action::SelectObject(loc, name, kind) => {
                    self.sel = Sel::Obj(loc.clone(), name.clone(), kind);
                    self.obj_sel = Some(name.clone());
                    self.request_ddl(ctx, &loc, &name, kind);
                }
            }
        }
    }

    fn request_ddl(&mut self, ctx: &egui::Context, loc: &Loc, name: &str, kind: ObjKind) {
        if let Some((l, n, k, _, _)) = &self.ddl {
            if l == loc && n == name && *k == kind {
                return;
            }
        }
        let Some(db) = self.session(&loc.conn_id, &loc.db) else { return };
        let schema = loc.schema.clone();
        let nm = name.to_string();
        let extra = self.objects.get(loc).and_then(|v| v.iter().find(|o| o.name == name && o.kind == kind)).map(|o| o.extra.clone()).unwrap_or_default();
        let p = worker::spawn(ctx, move || db.ddl(schema.as_deref(), &nm, kind, &extra));
        self.ddl = Some((loc.clone(), name.to_string(), kind, Some(p), "Loading…".into()));
    }

    fn run_sql_bg(&mut self, ctx: &egui::Context, loc: Loc, stmts: Vec<String>, msg: String) {
        let Some(db) = self.session(&loc.conn_id, &loc.db) else { return };
        let key = format!("{:?}{}", loc, stmts.join(";"));
        let p = worker::spawn(ctx, move || {
            for s in &stmts {
                db.exec(s)?;
            }
            Ok(msg)
        });
        self.run_busy.insert(key, p);
        // refresh after a moment
        self.actions.push(Action::RefreshObjects(loc));
    }

    // -----------------------------------------------------------------------
    // UI pieces
    // -----------------------------------------------------------------------

    fn menu_bar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        egui::menu::bar(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New Connection…").clicked() {
                    self.actions.push(Action::EditConn(None));
                    ui.close_menu();
                }
                if ui.button("New Query").clicked() {
                    self.new_query();
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("Import Connections…").clicked() {
                    if let Some(p) = crate::files::open("JSON", &["json"]) {
                        match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|s| serde_json::from_str::<Vec<ConnConfig>>(&s).map_err(|e| e.to_string())) {
                            Ok(v) => {
                                let n = v.len();
                                for mut c in v {
                                    if self.cfg.conn(&c.id).is_some() {
                                        c.id = new_id();
                                    }
                                    self.cfg.connections.push(c);
                                }
                                self.cfg.save();
                                self.toasts.push((format!("Imported {} connection(s)", n), false, Instant::now()));
                            }
                            Err(e) => self.toasts.push((e, true, Instant::now())),
                        }
                    }
                    ui.close_menu();
                }
                if ui.button("Export Connections…").clicked() {
                    if let Some(p) = crate::files::save("connections.json", "JSON", &["json"]) {
                        let s = serde_json::to_string_pretty(&self.cfg.connections).unwrap_or_default();
                        match std::fs::write(&p, s) {
                            Ok(_) => self.toasts.push((format!("Saved {}", p.display()), false, Instant::now())),
                            Err(e) => self.toasts.push((e.to_string(), true, Instant::now())),
                        }
                    }
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("Exit").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("View", |ui| {
                if ui.checkbox(&mut self.cfg.dark_mode, "Dark mode").changed() {
                    self.cfg.save();
                }
                if ui.checkbox(&mut self.cfg.show_info_panel, "Information pane").changed() {
                    self.cfg.save();
                }
                ui.horizontal(|ui| {
                    ui.label("Font size");
                    if ui.add(egui::Slider::new(&mut self.cfg.font_size, 11.0..=20.0).step_by(0.5)).changed() {
                        self.cfg.save();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Rows per page");
                    let mut ps = self.cfg.page_size as u32;
                    if ui.add(egui::DragValue::new(&mut ps).range(50..=100000).speed(50)).changed() {
                        self.cfg.page_size = ps as usize;
                        self.cfg.save();
                    }
                });
            });
            ui.menu_button("Tools", |ui| {
                let (cid, db) = self.current_conn_db();
                let item = |ui: &mut Ui, ic: Icon, label: &str| -> bool {
                    let r = theme::tool_button(ui, ic, label).clicked();
                    if r {
                        ui.close_menu();
                    }
                    r
                };
                if item(ui, Icon::Import, "Import Wizard") {
                    self.open_tool(Box::new(crate::tools::import::ImportTool::new(cid.clone(), db.clone(), None)));
                }
                if item(ui, Icon::Export, "Export Wizard") {
                    self.open_tool(Box::new(crate::tools::export::ExportTool::new(cid.clone(), db.clone(), vec![])));
                }
                if item(ui, Icon::Backup, "Backup (SQL dump)") {
                    self.open_tool(Box::new(crate::tools::backup::BackupTool::new(cid.clone(), db.clone(), false)));
                }
                if item(ui, Icon::Restore, "Restore / Execute SQL file") {
                    self.open_tool(Box::new(crate::tools::backup::BackupTool::new(cid.clone(), db.clone(), true)));
                }
                ui.separator();
                if item(ui, Icon::Transfer, "Data Transfer") {
                    self.open_tool(Box::new(crate::tools::transfer::TransferTool::new(cid.clone(), db.clone())));
                }
                if item(ui, Icon::Sync, "Structure Synchronization") {
                    self.open_tool(Box::new(crate::tools::sync::StructSyncTool::new(cid.clone(), db.clone())));
                }
                if item(ui, Icon::Sync, "Data Synchronization") {
                    self.open_tool(Box::new(crate::tools::datasync::DataSyncTool::new(cid.clone(), db.clone())));
                }
                if item(ui, Icon::Generate, "Data Generation") {
                    self.open_tool(Box::new(crate::tools::datagen::DataGenTool::new(cid.clone(), db.clone(), None)));
                }
                if item(ui, Icon::Dictionary, "Data Dictionary") {
                    self.open_tool(Box::new(crate::tools::dict::DictTool::new(cid.clone(), db.clone())));
                }
                if item(ui, Icon::Search, "Find in Database") {
                    self.open_tool(Box::new(crate::tools::search::SearchTool::new(cid.clone(), db.clone())));
                }
                ui.separator();
                if item(ui, Icon::Monitor, "Server Monitor") {
                    if let Some(c) = cid.clone() {
                        self.actions.push(Action::OpenMonitor(c));
                    }
                }
                if item(ui, Icon::User, "User Manager") {
                    if let Some(c) = cid.clone() {
                        self.actions.push(Action::OpenUsers(c));
                    }
                }
                if item(ui, Icon::Model, "ER Diagram") {
                    if let Some(l) = self.current_loc() {
                        self.actions.push(Action::OpenEr(l));
                    }
                }
                if item(ui, Icon::Automation, "Automation") {
                    self.open_tool(Box::new(crate::tools::automation::AutomationTool::default()));
                }
                ui.separator();
                if item(ui, Icon::History, "Query History") {
                    self.open_tool(Box::new(crate::tools::history::HistoryTool::default()));
                }
                if item(ui, Icon::Snippet, "Code Snippets") {
                    self.open_tool(Box::new(crate::tools::history::SnippetTool::default()));
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.button("ℹ About DBForge").clicked() {
                    self.show_about = true;
                    ui.close_menu();
                }
                if ui.button("🔄 Check for updates").clicked() {
                    self.show_about = true;
                    self.check_updates(ctx, false);
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("🌐 GitHub repository").clicked() {
                    crate::about::open_url(crate::about::REPO);
                    ui.close_menu();
                }
                if ui.button("🐛 Report a bug / request a feature").clicked() {
                    crate::about::open_url(crate::about::ISSUES);
                    ui.close_menu();
                }
                if ui.button(format!("💬 Discord: {}  (copy)", crate::about::DISCORD)).clicked() {
                    ui.ctx().copy_text(crate::about::DISCORD.to_string());
                    self.toasts.push(("Discord username copied: pathetic1337".into(), false, Instant::now()));
                    ui.close_menu();
                }
                if ui.button("💖 Donate (crypto)").clicked() {
                    crate::about::open_url(crate::about::DONATE);
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("Keyboard shortcuts").clicked() {
                    self.open_tool(Box::new(crate::tools::history::ShortcutsTool));
                    ui.close_menu();
                }
                if ui.button("Open config folder").clicked() {
                    crate::files::open_external(&config_dir().to_string_lossy());
                    ui.close_menu();
                }
            });
        });
    }

    fn current_conn_db(&self) -> (Option<String>, Option<String>) {
        match &self.sel {
            Sel::Conn(c) => (Some(c.clone()), None),
            Sel::Db(l) | Sel::Cat(l, _) | Sel::Obj(l, _, _) => (Some(l.conn_id.clone()), Some(l.db.clone())),
            _ => {
                if let Some(l) = &self.obj_loc {
                    (Some(l.conn_id.clone()), Some(l.db.clone()))
                } else {
                    (self.cfg.connections.first().map(|c| c.id.clone()), None)
                }
            }
        }
    }

    fn current_loc(&self) -> Option<Loc> {
        match &self.sel {
            Sel::Db(l) | Sel::Cat(l, _) | Sel::Obj(l, _, _) => Some(l.clone()),
            _ => self.obj_loc.clone(),
        }
    }

    fn new_query(&mut self) {
        let (cid, db) = self.current_conn_db();
        if let Some(cid) = cid {
            let db = db.unwrap_or_else(|| self.root_db_name(&cid));
            self.actions.push(Action::OpenQuery(cid, db, String::new()));
        } else {
            self.toasts.push(("Create a connection first".into(), true, Instant::now()));
            self.actions.push(Action::EditConn(None));
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let r = theme::big_button(ui, Icon::Connection, "Connection");
            let popup_id = ui.make_persistent_id("conn_popup");
            if r.clicked() {
                ui.memory_mut(|m| m.toggle_popup(popup_id));
            }
            egui::popup::popup_below_widget(ui, popup_id, &r, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                ui.set_min_width(160.0);
                for k in DbKind::ALL {
                    if theme::tool_button(ui, Icon::Database(theme::rgb(k.color())), k.label()).clicked() {
                        let c = ConnConfig { kind: k, port: k.default_port(), user: if k == DbKind::Postgres { "postgres".into() } else { "root".into() }, ..Default::default() };
                        self.open_tool(Box::new(crate::conn_dialog::ConnDialog::new_kind(c)));
                    }
                }
            });
            if theme::big_button(ui, Icon::Query, "New Query").clicked() {
                self.new_query();
            }
            theme::separator_v(ui);
            let loc = self.current_loc();
            let mut cat = |ui: &mut Ui, ic: Icon, label: &str, kind: ObjKind| {
                if theme::big_button(ui, ic, label).clicked() {
                    if let Some(l) = &loc {
                        self.sel = Sel::Cat(l.clone(), kind);
                        self.obj_loc = Some(l.clone());
                        self.obj_kind = kind;
                        self.active = 0;
                    }
                }
            };
            cat(ui, Icon::Table, "Table", ObjKind::Table);
            cat(ui, Icon::View, "View", ObjKind::View);
            cat(ui, Icon::Function, "Function", ObjKind::Function);
            cat(ui, Icon::Trigger, "Trigger", ObjKind::Trigger);
            if theme::big_button(ui, Icon::User, "User").clicked() {
                if let (Some(c), _) = self.current_conn_db() {
                    self.actions.push(Action::OpenUsers(c));
                }
            }
            theme::separator_v(ui);
            let (cid, db) = self.current_conn_db();
            if theme::big_button(ui, Icon::Backup, "Backup").clicked() {
                self.open_tool(Box::new(crate::tools::backup::BackupTool::new(cid.clone(), db.clone(), false)));
            }
            if theme::big_button(ui, Icon::Automation, "Automation").clicked() {
                self.open_tool(Box::new(crate::tools::automation::AutomationTool::default()));
            }
            if theme::big_button(ui, Icon::Model, "Model").clicked() {
                if let Some(l) = self.current_loc() {
                    self.actions.push(Action::OpenEr(l));
                } else {
                    self.toasts.push(("Select a database first".into(), true, Instant::now()));
                }
            }
            if theme::big_button(ui, Icon::Transfer, "Transfer").clicked() {
                self.open_tool(Box::new(crate::tools::transfer::TransferTool::new(cid.clone(), db.clone())));
            }
            if theme::big_button(ui, Icon::Sync, "Sync").clicked() {
                self.open_tool(Box::new(crate::tools::sync::StructSyncTool::new(cid.clone(), db.clone())));
            }
            if theme::big_button(ui, Icon::Monitor, "Monitor").clicked() {
                if let Some(c) = cid.clone() {
                    self.actions.push(Action::OpenMonitor(c));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::big_button(ui, Icon::Theme, if self.cfg.dark_mode { "Light" } else { "Dark" }).clicked() {
                    self.cfg.dark_mode = !self.cfg.dark_mode;
                    self.cfg.save();
                }
                if theme::big_button(ui, Icon::Heart, "Support").on_hover_text("Donate, Discord help, GitHub and updates").clicked() {
                    self.show_about = true;
                }
            });
        });
    }

    fn tree(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.tree_filter).hint_text("🔍 Search objects").desired_width(ui.available_width()));
        });
        ui.add_space(2.0);
        let filter = self.tree_filter.to_lowercase();
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.spacing_mut().indent = 14.0;
            // favorites
            if !self.cfg.favorites.is_empty() {
                let id = ui.make_persistent_id("favs");
                egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, false)
                    .show_header(ui, |ui| {
                        theme::icon_selectable(ui, Icon::Star, "Favorites", false);
                    })
                    .body(|ui| {
                        let favs = self.cfg.favorites.clone();
                        for f in favs {
                            let ic = obj_icon(f.kind);
                            let r = theme::icon_selectable(ui, ic, &format!("{}  ·  {}", f.name, f.db), false);
                            let loc = Loc::new(&f.conn_id, &f.db, f.schema.clone());
                            if r.double_clicked() {
                                self.actions.push(Action::OpenData(loc.clone(), f.name.clone()));
                            }
                            r.context_menu(|ui| {
                                if ui.button("Remove from favorites").clicked() {
                                    self.cfg.favorites.retain(|x| x != &f);
                                    self.cfg.save();
                                    ui.close_menu();
                                }
                            });
                        }
                    });
            }
            let conns = self.cfg.connections.clone();
            if conns.is_empty() {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No connections yet").color(theme::weak(ui)));
                    if ui.button("➕ New Connection").clicked() {
                        self.actions.push(Action::EditConn(None));
                    }
                });
            }
            for c in conns {
                self.tree_conn(ui, ctx, &c, &filter);
            }
        });
    }

    fn tree_conn(&mut self, ui: &mut Ui, ctx: &egui::Context, c: &ConnConfig, filter: &str) {
        let id = ui.make_persistent_id(("conn", &c.id));
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, false);
        if self.expand_req.remove(&c.id) {
            state.set_open(true);
        }
        let open = self.conns.get(&c.id).map(|s| s.open).unwrap_or(false);
        let loading = self.conn_load.contains_key(&c.id);
        let err = self.conns.get(&c.id).and_then(|s| s.error.clone());
        let was_open = state.is_open();
        let header = state.show_header(ui, |ui| {
            let ic = if open { Icon::Database(theme::rgb(c.kind.color())) } else { Icon::DatabaseClosed };
            let label = if loading { format!("{}  (connecting…)", c.name) } else { c.name.clone() };
            let r = theme::icon_selectable(ui, ic, &label, self.sel == Sel::Conn(c.id.clone()));
            if c.color != [0, 0, 0] {
                let rr = r.rect;
                ui.painter().rect_filled(egui::Rect::from_min_size(rr.min, vec2(3.0, rr.height())), 1.0, theme::rgb(c.color));
            }
            r
        });
        let (toggle, hdr, body) = header.body(|ui| {
            if let Some(e) = &err {
                ui.label(RichText::new(e).color(Color32::from_rgb(210, 70, 60)).small());
                return;
            }
            let dbs = self.dbs.get(&c.id).cloned().unwrap_or_default();
            if !open && loading {
                ui.spinner();
            }
            for d in dbs {
                self.tree_db(ui, ctx, c, &d, filter);
            }
            // saved queries without database
        });
        let _ = (toggle, body);
        let r = hdr.inner;
        let now_open = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, false).is_open();
        if (now_open && !was_open || r.double_clicked()) && !open && !loading {
            self.connect(ctx, &c.id);
            if r.double_clicked() {
                self.expand_req.insert(c.id.clone());
            }
        }
        if r.clicked() {
            self.sel = Sel::Conn(c.id.clone());
        }
        let cid = c.id.clone();
        r.on_hover_text(format!("{} {}:{}\n{}", c.kind.label(), if c.kind == DbKind::Sqlite { &c.file } else { &c.host }, c.port, self.conns.get(&c.id).map(|s| s.version.clone()).unwrap_or_default()))
            .context_menu(|ui| {
                if open {
                    if ui.button("Close Connection").clicked() {
                        self.disconnect(&cid);
                        ui.close_menu();
                    }
                } else if ui.button("Open Connection").clicked() {
                    self.connect(ctx, &cid);
                    self.expand_req.insert(cid.clone());
                    ui.close_menu();
                }
                if ui.button("Edit Connection…").clicked() {
                    self.actions.push(Action::EditConn(Some(cid.clone())));
                    ui.close_menu();
                }
                if ui.button("Duplicate Connection").clicked() {
                    let mut n = c.clone();
                    n.id = new_id();
                    n.name = format!("{} copy", c.name);
                    self.cfg.connections.push(n);
                    self.cfg.save();
                    ui.close_menu();
                }
                if ui.button("Delete Connection").clicked() {
                    self.confirm = Some(("Delete connection".into(), format!("Delete connection '{}'?", c.name), ConfirmAction::DeleteConn(cid.clone())));
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("New Query").clicked() {
                    self.actions.push(Action::OpenQuery(cid.clone(), self.root_db_name(&cid), String::new()));
                    ui.close_menu();
                }
                if c.kind != DbKind::Sqlite && ui.button("New Database…").clicked() {
                    self.prompt = Some(("New database".into(), "Database name".into(), String::new(), PromptAction::NewDatabase(cid.clone())));
                    ui.close_menu();
                }
                if ui.button("Refresh").clicked() {
                    self.actions.push(Action::RefreshConn(cid.clone()));
                    ui.close_menu();
                }
                ui.separator();
                if c.kind != DbKind::Sqlite {
                    if ui.button("Server Monitor").clicked() {
                        self.actions.push(Action::OpenMonitor(cid.clone()));
                        ui.close_menu();
                    }
                    if ui.button("User Manager").clicked() {
                        self.actions.push(Action::OpenUsers(cid.clone()));
                        ui.close_menu();
                    }
                }
                ui.menu_button("Colour tag", |ui| {
                    for (name, col) in [("None", [0, 0, 0]), ("Red", [230, 70, 60]), ("Orange", [240, 150, 40]), ("Green", [50, 170, 80]), ("Blue", [50, 120, 230]), ("Purple", [150, 90, 210])] {
                        if ui.button(name).clicked() {
                            if let Some(cc) = self.cfg.connections.iter_mut().find(|x| x.id == cid) {
                                cc.color = col;
                            }
                            self.cfg.save();
                            ui.close_menu();
                        }
                    }
                });
            });
    }

    fn tree_db(&mut self, ui: &mut Ui, ctx: &egui::Context, c: &ConnConfig, d: &str, filter: &str) {
        let id = ui.make_persistent_id(("db", &c.id, d));
        let state = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, false);
        let was_open = state.is_open();
        let base = Loc::new(&c.id, d, None);
        let is_pg = c.kind == DbKind::Postgres;
        let loaded = if is_pg { self.schemas.contains_key(&(c.id.clone(), d.to_string())) } else { self.objects.contains_key(&base) };
        let ic = if loaded { Icon::Database(theme::rgb(c.kind.color())) } else { Icon::DatabaseClosed };
        let selected = self.sel == Sel::Db(base.clone());
        let resp = state
            .show_header(ui, |ui| theme::icon_selectable(ui, ic, d, selected))
            .body(|ui| {
                if is_pg {
                    let key = (c.id.clone(), d.to_string());
                    if let Some(schemas) = self.schemas.get(&key).cloned() {
                        for s in schemas {
                            let loc = Loc::new(&c.id, d, Some(s.clone()));
                            let sid = ui.make_persistent_id(("schema", &c.id, d, &s));
                            let st = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, sid, s == "public");
                            let sw = st.is_open();
                            let sel = self.sel == Sel::Db(loc.clone());
                            let r2 = st.show_header(ui, |ui| theme::icon_selectable(ui, Icon::Schema, &s, sel)).body(|ui| self.tree_categories(ui, ctx, c, &loc, filter));
                            let hr = r2.1.inner;
                            let now = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, sid, s == "public").is_open();
                            if now && !self.objects.contains_key(&loc) && !self.obj_load.contains_key(&loc) && (now != sw || true) {
                                self.load_objects(ctx, &loc);
                            }
                            if hr.clicked() {
                                self.sel = Sel::Db(loc.clone());
                                self.obj_loc = Some(loc.clone());
                                self.active = 0;
                                if !self.objects.contains_key(&loc) {
                                    self.load_objects(ctx, &loc);
                                }
                            }
                            self.db_context(&hr, c, &loc);
                        }
                    } else {
                        ui.spinner();
                    }
                } else {
                    self.tree_categories(ui, ctx, c, &base, filter);
                }
            });
        let hr = resp.1.inner;
        let now_open = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, false).is_open();
        let open_req = (now_open && !was_open) || hr.double_clicked();
        if open_req || hr.clicked() {
            if is_pg {
                if !self.schemas.contains_key(&(c.id.clone(), d.to_string())) {
                    self.load_schemas(ctx, &c.id, d);
                }
            } else if !self.objects.contains_key(&base) {
                self.load_objects(ctx, &base);
            }
        }
        if hr.double_clicked() {
            let mut s = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, false);
            s.set_open(!was_open);
            s.store(ctx);
        }
        if hr.clicked() {
            self.sel = Sel::Db(base.clone());
            if !is_pg {
                self.obj_loc = Some(base.clone());
                self.active = 0;
            } else {
                let pl = Loc::new(&c.id, d, Some("public".into()));
                self.obj_loc = Some(pl.clone());
                if !self.objects.contains_key(&pl) {
                    self.load_objects(ctx, &pl);
                }
                self.active = 0;
            }
        }
        let ctx_loc = if is_pg { Loc::new(&c.id, d, Some("public".into())) } else { base.clone() };
        self.db_context(&hr, c, &ctx_loc);
    }

    fn db_context(&mut self, r: &egui::Response, c: &ConnConfig, loc: &Loc) {
        let cid = c.id.clone();
        r.context_menu(|ui| {
            if ui.button("New Query").clicked() {
                self.actions.push(Action::OpenQuery(cid.clone(), loc.db.clone(), String::new()));
                ui.close_menu();
            }
            if ui.button("New Table").clicked() {
                self.actions.push(Action::OpenDesigner(loc.clone(), None));
                ui.close_menu();
            }
            if c.kind == DbKind::Postgres && ui.button("New Schema…").clicked() {
                self.prompt = Some(("New schema".into(), "Schema name".into(), String::new(), PromptAction::NewSchema(cid.clone(), loc.db.clone())));
                ui.close_menu();
            }
            ui.separator();
            if ui.button("Import Wizard…").clicked() {
                self.open_tool(Box::new(crate::tools::import::ImportTool::new(Some(cid.clone()), Some(loc.db.clone()), None)));
                ui.close_menu();
            }
            if ui.button("Export Wizard…").clicked() {
                self.open_tool(Box::new(crate::tools::export::ExportTool::new(Some(cid.clone()), Some(loc.db.clone()), vec![])));
                ui.close_menu();
            }
            if ui.button("Dump SQL File / Backup…").clicked() {
                self.open_tool(Box::new(crate::tools::backup::BackupTool::new(Some(cid.clone()), Some(loc.db.clone()), false)));
                ui.close_menu();
            }
            if ui.button("Execute SQL File…").clicked() {
                self.open_tool(Box::new(crate::tools::backup::BackupTool::new(Some(cid.clone()), Some(loc.db.clone()), true)));
                ui.close_menu();
            }
            ui.separator();
            if ui.button("ER Diagram").clicked() {
                self.actions.push(Action::OpenEr(loc.clone()));
                ui.close_menu();
            }
            if ui.button("Data Dictionary…").clicked() {
                self.open_tool(Box::new(crate::tools::dict::DictTool::new(Some(cid.clone()), Some(loc.db.clone()))));
                ui.close_menu();
            }
            if ui.button("Find in Database…").clicked() {
                self.open_tool(Box::new(crate::tools::search::SearchTool::new(Some(cid.clone()), Some(loc.db.clone()))));
                ui.close_menu();
            }
            if ui.button("Data Generation…").clicked() {
                self.open_tool(Box::new(crate::tools::datagen::DataGenTool::new(Some(cid.clone()), Some(loc.db.clone()), None)));
                ui.close_menu();
            }
            ui.separator();
            if ui.button("Refresh").clicked() {
                self.actions.push(Action::RefreshObjects(loc.clone()));
                if c.kind == DbKind::Postgres {
                    self.schemas.remove(&(cid.clone(), loc.db.clone()));
                }
                ui.close_menu();
            }
            if c.kind != DbKind::Sqlite && ui.button("Drop Database…").clicked() {
                let d = c.kind.dialect();
                let root = Loc::new(&cid, &self.root_db_name(&cid), None);
                self.confirm = Some((
                    "Drop database".into(),
                    format!("Permanently DROP database '{}' and everything in it?", loc.db),
                    ConfirmAction::Sql(root, vec![format!("DROP DATABASE {}", d.q(&loc.db))]),
                ));
                ui.close_menu();
            }
        });
    }

    fn tree_categories(&mut self, ui: &mut Ui, ctx: &egui::Context, c: &ConnConfig, loc: &Loc, filter: &str) {
        let Some(objs) = self.objects.get(loc).cloned() else {
            if let Some(e) = self.obj_err.get(loc) {
                ui.label(RichText::new(e).small().color(Color32::from_rgb(210, 70, 60)));
            } else {
                ui.spinner();
            }
            return;
        };
        let kinds = [ObjKind::Table, ObjKind::View, ObjKind::Function, ObjKind::Procedure, ObjKind::Trigger, ObjKind::Event, ObjKind::Sequence];
        for kind in kinds {
            let items: Vec<&ObjInfo> = objs.iter().filter(|o| o.kind == kind && (filter.is_empty() || o.name.to_lowercase().contains(filter))).collect();
            if items.is_empty() && !matches!(kind, ObjKind::Table | ObjKind::View) {
                continue;
            }
            let id = ui.make_persistent_id(("cat", &loc.conn_id, &loc.db, &loc.schema, kind.label()));
            let default_open = !filter.is_empty() && !items.is_empty();
            let mut st = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, false);
            if default_open {
                st.set_open(true);
            }
            let sel = self.sel == Sel::Cat(loc.clone(), kind);
            let (_, hr, _) = st
                .show_header(ui, |ui| theme::icon_selectable(ui, obj_icon(kind), &format!("{} ({})", kind.plural(), items.len()), sel))
                .body(|ui| {
                    for o in &items {
                        let selected = self.sel == Sel::Obj(loc.clone(), o.name.clone(), kind);
                        let r = theme::icon_selectable(ui, obj_icon(kind), &o.name, selected);
                        if r.clicked() {
                            self.sel = Sel::Obj(loc.clone(), o.name.clone(), kind);
                            self.obj_loc = Some(loc.clone());
                            self.obj_kind = kind;
                            self.obj_sel = Some(o.name.clone());
                            self.request_ddl(ctx, loc, &o.name, kind);
                        }
                        if r.double_clicked() {
                            match kind {
                                ObjKind::Table | ObjKind::View => self.actions.push(Action::OpenData(loc.clone(), o.name.clone())),
                                _ => self.open_routine(ctx, loc, o),
                            }
                        }
                        let ob = (*o).clone();
                        r.context_menu(|ui| self.object_menu(ui, c, loc, &ob));
                    }
                });
            if hr.inner.clicked() {
                self.sel = Sel::Cat(loc.clone(), kind);
                self.obj_loc = Some(loc.clone());
                self.obj_kind = kind;
                self.active = 0;
            }
            if kind == ObjKind::Table {
                let l2 = loc.clone();
                hr.inner.context_menu(|ui| {
                    if ui.button("New Table").clicked() {
                        self.actions.push(Action::OpenDesigner(l2.clone(), None));
                        ui.close_menu();
                    }
                    if ui.button("Import Wizard…").clicked() {
                        self.open_tool(Box::new(crate::tools::import::ImportTool::new(Some(l2.conn_id.clone()), Some(l2.db.clone()), None)));
                        ui.close_menu();
                    }
                    if ui.button("Refresh").clicked() {
                        self.actions.push(Action::RefreshObjects(l2.clone()));
                        ui.close_menu();
                    }
                });
            }
        }
        // saved queries for this database
        let qs: Vec<SavedQuery> = self.cfg.saved_queries.iter().filter(|q| q.conn_id == c.id && q.db == loc.db).cloned().collect();
        if !qs.is_empty() && loc.schema.as_deref().map(|s| s == "public").unwrap_or(true) {
            let id = ui.make_persistent_id(("queries", &loc.conn_id, &loc.db));
            egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, false)
                .show_header(ui, |ui| theme::icon_selectable(ui, Icon::Query, &format!("Queries ({})", qs.len()), false))
                .body(|ui| {
                    for q in qs {
                        let r = theme::icon_selectable(ui, Icon::Query, &q.name, self.sel == Sel::Query(q.id.clone()));
                        if r.clicked() {
                            self.sel = Sel::Query(q.id.clone());
                        }
                        if r.double_clicked() {
                            self.actions.push(Action::OpenSavedQuery(q.id.clone()));
                        }
                        r.context_menu(|ui| {
                            if ui.button("Open").clicked() {
                                self.actions.push(Action::OpenSavedQuery(q.id.clone()));
                                ui.close_menu();
                            }
                            if ui.button("Delete").clicked() {
                                self.cfg.saved_queries.retain(|x| x.id != q.id);
                                self.cfg.save();
                                ui.close_menu();
                            }
                        });
                    }
                });
        }
    }

    fn open_routine(&mut self, ctx: &egui::Context, loc: &Loc, o: &ObjInfo) {
        // open the DDL in a query editor so it can be edited & re-run
        let Some(db) = self.session(&loc.conn_id, &loc.db) else { return };
        let schema = loc.schema.clone();
        let (name, kind, extra) = (o.name.clone(), o.kind, o.extra.clone());
        let conn = loc.conn_id.clone();
        let dbn = loc.db.clone();
        let d = db.dialect();
        match db.ddl(schema.as_deref(), &name, kind, &extra) {
            Ok(mut sql) => {
                if d == crate::model::Dialect::MySql && matches!(kind, ObjKind::Function | ObjKind::Procedure | ObjKind::Trigger | ObjKind::Event) {
                    let tref = TableRef::new(db.default_schema(schema.as_deref()), &name);
                    sql = format!("DROP {} IF EXISTS {};\nDELIMITER $$\n{}$$\nDELIMITER ;\n", kind.label().to_uppercase(), tref.sql(d), sql);
                }
                self.actions.push(Action::OpenQuery(conn, dbn, sql));
            }
            Err(e) => self.toasts.push((e, true, Instant::now())),
        }
        let _ = ctx;
    }

    fn object_menu(&mut self, ui: &mut Ui, c: &ConnConfig, loc: &Loc, o: &ObjInfo) {
        let d = c.kind.dialect();
        let schema = match c.kind {
            DbKind::MySql | DbKind::MariaDb => Some(loc.db.clone()),
            DbKind::Postgres => loc.schema.clone(),
            DbKind::Sqlite => None,
        };
        let tref = TableRef::new(schema, &o.name);
        match o.kind {
            ObjKind::Table | ObjKind::View => {
                if ui.button(if o.kind == ObjKind::Table { "Open Table" } else { "Open View" }).clicked() {
                    self.actions.push(Action::OpenData(loc.clone(), o.name.clone()));
                    ui.close_menu();
                }
                if o.kind == ObjKind::Table && ui.button("Design Table").clicked() {
                    self.actions.push(Action::OpenDesigner(loc.clone(), Some(o.name.clone())));
                    ui.close_menu();
                }
                if o.kind == ObjKind::View && ui.button("Edit View SQL").clicked() {
                    let ctx = ui.ctx().clone();
                    self.open_routine(&ctx, loc, o);
                    ui.close_menu();
                }
                if ui.button("New Table").clicked() {
                    self.actions.push(Action::OpenDesigner(loc.clone(), None));
                    ui.close_menu();
                }
                if ui.button("Query this table").clicked() {
                    self.actions.push(Action::OpenQuery(loc.conn_id.clone(), loc.db.clone(), format!("SELECT *\nFROM {}\nLIMIT 100;", tref.sql(d))));
                    ui.close_menu();
                }
                ui.separator();
                if o.kind == ObjKind::Table {
                    if ui.button("Empty Table (DELETE)").clicked() {
                        self.confirm = Some(("Empty table".into(), format!("Delete ALL rows from '{}'?", o.name), ConfirmAction::Sql(loc.clone(), vec![format!("DELETE FROM {}", tref.sql(d))])));
                        ui.close_menu();
                    }
                    if d != crate::model::Dialect::Sqlite && ui.button("Truncate Table").clicked() {
                        self.confirm = Some(("Truncate table".into(), format!("TRUNCATE '{}'? This cannot be undone.", o.name), ConfirmAction::Sql(loc.clone(), vec![format!("TRUNCATE TABLE {}", tref.sql(d))])));
                        ui.close_menu();
                    }
                }
                if ui.button(format!("Drop {}", o.kind.label())).clicked() {
                    self.confirm = Some((
                        format!("Drop {}", o.kind.label().to_lowercase()),
                        format!("Permanently DROP {} '{}'?", o.kind.label().to_lowercase(), o.name),
                        ConfirmAction::Sql(loc.clone(), vec![format!("DROP {} {}", if o.kind == ObjKind::View { "VIEW" } else { "TABLE" }, tref.sql(d))]),
                    ));
                    ui.close_menu();
                }
                if o.kind == ObjKind::Table {
                    if ui.button("Rename…").clicked() {
                        self.prompt = Some(("Rename table".into(), "New name".into(), o.name.clone(), PromptAction::RenameTable(loc.clone(), o.name.clone())));
                        ui.close_menu();
                    }
                    ui.menu_button("Duplicate Table", |ui| {
                        if ui.button("Structure + Data").clicked() {
                            self.prompt = Some(("Duplicate table".into(), "New table name".into(), format!("{}_copy", o.name), PromptAction::DuplicateTable(loc.clone(), o.name.clone(), true)));
                            ui.close_menu();
                        }
                        if ui.button("Structure only").clicked() {
                            self.prompt = Some(("Duplicate table".into(), "New table name".into(), format!("{}_copy", o.name), PromptAction::DuplicateTable(loc.clone(), o.name.clone(), false)));
                            ui.close_menu();
                        }
                    });
                }
                ui.separator();
                if ui.button("Import Wizard…").clicked() {
                    self.open_tool(Box::new(crate::tools::import::ImportTool::new(Some(loc.conn_id.clone()), Some(loc.db.clone()), Some((loc.schema.clone(), o.name.clone())))));
                    ui.close_menu();
                }
                if ui.button("Export Wizard…").clicked() {
                    self.open_tool(Box::new(crate::tools::export::ExportTool::new(Some(loc.conn_id.clone()), Some(loc.db.clone()), vec![(loc.schema.clone(), o.name.clone())])));
                    ui.close_menu();
                }
                if o.kind == ObjKind::Table && ui.button("Generate Data…").clicked() {
                    self.open_tool(Box::new(crate::tools::datagen::DataGenTool::new(Some(loc.conn_id.clone()), Some(loc.db.clone()), Some((loc.schema.clone(), o.name.clone())))));
                    ui.close_menu();
                }
                if ui.button("Dump SQL (structure + data)…").clicked() {
                    let mut t = crate::tools::backup::BackupTool::new(Some(loc.conn_id.clone()), Some(loc.db.clone()), false);
                    t.only_tables = Some(vec![o.name.clone()]);
                    t.schema = loc.schema.clone();
                    self.open_tool(Box::new(t));
                    ui.close_menu();
                }
                ui.separator();
            }
            _ => {
                if ui.button("Edit / Open SQL").clicked() {
                    let ctx = ui.ctx().clone();
                    self.open_routine(&ctx, loc, o);
                    ui.close_menu();
                }
                let drop_sql = match (d, o.kind) {
                    (crate::model::Dialect::Postgres, ObjKind::Function | ObjKind::Procedure) => format!("DROP {} {}({})", o.kind.label().to_uppercase(), tref.sql(d), o.extra),
                    (crate::model::Dialect::Postgres, ObjKind::Trigger) => format!("DROP TRIGGER {} ON {}", d.q(&o.name), TableRef::new(loc.schema.clone(), &o.extra).sql(d)),
                    _ => format!("DROP {} {}", o.kind.label().to_uppercase(), tref.sql(d)),
                };
                if ui.button(format!("Drop {}", o.kind.label())).clicked() {
                    self.confirm = Some((format!("Drop {}", o.kind.label().to_lowercase()), format!("{}?", drop_sql), ConfirmAction::Sql(loc.clone(), vec![drop_sql.clone()])));
                    ui.close_menu();
                }
                ui.separator();
            }
        }
        let fav = Favorite { conn_id: loc.conn_id.clone(), db: loc.db.clone(), schema: loc.schema.clone(), name: o.name.clone(), kind: o.kind };
        let is_fav = self.cfg.favorites.contains(&fav);
        if ui.button(if is_fav { "★ Remove from favorites" } else { "☆ Add to favorites" }).clicked() {
            if is_fav {
                self.cfg.favorites.retain(|x| x != &fav);
            } else {
                self.cfg.favorites.push(fav);
            }
            self.cfg.save();
            ui.close_menu();
        }
        if ui.button("Copy name").clicked() {
            ui.ctx().copy_text(o.name.clone());
            ui.close_menu();
        }
        if ui.button("Refresh").clicked() {
            self.actions.push(Action::RefreshObjects(loc.clone()));
            ui.close_menu();
        }
    }

    fn objects_pane(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let Some(loc) = self.obj_loc.clone() else {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                ui.heading("DBForge");
                ui.label(RichText::new("Free database management for MySQL, MariaDB, PostgreSQL and SQLite").color(theme::weak(ui)));
                ui.add_space(16.0);
                if ui.add(egui::Button::new(RichText::new("➕  New Connection").size(15.0)).min_size(vec2(200.0, 34.0))).clicked() {
                    self.actions.push(Action::EditConn(None));
                }
                ui.add_space(8.0);
                ui.label(RichText::new("Open a connection in the left pane, then pick a database to see its objects here.").color(theme::weak(ui)));
            });
            return;
        };
        let Some(c) = self.cfg.conn(&loc.conn_id).cloned() else {
            self.obj_loc = None;
            return;
        };
        if !self.objects.contains_key(&loc) && !self.obj_load.contains_key(&loc) && !self.obj_err.contains_key(&loc) {
            self.load_objects(ctx, &loc);
        }
        let kind = self.obj_kind;
        // toolbar
        egui::Frame::new().fill(theme::toolbar_bg(ui)).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let sel = self.obj_sel.clone();
                let has = sel.is_some();
                match kind {
                    ObjKind::Table | ObjKind::View => {
                        if theme::tool_button_enabled(ui, Icon::Open, if kind == ObjKind::Table { "Open Table" } else { "Open View" }, has).clicked() {
                            self.actions.push(Action::OpenData(loc.clone(), sel.clone().unwrap()));
                        }
                        if kind == ObjKind::Table {
                            if theme::tool_button_enabled(ui, Icon::Design, "Design Table", has).clicked() {
                                self.actions.push(Action::OpenDesigner(loc.clone(), sel.clone()));
                            }
                            if theme::tool_button(ui, Icon::Add, "New Table").clicked() {
                                self.actions.push(Action::OpenDesigner(loc.clone(), None));
                            }
                        }
                        if theme::tool_button_enabled(ui, Icon::Close, "Delete", has).clicked() {
                            let d = c.kind.dialect();
                            let tref = TableRef::new(if c.kind.dialect() == crate::model::Dialect::MySql { Some(loc.db.clone()) } else { loc.schema.clone() }, sel.clone().unwrap());
                            self.confirm = Some((
                                "Drop".into(),
                                format!("Permanently DROP '{}'?", tref.name),
                                ConfirmAction::Sql(loc.clone(), vec![format!("DROP {} {}", if kind == ObjKind::View { "VIEW" } else { "TABLE" }, tref.sql(d))]),
                            ));
                        }
                        theme::separator_v(ui);
                        if theme::tool_button(ui, Icon::Import, "Import Wizard").clicked() {
                            self.open_tool(Box::new(crate::tools::import::ImportTool::new(Some(loc.conn_id.clone()), Some(loc.db.clone()), sel.clone().map(|s| (loc.schema.clone(), s)))));
                        }
                        if theme::tool_button(ui, Icon::Export, "Export Wizard").clicked() {
                            self.open_tool(Box::new(crate::tools::export::ExportTool::new(
                                Some(loc.conn_id.clone()),
                                Some(loc.db.clone()),
                                sel.clone().map(|s| vec![(loc.schema.clone(), s)]).unwrap_or_default(),
                            )));
                        }
                    }
                    _ => {
                        if theme::tool_button_enabled(ui, Icon::Design, "Edit SQL", has).clicked() {
                            if let Some(o) = self.objects.get(&loc).and_then(|v| v.iter().find(|o| Some(&o.name) == sel.as_ref() && o.kind == kind)).cloned() {
                                self.open_routine(ctx, &loc, &o);
                            }
                        }
                        if theme::tool_button(ui, Icon::Add, &format!("New {}", kind.label())).clicked() {
                            let tpl = crate::tools::templates::new_object(c.kind.dialect(), kind);
                            self.actions.push(Action::OpenQuery(loc.conn_id.clone(), loc.db.clone(), tpl));
                        }
                    }
                }
                if theme::tool_button(ui, Icon::Refresh, "").on_hover_text("Refresh").clicked() {
                    self.actions.push(Action::RefreshObjects(loc.clone()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.obj_filter).hint_text("🔍 Filter").desired_width(150.0));
                });
            });
        });
        // kind tabs
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} › {}", c.name, loc.label())).color(theme::weak(ui)));
            theme::separator_v(ui);
            for k in [ObjKind::Table, ObjKind::View, ObjKind::Function, ObjKind::Procedure, ObjKind::Trigger, ObjKind::Event, ObjKind::Sequence] {
                let cnt = self.objects.get(&loc).map(|v| v.iter().filter(|o| o.kind == k).count()).unwrap_or(0);
                if cnt == 0 && !matches!(k, ObjKind::Table | ObjKind::View) {
                    continue;
                }
                if ui.selectable_label(kind == k, format!("{} {}", k.plural(), cnt)).clicked() {
                    self.obj_kind = k;
                    self.obj_sel = None;
                }
            }
        });
        ui.separator();
        let Some(objs) = self.objects.get(&loc).cloned() else {
            if let Some(e) = self.obj_err.get(&loc) {
                ui.colored_label(Color32::from_rgb(210, 70, 60), e);
            } else {
                ui.spinner();
            }
            return;
        };
        let f = self.obj_filter.to_lowercase();
        let list: Vec<ObjInfo> = objs.into_iter().filter(|o| o.kind == kind && (f.is_empty() || o.name.to_lowercase().contains(&f))).collect();
        let is_table = matches!(kind, ObjKind::Table | ObjKind::View);
        use egui_extras::{Column, TableBuilder};
        let mut tb = TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::initial(240.0).at_least(120.0).clip(true));
        let headers: Vec<&str> = if is_table {
            tb = tb.column(Column::initial(90.0)).column(Column::initial(90.0)).column(Column::initial(90.0)).column(Column::initial(150.0)).column(Column::remainder().clip(true));
            vec!["Name", "Rows", "Size", "Engine", "Modified", "Comment"]
        } else {
            tb = tb.column(Column::initial(160.0)).column(Column::remainder().clip(true));
            vec!["Name", "Info", "Comment"]
        };
        let mut clicked: Option<(String, bool)> = None;
        let mut ctx_menu_obj: Option<(ObjInfo, egui::Response)> = None;
        tb.header(24.0, |mut h| {
            for t in &headers {
                h.col(|ui| {
                    ui.strong(*t);
                });
            }
        })
        .body(|body| {
            body.rows(24.0, list.len(), |mut row| {
                let o = &list[row.index()];
                row.set_selected(self.obj_sel.as_deref() == Some(o.name.as_str()));
                row.col(|ui| {
                    theme::icon(ui, obj_icon(o.kind), 16.0);
                    ui.label(&o.name);
                });
                if is_table {
                    row.col(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(o.rows.map(fmt_thousands).unwrap_or_default());
                        });
                    });
                    row.col(|ui| {
                        ui.label(o.size.map(fmt_size).unwrap_or_default());
                    });
                    row.col(|ui| {
                        ui.label(&o.engine);
                    });
                    row.col(|ui| {
                        ui.label(if o.updated.is_empty() { &o.created } else { &o.updated });
                    });
                } else {
                    row.col(|ui| {
                        ui.label(&o.extra);
                    });
                }
                row.col(|ui| {
                    ui.label(RichText::new(&o.comment).color(theme::weak(ui)));
                });
                let r = row.response();
                if r.clicked() {
                    clicked = Some((o.name.clone(), false));
                }
                if r.double_clicked() {
                    clicked = Some((o.name.clone(), true));
                }
                if r.secondary_clicked() {
                    clicked = Some((o.name.clone(), false));
                }
                ctx_menu_obj = if ctx_menu_obj.is_none() && r.contains_pointer() { Some((o.clone(), r)) } else { ctx_menu_obj.take() };
            });
        });
        if let Some((o, r)) = ctx_menu_obj {
            r.context_menu(|ui| self.object_menu(ui, &c, &loc, &o));
        }
        if let Some((name, dbl)) = clicked {
            self.obj_sel = Some(name.clone());
            self.sel = Sel::Obj(loc.clone(), name.clone(), kind);
            self.request_ddl(ctx, &loc, &name, kind);
            if dbl {
                if let Some(o) = list.iter().find(|o| o.name == name) {
                    match kind {
                        ObjKind::Table | ObjKind::View => self.actions.push(Action::OpenData(loc.clone(), name)),
                        _ => {
                            let o = o.clone();
                            self.open_routine(ctx, &loc, &o)
                        }
                    }
                }
            }
        }
    }

    fn info_panel(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.info_tab, 0, "General");
            ui.selectable_value(&mut self.info_tab, 1, "DDL");
        });
        ui.separator();
        let sel = self.sel.clone();
        match sel {
            Sel::Obj(loc, name, kind) => {
                let o = self.objects.get(&loc).and_then(|v| v.iter().find(|o| o.name == name && o.kind == kind)).cloned();
                if self.info_tab == 0 {
                    ui.horizontal(|ui| {
                        theme::icon(ui, obj_icon(kind), 32.0);
                        ui.vertical(|ui| {
                            ui.heading(&name);
                            ui.label(RichText::new(kind.label()).color(theme::weak(ui)));
                        });
                    });
                    ui.add_space(6.0);
                    if let Some(o) = o {
                        egui::Grid::new("info").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                            let mut kv = |k: &str, v: String| {
                                if !v.is_empty() {
                                    ui.label(RichText::new(k).color(theme::weak(ui)));
                                    ui.add(egui::Label::new(v).truncate());
                                    ui.end_row();
                                }
                            };
                            kv("Rows", o.rows.map(fmt_thousands).unwrap_or_default());
                            kv("Size", o.size.map(fmt_size).unwrap_or_default());
                            kv("Engine", o.engine.clone());
                            kv("Auto increment", o.auto_increment.map(|x| x.to_string()).unwrap_or_default());
                            kv("Collation", o.collation.clone());
                            kv("Created", o.created.clone());
                            kv("Modified", o.updated.clone());
                            kv(if kind == ObjKind::Trigger { "Table" } else { "Details" }, o.extra.clone());
                            kv("Comment", o.comment.clone());
                            kv("Location", format!("{} › {}", self.cfg.conn(&loc.conn_id).map(|c| c.name.clone()).unwrap_or_default(), loc.label()));
                        });
                    }
                } else {
                    let text = self.ddl.as_ref().filter(|d| d.0 == loc && d.1 == name).map(|d| d.4.clone()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        if ui.small_button("Copy").clicked() {
                            ui.ctx().copy_text(text.clone());
                        }
                        if ui.small_button("Open in editor").clicked() {
                            self.actions.push(Action::OpenQuery(loc.conn_id.clone(), loc.db.clone(), text.clone()));
                        }
                    });
                    egui::ScrollArea::both().show(ui, |ui| {
                        let mut t = text.clone();
                        let d = self.cfg.conn(&loc.conn_id).map(|c| c.kind.dialect()).unwrap_or(crate::model::Dialect::MySql);
                        let mut layouter = |ui: &Ui, s: &str, w: f32| {
                            let mut job = crate::highlight::highlight(ui, s, d);
                            job.wrap.max_width = w;
                            ui.fonts(|f| f.layout_job(job))
                        };
                        ui.add(egui::TextEdit::multiline(&mut t).code_editor().desired_width(f32::INFINITY).layouter(&mut layouter).interactive(true));
                    });
                }
            }
            Sel::Conn(id) => {
                if let Some(c) = self.cfg.conn(&id) {
                    ui.horizontal(|ui| {
                        theme::icon(ui, Icon::Database(theme::rgb(c.kind.color())), 32.0);
                        ui.vertical(|ui| {
                            ui.heading(&c.name);
                            ui.label(RichText::new(c.kind.label()).color(theme::weak(ui)));
                        });
                    });
                    egui::Grid::new("cinfo").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                        let st = self.conns.get(&id);
                        ui.label("Status");
                        ui.label(if st.map(|s| s.open).unwrap_or(false) { "Connected" } else { "Not connected" });
                        ui.end_row();
                        if c.kind == DbKind::Sqlite {
                            ui.label("File");
                            ui.label(&c.file);
                        } else {
                            ui.label("Host");
                            ui.label(format!("{}:{}", c.host, c.port));
                            ui.end_row();
                            ui.label("User");
                            ui.label(&c.user);
                        }
                        ui.end_row();
                        if let Some(s) = st {
                            ui.label("Server");
                            ui.add(egui::Label::new(&s.version).truncate());
                            ui.end_row();
                        }
                        ui.label("Databases");
                        ui.label(self.dbs.get(&id).map(|d| d.len().to_string()).unwrap_or("-".into()));
                        ui.end_row();
                    });
                }
            }
            Sel::Db(loc) | Sel::Cat(loc, _) => {
                ui.horizontal(|ui| {
                    theme::icon(ui, Icon::Database(theme::ACCENT), 32.0);
                    ui.heading(loc.label());
                });
                if let Some(objs) = self.objects.get(&loc) {
                    egui::Grid::new("dinfo").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                        for k in [ObjKind::Table, ObjKind::View, ObjKind::Function, ObjKind::Procedure, ObjKind::Trigger] {
                            ui.label(k.plural());
                            ui.label(objs.iter().filter(|o| o.kind == k).count().to_string());
                            ui.end_row();
                        }
                        let rows: i64 = objs.iter().filter_map(|o| o.rows).sum();
                        let size: i64 = objs.iter().filter_map(|o| o.size).sum();
                        ui.label("Total rows (approx.)");
                        ui.label(fmt_thousands(rows));
                        ui.end_row();
                        ui.label("Total size");
                        ui.label(fmt_size(size));
                        ui.end_row();
                    });
                }
            }
            _ => {
                ui.label(RichText::new("Select an object to see its details").color(theme::weak(ui)));
            }
        }
    }

    fn tab_bar(&mut self, ui: &mut Ui) {
        let mut close: Option<usize> = None;
        let mut close_others: Option<usize> = None;
        let mut close_all = false;
        egui::ScrollArea::horizontal().id_salt("tabbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let n = self.tabs.len();
                for i in 0..=n {
                    let (title, ic, color, dirty, tip) = if i == 0 {
                        ("Objects".to_string(), Icon::Objects, None, false, "Objects".to_string())
                    } else {
                        let t = &self.tabs[i - 1];
                        let col = t.conn_id().and_then(|id| self.cfg.conn(&id).map(|c| c.color)).filter(|c| *c != [0, 0, 0]).map(theme::rgb);
                        (t.title(), t.icon(), col, t.dirty(), t.tooltip())
                    };
                    let active = self.active == i;
                    let label = if dirty { format!("{} ●", title) } else { title };
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let tw = ui.fonts(|f| f.layout_no_wrap(label.clone(), font.clone(), Color32::WHITE).size().x);
                    let w = tw + 26.0 + if i > 0 { 20.0 } else { 0.0 };
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), egui::Sense::click());
                    let bg = if active { ui.visuals().extreme_bg_color } else if resp.hovered() { ui.visuals().widgets.hovered.weak_bg_fill } else { ui.visuals().panel_fill };
                    ui.painter().rect_filled(rect, egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, bg);
                    if active {
                        ui.painter().rect_filled(egui::Rect::from_min_size(rect.min, vec2(rect.width(), 2.5)), 1.0, color.unwrap_or(theme::ACCENT));
                    } else if let Some(c) = color {
                        ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(rect.min.x, rect.max.y - 2.0), vec2(rect.width(), 2.0)), 0.0, c);
                    }
                    theme::paint(ui.painter(), egui::Rect::from_center_size(egui::pos2(rect.min.x + 13.0, rect.center().y), vec2(15.0, 15.0)), ic, ui.visuals().dark_mode);
                    ui.painter().text(egui::pos2(rect.min.x + 24.0, rect.center().y), egui::Align2::LEFT_CENTER, &label, font, ui.visuals().text_color());
                    let resp = resp.on_hover_text(tip);
                    if i > 0 {
                        let cr = egui::Rect::from_center_size(egui::pos2(rect.max.x - 12.0, rect.center().y), vec2(16.0, 16.0));
                        let cresp = ui.interact(cr, ui.id().with(("tabclose", i)), egui::Sense::click());
                        if cresp.hovered() {
                            ui.painter().rect_filled(cr, 3.0, ui.visuals().widgets.active.weak_bg_fill);
                        }
                        if resp.hovered() || active || cresp.hovered() {
                            ui.painter().text(cr.center(), egui::Align2::CENTER_CENTER, "×", egui::FontId::proportional(15.0), ui.visuals().weak_text_color());
                        }
                        if cresp.clicked() {
                            close = Some(i);
                        }
                    }
                    if resp.clicked() {
                        self.active = i;
                    }
                    if resp.middle_clicked() && i > 0 {
                        close = Some(i);
                    }
                    if i > 0 {
                        resp.context_menu(|ui| {
                            if ui.button("Close").clicked() {
                                close = Some(i);
                                ui.close_menu();
                            }
                            if ui.button("Close Others").clicked() {
                                close_others = Some(i);
                                ui.close_menu();
                            }
                            if ui.button("Close All").clicked() {
                                close_all = true;
                                ui.close_menu();
                            }
                        });
                    }
                }
            });
        });
        if let Some(i) = close {
            if self.tabs[i - 1].dirty() {
                self.confirm_close = Some(i);
            } else {
                self.close_tab(i);
            }
        }
        if let Some(i) = close_others {
            let keep = self.tabs.remove(i - 1);
            self.tabs.retain(|t| t.dirty());
            self.tabs.insert(0, keep);
            self.active = 1;
        }
        if close_all {
            self.tabs.retain(|t| t.dirty());
            self.active = 0;
        }
    }

    fn close_tab(&mut self, i: usize) {
        if i == 0 || i > self.tabs.len() {
            return;
        }
        self.tabs.remove(i - 1);
        if self.active >= i {
            self.active = self.active.saturating_sub(1);
        }
        if self.active > self.tabs.len() {
            self.active = self.tabs.len();
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        // confirm
        let mut done: Option<bool> = None;
        if let Some((title, msg, _)) = &self.confirm {
            egui::Modal::new(egui::Id::new("confirm")).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.heading(title);
                ui.add_space(6.0);
                ui.label(msg);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("OK").color(Color32::WHITE)).fill(Color32::from_rgb(210, 70, 60))).clicked() {
                        done = Some(true);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        done = Some(false);
                    }
                });
            });
        }
        if let Some(ok) = done {
            if let Some((_, _, action)) = self.confirm.take() {
                if ok {
                    match action {
                        ConfirmAction::Sql(loc, stmts) => {
                            let is_drop_db = stmts.iter().any(|s| s.to_uppercase().starts_with("DROP DATABASE"));
                            let cid = loc.conn_id.clone();
                            self.run_sql_bg(ctx, loc, stmts, "Done".into());
                            if is_drop_db {
                                self.actions.push(Action::RefreshConn(cid));
                            }
                        }
                        ConfirmAction::DeleteConn(id) => {
                            self.disconnect(&id);
                            self.cfg.connections.retain(|c| c.id != id);
                            self.cfg.save();
                            self.sel = Sel::None;
                            self.obj_loc = None;
                        }
                    }
                }
            }
        }
        // prompt
        let mut pdone: Option<bool> = None;
        if let Some((title, label, value, _)) = &mut self.prompt {
            egui::Modal::new(egui::Id::new("prompt")).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.heading(title.as_str());
                ui.label(label.as_str());
                let r = ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
                r.request_focus();
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    pdone = Some(true);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        pdone = Some(true);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        pdone = Some(false);
                    }
                });
            });
        }
        if let Some(ok) = pdone {
            if let Some((_, _, value, action)) = self.prompt.take() {
                if ok && !value.trim().is_empty() {
                    self.prompt_ok(ctx, value.trim().to_string(), action);
                }
            }
        }
        // dirty tab close
        let mut cdone: Option<u8> = None;
        if let Some(i) = self.confirm_close {
            let title = self.tabs.get(i - 1).map(|t| t.title()).unwrap_or_default();
            egui::Modal::new(egui::Id::new("dirty")).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.heading("Unsaved changes");
                ui.label(format!("'{}' has unsaved changes. Close anyway and discard them?", title));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Discard and close").clicked() {
                        cdone = Some(1);
                    }
                    if ui.button("Cancel").clicked() {
                        cdone = Some(0);
                    }
                });
            });
        }
        if let Some(c) = cdone {
            if let Some(i) = self.confirm_close.take() {
                if c == 1 {
                    self.close_tab(i);
                }
            }
        }
        if self.show_about {
            let mut action = crate::about::AboutAction::None;
            let mut changed = false;
            egui::Modal::new(egui::Id::new("about")).show(ctx, |ui| {
                let (a, c) = crate::about::about_ui(ui, &mut self.cfg.check_updates, &self.update_state);
                action = a;
                changed = c;
            });
            if changed {
                self.cfg.save();
            }
            match action {
                crate::about::AboutAction::Close => self.show_about = false,
                crate::about::AboutAction::CheckUpdates => self.check_updates(ctx, false),
                crate::about::AboutAction::None => {}
            }
        }
    }

    fn prompt_ok(&mut self, ctx: &egui::Context, v: String, action: PromptAction) {
        match action {
            PromptAction::NewDatabase(cid) => {
                let Some(c) = self.cfg.conn(&cid).cloned() else { return };
                let d = c.kind.dialect();
                let sql = if d == crate::model::Dialect::MySql {
                    format!("CREATE DATABASE {} DEFAULT CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci", d.q(&v))
                } else {
                    format!("CREATE DATABASE {}", d.q(&v))
                };
                let root = Loc::new(&cid, &self.root_db_name(&cid), None);
                self.run_sql_bg(ctx, root, vec![sql], format!("Database {} created", v));
                self.actions.push(Action::RefreshConn(cid));
            }
            PromptAction::NewSchema(cid, db) => {
                let loc = Loc::new(&cid, &db, Some("public".into()));
                self.run_sql_bg(ctx, loc, vec![format!("CREATE SCHEMA \"{}\"", v.replace('"', "\"\""))], format!("Schema {} created", v));
                self.schemas.remove(&(cid, db));
            }
            PromptAction::RenameTable(loc, old) => {
                let Some(c) = self.cfg.conn(&loc.conn_id).cloned() else { return };
                let d = c.kind.dialect();
                let schema = if d == crate::model::Dialect::MySql { Some(loc.db.clone()) } else { loc.schema.clone() };
                let a = TableRef::new(schema.clone(), &old);
                let sql = match d {
                    crate::model::Dialect::MySql => format!("RENAME TABLE {} TO {}", a.sql(d), TableRef::new(schema, &v).sql(d)),
                    _ => format!("ALTER TABLE {} RENAME TO {}", a.sql(d), d.q(&v)),
                };
                self.run_sql_bg(ctx, loc, vec![sql], format!("Renamed to {}", v));
            }
            PromptAction::DuplicateTable(loc, old, with_data) => {
                let Some(db) = self.session(&loc.conn_id, &loc.db) else { return };
                let schema = db.default_schema(loc.schema.as_deref());
                let key = format!("dup{}", v);
                let l2 = loc.clone();
                let p = worker::spawn(ctx, move || {
                    let d = db.dialect();
                    let src = TableRef::new(schema.clone(), &old);
                    let dst = TableRef::new(schema.clone(), &v);
                    let mut td = db.table_def(&src)?;
                    td.name = v.clone();
                    td.fks.clear();
                    td.triggers.clear();
                    if d != crate::model::Dialect::MySql {
                        for ix in &mut td.indexes {
                            ix.name = format!("{}_{}", v, ix.name);
                        }
                        td.pk_name.clear();
                        // identity/serial defaults would point to the old sequence
                        for c in &mut td.columns {
                            if c.default.as_deref().map(|x| x.starts_with("nextval(")).unwrap_or(false) {
                                c.default = None;
                            }
                        }
                    }
                    let ddl = crate::sqlgen::create_table(d, &dst, &td, true);
                    for s in crate::sqlutil::split_statements(&ddl) {
                        db.exec(&s.sql)?;
                    }
                    if with_data {
                        let cols = td.columns.iter().map(|c| d.q(&c.name)).collect::<Vec<_>>().join(", ");
                        db.exec(&format!("INSERT INTO {} ({}) SELECT {} FROM {}", dst.sql(d), cols, cols, src.sql(d)))?;
                    }
                    Ok(format!("Created {}", v))
                });
                self.run_busy.insert(key, p);
                self.actions.push(Action::RefreshObjects(l2));
            }
            PromptAction::RenameConn(id) => {
                if let Some(c) = self.cfg.connections.iter_mut().find(|c| c.id == id) {
                    c.name = v;
                }
                self.cfg.save();
            }
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (cid, db) = self.current_conn_db();
            if let Some(c) = cid.and_then(|id| self.cfg.conn(&id).cloned()) {
                theme::icon(ui, Icon::Database(theme::rgb(c.kind.color())), 14.0);
                ui.label(RichText::new(&c.name).small());
                if let Some(d) = db {
                    ui.label(RichText::new(format!("› {}", d)).small());
                }
                if let Some(s) = self.conns.get(&c.id) {
                    ui.label(RichText::new(&s.version).small().color(theme::weak(ui)));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(u) = &self.update_available {
                    let r = ui.add(egui::Label::new(RichText::new(format!("⬆ Update available: {}", u.latest)).small().strong().color(Color32::from_rgb(40, 150, 80))).sense(egui::Sense::click()));
                    if r.on_hover_text("Click for details").clicked() {
                        self.show_about = true;
                    }
                }
                let busy = !self.conn_load.is_empty() || !self.obj_load.is_empty() || !self.run_busy.is_empty();
                if busy {
                    ui.spinner();
                }
                let n = self.cfg.jobs.iter().filter(|j| j.enabled).count();
                if n > 0 {
                    ui.label(RichText::new(format!("⏱ {} automation job(s) active", n)).small().color(theme::weak(ui)));
                }
            });
        });
    }

    fn toasts_ui(&mut self, ctx: &egui::Context) {
        self.toasts.retain(|t| t.2.elapsed().as_secs_f32() < if t.1 { 8.0 } else { 4.0 });
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::new("toasts")).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-14.0, -34.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            ui.set_max_width(420.0);
            let mut remove = None;
            for (i, (m, err, _)) in self.toasts.iter().enumerate() {
                let fill = if *err { Color32::from_rgb(190, 55, 50) } else { Color32::from_rgb(40, 140, 80) };
                let r = egui::Frame::new().fill(fill).corner_radius(6).inner_margin(10).show(ui, |ui| {
                    ui.label(RichText::new(m).color(Color32::WHITE));
                });
                if r.response.interact(egui::Sense::click()).clicked() {
                    remove = Some(i);
                }
                ui.add_space(4.0);
            }
            if let Some(i) = remove {
                self.toasts.remove(i);
            }
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }
}

pub fn obj_icon(k: ObjKind) -> Icon {
    match k {
        ObjKind::Table => Icon::Table,
        ObjKind::View => Icon::View,
        ObjKind::Function => Icon::Function,
        ObjKind::Procedure => Icon::Procedure,
        ObjKind::Trigger => Icon::Trigger,
        ObjKind::Event => Icon::Event,
        ObjKind::Sequence => Icon::Sequence,
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.style_applied != Some((self.cfg.dark_mode, self.cfg.font_size)) {
            theme::apply(ctx, self.cfg.dark_mode, self.cfg.font_size);
            self.style_applied = Some((self.cfg.dark_mode, self.cfg.font_size));
        }
        self.poll(ctx);
        self.poll_updates();
        if !self.startup_checked {
            self.startup_checked = true;
            if self.cfg.check_updates {
                self.check_updates(ctx, true);
            }
        }
        // automation scheduler
        {
            let msgs = self.auto.tick(ctx, &mut self.cfg);
            for (m, e) in msgs {
                self.toasts.push((m, e, Instant::now()));
            }
        }
        // global shortcuts
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Q))) {
            self.new_query();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::W))) && self.active > 0 {
            let i = self.active;
            if self.tabs[i - 1].dirty() {
                self.confirm_close = Some(i);
            } else {
                self.close_tab(i);
            }
        }

        egui::TopBottomPanel::top("menu").show(ctx, |ui| self.menu_bar(ui, ctx));
        egui::TopBottomPanel::top("toolbar").frame(egui::Frame::new().fill(theme::toolbar_fill(self.cfg.dark_mode)).inner_margin(egui::Margin::symmetric(8, 4))).show(ctx, |ui| self.toolbar(ui));
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| self.status_bar(ui));
        egui::SidePanel::left("tree").resizable(true).default_width(270.0).width_range(180.0..=600.0).show(ctx, |ui| self.tree(ui, ctx));
        if self.cfg.show_info_panel && self.active == 0 {
            egui::SidePanel::right("info").resizable(true).default_width(300.0).width_range(200.0..=700.0).show(ctx, |ui| self.info_panel(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(ctx.style().visuals.panel_fill)).show(ctx, |ui| {
            self.tab_bar(ui);
            let content = egui::Frame::new().fill(ui.visuals().extreme_bg_color).inner_margin(egui::Margin::same(0));
            content.show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                if self.active == 0 {
                    self.objects_pane(ui, ctx);
                } else if let Some(tab) = self.tabs.get_mut(self.active - 1) {
                    let mut cx = Cx { cfg: &mut self.cfg, actions: &mut self.actions, sessions: &mut self.sessions, dbs: &self.dbs, egui: ctx.clone() };
                    tab.ui(ui, &mut cx);
                }
            });
        });
        // tool windows
        let mut tools = std::mem::take(&mut self.tools);
        for (id, tool, open) in tools.iter_mut() {
            let [w, h] = tool.size();
            let title = tool.title();
            let mut cx = Cx { cfg: &mut self.cfg, actions: &mut self.actions, sessions: &mut self.sessions, dbs: &self.dbs, egui: ctx.clone() };
            let screen = ctx.screen_rect();
            let (w, h) = (w.min(screen.width() - 40.0), h.min(screen.height() - 80.0));
            let offset = ((*id % 5) as f32) * 24.0;
            egui::Window::new(title)
                .id(egui::Id::new(("tool", *id)))
                .open(open)
                .default_pos(egui::pos2(screen.center().x - w / 2.0 + offset, (screen.center().y - h / 2.0).max(60.0) + offset))
                .fixed_size([w, h])
                .constrain(true)
                .collapsible(false)
                .show(ctx, |ui| {
                    if tool.scroll() {
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            ui.set_max_width(w - 16.0);
                            tool.ui(ui, &mut cx)
                        });
                    } else {
                        tool.ui(ui, &mut cx);
                    }
                });
            if !tool.keep_open() {
                *open = false;
            }
        }
        tools.retain(|t| t.2);
        tools.extend(std::mem::take(&mut self.tools));
        self.tools = tools;
        self.dialogs(ctx);
        self.process_actions(ctx);
        self.toasts_ui(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cfg.save();
    }
}

