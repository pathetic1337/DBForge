//! Core data types shared by the whole app: connection settings, result sets,
//! schema metadata and the persisted application configuration.

use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::path::PathBuf;

// ---------------------------------------------------------------------------
// Connections
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum DbKind {
    #[default]
    MySql,
    MariaDb,
    Postgres,
    Sqlite,
}

impl DbKind {
    pub const ALL: [DbKind; 4] = [DbKind::MySql, DbKind::MariaDb, DbKind::Postgres, DbKind::Sqlite];
    pub fn label(self) -> &'static str {
        match self {
            DbKind::MySql => "MySQL",
            DbKind::MariaDb => "MariaDB",
            DbKind::Postgres => "PostgreSQL",
            DbKind::Sqlite => "SQLite",
        }
    }
    pub fn default_port(self) -> u16 {
        match self {
            DbKind::MySql | DbKind::MariaDb => 3306,
            DbKind::Postgres => 5432,
            DbKind::Sqlite => 0,
        }
    }
    pub fn dialect(self) -> Dialect {
        match self {
            DbKind::MySql | DbKind::MariaDb => Dialect::MySql,
            DbKind::Postgres => Dialect::Postgres,
            DbKind::Sqlite => Dialect::Sqlite,
        }
    }
    pub fn color(self) -> [u8; 3] {
        match self {
            DbKind::MySql => [61, 196, 80],
            DbKind::MariaDb => [196, 150, 100],
            DbKind::Postgres => [60, 120, 230],
            DbKind::Sqlite => [90, 210, 200],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dialect {
    MySql,
    Postgres,
    Sqlite,
}

impl Dialect {
    /// Quote an identifier.
    pub fn q(self, ident: &str) -> String {
        match self {
            Dialect::MySql => format!("`{}`", ident.replace('`', "``")),
            _ => format!("\"{}\"", ident.replace('"', "\"\"")),
        }
    }
    /// Quote a string literal.
    pub fn lit(self, s: &str) -> String {
        match self {
            Dialect::MySql => {
                let mut o = String::with_capacity(s.len() + 2);
                o.push('\'');
                for ch in s.chars() {
                    match ch {
                        '\\' => o.push_str("\\\\"),
                        '\'' => o.push_str("''"),
                        '\0' => o.push_str("\\0"),
                        _ => o.push(ch),
                    }
                }
                o.push('\'');
                o
            }
            _ => format!("'{}'", s.replace('\'', "''")),
        }
    }
    pub fn bytes_lit(self, b: &[u8]) -> String {
        let hex: String = b.iter().map(|x| format!("{:02X}", x)).collect();
        match self {
            Dialect::Postgres => format!("'\\x{}'::bytea", hex),
            _ => format!("X'{}'", hex),
        }
    }
    pub fn cell_lit(self, c: &Cell) -> String {
        match c {
            Cell::Null => "NULL".into(),
            Cell::Int(i) => i.to_string(),
            Cell::Float(f) => {
                if f.is_finite() {
                    f.to_string()
                } else {
                    "NULL".into()
                }
            }
            Cell::Text(s) => self.lit(s),
            Cell::Bytes(b) => self.bytes_lit(b),
        }
    }
    pub fn limit(self, limit: usize, offset: usize) -> String {
        if offset > 0 {
            format!(" LIMIT {} OFFSET {}", limit, offset)
        } else {
            format!(" LIMIT {}", limit)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ConnConfig {
    pub id: String,
    pub name: String,
    pub kind: DbKind,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub save_password: bool,
    /// Default/initial database (MySQL default schema, PostgreSQL maintenance DB).
    pub database: String,
    /// SQLite file path.
    pub file: String,
    pub ssl: bool,
    pub ssl_skip_verify: bool,
    /// Optional colour tag shown in the tree and tabs (0,0,0 = none).
    pub color: [u8; 3],
    pub group: String,
    /// Only show these databases in the tree (comma separated, empty = all).
    pub db_filter: String,
    pub show_system_dbs: bool,
}

impl Default for ConnConfig {
    fn default() -> Self {
        ConnConfig {
            id: new_id(),
            name: String::new(),
            kind: DbKind::MySql,
            host: "localhost".into(),
            port: 3306,
            user: "root".into(),
            password: String::new(),
            save_password: true,
            database: String::new(),
            file: String::new(),
            ssl: false,
            ssl_skip_verify: true,
            color: [0, 0, 0],
            group: String::new(),
            db_filter: String::new(),
            show_system_dbs: false,
        }
    }
}

impl ConnConfig {
    pub fn dialect(&self) -> Dialect {
        self.kind.dialect()
    }
    /// Parse a connection URI such as `mysql://user:pass@host:3306/db`,
    /// `postgres://...`, `mariadb://...` or `sqlite:///path/to/file.db`.
    pub fn from_uri(uri: &str) -> Result<ConnConfig, String> {
        let uri = uri.trim();
        let (scheme, rest) = uri.split_once("://").ok_or("URI must look like scheme://user:pass@host:port/db")?;
        let kind = match scheme.to_ascii_lowercase().as_str() {
            "mysql" => DbKind::MySql,
            "mariadb" => DbKind::MariaDb,
            "postgres" | "postgresql" | "pg" => DbKind::Postgres,
            "sqlite" | "sqlite3" | "file" => DbKind::Sqlite,
            s => return Err(format!("Unsupported scheme '{}'", s)),
        };
        let mut c = ConnConfig { kind, port: kind.default_port(), ..Default::default() };
        if kind == DbKind::Sqlite {
            let p = rest.trim_start_matches('/');
            // keep windows drive paths (C:/..) and absolute unix paths
            c.file = if p.len() > 1 && p.as_bytes()[1] == b':' { p.to_string() } else { format!("/{}", p) };
            c.name = std::path::Path::new(&c.file).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or("sqlite".into());
            return Ok(c);
        }
        let (auth_host, path) = match rest.split_once('/') {
            Some((a, p)) => (a, p),
            None => (rest, ""),
        };
        let (auth, hostport) = match auth_host.rsplit_once('@') {
            Some((a, h)) => (Some(a), h),
            None => (None, auth_host),
        };
        if let Some(a) = auth {
            match a.split_once(':') {
                Some((u, p)) => {
                    c.user = url_decode(u);
                    c.password = url_decode(p);
                }
                None => c.user = url_decode(a),
            }
        }
        match hostport.rsplit_once(':') {
            Some((h, p)) if !h.is_empty() => {
                c.host = h.trim_matches(|ch| ch == '[' || ch == ']').to_string();
                c.port = p.parse().map_err(|_| "Invalid port")?;
            }
            _ => c.host = hostport.to_string(),
        }
        let path = path.split('?').next().unwrap_or("");
        c.database = url_decode(path);
        if path_has_ssl(uri) {
            c.ssl = true;
        }
        c.name = format!("{}@{}", c.user, c.host);
        Ok(c)
    }
}

fn path_has_ssl(uri: &str) -> bool {
    let l = uri.to_ascii_lowercase();
    l.contains("sslmode=require") || l.contains("ssl=true") || l.contains("ssl-mode=required")
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn new_id() -> String {
    use rand::Rng;
    let mut r = rand::thread_rng();
    format!("{:016x}", r.gen::<u64>())
}

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
}

impl Cell {
    pub fn is_null(&self) -> bool {
        matches!(self, Cell::Null)
    }
    /// Short display string used in grids.
    pub fn display(&self) -> Cow<'_, str> {
        match self {
            Cell::Null => Cow::Borrowed("(NULL)"),
            Cell::Int(i) => Cow::Owned(i.to_string()),
            Cell::Float(f) => Cow::Owned(f.to_string()),
            Cell::Text(s) => {
                if s.len() > 300 || s.contains('\n') {
                    let mut t: String = s.chars().take(300).collect();
                    t = t.replace(['\n', '\r'], " ");
                    if s.chars().count() > 300 {
                        t.push('…');
                    }
                    Cow::Owned(t)
                } else {
                    Cow::Borrowed(s.as_str())
                }
            }
            Cell::Bytes(b) => {
                if let Some(k) = image_kind(b) {
                    Cow::Owned(format!("({} image, {} bytes)", k, b.len()))
                } else {
                    Cow::Owned(format!("(BLOB) {} bytes", b.len()))
                }
            }
        }
    }
    /// Full text value used for editing and export ("" for NULL).
    pub fn as_text(&self) -> Cow<'_, str> {
        match self {
            Cell::Null => Cow::Borrowed(""),
            Cell::Int(i) => Cow::Owned(i.to_string()),
            Cell::Float(f) => Cow::Owned(f.to_string()),
            Cell::Text(s) => Cow::Borrowed(s.as_str()),
            Cell::Bytes(b) => match std::str::from_utf8(b) {
                Ok(s) => Cow::Borrowed(s),
                Err(_) => Cow::Owned(hex(b)),
            },
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Cell::Int(i) => Some(*i as f64),
            Cell::Float(f) => Some(*f),
            Cell::Text(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Cell::Null => serde_json::Value::Null,
            Cell::Int(i) => serde_json::Value::from(*i),
            Cell::Float(f) => serde_json::Number::from_f64(*f).map(serde_json::Value::Number).unwrap_or(serde_json::Value::Null),
            Cell::Text(s) => serde_json::Value::String(s.clone()),
            Cell::Bytes(b) => serde_json::Value::String(hex(b)),
        }
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02X}", x)).collect()
}

pub fn image_kind(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("PNG")
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("JPEG")
    } else if b.starts_with(b"GIF8") {
        Some("GIF")
    } else if b.starts_with(b"BM") && b.len() > 54 {
        Some("BMP")
    } else {
        None
    }
}

#[derive(Clone, Debug, Default)]
pub struct ColMeta {
    pub name: String,
    pub type_name: String,
    pub numeric: bool,
    pub binary: bool,
}

#[derive(Clone, Debug, Default)]
pub struct QueryResult {
    pub sql: String,
    pub columns: Vec<ColMeta>,
    pub rows: Vec<Vec<Cell>>,
    pub affected: u64,
    pub elapsed_ms: f64,
    /// true when the statement produced a result set (even an empty one)
    pub has_rows: bool,
    pub truncated: bool,
    pub info: String,
}

impl QueryResult {
    pub fn col_index(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.name.eq_ignore_ascii_case(name))
    }
    pub fn get(&self, row: usize, name: &str) -> Option<&Cell> {
        let i = self.col_index(name)?;
        self.rows.get(row)?.get(i)
    }
    pub fn str_at(&self, row: usize, col: usize) -> String {
        self.rows.get(row).and_then(|r| r.get(col)).map(|c| c.as_text().to_string()).unwrap_or_default()
    }
    pub fn opt_at(&self, row: usize, col: usize) -> Option<String> {
        match self.rows.get(row).and_then(|r| r.get(col)) {
            None | Some(Cell::Null) => None,
            Some(c) => Some(c.as_text().to_string()),
        }
    }
    pub fn i64_at(&self, row: usize, col: usize) -> Option<i64> {
        self.rows.get(row).and_then(|r| r.get(col)).and_then(|c| match c {
            Cell::Int(i) => Some(*i),
            Cell::Float(f) => Some(*f as i64),
            Cell::Text(s) => s.trim().parse::<f64>().ok().map(|f| f as i64),
            _ => None,
        })
    }
}

// ---------------------------------------------------------------------------
// Schema metadata
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ObjKind {
    Table,
    View,
    Function,
    Procedure,
    Trigger,
    Event,
    Sequence,
}

impl ObjKind {
    pub fn label(self) -> &'static str {
        match self {
            ObjKind::Table => "Table",
            ObjKind::View => "View",
            ObjKind::Function => "Function",
            ObjKind::Procedure => "Procedure",
            ObjKind::Trigger => "Trigger",
            ObjKind::Event => "Event",
            ObjKind::Sequence => "Sequence",
        }
    }
    pub fn plural(self) -> &'static str {
        match self {
            ObjKind::Table => "Tables",
            ObjKind::View => "Views",
            ObjKind::Function => "Functions",
            ObjKind::Procedure => "Procedures",
            ObjKind::Trigger => "Triggers",
            ObjKind::Event => "Events",
            ObjKind::Sequence => "Sequences",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ObjInfo {
    pub name: String,
    pub kind: ObjKind,
    pub rows: Option<i64>,
    pub size: Option<i64>,
    pub engine: String,
    pub created: String,
    pub updated: String,
    pub comment: String,
    pub collation: String,
    pub auto_increment: Option<i64>,
    /// For triggers: the table; for routines: argument list
    pub extra: String,
}

impl ObjInfo {
    pub fn new(name: impl Into<String>, kind: ObjKind) -> Self {
        ObjInfo {
            name: name.into(),
            kind,
            rows: None,
            size: None,
            engine: String::new(),
            created: String::new(),
            updated: String::new(),
            comment: String::new(),
            collation: String::new(),
            auto_increment: None,
            extra: String::new(),
        }
    }
}

/// Reference to a table-like object inside the database a `Db` is bound to.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TableRef {
    /// MySQL: database name, PostgreSQL: schema name, SQLite: None
    pub schema: Option<String>,
    pub name: String,
}

impl TableRef {
    pub fn new(schema: Option<String>, name: impl Into<String>) -> Self {
        TableRef { schema, name: name.into() }
    }
    pub fn sql(&self, d: Dialect) -> String {
        match &self.schema {
            Some(s) if !s.is_empty() && d != Dialect::Sqlite => format!("{}.{}", d.q(s), d.q(&self.name)),
            _ => d.q(&self.name),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct ColumnDef {
    pub name: String,
    pub data_type: String,
    pub length: String,
    pub scale: String,
    pub unsigned: bool,
    pub not_null: bool,
    pub pk: bool,
    pub auto_inc: bool,
    /// Raw SQL default expression (already quoted for strings), None = no default.
    pub default: Option<String>,
    pub comment: String,
    pub on_update: String,
    pub collation: String,
}

impl ColumnDef {
    pub fn full_type(&self) -> String {
        let mut t = self.data_type.clone();
        if !self.length.trim().is_empty() {
            if !self.scale.trim().is_empty() {
                t = format!("{}({},{})", t, self.length.trim(), self.scale.trim());
            } else {
                t = format!("{}({})", t, self.length.trim());
            }
        }
        if self.unsigned {
            t.push_str(" unsigned");
        }
        t
    }
    /// Split a full type such as `decimal(10,2) unsigned` into its parts.
    pub fn set_full_type(&mut self, full: &str) {
        let full = full.trim();
        let lower = full.to_ascii_lowercase();
        self.unsigned = lower.contains(" unsigned");
        if let (Some(a), Some(b)) = (full.find('('), full.rfind(')')) {
            if b > a {
                let base = full[..a].trim();
                let after = full[b + 1..].trim();
                let inner = &full[a + 1..b];
                let after_clean = after.replace("unsigned", "").replace("zerofill", "").replace("UNSIGNED", "").trim().to_string();
                self.data_type = if after_clean.is_empty() { base.to_string() } else { format!("{} {}", base, after_clean) };
                let is_enum = base.eq_ignore_ascii_case("enum") || base.eq_ignore_ascii_case("set");
                if !is_enum {
                    if let Some((l, s)) = inner.split_once(',') {
                        self.length = l.trim().to_string();
                        self.scale = s.trim().to_string();
                        return;
                    }
                }
                self.length = inner.to_string();
                self.scale.clear();
                return;
            }
        }
        self.data_type = full.replace(" unsigned", "").replace(" UNSIGNED", "").replace(" zerofill", "").trim().to_string();
        self.length.clear();
        self.scale.clear();
    }
    pub fn is_numeric(&self) -> bool {
        is_numeric_type(&self.data_type)
    }
}

pub fn is_numeric_type(t: &str) -> bool {
    let t = t.to_ascii_lowercase();
    ["int", "decimal", "numeric", "float", "double", "real", "serial", "money", "bit", "bool", "number"].iter().any(|k| t.contains(k))
        && !t.contains("interval")
        && !t.contains("point")
}

pub fn is_text_type(t: &str) -> bool {
    let t = t.to_ascii_lowercase();
    ["char", "text", "clob", "string", "enum", "set", "json", "uuid", "citext", "xml"].iter().any(|k| t.contains(k))
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct IndexDef {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
    pub primary: bool,
    /// BTREE / HASH / FULLTEXT / SPATIAL / GIN...
    pub method: String,
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct FkDef {
    pub name: String,
    pub columns: Vec<String>,
    pub ref_schema: String,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
    pub on_update: String,
    pub on_delete: String,
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct TableDef {
    pub name: String,
    pub columns: Vec<ColumnDef>,
    pub indexes: Vec<IndexDef>,
    pub fks: Vec<FkDef>,
    pub comment: String,
    pub engine: String,
    pub charset: String,
    pub collation: String,
    pub auto_increment: Option<i64>,
    pub pk_name: String,
    pub checks: Vec<(String, String)>,
    pub triggers: Vec<(String, String)>,
}

impl TableDef {
    pub fn pk_columns(&self) -> Vec<String> {
        self.columns.iter().filter(|c| c.pk).map(|c| c.name.clone()).collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProcessInfo {
    pub id: String,
    pub user: String,
    pub host: String,
    pub db: String,
    pub command: String,
    pub time: String,
    pub state: String,
    pub info: String,
}

// ---------------------------------------------------------------------------
// Persisted configuration
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Snippet {
    pub name: String,
    pub sql: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HistoryEntry {
    pub time: String,
    pub conn: String,
    pub db: String,
    pub sql: String,
    pub ok: bool,
    pub ms: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedQuery {
    pub id: String,
    pub name: String,
    pub conn_id: String,
    pub db: String,
    pub sql: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum JobKind {
    #[default]
    Backup,
    RunSql,
    ExportCsv,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationJob {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub kind: JobKind,
    pub conn_id: String,
    pub db: String,
    /// SQL for RunSql, table for ExportCsv
    pub payload: String,
    pub out_dir: String,
    /// repeat every N minutes (0 = use daily time)
    pub every_minutes: u32,
    /// HH:MM, used when every_minutes == 0
    pub daily_at: String,
    pub last_run: String,
    pub last_status: String,
}

impl Default for AutomationJob {
    fn default() -> Self {
        AutomationJob {
            id: new_id(),
            name: "New job".into(),
            enabled: true,
            kind: JobKind::Backup,
            conn_id: String::new(),
            db: String::new(),
            payload: String::new(),
            out_dir: default_backup_dir().to_string_lossy().to_string(),
            every_minutes: 60,
            daily_at: "02:00".into(),
            last_run: String::new(),
            last_status: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct Favorite {
    pub conn_id: String,
    pub db: String,
    pub schema: Option<String>,
    pub name: String,
    pub kind: ObjKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub connections: Vec<ConnConfig>,
    pub dark_mode: bool,
    pub font_size: f32,
    pub page_size: usize,
    pub snippets: Vec<Snippet>,
    pub history: Vec<HistoryEntry>,
    pub saved_queries: Vec<SavedQuery>,
    pub jobs: Vec<AutomationJob>,
    pub favorites: Vec<Favorite>,
    pub show_info_panel: bool,
    pub confirm_on_save: bool,
    pub check_updates: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            connections: vec![],
            dark_mode: false,
            font_size: 14.0,
            page_size: 1000,
            snippets: default_snippets(),
            history: vec![],
            saved_queries: vec![],
            jobs: vec![],
            favorites: vec![],
            show_info_panel: true,
            confirm_on_save: false,
            check_updates: true,
        }
    }
}

fn default_snippets() -> Vec<Snippet> {
    let s = |n: &str, q: &str| Snippet { name: n.into(), sql: q.into() };
    vec![
        s("Select all", "SELECT *\nFROM table_name\nWHERE 1 = 1\nLIMIT 100;"),
        s("Insert", "INSERT INTO table_name (col1, col2)\nVALUES (value1, value2);"),
        s("Update", "UPDATE table_name\nSET col1 = value1\nWHERE id = 1;"),
        s("Delete", "DELETE FROM table_name\nWHERE id = 1;"),
        s("Inner join", "SELECT a.*, b.*\nFROM table_a a\nINNER JOIN table_b b ON b.a_id = a.id;"),
        s("Left join", "SELECT a.*, b.*\nFROM table_a a\nLEFT JOIN table_b b ON b.a_id = a.id;"),
        s("Group by count", "SELECT col, COUNT(*) AS cnt\nFROM table_name\nGROUP BY col\nORDER BY cnt DESC;"),
        s("Create table", "CREATE TABLE new_table (\n  id INT NOT NULL AUTO_INCREMENT PRIMARY KEY,\n  name VARCHAR(255) NOT NULL,\n  created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP\n);"),
        s("Add column", "ALTER TABLE table_name ADD COLUMN new_col VARCHAR(255) NULL;"),
        s("Create index", "CREATE INDEX idx_name ON table_name (col);"),
        s("Duplicate rows", "SELECT col, COUNT(*)\nFROM table_name\nGROUP BY col\nHAVING COUNT(*) > 1;"),
        s("Common table expression", "WITH cte AS (\n  SELECT *\n  FROM table_name\n)\nSELECT *\nFROM cte;"),
        s("Window function", "SELECT *, ROW_NUMBER() OVER (PARTITION BY col ORDER BY id) AS rn\nFROM table_name;"),
    ]
}

pub fn config_dir() -> PathBuf {
    let d = dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("DBForge");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn default_backup_dir() -> PathBuf {
    dirs::document_dir().unwrap_or_else(|| PathBuf::from(".")).join("DBForge").join("Backups")
}

impl AppConfig {
    pub fn path() -> PathBuf {
        config_dir().join("config.json")
    }
    pub fn load() -> AppConfig {
        match std::fs::read_to_string(Self::path()) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => AppConfig::default(),
        }
    }
    pub fn save(&self) {
        let mut c = self.clone();
        for conn in &mut c.connections {
            if !conn.save_password {
                conn.password.clear();
            }
        }
        if c.history.len() > 2000 {
            let n = c.history.len() - 2000;
            c.history.drain(0..n);
        }
        if let Ok(s) = serde_json::to_string_pretty(&c) {
            let tmp = Self::path().with_extension("tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, Self::path());
            }
        }
    }
    pub fn conn(&self, id: &str) -> Option<&ConnConfig> {
        self.connections.iter().find(|c| c.id == id)
    }
}

pub fn now_str() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn fmt_size(b: i64) -> String {
    let b = b as f64;
    if b < 1024.0 {
        format!("{} B", b)
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", b / 1024.0 / 1024.0)
    } else {
        format!("{:.2} GB", b / 1024.0 / 1024.0 / 1024.0)
    }
}

pub fn fmt_thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{}", out)
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uri() {
        let c = ConnConfig::from_uri("mysql://root:p%40ss@db.local:3307/shop").unwrap();
        assert_eq!(c.user, "root");
        assert_eq!(c.password, "p@ss");
        assert_eq!(c.host, "db.local");
        assert_eq!(c.port, 3307);
        assert_eq!(c.database, "shop");
        let p = ConnConfig::from_uri("postgres://u@h/db?sslmode=require").unwrap();
        assert!(p.ssl);
        assert_eq!(p.port, 5432);
    }
    #[test]
    fn types() {
        let mut c = ColumnDef::default();
        c.set_full_type("decimal(10,2) unsigned");
        assert_eq!((c.data_type.as_str(), c.length.as_str(), c.scale.as_str(), c.unsigned), ("decimal", "10", "2", true));
        assert_eq!(c.full_type(), "decimal(10,2) unsigned");
        c.set_full_type("enum('a','b,c')");
        assert_eq!(c.length, "'a','b,c'");
        c.set_full_type("character varying(50)");
        assert_eq!(c.data_type, "character varying");
        c.set_full_type("text");
        assert_eq!(c.full_type(), "text");
    }
}
