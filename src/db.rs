//! Database access layer. One `Db` = one session bound to a connection config and
//! a database. All methods are blocking; the UI calls them from worker threads
//! (see `worker.rs`).

use crate::model::*;
use crate::sqlutil;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type R<T> = Result<T, String>;

/// Maximum rows kept from a single result set in the query editor.
pub const MAX_ROWS: usize = 200_000;

enum Driver {
    My(mysql::Conn),
    Pg(postgres::Client),
    Lite(rusqlite::Connection),
}

enum Cancel {
    None,
    My(u32),
    Pg(postgres::CancelToken),
    Lite(rusqlite::InterruptHandle),
}

#[derive(Clone)]
pub struct Db {
    pub cfg: ConnConfig,
    /// Database this session is bound to ("" = server default)
    pub database: String,
    inner: Arc<Mutex<Option<Driver>>>,
    cancel: Arc<Mutex<Cancel>>,
    pub version: Arc<Mutex<String>>,
}

fn e2s<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn my_err(e: mysql::Error) -> String {
    match e {
        mysql::Error::MySqlError(m) => format!("{} ({}): {}", m.code, m.state, m.message),
        other => other.to_string(),
    }
}

fn pg_err(e: postgres::Error) -> String {
    if let Some(db) = e.as_db_error() {
        let mut s = format!("{}: {}", db.severity(), db.message());
        if let Some(d) = db.detail() {
            s.push_str(&format!("\nDETAIL: {}", d));
        }
        if let Some(h) = db.hint() {
            s.push_str(&format!("\nHINT: {}", h));
        }
        if let Some(postgres::error::ErrorPosition::Original(p)) = db.position() {
            s.push_str(&format!("\nPOSITION: {}", p));
        }
        s
    } else {
        // include the source chain: "error connecting to server: Connection refused"
        let mut s = e.to_string();
        let mut src = std::error::Error::source(&e);
        while let Some(x) = src {
            let t = x.to_string();
            if !s.contains(&t) {
                s.push_str(": ");
                s.push_str(&t);
            }
            src = x.source();
        }
        s
    }
}

impl Db {
    pub fn new(cfg: &ConnConfig, database: &str) -> Db {
        Db {
            cfg: cfg.clone(),
            database: database.to_string(),
            inner: Arc::new(Mutex::new(None)),
            cancel: Arc::new(Mutex::new(Cancel::None)),
            version: Arc::new(Mutex::new(String::new())),
        }
    }

    /// A fresh, independent session to the same server/database.
    pub fn fork(&self, database: &str) -> Db {
        Db::new(&self.cfg, database)
    }

    pub fn dialect(&self) -> Dialect {
        self.cfg.kind.dialect()
    }

    pub fn is_mariadb(&self) -> bool {
        self.cfg.kind == DbKind::MariaDb || self.version.lock().unwrap().to_ascii_lowercase().contains("mariadb")
    }

    fn connect(&self) -> R<Driver> {
        let c = &self.cfg;
        match c.kind {
            DbKind::MySql | DbKind::MariaDb => {
                let db = if self.database.is_empty() { None } else { Some(self.database.clone()) };
                let mut b = mysql::OptsBuilder::new()
                    .ip_or_hostname(Some(if c.host.is_empty() { "localhost".to_string() } else { c.host.clone() }))
                    .tcp_port(if c.port == 0 { 3306 } else { c.port })
                    .user(Some(c.user.clone()))
                    .pass(Some(c.password.clone()))
                    .db_name(db)
                    .prefer_socket(false)
                    .tcp_connect_timeout(Some(Duration::from_secs(10)))
                    .init(vec!["SET NAMES utf8mb4".to_string()]);
                if c.ssl {
                    b = b.ssl_opts(Some(mysql::SslOpts::default().with_danger_accept_invalid_certs(c.ssl_skip_verify).with_danger_skip_domain_validation(c.ssl_skip_verify)));
                }
                let mut conn = mysql::Conn::new(b).map_err(my_err)?;
                *self.cancel.lock().unwrap() = Cancel::My(conn.connection_id());
                use mysql::prelude::Queryable;
                let v: Option<String> = conn.query_first("SELECT VERSION()").map_err(my_err)?;
                *self.version.lock().unwrap() = v.unwrap_or_default();
                Ok(Driver::My(conn))
            }
            DbKind::Postgres => {
                let mut pc = postgres::Config::new();
                pc.host(if c.host.is_empty() { "localhost" } else { &c.host })
                    .port(if c.port == 0 { 5432 } else { c.port })
                    .user(&c.user)
                    .password(&c.password)
                    .application_name("DBForge")
                    .connect_timeout(Duration::from_secs(10));
                let dbn = if !self.database.is_empty() {
                    self.database.clone()
                } else if !c.database.is_empty() {
                    c.database.clone()
                } else {
                    "postgres".to_string()
                };
                pc.dbname(&dbn);
                let mut client = if c.ssl {
                    pc.ssl_mode(postgres::config::SslMode::Require);
                    pc.connect(crate::pgtls::make(c.ssl_skip_verify)).map_err(pg_err)?
                } else {
                    pc.connect(postgres::NoTls).map_err(pg_err)?
                };
                *self.cancel.lock().unwrap() = Cancel::Pg(client.cancel_token());
                let v = client.query_one("SELECT version()", &[]).map_err(pg_err)?;
                let s: String = v.get(0);
                // "PostgreSQL 16.1 (Ubuntu ...) on x86_64-pc-linux-gnu, compiled by ..." -> "PostgreSQL 16.1 (Ubuntu ...)"
                *self.version.lock().unwrap() = s.split(" on ").next().unwrap_or(&s).to_string();
                Ok(Driver::Pg(client))
            }
            DbKind::Sqlite => {
                if c.file.trim().is_empty() {
                    return Err("No SQLite database file specified".into());
                }
                let conn = rusqlite::Connection::open(c.file.trim()).map_err(e2s)?;
                let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
                conn.busy_timeout(Duration::from_secs(5)).map_err(e2s)?;
                *self.cancel.lock().unwrap() = Cancel::Lite(conn.get_interrupt_handle());
                let v: String = conn.query_row("SELECT sqlite_version()", [], |r| r.get(0)).map_err(e2s)?;
                *self.version.lock().unwrap() = format!("SQLite {}", v);
                Ok(Driver::Lite(conn))
            }
        }
    }

    fn with<T>(&self, f: impl Fn(&mut Driver) -> R<T>) -> R<T> {
        let mut g = self.inner.lock().map_err(|_| "session lock poisoned".to_string())?;
        if g.is_none() {
            *g = Some(self.connect()?);
        }
        let r = f(g.as_mut().unwrap());
        if let Err(e) = &r {
            let l = e.to_ascii_lowercase();
            let lost = l.contains("server has gone away")
                || l.contains("lost connection")
                || l.contains("connection closed")
                || l.contains("broken pipe")
                || l.contains("connection reset")
                || l.contains("driver error: `connectionclosed`")
                || l.contains("io error");
            if lost {
                // reconnect once and retry
                *g = None;
                *g = Some(self.connect()?);
                return f(g.as_mut().unwrap());
            }
        }
        r
    }

    pub fn ping(&self) -> R<String> {
        self.with(|_| Ok(()))?;
        Ok(self.version.lock().unwrap().clone())
    }

    pub fn close(&self) {
        if let Ok(mut g) = self.inner.lock() {
            *g = None;
        }
    }

    pub fn is_connected(&self) -> bool {
        self.inner.try_lock().map(|g| g.is_some()).unwrap_or(true)
    }

    /// Cancel the statement currently running in this session.
    pub fn cancel(&self) -> R<()> {
        let c = self.cancel.lock().unwrap();
        match &*c {
            Cancel::None => Ok(()),
            Cancel::My(id) => {
                let id = *id;
                drop(c);
                let other = Db::new(&self.cfg, "");
                other.exec(&format!("KILL QUERY {}", id)).map(|_| ())
            }
            Cancel::Pg(tok) => tok.cancel_query(postgres::NoTls).map_err(pg_err),
            Cancel::Lite(h) => {
                h.interrupt();
                Ok(())
            }
        }
    }

    // -----------------------------------------------------------------------
    // Execution
    // -----------------------------------------------------------------------

    /// Execute one statement and return all result sets it produced.
    pub fn execute(&self, sql: &str) -> R<Vec<QueryResult>> {
        self.execute_limited(sql, MAX_ROWS)
    }

    pub fn execute_limited(&self, sql: &str, max_rows: usize) -> R<Vec<QueryResult>> {
        let start = Instant::now();
        let mut res = self.with(|d| match d {
            Driver::My(c) => my_exec(c, sql, max_rows),
            Driver::Pg(c) => pg_exec(c, sql, max_rows),
            Driver::Lite(c) => lite_exec(c, sql, max_rows),
        })?;
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        for r in &mut res {
            r.sql = sql.to_string();
            r.elapsed_ms = ms;
        }
        if res.is_empty() {
            res.push(QueryResult { sql: sql.to_string(), elapsed_ms: ms, ..Default::default() });
        }
        Ok(res)
    }

    /// Execute a statement, return the first result set.
    pub fn query(&self, sql: &str) -> R<QueryResult> {
        let mut v = self.execute(sql)?;
        let i = v.iter().position(|r| r.has_rows).unwrap_or(0);
        Ok(v.swap_remove(i))
    }

    /// Execute a statement, ignore results, return affected rows.
    pub fn exec(&self, sql: &str) -> R<u64> {
        Ok(self.execute(sql)?.iter().map(|r| r.affected).sum())
    }

    /// Execute a multi-statement script. `on_stmt(index, total, sql, result)`
    /// is called after every statement. Returns (ok, failed).
    pub fn exec_script(&self, script: &str, continue_on_error: bool, mut on_stmt: impl FnMut(usize, usize, &str, &R<u64>)) -> (usize, usize) {
        let stmts = sqlutil::split_statements(script);
        let n = stmts.len();
        let (mut ok, mut bad) = (0, 0);
        for (i, s) in stmts.iter().enumerate() {
            let r = self.exec(&s.sql);
            on_stmt(i, n, &s.sql, &r);
            match r {
                Ok(_) => ok += 1,
                Err(_) => {
                    bad += 1;
                    if !continue_on_error {
                        break;
                    }
                }
            }
        }
        (ok, bad)
    }

    /// Run statements in a transaction (rolls back on the first error).
    pub fn exec_in_tx(&self, stmts: &[String]) -> R<u64> {
        let begin = match self.dialect() {
            Dialect::MySql => "START TRANSACTION",
            _ => "BEGIN",
        };
        self.exec(begin)?;
        let mut total = 0;
        for s in stmts {
            match self.exec(s) {
                Ok(n) => total += n,
                Err(e) => {
                    let _ = self.exec("ROLLBACK");
                    return Err(format!("{}\n\nStatement:\n{}", e, s));
                }
            }
        }
        self.exec("COMMIT")?;
        Ok(total)
    }

    pub fn scalar(&self, sql: &str) -> R<Option<String>> {
        let r = self.query(sql)?;
        Ok(r.opt_at(0, 0))
    }

    // -----------------------------------------------------------------------
    // Metadata
    // -----------------------------------------------------------------------

    pub fn list_databases(&self) -> R<Vec<String>> {
        let mut v: Vec<String> = match self.dialect() {
            Dialect::MySql => {
                let r = self.query("SHOW DATABASES")?;
                (0..r.rows.len()).map(|i| r.str_at(i, 0)).collect()
            }
            Dialect::Postgres => {
                let r = self.query("SELECT datname FROM pg_database WHERE NOT datistemplate AND datallowconn ORDER BY datname")?;
                (0..r.rows.len()).map(|i| r.str_at(i, 0)).collect()
            }
            Dialect::Sqlite => {
                let r = self.query("PRAGMA database_list")?;
                (0..r.rows.len()).map(|i| r.str_at(i, 1)).collect()
            }
        };
        if !self.cfg.show_system_dbs {
            let sys = ["information_schema", "performance_schema", "mysql", "sys"];
            if self.dialect() == Dialect::MySql {
                v.retain(|d| !sys.contains(&d.to_ascii_lowercase().as_str()));
            }
        }
        let filt: Vec<String> = self.cfg.db_filter.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        if !filt.is_empty() {
            v.retain(|d| filt.iter().any(|f| f.eq_ignore_ascii_case(d)));
        }
        Ok(v)
    }

    pub fn list_schemas(&self) -> R<Vec<String>> {
        match self.dialect() {
            Dialect::Postgres => {
                let r = self.query(
                    "SELECT nspname FROM pg_namespace WHERE nspname NOT LIKE 'pg\\_%' AND nspname <> 'information_schema' ORDER BY nspname = 'public' DESC, nspname",
                )?;
                Ok((0..r.rows.len()).map(|i| r.str_at(i, 0)).collect())
            }
            _ => Ok(vec![]),
        }
    }

    /// The schema qualifier to use for tables of this session.
    pub fn default_schema(&self, schema: Option<&str>) -> Option<String> {
        match self.dialect() {
            Dialect::MySql => Some(schema.map(|s| s.to_string()).unwrap_or_else(|| self.database.clone())).filter(|s| !s.is_empty()),
            Dialect::Postgres => Some(schema.unwrap_or("public").to_string()),
            Dialect::Sqlite => None,
        }
    }

    pub fn list_objects(&self, schema: Option<&str>) -> R<Vec<ObjInfo>> {
        let d = self.dialect();
        let mut out = Vec::new();
        match d {
            Dialect::MySql => {
                let db = schema.map(|s| s.to_string()).unwrap_or(self.database.clone());
                let l = d.lit(&db);
                let r = self.query(&format!(
                    "SELECT TABLE_NAME, TABLE_TYPE, ENGINE, TABLE_ROWS, DATA_LENGTH + INDEX_LENGTH, CREATE_TIME, UPDATE_TIME, TABLE_COMMENT, TABLE_COLLATION, AUTO_INCREMENT \
                     FROM information_schema.TABLES WHERE TABLE_SCHEMA = {} ORDER BY TABLE_NAME",
                    l
                ))?;
                for i in 0..r.rows.len() {
                    let t = r.str_at(i, 1);
                    let mut o = ObjInfo::new(r.str_at(i, 0), if t.contains("VIEW") { ObjKind::View } else { ObjKind::Table });
                    o.engine = r.str_at(i, 2);
                    o.rows = r.i64_at(i, 3);
                    o.size = r.i64_at(i, 4);
                    o.created = r.str_at(i, 5);
                    o.updated = r.str_at(i, 6);
                    o.comment = r.str_at(i, 7);
                    o.collation = r.str_at(i, 8);
                    o.auto_increment = r.i64_at(i, 9);
                    if o.kind == ObjKind::View && o.comment == "VIEW" {
                        o.comment.clear();
                    }
                    out.push(o);
                }
                let r = self.query(&format!(
                    "SELECT ROUTINE_NAME, ROUTINE_TYPE, CREATED, LAST_ALTERED, ROUTINE_COMMENT FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = {} ORDER BY ROUTINE_NAME",
                    l
                ))?;
                for i in 0..r.rows.len() {
                    let mut o = ObjInfo::new(r.str_at(i, 0), if r.str_at(i, 1) == "PROCEDURE" { ObjKind::Procedure } else { ObjKind::Function });
                    o.created = r.str_at(i, 2);
                    o.updated = r.str_at(i, 3);
                    o.comment = r.str_at(i, 4);
                    out.push(o);
                }
                let r = self.query(&format!(
                    "SELECT TRIGGER_NAME, EVENT_OBJECT_TABLE, ACTION_TIMING, EVENT_MANIPULATION, CREATED FROM information_schema.TRIGGERS WHERE TRIGGER_SCHEMA = {} ORDER BY TRIGGER_NAME",
                    l
                ))?;
                for i in 0..r.rows.len() {
                    let mut o = ObjInfo::new(r.str_at(i, 0), ObjKind::Trigger);
                    o.extra = r.str_at(i, 1);
                    o.comment = format!("{} {} ON {}", r.str_at(i, 2), r.str_at(i, 3), r.str_at(i, 1));
                    o.created = r.str_at(i, 4);
                    out.push(o);
                }
                if let Ok(r) = self.query(&format!("SELECT EVENT_NAME, STATUS, CREATED, LAST_ALTERED, EVENT_COMMENT FROM information_schema.EVENTS WHERE EVENT_SCHEMA = {}", l)) {
                    for i in 0..r.rows.len() {
                        let mut o = ObjInfo::new(r.str_at(i, 0), ObjKind::Event);
                        o.engine = r.str_at(i, 1);
                        o.created = r.str_at(i, 2);
                        o.updated = r.str_at(i, 3);
                        o.comment = r.str_at(i, 4);
                        out.push(o);
                    }
                }
            }
            Dialect::Postgres => {
                let s = d.lit(schema.unwrap_or("public"));
                let r = self.query(&format!(
                    "SELECT c.relname, c.relkind, CASE WHEN c.reltuples < 0 THEN NULL ELSE c.reltuples::bigint END, pg_total_relation_size(c.oid), \
                     obj_description(c.oid, 'pg_class'), pg_get_userbyid(c.relowner) \
                     FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                     WHERE n.nspname = {} AND c.relkind IN ('r','p','v','m','f','S') ORDER BY c.relname",
                    s
                ))?;
                for i in 0..r.rows.len() {
                    let kind = match r.str_at(i, 1).as_str() {
                        "v" | "m" => ObjKind::View,
                        "S" => ObjKind::Sequence,
                        _ => ObjKind::Table,
                    };
                    let mut o = ObjInfo::new(r.str_at(i, 0), kind);
                    o.rows = r.i64_at(i, 2);
                    o.size = r.i64_at(i, 3);
                    o.comment = r.str_at(i, 4);
                    o.engine = match r.str_at(i, 1).as_str() {
                        "m" => "materialized".into(),
                        "p" => "partitioned".into(),
                        "f" => "foreign".into(),
                        _ => String::new(),
                    };
                    o.extra = r.str_at(i, 5);
                    out.push(o);
                }
                let r = self.query(&format!(
                    "SELECT p.proname, oidvectortypes(p.proargtypes), CASE WHEN p.prokind = 'p' THEN 'P' ELSE 'F' END, obj_description(p.oid, 'pg_proc') \
                     FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace \
                     LEFT JOIN pg_depend dep ON dep.objid = p.oid AND dep.deptype = 'e' \
                     WHERE n.nspname = {} AND dep.objid IS NULL AND p.prokind IN ('f','p') ORDER BY p.proname",
                    s
                ))
                .or_else(|_| {
                    // PostgreSQL < 11 has no prokind
                    self.query(&format!(
                        "SELECT p.proname, oidvectortypes(p.proargtypes), 'F', obj_description(p.oid, 'pg_proc') FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace WHERE n.nspname = {} AND NOT p.proisagg ORDER BY p.proname",
                        s
                    ))
                })?;
                for i in 0..r.rows.len() {
                    let mut o = ObjInfo::new(r.str_at(i, 0), if r.str_at(i, 2) == "P" { ObjKind::Procedure } else { ObjKind::Function });
                    o.extra = r.str_at(i, 1);
                    o.comment = r.str_at(i, 3);
                    out.push(o);
                }
                let r = self.query(&format!(
                    "SELECT t.tgname, c.relname FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
                     WHERE n.nspname = {} AND NOT t.tgisinternal ORDER BY t.tgname",
                    s
                ))?;
                for i in 0..r.rows.len() {
                    let mut o = ObjInfo::new(r.str_at(i, 0), ObjKind::Trigger);
                    o.extra = r.str_at(i, 1);
                    o.comment = format!("ON {}", r.str_at(i, 1));
                    out.push(o);
                }
            }
            Dialect::Sqlite => {
                let r = self.query("SELECT name, type, tbl_name FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' AND type IN ('table','view','trigger') ORDER BY name")?;
                for i in 0..r.rows.len() {
                    let kind = match r.str_at(i, 1).as_str() {
                        "view" => ObjKind::View,
                        "trigger" => ObjKind::Trigger,
                        _ => ObjKind::Table,
                    };
                    let mut o = ObjInfo::new(r.str_at(i, 0), kind);
                    if kind == ObjKind::Trigger {
                        o.extra = r.str_at(i, 2);
                        o.comment = format!("ON {}", o.extra);
                    }
                    out.push(o);
                }
                // row counts (cheap enough for typical sqlite files)
                for o in out.iter_mut().filter(|o| o.kind == ObjKind::Table) {
                    if let Ok(Some(n)) = self.scalar(&format!("SELECT COUNT(*) FROM {}", d.q(&o.name))) {
                        o.rows = n.parse().ok();
                    }
                }
            }
        }
        Ok(out)
    }

    pub fn table_def(&self, t: &TableRef) -> R<TableDef> {
        let d = self.dialect();
        let mut td = TableDef { name: t.name.clone(), ..Default::default() };
        match d {
            Dialect::MySql => {
                let schema = t.schema.clone().unwrap_or(self.database.clone());
                let (sl, tl) = (d.lit(&schema), d.lit(&t.name));
                let mariadb = self.is_mariadb();
                let r = self.query(&format!(
                    "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, EXTRA, COLUMN_KEY, COLUMN_COMMENT, DATA_TYPE, COLLATION_NAME \
                     FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = {} AND TABLE_NAME = {} ORDER BY ORDINAL_POSITION",
                    sl, tl
                ))?;
                for i in 0..r.rows.len() {
                    let mut c = ColumnDef { name: r.str_at(i, 0), ..Default::default() };
                    c.set_full_type(&r.str_at(i, 1));
                    c.not_null = r.str_at(i, 2) == "NO";
                    let extra = r.str_at(i, 4);
                    let el = extra.to_ascii_lowercase();
                    c.auto_inc = el.contains("auto_increment");
                    if let Some(p) = el.find("on update ") {
                        c.on_update = extra[p + 10..].trim().to_string();
                    }
                    c.pk = r.str_at(i, 5) == "PRI";
                    c.comment = r.str_at(i, 6);
                    c.collation = r.str_at(i, 8);
                    let dt = r.str_at(i, 7).to_ascii_lowercase();
                    c.default = match r.opt_at(i, 3) {
                        None => None,
                        Some(v) => {
                            if mariadb {
                                if v == "NULL" {
                                    None
                                } else {
                                    Some(v)
                                }
                            } else if el.contains("default_generated") || is_numeric_type(&dt) || v.eq_ignore_ascii_case("CURRENT_TIMESTAMP") {
                                if el.contains("default_generated") && !v.to_ascii_uppercase().starts_with("CURRENT_TIMESTAMP") && !v.starts_with('(') {
                                    Some(format!("({})", v))
                                } else {
                                    Some(v)
                                }
                            } else {
                                Some(d.lit(&v))
                            }
                        }
                    };
                    td.columns.push(c);
                }
                if td.columns.is_empty() {
                    return Err(format!("Table {} not found", t.name));
                }
                let r = self.query(&format!(
                    "SELECT INDEX_NAME, NON_UNIQUE, COLUMN_NAME, INDEX_TYPE, SUB_PART FROM information_schema.STATISTICS \
                     WHERE TABLE_SCHEMA = {} AND TABLE_NAME = {} ORDER BY INDEX_NAME = 'PRIMARY' DESC, INDEX_NAME, SEQ_IN_INDEX",
                    sl, tl
                ))?;
                for i in 0..r.rows.len() {
                    let name = r.str_at(i, 0);
                    let mut col = r.str_at(i, 2);
                    if let Some(sp) = r.opt_at(i, 4) {
                        col = format!("{}({})", col, sp);
                    }
                    if let Some(ix) = td.indexes.iter_mut().find(|x| x.name == name) {
                        ix.columns.push(col);
                    } else {
                        let method = r.str_at(i, 3);
                        td.indexes.push(IndexDef {
                            primary: name == "PRIMARY",
                            unique: r.str_at(i, 1) == "0",
                            name,
                            columns: vec![col],
                            method,
                        });
                    }
                }
                let r = self.query(&format!(
                    "SELECT k.CONSTRAINT_NAME, k.COLUMN_NAME, k.REFERENCED_TABLE_SCHEMA, k.REFERENCED_TABLE_NAME, k.REFERENCED_COLUMN_NAME, rc.UPDATE_RULE, rc.DELETE_RULE \
                     FROM information_schema.KEY_COLUMN_USAGE k JOIN information_schema.REFERENTIAL_CONSTRAINTS rc \
                     ON rc.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA AND rc.CONSTRAINT_NAME = k.CONSTRAINT_NAME AND rc.TABLE_NAME = k.TABLE_NAME \
                     WHERE k.TABLE_SCHEMA = {} AND k.TABLE_NAME = {} AND k.REFERENCED_TABLE_NAME IS NOT NULL ORDER BY k.CONSTRAINT_NAME, k.ORDINAL_POSITION",
                    sl, tl
                ))?;
                for i in 0..r.rows.len() {
                    let name = r.str_at(i, 0);
                    if let Some(fk) = td.fks.iter_mut().find(|f| f.name == name) {
                        fk.columns.push(r.str_at(i, 1));
                        fk.ref_columns.push(r.str_at(i, 4));
                    } else {
                        td.fks.push(FkDef {
                            name,
                            columns: vec![r.str_at(i, 1)],
                            ref_schema: r.str_at(i, 2),
                            ref_table: r.str_at(i, 3),
                            ref_columns: vec![r.str_at(i, 4)],
                            on_update: r.str_at(i, 5),
                            on_delete: r.str_at(i, 6),
                        });
                    }
                }
                let r = self.query(&format!(
                    "SELECT t.ENGINE, t.TABLE_COLLATION, t.TABLE_COMMENT, t.AUTO_INCREMENT, c.CHARACTER_SET_NAME FROM information_schema.TABLES t \
                     LEFT JOIN information_schema.COLLATION_CHARACTER_SET_APPLICABILITY c ON c.COLLATION_NAME = t.TABLE_COLLATION \
                     WHERE t.TABLE_SCHEMA = {} AND t.TABLE_NAME = {}",
                    sl, tl
                ))?;
                if !r.rows.is_empty() {
                    td.engine = r.str_at(0, 0);
                    td.collation = r.str_at(0, 1);
                    td.comment = r.str_at(0, 2);
                    td.auto_increment = r.i64_at(0, 3);
                    td.charset = r.str_at(0, 4);
                }
                if let Ok(r) = self.query(&format!(
                    "SELECT cc.CONSTRAINT_NAME, cc.CHECK_CLAUSE FROM information_schema.CHECK_CONSTRAINTS cc JOIN information_schema.TABLE_CONSTRAINTS tc \
                     ON tc.CONSTRAINT_SCHEMA = cc.CONSTRAINT_SCHEMA AND tc.CONSTRAINT_NAME = cc.CONSTRAINT_NAME \
                     WHERE tc.TABLE_SCHEMA = {} AND tc.TABLE_NAME = {} AND tc.CONSTRAINT_TYPE = 'CHECK'",
                    sl, tl
                )) {
                    for i in 0..r.rows.len() {
                        td.checks.push((r.str_at(i, 0), r.str_at(i, 1)));
                    }
                }
                if let Ok(r) = self.query(&format!(
                    "SELECT TRIGGER_NAME, CONCAT(ACTION_TIMING, ' ', EVENT_MANIPULATION) FROM information_schema.TRIGGERS WHERE EVENT_OBJECT_SCHEMA = {} AND EVENT_OBJECT_TABLE = {}",
                    sl, tl
                )) {
                    for i in 0..r.rows.len() {
                        td.triggers.push((r.str_at(i, 0), r.str_at(i, 1)));
                    }
                }
            }
            Dialect::Postgres => {
                let reg = d.lit(&t.sql(d));
                let r = self.query(&format!(
                    "SELECT a.attname, format_type(a.atttypid, a.atttypmod), a.attnotnull, pg_get_expr(ad.adbin, ad.adrelid), col_description(a.attrelid, a.attnum), \
                     COALESCE((SELECT true FROM pg_index i WHERE i.indrelid = a.attrelid AND i.indisprimary AND a.attnum = ANY(i.indkey)), false), \
                     a.attidentity, (SELECT collname FROM pg_collation co WHERE co.oid = a.attcollation AND co.collname <> 'default') \
                     FROM pg_attribute a LEFT JOIN pg_attrdef ad ON ad.adrelid = a.attrelid AND ad.adnum = a.attnum \
                     WHERE a.attrelid = {}::regclass AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum",
                    reg
                ))?;
                for i in 0..r.rows.len() {
                    let mut c = ColumnDef { name: r.str_at(i, 0), ..Default::default() };
                    c.set_full_type(&r.str_at(i, 1));
                    c.not_null = r.str_at(i, 2) == "t" || r.str_at(i, 2) == "true";
                    c.default = r.opt_at(i, 3);
                    c.comment = r.str_at(i, 4);
                    c.pk = r.str_at(i, 5) == "t" || r.str_at(i, 5) == "true";
                    let ident = r.str_at(i, 6);
                    c.auto_inc = !ident.is_empty() || c.default.as_deref().map(|x| x.starts_with("nextval(")).unwrap_or(false);
                    c.collation = r.str_at(i, 7);
                    td.columns.push(c);
                }
                let r = self.query(&format!(
                    "SELECT ic.relname, ix.indisunique, ix.indisprimary, am.amname, \
                     (SELECT string_agg(COALESCE(a.attname, '(expr)'), ',' ORDER BY k.n) FROM unnest(ix.indkey) WITH ORDINALITY k(attnum, n) \
                      LEFT JOIN pg_attribute a ON a.attrelid = ix.indrelid AND a.attnum = k.attnum) \
                     FROM pg_index ix JOIN pg_class ic ON ic.oid = ix.indexrelid JOIN pg_am am ON am.oid = ic.relam \
                     WHERE ix.indrelid = {}::regclass ORDER BY ix.indisprimary DESC, ic.relname",
                    reg
                ))?;
                for i in 0..r.rows.len() {
                    let ix = IndexDef {
                        name: r.str_at(i, 0),
                        unique: r.str_at(i, 1) == "t",
                        primary: r.str_at(i, 2) == "t",
                        method: r.str_at(i, 3),
                        columns: r.str_at(i, 4).split(',').map(|s| s.to_string()).filter(|s| !s.is_empty()).collect(),
                    };
                    if ix.primary {
                        td.pk_name = ix.name.clone();
                    }
                    td.indexes.push(ix);
                }
                let r = self.query(&format!(
                    "SELECT c.conname, \
                     (SELECT string_agg(a.attname, ',' ORDER BY k.n) FROM unnest(c.conkey) WITH ORDINALITY k(attnum, n) JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.attnum), \
                     nf.nspname, cf.relname, \
                     (SELECT string_agg(a.attname, ',' ORDER BY k.n) FROM unnest(c.confkey) WITH ORDINALITY k(attnum, n) JOIN pg_attribute a ON a.attrelid = c.confrelid AND a.attnum = k.attnum), \
                     c.confupdtype, c.confdeltype \
                     FROM pg_constraint c JOIN pg_class cf ON cf.oid = c.confrelid JOIN pg_namespace nf ON nf.oid = cf.relnamespace \
                     WHERE c.contype = 'f' AND c.conrelid = {}::regclass ORDER BY c.conname",
                    reg
                ))?;
                for i in 0..r.rows.len() {
                    td.fks.push(FkDef {
                        name: r.str_at(i, 0),
                        columns: r.str_at(i, 1).split(',').map(|s| s.to_string()).collect(),
                        ref_schema: r.str_at(i, 2),
                        ref_table: r.str_at(i, 3),
                        ref_columns: r.str_at(i, 4).split(',').map(|s| s.to_string()).collect(),
                        on_update: pg_fk_action(&r.str_at(i, 5)),
                        on_delete: pg_fk_action(&r.str_at(i, 6)),
                    });
                }
                let r = self.query(&format!(
                    "SELECT conname, pg_get_constraintdef(oid) FROM pg_constraint WHERE contype = 'c' AND conrelid = {}::regclass",
                    reg
                ))?;
                for i in 0..r.rows.len() {
                    let mut def = r.str_at(i, 1);
                    if def.starts_with("CHECK ") {
                        def = def[6..].to_string();
                    }
                    td.checks.push((r.str_at(i, 0), def));
                }
                if let Ok(Some(c)) = self.scalar(&format!("SELECT obj_description({}::regclass, 'pg_class')", reg)) {
                    td.comment = c;
                }
                if let Ok(r) = self.query(&format!("SELECT tgname, pg_get_triggerdef(oid) FROM pg_trigger WHERE tgrelid = {}::regclass AND NOT tgisinternal", reg)) {
                    for i in 0..r.rows.len() {
                        td.triggers.push((r.str_at(i, 0), r.str_at(i, 1)));
                    }
                }
            }
            Dialect::Sqlite => {
                let qn = d.lit(&t.name);
                let sql = self.scalar(&format!("SELECT sql FROM sqlite_master WHERE name = {}", qn))?.unwrap_or_default();
                let autoinc = sql.to_ascii_uppercase().contains("AUTOINCREMENT");
                let r = self.query(&format!("PRAGMA table_info({})", qn))?;
                let pk_count = (0..r.rows.len()).filter(|i| r.i64_at(*i, 5).unwrap_or(0) > 0).count();
                for i in 0..r.rows.len() {
                    let mut c = ColumnDef { name: r.str_at(i, 1), ..Default::default() };
                    c.set_full_type(&r.str_at(i, 2));
                    c.not_null = r.i64_at(i, 3) == Some(1);
                    c.default = r.opt_at(i, 4);
                    c.pk = r.i64_at(i, 5).unwrap_or(0) > 0;
                    c.auto_inc = c.pk && pk_count == 1 && (autoinc || c.data_type.eq_ignore_ascii_case("integer"));
                    if c.pk {
                        c.not_null = true;
                    }
                    td.columns.push(c);
                }
                if td.columns.is_empty() {
                    return Err(format!("Table {} not found", t.name));
                }
                let r = self.query(&format!("PRAGMA index_list({})", qn))?;
                for i in 0..r.rows.len() {
                    let name = r.str_at(i, 1);
                    let origin = r.str_at(i, 3);
                    if origin == "pk" {
                        continue;
                    }
                    let cols = self.query(&format!("PRAGMA index_info({})", d.lit(&name)))?;
                    td.indexes.push(IndexDef {
                        name: name.clone(),
                        unique: r.i64_at(i, 2) == Some(1),
                        primary: false,
                        method: if origin == "u" { "constraint".into() } else { String::new() },
                        columns: (0..cols.rows.len()).map(|j| cols.str_at(j, 2)).collect(),
                    });
                }
                let r = self.query(&format!("PRAGMA foreign_key_list({})", qn))?;
                for i in 0..r.rows.len() {
                    let id = r.str_at(i, 0);
                    let name = format!("fk_{}_{}", t.name, id);
                    if let Some(fk) = td.fks.iter_mut().find(|f| f.name == name) {
                        fk.columns.push(r.str_at(i, 3));
                        fk.ref_columns.push(r.str_at(i, 4));
                    } else {
                        td.fks.push(FkDef {
                            name,
                            columns: vec![r.str_at(i, 3)],
                            ref_schema: String::new(),
                            ref_table: r.str_at(i, 2),
                            ref_columns: vec![r.str_at(i, 4)],
                            on_update: r.str_at(i, 5),
                            on_delete: r.str_at(i, 6),
                        });
                    }
                }
            }
        }
        Ok(td)
    }

    /// Bulk column listing for a whole schema: (table, columns) — used by the
    /// ER diagram, code completion, sync and search.
    pub fn schema_columns(&self, schema: Option<&str>) -> R<Vec<(String, Vec<ColumnDef>)>> {
        let d = self.dialect();
        let mut out: Vec<(String, Vec<ColumnDef>)> = Vec::new();
        let mut push = |t: String, c: ColumnDef| {
            if let Some(last) = out.last_mut() {
                if last.0 == t {
                    last.1.push(c);
                    return;
                }
            }
            out.push((t, vec![c]));
        };
        match d {
            Dialect::MySql => {
                let db = schema.map(|s| s.to_string()).unwrap_or(self.database.clone());
                let r = self.query(&format!(
                    "SELECT TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_KEY, EXTRA, COLUMN_COMMENT FROM information_schema.COLUMNS \
                     WHERE TABLE_SCHEMA = {} ORDER BY TABLE_NAME, ORDINAL_POSITION",
                    d.lit(&db)
                ))?;
                for i in 0..r.rows.len() {
                    let mut c = ColumnDef { name: r.str_at(i, 1), ..Default::default() };
                    c.set_full_type(&r.str_at(i, 2));
                    c.not_null = r.str_at(i, 3) == "NO";
                    c.pk = r.str_at(i, 4) == "PRI";
                    c.auto_inc = r.str_at(i, 5).contains("auto_increment");
                    c.comment = r.str_at(i, 6);
                    push(r.str_at(i, 0), c);
                }
            }
            Dialect::Postgres => {
                let r = self.query(&format!(
                    "SELECT c.relname, a.attname, format_type(a.atttypid, a.atttypmod), a.attnotnull, \
                     COALESCE((SELECT true FROM pg_index i WHERE i.indrelid = a.attrelid AND i.indisprimary AND a.attnum = ANY(i.indkey)), false), \
                     col_description(a.attrelid, a.attnum) \
                     FROM pg_attribute a JOIN pg_class c ON c.oid = a.attrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
                     WHERE n.nspname = {} AND c.relkind IN ('r','p','v','m','f') AND a.attnum > 0 AND NOT a.attisdropped ORDER BY c.relname, a.attnum",
                    d.lit(schema.unwrap_or("public"))
                ))?;
                for i in 0..r.rows.len() {
                    let mut c = ColumnDef { name: r.str_at(i, 1), ..Default::default() };
                    c.set_full_type(&r.str_at(i, 2));
                    c.not_null = r.str_at(i, 3) == "t";
                    c.pk = r.str_at(i, 4) == "t";
                    c.comment = r.str_at(i, 5);
                    push(r.str_at(i, 0), c);
                }
            }
            Dialect::Sqlite => {
                let r = self.query("SELECT name FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY name")?;
                for i in 0..r.rows.len() {
                    let t = r.str_at(i, 0);
                    let ti = self.query(&format!("PRAGMA table_info({})", d.lit(&t)))?;
                    for j in 0..ti.rows.len() {
                        let mut c = ColumnDef { name: ti.str_at(j, 1), ..Default::default() };
                        c.set_full_type(&ti.str_at(j, 2));
                        c.not_null = ti.i64_at(j, 3) == Some(1);
                        c.pk = ti.i64_at(j, 5).unwrap_or(0) > 0;
                        push(t.clone(), c);
                    }
                }
            }
        }
        Ok(out)
    }

    /// All foreign keys of a schema: (table, fk).
    pub fn schema_fks(&self, schema: Option<&str>) -> R<Vec<(String, FkDef)>> {
        let d = self.dialect();
        let mut out: Vec<(String, FkDef)> = Vec::new();
        match d {
            Dialect::MySql => {
                let db = schema.map(|s| s.to_string()).unwrap_or(self.database.clone());
                let r = self.query(&format!(
                    "SELECT TABLE_NAME, CONSTRAINT_NAME, COLUMN_NAME, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME FROM information_schema.KEY_COLUMN_USAGE \
                     WHERE TABLE_SCHEMA = {} AND REFERENCED_TABLE_NAME IS NOT NULL ORDER BY TABLE_NAME, CONSTRAINT_NAME, ORDINAL_POSITION",
                    d.lit(&db)
                ))?;
                for i in 0..r.rows.len() {
                    let (t, n) = (r.str_at(i, 0), r.str_at(i, 1));
                    if let Some((_, fk)) = out.iter_mut().find(|(tt, f)| *tt == t && f.name == n) {
                        fk.columns.push(r.str_at(i, 2));
                        fk.ref_columns.push(r.str_at(i, 4));
                    } else {
                        out.push((t, FkDef { name: n, columns: vec![r.str_at(i, 2)], ref_table: r.str_at(i, 3), ref_columns: vec![r.str_at(i, 4)], ..Default::default() }));
                    }
                }
            }
            Dialect::Postgres => {
                let r = self.query(&format!(
                    "SELECT cl.relname, c.conname, \
                     (SELECT string_agg(a.attname, ',' ORDER BY k.n) FROM unnest(c.conkey) WITH ORDINALITY k(attnum, n) JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.attnum), \
                     cf.relname, \
                     (SELECT string_agg(a.attname, ',' ORDER BY k.n) FROM unnest(c.confkey) WITH ORDINALITY k(attnum, n) JOIN pg_attribute a ON a.attrelid = c.confrelid AND a.attnum = k.attnum) \
                     FROM pg_constraint c JOIN pg_class cl ON cl.oid = c.conrelid JOIN pg_namespace n ON n.oid = cl.relnamespace JOIN pg_class cf ON cf.oid = c.confrelid \
                     WHERE c.contype = 'f' AND n.nspname = {}",
                    d.lit(schema.unwrap_or("public"))
                ))?;
                for i in 0..r.rows.len() {
                    out.push((
                        r.str_at(i, 0),
                        FkDef {
                            name: r.str_at(i, 1),
                            columns: r.str_at(i, 2).split(',').map(String::from).collect(),
                            ref_table: r.str_at(i, 3),
                            ref_columns: r.str_at(i, 4).split(',').map(String::from).collect(),
                            ..Default::default()
                        },
                    ));
                }
            }
            Dialect::Sqlite => {
                let r = self.query("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")?;
                for i in 0..r.rows.len() {
                    let t = r.str_at(i, 0);
                    let f = self.query(&format!("PRAGMA foreign_key_list({})", d.lit(&t)))?;
                    for j in 0..f.rows.len() {
                        let n = format!("fk_{}_{}", t, f.str_at(j, 0));
                        if let Some((_, fk)) = out.iter_mut().find(|(tt, x)| *tt == t && x.name == n) {
                            fk.columns.push(f.str_at(j, 3));
                            fk.ref_columns.push(f.str_at(j, 4));
                        } else {
                            out.push((t.clone(), FkDef { name: n, columns: vec![f.str_at(j, 3)], ref_table: f.str_at(j, 2), ref_columns: vec![f.str_at(j, 4)], ..Default::default() }));
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    /// DDL of an object.
    pub fn ddl(&self, schema: Option<&str>, name: &str, kind: ObjKind, extra: &str) -> R<String> {
        let d = self.dialect();
        let tref = TableRef::new(self.default_schema(schema), name);
        match d {
            Dialect::MySql => {
                let (sql, col) = match kind {
                    ObjKind::Table => (format!("SHOW CREATE TABLE {}", tref.sql(d)), 1),
                    ObjKind::View => (format!("SHOW CREATE VIEW {}", tref.sql(d)), 1),
                    ObjKind::Function => (format!("SHOW CREATE FUNCTION {}", tref.sql(d)), 2),
                    ObjKind::Procedure => (format!("SHOW CREATE PROCEDURE {}", tref.sql(d)), 2),
                    ObjKind::Trigger => (format!("SHOW CREATE TRIGGER {}", tref.sql(d)), 2),
                    ObjKind::Event => (format!("SHOW CREATE EVENT {}", tref.sql(d)), 3),
                    ObjKind::Sequence => (format!("SHOW CREATE SEQUENCE {}", tref.sql(d)), 1),
                };
                let r = self.query(&sql)?;
                Ok(r.str_at(0, col))
            }
            Dialect::Postgres => match kind {
                ObjKind::Table => {
                    let td = self.table_def(&tref)?;
                    Ok(crate::sqlgen::create_table(d, &tref, &td, true))
                }
                ObjKind::View => {
                    let mat = self.scalar(&format!("SELECT relkind FROM pg_class WHERE oid = {}::regclass", d.lit(&tref.sql(d))))?.unwrap_or_default() == "m";
                    let def = self.scalar(&format!("SELECT pg_get_viewdef({}::regclass, true)", d.lit(&tref.sql(d))))?.unwrap_or_default();
                    Ok(format!("CREATE {}VIEW {} AS\n{}", if mat { "MATERIALIZED " } else { "OR REPLACE " }, tref.sql(d), def))
                }
                ObjKind::Function | ObjKind::Procedure => {
                    let sig = format!("{}({})", tref.sql(d), extra);
                    Ok(self.scalar(&format!("SELECT pg_get_functiondef({}::regprocedure)", d.lit(&sig)))?.unwrap_or_default())
                }
                ObjKind::Trigger => Ok(self
                    .scalar(&format!(
                        "SELECT pg_get_triggerdef(t.oid, true) FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid JOIN pg_namespace n ON n.oid = c.relnamespace WHERE t.tgname = {} AND n.nspname = {}",
                        d.lit(name),
                        d.lit(tref.schema.as_deref().unwrap_or("public"))
                    ))?
                    .unwrap_or_default()),
                ObjKind::Sequence => {
                    let r = self.query(&format!(
                        "SELECT start_value, increment_by, min_value, max_value, cycle FROM pg_sequences WHERE schemaname = {} AND sequencename = {}",
                        d.lit(tref.schema.as_deref().unwrap_or("public")),
                        d.lit(name)
                    ))?;
                    Ok(format!(
                        "CREATE SEQUENCE {} START {} INCREMENT {} MINVALUE {} MAXVALUE {}{};",
                        tref.sql(d),
                        r.str_at(0, 0),
                        r.str_at(0, 1),
                        r.str_at(0, 2),
                        r.str_at(0, 3),
                        if r.str_at(0, 4) == "t" { " CYCLE" } else { "" }
                    ))
                }
                ObjKind::Event => Ok(String::new()),
            },
            Dialect::Sqlite => Ok(self.scalar(&format!("SELECT sql FROM sqlite_master WHERE name = {}", d.lit(name)))?.unwrap_or_default() + ";"),
        }
    }

    pub fn processes(&self) -> R<Vec<ProcessInfo>> {
        match self.dialect() {
            Dialect::MySql => {
                let r = self.query("SHOW FULL PROCESSLIST")?;
                Ok((0..r.rows.len())
                    .map(|i| ProcessInfo {
                        id: r.str_at(i, 0),
                        user: r.str_at(i, 1),
                        host: r.str_at(i, 2),
                        db: r.str_at(i, 3),
                        command: r.str_at(i, 4),
                        time: r.str_at(i, 5),
                        state: r.str_at(i, 6),
                        info: r.str_at(i, 7),
                    })
                    .collect())
            }
            Dialect::Postgres => {
                let r = self.query(
                    "SELECT pid, usename, COALESCE(client_addr::text, 'local'), datname, backend_type, \
                     COALESCE(EXTRACT(EPOCH FROM (now() - query_start))::bigint::text, ''), state, query FROM pg_stat_activity ORDER BY pid",
                )?;
                Ok((0..r.rows.len())
                    .map(|i| ProcessInfo {
                        id: r.str_at(i, 0),
                        user: r.str_at(i, 1),
                        host: r.str_at(i, 2),
                        db: r.str_at(i, 3),
                        command: r.str_at(i, 4),
                        time: r.str_at(i, 5),
                        state: r.str_at(i, 6),
                        info: r.str_at(i, 7),
                    })
                    .collect())
            }
            Dialect::Sqlite => Ok(vec![]),
        }
    }

    pub fn kill(&self, id: &str, query_only: bool) -> R<()> {
        let id: i64 = id.parse().map_err(|_| "bad id")?;
        match self.dialect() {
            Dialect::MySql => self.exec(&format!("KILL {}{}", if query_only { "QUERY " } else { "" }, id)).map(|_| ()),
            Dialect::Postgres => self
                .exec(&format!("SELECT {}({})", if query_only { "pg_cancel_backend" } else { "pg_terminate_backend" }, id))
                .map(|_| ()),
            Dialect::Sqlite => Err("Not supported for SQLite".into()),
        }
    }
}

fn pg_fk_action(c: &str) -> String {
    match c {
        "a" => "NO ACTION",
        "r" => "RESTRICT",
        "c" => "CASCADE",
        "n" => "SET NULL",
        "d" => "SET DEFAULT",
        _ => "NO ACTION",
    }
    .to_string()
}

// ---------------------------------------------------------------------------
// Driver-specific execution
// ---------------------------------------------------------------------------

fn my_exec(c: &mut mysql::Conn, sql: &str, max_rows: usize) -> R<Vec<QueryResult>> {
    use mysql::consts::ColumnType as CT;
    use mysql::prelude::Queryable;
    let mut out = Vec::new();
    let mut res = c.query_iter(sql).map_err(my_err)?;
    while let Some(set) = res.iter() {
        let cols: Vec<ColMeta> = set
            .columns()
            .as_ref()
            .iter()
            .map(|col| {
                let t = col.column_type();
                let numeric = matches!(
                    t,
                    CT::MYSQL_TYPE_TINY
                        | CT::MYSQL_TYPE_SHORT
                        | CT::MYSQL_TYPE_LONG
                        | CT::MYSQL_TYPE_INT24
                        | CT::MYSQL_TYPE_LONGLONG
                        | CT::MYSQL_TYPE_DECIMAL
                        | CT::MYSQL_TYPE_NEWDECIMAL
                        | CT::MYSQL_TYPE_FLOAT
                        | CT::MYSQL_TYPE_DOUBLE
                        | CT::MYSQL_TYPE_YEAR
                );
                let binary = col.character_set() == 63
                    && matches!(
                        t,
                        CT::MYSQL_TYPE_BLOB
                            | CT::MYSQL_TYPE_TINY_BLOB
                            | CT::MYSQL_TYPE_MEDIUM_BLOB
                            | CT::MYSQL_TYPE_LONG_BLOB
                            | CT::MYSQL_TYPE_VAR_STRING
                            | CT::MYSQL_TYPE_STRING
                            | CT::MYSQL_TYPE_GEOMETRY
                            | CT::MYSQL_TYPE_BIT
                    );
                ColMeta { name: col.name_str().to_string(), type_name: my_type_name(t), numeric, binary }
            })
            .collect();
        let has_rows = !cols.is_empty();
        let mut rows = Vec::new();
        let mut truncated = false;
        let affected = set.affected_rows();
        let info = set.info_str().to_string();
        for row in set {
            let row = row.map_err(my_err)?;
            if rows.len() >= max_rows {
                truncated = true;
                continue; // drain
            }
            let vals = row.unwrap();
            rows.push(
                vals.into_iter()
                    .enumerate()
                    .map(|(i, v)| match v {
                        mysql::Value::NULL => Cell::Null,
                        mysql::Value::Bytes(b) => {
                            let meta = &cols[i];
                            if meta.binary {
                                Cell::Bytes(b)
                            } else {
                                match String::from_utf8(b) {
                                    Ok(s) => Cell::Text(s),
                                    Err(e) => Cell::Bytes(e.into_bytes()),
                                }
                            }
                        }
                        mysql::Value::Int(i) => Cell::Int(i),
                        mysql::Value::UInt(u) => {
                            if u <= i64::MAX as u64 {
                                Cell::Int(u as i64)
                            } else {
                                Cell::Text(u.to_string())
                            }
                        }
                        mysql::Value::Float(f) => Cell::Float(f as f64),
                        mysql::Value::Double(f) => Cell::Float(f),
                        mysql::Value::Date(y, m, d, h, mi, s, us) => {
                            Cell::Text(if us > 0 { format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:06}", y, m, d, h, mi, s, us) } else { format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", y, m, d, h, mi, s) })
                        }
                        mysql::Value::Time(neg, d, h, m, s, _us) => Cell::Text(format!("{}{:02}:{:02}:{:02}", if neg { "-" } else { "" }, d * 24 + h as u32, m, s)),
                    })
                    .collect(),
            );
        }
        out.push(QueryResult { columns: cols, rows, affected, has_rows, truncated, info, ..Default::default() });
    }
    Ok(out)
}

fn my_type_name(t: mysql::consts::ColumnType) -> String {
    let s = format!("{:?}", t);
    let s = s.trim_start_matches("MYSQL_TYPE_").to_ascii_lowercase();
    match s.as_str() {
        "var_string" | "varchar" => "varchar",
        "string" => "char",
        "longlong" => "bigint",
        "long" => "int",
        "int24" => "mediumint",
        "short" => "smallint",
        "tiny" => "tinyint",
        "newdecimal" | "decimal" => "decimal",
        "blob" | "tiny_blob" | "medium_blob" | "long_blob" => "text/blob",
        "newdate" => "date",
        other => return other.to_string(),
    }
    .to_string()
}

fn pg_exec(c: &mut postgres::Client, sql: &str, max_rows: usize) -> R<Vec<QueryResult>> {
    use postgres::SimpleQueryMessage as M;
    // Try to obtain column types via prepare (gives nice type names); ignore failures.
    let mut types: Vec<(String, String)> = Vec::new();
    if sqlutil::returns_rows(sql) {
        if let Ok(st) = c.prepare(sql) {
            types = st.columns().iter().map(|col| (col.name().to_string(), col.type_().name().to_string())).collect();
        }
    }
    let msgs = c.simple_query(sql).map_err(pg_err)?;
    let mut out = Vec::new();
    let mut cur: Option<QueryResult> = None;
    for m in msgs {
        match m {
            M::RowDescription(cols) => {
                let cols: Vec<ColMeta> = cols
                    .iter()
                    .enumerate()
                    .map(|(i, col)| {
                        let tn = types.get(i).map(|t| t.1.clone()).unwrap_or_default();
                        ColMeta { name: col.name().to_string(), numeric: pg_numeric(&tn), binary: false, type_name: tn }
                    })
                    .collect();
                cur = Some(QueryResult { columns: cols, has_rows: true, ..Default::default() });
            }
            M::Row(row) => {
                if cur.is_none() {
                    let cols = row
                        .columns()
                        .iter()
                        .enumerate()
                        .map(|(i, col)| {
                            let tn = types.get(i).map(|t| t.1.clone()).unwrap_or_default();
                            ColMeta { name: col.name().to_string(), numeric: pg_numeric(&tn), binary: false, type_name: tn }
                        })
                        .collect();
                    cur = Some(QueryResult { columns: cols, has_rows: true, ..Default::default() });
                }
                let q = cur.as_mut().unwrap();
                if q.rows.len() >= max_rows {
                    q.truncated = true;
                    continue;
                }
                let mut v = Vec::with_capacity(row.len());
                for i in 0..row.len() {
                    v.push(match row.get(i) {
                        None => Cell::Null,
                        Some(s) => {
                            let tn = q.columns.get(i).map(|c| c.type_name.as_str()).unwrap_or("");
                            if matches!(tn, "int2" | "int4" | "int8" | "oid") {
                                s.parse::<i64>().map(Cell::Int).unwrap_or_else(|_| Cell::Text(s.to_string()))
                            } else {
                                Cell::Text(s.to_string())
                            }
                        }
                    });
                }
                q.rows.push(v);
            }
            M::CommandComplete(n) => {
                let mut q = cur.take().unwrap_or_default();
                q.affected = n;
                out.push(q);
            }
            _ => {}
        }
    }
    if let Some(q) = cur {
        out.push(q);
    }
    Ok(out)
}

fn pg_numeric(t: &str) -> bool {
    matches!(t, "int2" | "int4" | "int8" | "float4" | "float8" | "numeric" | "money" | "oid")
}

fn lite_exec(c: &mut rusqlite::Connection, sql: &str, max_rows: usize) -> R<Vec<QueryResult>> {
    use rusqlite::types::ValueRef;
    let mut st = c.prepare(sql).map_err(e2s)?;
    let ncol = st.column_count();
    if ncol == 0 {
        let n = st.raw_execute().map_err(e2s)?;
        let _ = n;
        let changes = c.changes();
        return Ok(vec![QueryResult { affected: changes, ..Default::default() }]);
    }
    let cols: Vec<ColMeta> = st
        .columns()
        .iter()
        .map(|col| {
            let t = col.decl_type().unwrap_or("").to_string();
            ColMeta { name: col.name().to_string(), numeric: is_numeric_type(&t), binary: t.to_ascii_lowercase().contains("blob"), type_name: t }
        })
        .collect();
    let mut rows = Vec::new();
    let mut truncated = false;
    let mut q = st.query([]).map_err(e2s)?;
    while let Some(r) = q.next().map_err(e2s)? {
        if rows.len() >= max_rows {
            truncated = true;
            break;
        }
        let mut v = Vec::with_capacity(ncol);
        for i in 0..ncol {
            v.push(match r.get_ref(i).map_err(e2s)? {
                ValueRef::Null => Cell::Null,
                ValueRef::Integer(i) => Cell::Int(i),
                ValueRef::Real(f) => Cell::Float(f),
                ValueRef::Text(t) => Cell::Text(String::from_utf8_lossy(t).to_string()),
                ValueRef::Blob(b) => Cell::Bytes(b.to_vec()),
            });
        }
        rows.push(v);
    }
    Ok(vec![QueryResult { columns: cols, rows, has_rows: true, truncated, ..Default::default() }])
}

/// Quick connection test used by the connection dialog.
pub fn test_connection(cfg: &ConnConfig) -> R<String> {
    let db = Db::new(cfg, &cfg.database);
    let v = db.ping()?;
    db.close();
    Ok(v)
}

#[cfg(test)]
mod itest {
    //! Run with: DBFORGE_IT=1 cargo test itest -- --test-threads=1
    use super::*;
    use crate::sqlgen;

    fn cfgs() -> Vec<(ConnConfig, String)> {
        let my = ConnConfig { kind: DbKind::MariaDb, host: "127.0.0.1".into(), port: 3306, user: "test".into(), password: "test".into(), ..Default::default() };
        let pg = ConnConfig { kind: DbKind::Postgres, host: "127.0.0.1".into(), port: 5432, user: "test".into(), password: "test".into(), ..Default::default() };
        let lite = ConnConfig { kind: DbKind::Sqlite, file: "/tmp/dbforge_it.db".into(), ..Default::default() };
        vec![(my, "shop".into()), (pg, "shop".into()), (lite, "main".into())]
    }

    #[test]
    fn itest_all() {
        if std::env::var("DBFORGE_IT").is_err() {
            return;
        }
        let _ = std::fs::remove_file("/tmp/dbforge_it.db");
        for (cfg, dbn) in cfgs() {
            let db = Db::new(&cfg, &dbn);
            let d = db.dialect();
            println!("== {:?} {}", cfg.kind, db.ping().unwrap());
            if d == Dialect::Sqlite {
                db.exec("CREATE TABLE customers (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, email TEXT UNIQUE, city TEXT)").unwrap();
                db.exec("CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER REFERENCES customers(id), total REAL)").unwrap();
                db.exec("INSERT INTO customers(name,email) VALUES ('a','a@x'),('b','b@x')").unwrap();
            }
            let dbs = db.list_databases().unwrap();
            println!("dbs {:?}", dbs);
            let schema = db.default_schema(None);
            let objs = db.list_objects(schema.as_deref()).unwrap();
            println!("objs {:?}", objs.iter().map(|o| (o.name.clone(), o.kind, o.rows)).collect::<Vec<_>>());
            let t = TableRef::new(schema.clone(), "customers");
            let td = db.table_def(&t).unwrap();
            println!("cols {:?}", td.columns.iter().map(|c| (c.name.clone(), c.full_type(), c.default.clone(), c.pk, c.auto_inc)).collect::<Vec<_>>());
            println!("idx {:?}", td.indexes);
            let ddl = db.ddl(schema.as_deref(), "customers", ObjKind::Table, "").unwrap();
            println!("ddl:\n{}", ddl);
            let to = db.table_def(&TableRef::new(schema.clone(), "orders")).unwrap();
            println!("fks {:?}", to.fks);
            assert!(!to.fks.is_empty());
            // designer round trip: no-op diff must be empty
            let orig: Vec<Option<String>> = td.columns.iter().map(|c| Some(c.name.clone())).collect();
            let noop = sqlgen::alter_table(d, &t, &td, &td, &orig);
            assert!(noop.is_empty(), "noop diff not empty: {:?}", noop);
            // add + rename + index
            let mut nd = td.clone();
            let mut orig2 = orig.clone();
            let mut c = ColumnDef { name: "phone".into(), ..Default::default() };
            c.set_full_type(if d == Dialect::Sqlite { "TEXT" } else { "varchar(30)" });
            nd.columns.push(c);
            orig2.push(None);
            let ci = nd.columns.iter().position(|c| c.name == "city").unwrap();
            nd.columns[ci].name = "town".into();
            nd.indexes.push(IndexDef { name: "idx_customers_town".into(), columns: vec!["town".into()], ..Default::default() });
            let stmts = sqlgen::alter_table(d, &t, &td, &nd, &orig2);
            println!("alter {:?}", stmts);
            for s in &stmts { db.exec(s).unwrap(); }
            let td2 = db.table_def(&t).unwrap();
            assert!(td2.columns.iter().any(|c| c.name == "town"));
            assert!(td2.columns.iter().any(|c| c.name == "phone"));
            // after reload, no diff again
            let orig3: Vec<Option<String>> = td2.columns.iter().map(|c| Some(c.name.clone())).collect();
            let again = sqlgen::alter_table(d, &t, &td2, &td2, &orig3);
            assert!(again.is_empty(), "{:?}", again);
            // revert
            let ti = orig3.iter().position(|o| o.as_deref() == Some("town")).unwrap();
            let mut back = td2.clone();
            back.columns[ti].name = "city".into();
            let pi = back.columns.iter().position(|c| c.name == "phone").unwrap();
            back.columns.remove(pi);
            let mut ob = orig3.clone();
            ob.remove(pi);
            back.indexes.retain(|i| i.name != "idx_customers_town");
            let rs = sqlgen::alter_table(d, &t, &td2, &back, &ob);
            println!("revert {:?}", rs);
            for s in &rs {
                db.exec(s).unwrap();
            }
            // query results
            let r = db.query("SELECT * FROM customers ORDER BY id").unwrap();
            println!("rows {} cols {:?}", r.rows.len(), r.columns.iter().map(|c| (&c.name, &c.type_name, c.numeric)).collect::<Vec<_>>());
            assert!(r.rows.len() >= 2);
            let fks = db.schema_fks(schema.as_deref()).unwrap();
            assert!(!fks.is_empty());
            let sc = db.schema_columns(schema.as_deref()).unwrap();
            assert!(sc.iter().any(|(t, _)| t == "customers"));
            // empty result still has columns
            let e = db.query("SELECT id, name FROM customers WHERE 1=0").unwrap();
            assert_eq!(e.columns.len(), 2, "empty result columns");
            if d != Dialect::Sqlite {
                assert!(!db.processes().unwrap().is_empty());
            }
        }
    }
}
