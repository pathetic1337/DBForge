//! Data Generation: fill a table with realistic test data.

use super::{progress_ui, running, DbPicker, TableList};
use crate::app::{Action, Cx, Tool};
use crate::model::*;
use crate::worker::{self, Pending, Progress};
use eframe::egui::{self, RichText, Ui};
use rand::seq::SliceRandom;
use rand::Rng;

#[derive(Clone, PartialEq, Debug)]
pub enum Gen {
    Skip,
    Null,
    Sequence(i64),
    Int(i64, i64),
    Decimal(f64, f64, u32),
    FirstName,
    LastName,
    FullName,
    Email,
    Phone,
    City,
    Country,
    Company,
    Street,
    Word,
    Sentence,
    Paragraph,
    Date(String, String),
    DateTime(String, String),
    Bool,
    Uuid,
    Fixed(String),
    List(String),
    Foreign,
}

impl Gen {
    fn label(&self) -> &'static str {
        match self {
            Gen::Skip => "Skip (use default)",
            Gen::Null => "NULL",
            Gen::Sequence(_) => "Sequence",
            Gen::Int(..) => "Integer range",
            Gen::Decimal(..) => "Decimal range",
            Gen::FirstName => "First name",
            Gen::LastName => "Last name",
            Gen::FullName => "Full name",
            Gen::Email => "Email",
            Gen::Phone => "Phone",
            Gen::City => "City",
            Gen::Country => "Country",
            Gen::Company => "Company",
            Gen::Street => "Street address",
            Gen::Word => "Word",
            Gen::Sentence => "Sentence",
            Gen::Paragraph => "Paragraph",
            Gen::Date(..) => "Date range",
            Gen::DateTime(..) => "Date-time range",
            Gen::Bool => "Boolean",
            Gen::Uuid => "UUID",
            Gen::Fixed(_) => "Fixed value",
            Gen::List(_) => "Random from list",
            Gen::Foreign => "Existing value from referenced table",
        }
    }
    fn all() -> Vec<Gen> {
        vec![
            Gen::Skip,
            Gen::Null,
            Gen::Sequence(1),
            Gen::Int(1, 1000),
            Gen::Decimal(0.0, 1000.0, 2),
            Gen::FirstName,
            Gen::LastName,
            Gen::FullName,
            Gen::Email,
            Gen::Phone,
            Gen::City,
            Gen::Country,
            Gen::Company,
            Gen::Street,
            Gen::Word,
            Gen::Sentence,
            Gen::Paragraph,
            Gen::Date("2020-01-01".into(), "2026-12-31".into()),
            Gen::DateTime("2020-01-01".into(), "2026-12-31".into()),
            Gen::Bool,
            Gen::Uuid,
            Gen::Fixed(String::new()),
            Gen::List("a,b,c".into()),
            Gen::Foreign,
        ]
    }
}

const FIRST: &[&str] = &["James", "Mary", "Robert", "Patricia", "John", "Jennifer", "Michael", "Linda", "David", "Elizabeth", "William", "Barbara", "Richard", "Susan", "Joseph", "Jessica", "Thomas", "Sarah", "Lucas", "Emma", "Noah", "Olivia", "Liam", "Ava", "Mateo", "Sofia", "Yuki", "Wei", "Aisha", "Omar", "Elena", "Pierre", "Hannah", "Lars", "Fatima", "Diego"];
const LAST: &[&str] = &["Smith", "Johnson", "Williams", "Brown", "Jones", "Garcia", "Miller", "Davis", "Rodriguez", "Martinez", "Hernandez", "Lopez", "Wilson", "Anderson", "Taylor", "Moore", "Martin", "Lee", "Thompson", "White", "Müller", "Schmidt", "Rossi", "Dubois", "Novak", "Kowalski", "Tanaka", "Chen", "Kim", "Singh", "Haddad", "Silva"];
const CITY: &[&str] = &["London", "Paris", "Berlin", "Madrid", "Rome", "Amsterdam", "Vienna", "Prague", "Warsaw", "Lisbon", "New York", "Chicago", "Toronto", "Sydney", "Tokyo", "Seoul", "Singapore", "Dubai", "Cairo", "Lagos", "São Paulo", "Mexico City", "Mumbai", "Istanbul"];
const COUNTRY: &[&str] = &["United Kingdom", "France", "Germany", "Spain", "Italy", "Netherlands", "Austria", "Poland", "Portugal", "United States", "Canada", "Australia", "Japan", "South Korea", "Singapore", "UAE", "Egypt", "Nigeria", "Brazil", "Mexico", "India", "Turkey"];
const COMPANY_A: &[&str] = &["Blue", "North", "Bright", "Iron", "Silver", "Rapid", "Green", "Prime", "Nova", "Summit", "Atlas", "Vertex"];
const COMPANY_B: &[&str] = &["Systems", "Labs", "Holdings", "Industries", "Solutions", "Logistics", "Foods", "Media", "Dynamics", "Works", "Capital", "Networks"];
const STREETS: &[&str] = &["Main St", "High St", "Oak Ave", "Park Rd", "Church Ln", "Mill Rd", "Station Rd", "Maple Dr", "Elm St", "Lake View"];
const WORDS: &[&str] = &["lorem", "ipsum", "dolor", "sit", "amet", "consectetur", "adipiscing", "elit", "sed", "do", "eiusmod", "tempor", "incididunt", "ut", "labore", "et", "dolore", "magna", "aliqua", "enim", "minim", "veniam", "quis", "nostrud", "exercitation", "ullamco", "laboris", "nisi", "aliquip", "commodo"];

fn guess(c: &ColumnDef, fk: bool) -> Gen {
    let n = c.name.to_lowercase();
    let t = c.data_type.to_lowercase();
    if fk {
        return Gen::Foreign;
    }
    if c.auto_inc {
        return Gen::Skip;
    }
    if c.pk && is_numeric_type(&t) {
        return Gen::Sequence(1);
    }
    if t.contains("uuid") || n == "uuid" || n.ends_with("_uuid") || (n == "guid") {
        return Gen::Uuid;
    }
    if n.contains("email") {
        return Gen::Email;
    }
    if n.contains("phone") || n.contains("mobile") || n == "tel" {
        return Gen::Phone;
    }
    if n.contains("first") && n.contains("name") {
        return Gen::FirstName;
    }
    if (n.contains("last") || n.contains("sur")) && n.contains("name") {
        return Gen::LastName;
    }
    if n.contains("company") || n.contains("organi") {
        return Gen::Company;
    }
    if n == "name" || n.contains("full_name") || n.contains("fullname") || n == "customer" || n == "author" {
        return Gen::FullName;
    }
    if n.contains("city") || n == "town" {
        return Gen::City;
    }
    if n.contains("country") {
        return Gen::Country;
    }
    if n.contains("address") || n.contains("street") {
        return Gen::Street;
    }
    if t.contains("bool") || (t == "tinyint" && c.length == "1") || t == "bit" {
        return Gen::Bool;
    }
    if t.contains("timestamp") || t.contains("datetime") {
        return Gen::DateTime("2020-01-01".into(), "2026-12-31".into());
    }
    if t == "date" {
        return Gen::Date("2020-01-01".into(), "2026-12-31".into());
    }
    if t == "enum" || t == "set" {
        return Gen::List(c.length.replace('\'', ""));
    }
    if t.contains("int") || t.contains("serial") {
        return Gen::Int(1, 1000);
    }
    if t.contains("dec") || t.contains("numeric") || t.contains("float") || t.contains("double") || t.contains("real") || t.contains("money") {
        return Gen::Decimal(0.0, 1000.0, c.scale.parse().unwrap_or(2));
    }
    if t.contains("text") || t.contains("clob") {
        return Gen::Sentence;
    }
    if t.contains("json") {
        return Gen::Fixed("{}".into());
    }
    if t.contains("char") || t.contains("string") {
        if n.contains("title") || n.contains("desc") || n.contains("note") || n.contains("comment") {
            return Gen::Sentence;
        }
        if n.contains("code") || n.contains("sku") {
            return Gen::Fixed("".into());
        }
        return Gen::Word;
    }
    Gen::Skip
}

fn parse_date(s: &str) -> chrono::NaiveDateTime {
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
        .or_else(|_| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").map(|d| d.and_hms_opt(0, 0, 0).unwrap()))
        .unwrap_or_else(|_| chrono::NaiveDate::from_ymd_opt(2020, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap())
}

pub fn generate(g: &Gen, row: usize, c: &ColumnDef, fk_vals: &[Cell], rng: &mut impl Rng) -> Option<Cell> {
    let maxlen: usize = c.length.parse().unwrap_or(10_000);
    let fit = |s: String| -> Cell { Cell::Text(s.chars().take(maxlen.max(1)).collect()) };
    Some(match g {
        Gen::Skip => return None,
        Gen::Null => Cell::Null,
        Gen::Sequence(s) => Cell::Int(s + row as i64),
        Gen::Int(a, b) => Cell::Int(rng.gen_range(*a.min(b)..=*a.max(b))),
        Gen::Decimal(a, b, sc) => {
            let v: f64 = rng.gen_range(a.min(*b)..=a.max(*b));
            Cell::Text(format!("{:.*}", *sc as usize, v))
        }
        Gen::FirstName => fit(FIRST.choose(rng).unwrap().to_string()),
        Gen::LastName => fit(LAST.choose(rng).unwrap().to_string()),
        Gen::FullName => fit(format!("{} {}", FIRST.choose(rng).unwrap(), LAST.choose(rng).unwrap())),
        Gen::Email => fit(format!("{}.{}{}@example.com", FIRST.choose(rng).unwrap().to_lowercase(), LAST.choose(rng).unwrap().to_lowercase().replace('ü', "u"), row)),
        Gen::Phone => fit(format!("+1-{:03}-{:03}-{:04}", rng.gen_range(200..999), rng.gen_range(100..999), rng.gen_range(0..9999))),
        Gen::City => fit(CITY.choose(rng).unwrap().to_string()),
        Gen::Country => fit(COUNTRY.choose(rng).unwrap().to_string()),
        Gen::Company => fit(format!("{} {}", COMPANY_A.choose(rng).unwrap(), COMPANY_B.choose(rng).unwrap())),
        Gen::Street => fit(format!("{} {}", rng.gen_range(1..300), STREETS.choose(rng).unwrap())),
        Gen::Word => fit(WORDS.choose(rng).unwrap().to_string()),
        Gen::Sentence => {
            let n = rng.gen_range(5..12);
            let mut s = (0..n).map(|_| *WORDS.choose(rng).unwrap()).collect::<Vec<_>>().join(" ");
            if let Some(f) = s.get_mut(0..1) {
                f.make_ascii_uppercase();
            }
            fit(s + ".")
        }
        Gen::Paragraph => {
            let s: Vec<String> = (0..rng.gen_range(3..6))
                .map(|_| {
                    let n = rng.gen_range(6..14);
                    let mut s = (0..n).map(|_| *WORDS.choose(rng).unwrap()).collect::<Vec<_>>().join(" ");
                    if let Some(f) = s.get_mut(0..1) {
                        f.make_ascii_uppercase();
                    }
                    s + "."
                })
                .collect();
            fit(s.join(" "))
        }
        Gen::Date(a, b) | Gen::DateTime(a, b) => {
            let (x, y) = (parse_date(a), parse_date(b));
            let span = (y - x).num_seconds().max(1);
            let t = x + chrono::Duration::seconds(rng.gen_range(0..span));
            Cell::Text(if matches!(g, Gen::Date(..)) { t.format("%Y-%m-%d").to_string() } else { t.format("%Y-%m-%d %H:%M:%S").to_string() })
        }
        Gen::Bool => {
            let b: bool = rng.gen();
            if c.data_type.to_lowercase().contains("bool") {
                Cell::Text(if b { "true".into() } else { "false".into() })
            } else {
                Cell::Int(b as i64)
            }
        }
        Gen::Uuid => {
            let b: [u8; 16] = rng.gen();
            Cell::Text(format!(
                "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-4{:01x}{:02x}-{:01x}{:01x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                b[0], b[1], b[2], b[3], b[4], b[5], b[6] & 0xf, b[7], 8 | (b[8] & 3), b[8] >> 4, b[9], b[10], b[11], b[12], b[13], b[14], b[15]
            ))
        }
        Gen::Fixed(v) => {
            if v.is_empty() && (c.data_type.to_lowercase().contains("char")) {
                fit(format!("{:0w$}", row + 1, w = maxlen.min(12)))
            } else {
                Cell::Text(v.clone())
            }
        }
        Gen::List(l) => {
            let items: Vec<&str> = l.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
            Cell::Text(items.choose(rng).map(|s| s.to_string()).unwrap_or_default())
        }
        Gen::Foreign => fk_vals.choose(rng).cloned().unwrap_or(Cell::Null),
    })
}

pub struct DataGenTool {
    picker: DbPicker,
    tables: TableList,
    table: String,
    def: Option<TableDef>,
    def_load: Option<Pending<TableDef>>,
    def_for: String,
    gens: Vec<Gen>,
    rows: usize,
    batch: usize,
    empty_first: bool,
    preview: Vec<Vec<Cell>>,
    progress: Option<Progress>,
}

impl DataGenTool {
    pub fn new(conn: Option<String>, db: Option<String>, table: Option<(Option<String>, String)>) -> Self {
        let mut picker = DbPicker::new(conn, db);
        let t = table.map(|(s, t)| {
            picker.schema = s;
            t
        });
        DataGenTool {
            picker,
            tables: TableList::default(),
            table: t.unwrap_or_default(),
            def: None,
            def_load: None,
            def_for: String::new(),
            gens: vec![],
            rows: 1000,
            batch: 500,
            empty_first: false,
            preview: vec![],
            progress: None,
        }
    }
}

impl Tool for DataGenTool {
    fn title(&self) -> String {
        "Data Generation".into()
    }
    fn size(&self) -> [f32; 2] {
        [860.0, 660.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if let Some(r) = worker::take(&mut self.def_load) {
            match r {
                Ok(d) => {
                    self.gens = d.columns.iter().map(|c| guess(c, d.fks.iter().any(|f| f.columns.len() == 1 && f.columns[0] == c.name))).collect();
                    self.def = Some(d);
                    self.preview.clear();
                }
                Err(e) => cx.toast(e, true),
            }
        }
        let busy = running(&self.progress);
        self.picker.ui(ui, cx, "dg");
        self.tables.sync(cx, &self.picker, &[], false);
        ui.horizontal(|ui| {
            ui.label("Table");
            egui::ComboBox::from_id_salt("dgt").selected_text(if self.table.is_empty() { "Select…" } else { &self.table }).width(220.0).show_ui(ui, |ui| {
                for (t, _, _) in &self.tables.items {
                    ui.selectable_value(&mut self.table, t.clone(), t);
                }
            });
            ui.label("Rows");
            ui.add(egui::DragValue::new(&mut self.rows).range(1..=10_000_000).speed(10));
            ui.label("Batch");
            ui.add(egui::DragValue::new(&mut self.batch).range(1..=5000));
            ui.checkbox(&mut self.empty_first, "Delete existing rows first");
        });
        if !self.table.is_empty() && self.def_for != self.table {
            self.def_for = self.table.clone();
            if let Some(db) = self.picker.session(cx) {
                let t = TableRef::new(self.picker.table_schema(cx), &self.table);
                self.def_load = Some(worker::spawn(&cx.egui, move || {
                    let r = db.table_def(&t);
                    db.close();
                    r
                }));
            }
        }
        ui.separator();
        if let Some(def) = self.def.clone() {
            egui::ScrollArea::vertical().id_salt("dggrid").max_height(260.0).show(ui, |ui| {
                egui::Grid::new("dgcols").striped(true).num_columns(4).spacing([10.0, 4.0]).show(ui, |ui| {
                    ui.strong("Field");
                    ui.strong("Type");
                    ui.strong("Generator");
                    ui.strong("Settings");
                    ui.end_row();
                    for (i, c) in def.columns.iter().enumerate() {
                        ui.label(&c.name);
                        ui.label(RichText::new(c.full_type()).small());
                        let g = &mut self.gens[i];
                        egui::ComboBox::from_id_salt(("gen", i)).selected_text(g.label()).width(220.0).show_ui(ui, |ui| {
                            for opt in Gen::all() {
                                let l = opt.label();
                                if ui.selectable_label(std::mem::discriminant(g) == std::mem::discriminant(&opt), l).clicked() {
                                    *g = opt;
                                }
                            }
                        });
                        ui.horizontal(|ui| match g {
                            Gen::Sequence(s) => {
                                ui.label("start");
                                ui.add(egui::DragValue::new(s));
                            }
                            Gen::Int(a, b) => {
                                ui.add(egui::DragValue::new(a));
                                ui.label("to");
                                ui.add(egui::DragValue::new(b));
                            }
                            Gen::Decimal(a, b, sc) => {
                                ui.add(egui::DragValue::new(a));
                                ui.label("to");
                                ui.add(egui::DragValue::new(b));
                                ui.label("scale");
                                ui.add(egui::DragValue::new(sc).range(0..=10));
                            }
                            Gen::Date(a, b) | Gen::DateTime(a, b) => {
                                ui.add(egui::TextEdit::singleline(a).desired_width(90.0));
                                ui.label("to");
                                ui.add(egui::TextEdit::singleline(b).desired_width(90.0));
                            }
                            Gen::Fixed(v) => {
                                ui.add(egui::TextEdit::singleline(v).desired_width(200.0).hint_text("empty = numbered"));
                            }
                            Gen::List(v) => {
                                ui.add(egui::TextEdit::singleline(v).desired_width(200.0).hint_text("comma separated"));
                            }
                            _ => {}
                        });
                        ui.end_row();
                    }
                });
            });
            ui.horizontal(|ui| {
                if ui.button("Preview").clicked() {
                    let mut rng = rand::thread_rng();
                    self.preview = (0..10)
                        .map(|r| def.columns.iter().enumerate().map(|(i, c)| generate(&self.gens[i], r, c, &[Cell::Text("(fk)".into())], &mut rng).unwrap_or(Cell::Text("(default)".into()))).collect())
                        .collect();
                }
                let can = !busy;
                if ui.add_enabled(can, egui::Button::new(RichText::new("  Generate  ").strong())).clicked() {
                    if let (Some(db), Some(loc)) = (self.picker.session(cx), self.picker.loc(cx)) {
                        let p = Progress::new(&cx.egui);
                        self.progress = Some(p.clone());
                        let schema = self.picker.table_schema(cx);
                        let gens = self.gens.clone();
                        let (rows, batch, empty) = (self.rows, self.batch, self.empty_first);
                        let table = self.table.clone();
                        cx.actions.push(Action::RefreshObjects(loc));
                        let def = def.clone();
                        std::thread::spawn(move || {
                            let d = db.dialect();
                            let tref = TableRef::new(schema.clone(), &table);
                            let res = (|| -> Result<(), String> {
                                if empty {
                                    db.exec(&format!("DELETE FROM {}", tref.sql(d)))?;
                                }
                                // foreign key value pools
                                let mut pools: Vec<Vec<Cell>> = vec![vec![]; def.columns.len()];
                                for (i, c) in def.columns.iter().enumerate() {
                                    if gens[i] == Gen::Foreign {
                                        if let Some(f) = def.fks.iter().find(|f| f.columns.len() == 1 && f.columns[0] == c.name) {
                                            let rt = TableRef::new(if d == Dialect::Sqlite { None } else if f.ref_schema.is_empty() { schema.clone() } else { Some(f.ref_schema.clone()) }, &f.ref_table);
                                            let r = db.query(&format!("SELECT {} FROM {}{}", d.q(&f.ref_columns[0]), rt.sql(d), d.limit(10000, 0)))?;
                                            pools[i] = r.rows.into_iter().map(|mut x| x.remove(0)).collect();
                                            if pools[i].is_empty() {
                                                p.log(format!("warning: {} has no rows; {} will be NULL", f.ref_table, c.name));
                                            }
                                        }
                                    }
                                }
                                let idx: Vec<usize> = (0..def.columns.len()).filter(|i| gens[*i] != Gen::Skip).collect();
                                let cols: Vec<String> = idx.iter().map(|i| def.columns[*i].name.clone()).collect();
                                let mut rng = rand::thread_rng();
                                let mut done = 0;
                                while done < rows {
                                    if p.cancelled() {
                                        p.log("Cancelled");
                                        break;
                                    }
                                    let n = batch.min(rows - done);
                                    let data: Vec<Vec<Cell>> = (0..n).map(|r| idx.iter().map(|i| generate(&gens[*i], done + r, &def.columns[*i], &pools[*i], &mut rng).unwrap_or(Cell::Null)).collect()).collect();
                                    let stmt = if cols.is_empty() {
                                        (0..n).map(|_| if d == Dialect::MySql { format!("INSERT INTO {} () VALUES ()", tref.sql(d)) } else { format!("INSERT INTO {} DEFAULT VALUES", tref.sql(d)) }).collect::<Vec<_>>()
                                    } else {
                                        crate::sqlgen::insert_statements(d, &tref, &cols, &data, n)
                                    };
                                    db.exec_in_tx(&stmt)?;
                                    done += n;
                                    p.set(done as f32 / rows as f32);
                                }
                                p.log(format!("Inserted {} rows into {}", done, table));
                                Ok(())
                            })();
                            if let Err(e) = res {
                                p.log(format!("ERROR: {}", e));
                            }
                            db.close();
                            p.finish();
                        });
                    }
                }
                if busy && ui.button("Cancel").clicked() {
                    if let Some(p) = &self.progress {
                        p.request_cancel();
                    }
                }
            });
            if !self.preview.is_empty() {
                egui::ScrollArea::both().id_salt("dgprev").max_height(150.0).show(ui, |ui| {
                    egui::Grid::new("dgp").striped(true).show(ui, |ui| {
                        for c in &def.columns {
                            ui.strong(&c.name);
                        }
                        ui.end_row();
                        for r in &self.preview {
                            for c in r {
                                ui.label(c.display().chars().take(28).collect::<String>());
                            }
                            ui.end_row();
                        }
                    });
                });
            }
        } else if self.def_load.is_some() {
            ui.spinner();
        }
        progress_ui(ui, &self.progress, 100.0);
    }
}
