//! User Manager: list users/roles, create, drop, change password, grant and revoke.

use crate::app::{Cx, Tab};
use crate::db::Db;
use crate::model::*;
use crate::theme::{self, Icon};
use crate::worker::{self, Pending};
use eframe::egui::{self, Color32, RichText, Ui};

#[derive(Clone, Default)]
struct User {
    name: String,
    host: String,
    attrs: String,
}

#[derive(Default)]
struct NewUser {
    name: String,
    host: String,
    password: String,
    superuser: bool,
    createdb: bool,
}

pub struct UsersTab {
    db: Db,
    users: Vec<User>,
    load: Option<Pending<Vec<User>>>,
    sel: Option<usize>,
    grants: Option<String>,
    gload: Option<Pending<String>>,
    action: Option<Pending<String>>,
    new_user: Option<NewUser>,
    password: String,
    privs: Vec<(&'static str, bool)>,
    scope_db: String,
    sql_preview: String,
    dbs: Vec<String>,
    dload: Option<Pending<Vec<String>>>,
}

const MY_PRIVS: &[&str] = &["SELECT", "INSERT", "UPDATE", "DELETE", "CREATE", "DROP", "ALTER", "INDEX", "REFERENCES", "CREATE VIEW", "SHOW VIEW", "TRIGGER", "EXECUTE", "CREATE ROUTINE", "ALTER ROUTINE", "EVENT", "LOCK TABLES", "CREATE TEMPORARY TABLES"];
const PG_PRIVS: &[&str] = &["SELECT", "INSERT", "UPDATE", "DELETE", "TRUNCATE", "REFERENCES", "TRIGGER"];

impl UsersTab {
    pub fn new(db: Db) -> Self {
        let privs = if db.dialect() == Dialect::Postgres { PG_PRIVS } else { MY_PRIVS };
        UsersTab {
            db,
            users: vec![],
            load: None,
            sel: None,
            grants: None,
            gload: None,
            action: None,
            new_user: None,
            password: String::new(),
            privs: privs.iter().map(|p| (*p, false)).collect(),
            scope_db: "*".into(),
            sql_preview: String::new(),
            dbs: vec![],
            dload: None,
        }
    }

    fn user_sql(&self, u: &User) -> String {
        match self.db.dialect() {
            Dialect::MySql => format!("{}@{}", Dialect::MySql.lit(&u.name), Dialect::MySql.lit(&u.host)),
            _ => Dialect::Postgres.q(&u.name),
        }
    }

    fn reload(&mut self, ctx: &egui::Context) {
        let db = self.db.clone();
        self.load = Some(worker::spawn(ctx, move || match db.dialect() {
            Dialect::MySql => {
                let r = db.query("SELECT User, Host FROM mysql.user ORDER BY User, Host")?;
                Ok((0..r.rows.len()).map(|i| User { name: r.str_at(i, 0), host: r.str_at(i, 1), attrs: String::new() }).collect())
            }
            Dialect::Postgres => {
                let r = db.query(
                    "SELECT rolname, concat_ws(', ', CASE WHEN rolsuper THEN 'superuser' END, CASE WHEN rolcanlogin THEN 'login' END, CASE WHEN rolcreatedb THEN 'create db' END, CASE WHEN rolcreaterole THEN 'create role' END) FROM pg_roles WHERE rolname NOT LIKE 'pg\\_%' ORDER BY rolname",
                )?;
                Ok((0..r.rows.len()).map(|i| User { name: r.str_at(i, 0), host: String::new(), attrs: r.str_at(i, 1) }).collect())
            }
            Dialect::Sqlite => Err("SQLite has no users".into()),
        }));
        if self.dbs.is_empty() && self.dload.is_none() {
            let db = self.db.clone();
            self.dload = Some(worker::spawn(ctx, move || db.list_databases()));
        }
    }

    fn load_grants(&mut self, ctx: &egui::Context) {
        let Some(u) = self.sel.and_then(|i| self.users.get(i)).cloned() else { return };
        let db = self.db.clone();
        let us = self.user_sql(&u);
        self.grants = None;
        self.gload = Some(worker::spawn(ctx, move || match db.dialect() {
            Dialect::MySql => {
                let r = db.query(&format!("SHOW GRANTS FOR {}", us))?;
                Ok((0..r.rows.len()).map(|i| r.str_at(i, 0) + ";").collect::<Vec<_>>().join("\n"))
            }
            _ => {
                let r = db.query(&format!(
                    "SELECT table_schema || '.' || table_name, string_agg(privilege_type, ', ' ORDER BY privilege_type) FROM information_schema.role_table_grants WHERE grantee = {} GROUP BY 1 ORDER BY 1",
                    Dialect::Postgres.lit(&u.name)
                ))?;
                let mut s = format!("-- Role {} ({})\n", u.name, u.attrs);
                let m = db.query(&format!("SELECT b.rolname FROM pg_auth_members m JOIN pg_roles b ON b.oid = m.roleid JOIN pg_roles r ON r.oid = m.member WHERE r.rolname = {}", Dialect::Postgres.lit(&u.name)))?;
                if !m.rows.is_empty() {
                    s.push_str(&format!("-- Member of: {}\n", (0..m.rows.len()).map(|i| m.str_at(i, 0)).collect::<Vec<_>>().join(", ")));
                }
                for i in 0..r.rows.len() {
                    s.push_str(&format!("{}: {}\n", r.str_at(i, 0), r.str_at(i, 1)));
                }
                if r.rows.is_empty() {
                    s.push_str("(no table privileges in this database)\n");
                }
                Ok(s)
            }
        }));
    }

    fn run(&mut self, ctx: &egui::Context, stmts: Vec<String>, msg: &str) {
        let db = self.db.clone();
        let msg = msg.to_string();
        self.action = Some(worker::spawn(ctx, move || {
            for s in &stmts {
                db.exec(s)?;
            }
            if db.dialect() == Dialect::MySql {
                let _ = db.exec("FLUSH PRIVILEGES");
            }
            Ok(msg)
        }));
    }
}

impl Tab for UsersTab {
    fn title(&self) -> String {
        format!("Users - {}", self.db.cfg.name)
    }
    fn icon(&self) -> Icon {
        Icon::User
    }
    fn conn_id(&self) -> Option<String> {
        Some(self.db.cfg.id.clone())
    }
    fn key(&self) -> Option<String> {
        Some(format!("users:{}", self.db.cfg.id))
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let ctx = cx.egui.clone();
        let d = self.db.dialect();
        if self.users.is_empty() && self.load.is_none() {
            self.reload(&ctx);
        }
        if let Some(r) = worker::take(&mut self.load) {
            match r {
                Ok(u) => self.users = u,
                Err(e) => cx.toast(e, true),
            }
        }
        if let Some(r) = worker::take(&mut self.dload) {
            self.dbs = r.unwrap_or_default();
        }
        if let Some(r) = worker::take(&mut self.gload) {
            self.grants = Some(r.unwrap_or_else(|e| format!("-- {}", e)));
        }
        if let Some(r) = worker::take(&mut self.action) {
            match r {
                Ok(m) => {
                    cx.toast(m, false);
                    self.reload(&ctx);
                    self.load_grants(&ctx);
                }
                Err(e) => cx.toast(e, true),
            }
        }
        egui::Frame::new().fill(theme::toolbar_bg(ui)).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if theme::tool_button(ui, Icon::Add, "New User").clicked() {
                    self.new_user = Some(NewUser { host: "%".into(), ..Default::default() });
                }
                let has = self.sel.is_some();
                if theme::tool_button_enabled(ui, Icon::Close, "Delete User", has).clicked() {
                    if let Some(u) = self.sel.and_then(|i| self.users.get(i)).cloned() {
                        let s = format!("DROP {} {}", if d == Dialect::MySql { "USER" } else { "ROLE" }, self.user_sql(&u));
                        self.run(&ctx, vec![s], "User deleted");
                        self.sel = None;
                    }
                }
                if theme::tool_button(ui, Icon::Refresh, "Refresh").clicked() {
                    self.reload(&ctx);
                }
            });
        });
        egui::SidePanel::left(ui.id().with("ulist")).resizable(true).default_width(260.0).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let mut clicked = None;
                for (i, u) in self.users.iter().enumerate() {
                    let label = if u.host.is_empty() { u.name.clone() } else { format!("{}@{}", u.name, u.host) };
                    if theme::icon_selectable(ui, Icon::User, &label, self.sel == Some(i)).clicked() {
                        clicked = Some(i);
                    }
                }
                if let Some(i) = clicked {
                    self.sel = Some(i);
                    self.load_grants(&ctx);
                }
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(8)).show_inside(ui, |ui| {
            let Some(u) = self.sel.and_then(|i| self.users.get(i)).cloned() else {
                ui.label(RichText::new("Select a user").color(theme::weak(ui)));
                return;
            };
            ui.heading(if u.host.is_empty() { u.name.clone() } else { format!("{}@{}", u.name, u.host) });
            if !u.attrs.is_empty() {
                ui.label(&u.attrs);
            }
            ui.horizontal(|ui| {
                ui.label("New password");
                ui.add(egui::TextEdit::singleline(&mut self.password).password(true).desired_width(200.0));
                if ui.add_enabled(!self.password.is_empty(), egui::Button::new("Change password")).clicked() {
                    let s = match d {
                        Dialect::MySql => format!("ALTER USER {} IDENTIFIED BY {}", self.user_sql(&u), d.lit(&self.password)),
                        _ => format!("ALTER ROLE {} WITH PASSWORD {}", self.user_sql(&u), d.lit(&self.password)),
                    };
                    self.password.clear();
                    self.run(&ctx, vec![s], "Password changed");
                }
            });
            ui.separator();
            ui.strong("Privileges");
            ui.horizontal(|ui| {
                ui.label(if d == Dialect::MySql { "On database" } else { "On all tables in schema of database" });
                egui::ComboBox::from_id_salt("privdb").selected_text(if self.scope_db == "*" { "* (all databases)".to_string() } else { self.scope_db.clone() }).show_ui(ui, |ui| {
                    if d == Dialect::MySql {
                        ui.selectable_value(&mut self.scope_db, "*".into(), "* (all databases)");
                    }
                    for db in &self.dbs {
                        ui.selectable_value(&mut self.scope_db, db.clone(), db);
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                for (p, on) in self.privs.iter_mut() {
                    ui.checkbox(on, *p);
                }
            });
            ui.horizontal(|ui| {
                if ui.small_button("All").clicked() {
                    self.privs.iter_mut().for_each(|p| p.1 = true);
                }
                if ui.small_button("None").clicked() {
                    self.privs.iter_mut().for_each(|p| p.1 = false);
                }
            });
            let chosen: Vec<&str> = self.privs.iter().filter(|p| p.1).map(|p| p.0).collect();
            let mk = |grant: bool| -> Vec<String> {
                if chosen.is_empty() {
                    return vec![];
                }
                match d {
                    Dialect::MySql => {
                        let on = if self.scope_db == "*" { "*.*".to_string() } else { format!("{}.*", d.q(&self.scope_db)) };
                        vec![format!("{} {} ON {} {} {}", if grant { "GRANT" } else { "REVOKE" }, chosen.join(", "), on, if grant { "TO" } else { "FROM" }, self.user_sql(&u))]
                    }
                    _ => {
                        let mut v = vec![];
                        if grant && self.scope_db != "*" {
                            v.push(format!("GRANT CONNECT ON DATABASE {} TO {}", d.q(&self.scope_db), self.user_sql(&u)));
                        }
                        v.push(format!("{} {} ON ALL TABLES IN SCHEMA public {} {}", if grant { "GRANT" } else { "REVOKE" }, chosen.join(", "), if grant { "TO" } else { "FROM" }, self.user_sql(&u)));
                        v
                    }
                }
            };
            let grant_sql = mk(true);
            let revoke_sql = mk(false);
            ui.horizontal(|ui| {
                if ui.add_enabled(!chosen.is_empty(), egui::Button::new("Grant")).clicked() {
                    let s = grant_sql.clone();
                    self.sql_preview = s.join(";\n");
                    self.run(&ctx, s, "Granted");
                }
                if ui.add_enabled(!chosen.is_empty(), egui::Button::new("Revoke")).clicked() {
                    let s = revoke_sql.clone();
                    self.sql_preview = s.join(";\n");
                    self.run(&ctx, s, "Revoked");
                }
                if d == Dialect::Postgres {
                    ui.label(RichText::new("Table grants apply to the database this connection is using.").small().color(theme::weak(ui)));
                }
            });
            if !self.sql_preview.is_empty() {
                ui.label(RichText::new(&self.sql_preview).monospace().small());
            }
            ui.separator();
            ui.strong("Current grants");
            egui::ScrollArea::vertical().show(ui, |ui| match &self.grants {
                None => {
                    ui.spinner();
                }
                Some(g) => {
                    let mut s = g.clone();
                    ui.add(egui::TextEdit::multiline(&mut s).code_editor().desired_width(f32::INFINITY));
                }
            });
        });
        // new user dialog
        let mut close = false;
        let mut create: Option<Vec<String>> = None;
        if let Some(nu) = &mut self.new_user {
            egui::Modal::new(egui::Id::new(("newuser", &self.db.cfg.id))).show(&ctx, |ui| {
                ui.set_width(380.0);
                ui.heading("New user");
                egui::Grid::new("nu").num_columns(2).show(ui, |ui| {
                    ui.label("User name");
                    ui.text_edit_singleline(&mut nu.name);
                    ui.end_row();
                    if d == Dialect::MySql {
                        ui.label("Host");
                        ui.text_edit_singleline(&mut nu.host);
                        ui.end_row();
                    }
                    ui.label("Password");
                    ui.add(egui::TextEdit::singleline(&mut nu.password).password(true));
                    ui.end_row();
                    if d == Dialect::Postgres {
                        ui.label("");
                        ui.checkbox(&mut nu.superuser, "Superuser");
                        ui.end_row();
                        ui.label("");
                        ui.checkbox(&mut nu.createdb, "Can create databases");
                        ui.end_row();
                    }
                });
                ui.horizontal(|ui| {
                    if ui.add_enabled(!nu.name.is_empty(), egui::Button::new("Create")).clicked() {
                        let s = match d {
                            Dialect::MySql => format!("CREATE USER {}@{} IDENTIFIED BY {}", d.lit(&nu.name), d.lit(&nu.host), d.lit(&nu.password)),
                            _ => format!(
                                "CREATE ROLE {} LOGIN PASSWORD {}{}{}",
                                d.q(&nu.name),
                                d.lit(&nu.password),
                                if nu.superuser { " SUPERUSER" } else { "" },
                                if nu.createdb { " CREATEDB" } else { "" }
                            ),
                        };
                        create = Some(vec![s]);
                        close = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
                ui.label(RichText::new("Set privileges after creating the user.").small().color(Color32::GRAY));
            });
        }
        if close {
            self.new_user = None;
        }
        if let Some(s) = create {
            self.run(&ctx, s, "User created");
        }
    }
}
