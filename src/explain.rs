//! Visual EXPLAIN: converts MySQL/MariaDB/PostgreSQL JSON plans and SQLite
//! query plans into a node tree and draws it as connected boxes.

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, Ui};
use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct PlanNode {
    pub label: String,
    pub sub: String,
    pub cost: Option<f64>,
    pub rows: Option<f64>,
    pub details: Vec<(String, String)>,
    pub children: Vec<PlanNode>,
}

impl PlanNode {
    fn max_cost(&self) -> f64 {
        self.children.iter().map(|c| c.max_cost()).fold(self.cost.unwrap_or(0.0), f64::max)
    }
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(a) if a.iter().all(|x| !x.is_object() && !x.is_array()) => Some(a.iter().filter_map(scalar).collect::<Vec<_>>().join(", ")),
        _ => None,
    }
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

// ----- PostgreSQL -----------------------------------------------------------

pub fn from_pg(json: &str) -> Option<PlanNode> {
    let v: Value = serde_json::from_str(json).ok()?;
    let plan = v.get(0)?.get("Plan")?;
    Some(pg_node(plan))
}

fn pg_node(p: &Value) -> PlanNode {
    let mut n = PlanNode { label: p.get("Node Type").and_then(|x| x.as_str()).unwrap_or("?").to_string(), ..Default::default() };
    let mut sub = vec![];
    for k in ["Relation Name", "Index Name", "Join Type", "Strategy", "CTE Name", "Function Name"] {
        if let Some(s) = p.get(k).and_then(|x| x.as_str()) {
            sub.push(s.to_string());
        }
    }
    n.sub = sub.join(" · ");
    n.cost = num(p.get("Total Cost"));
    n.rows = num(p.get("Actual Rows")).or(num(p.get("Plan Rows")));
    if let Some(o) = p.as_object() {
        for (k, val) in o {
            if k == "Plans" {
                continue;
            }
            if let Some(s) = scalar(val) {
                n.details.push((k.clone(), s));
            }
        }
    }
    if let Some(Value::Array(ch)) = p.get("Plans") {
        n.children = ch.iter().map(pg_node).collect();
    }
    n
}

// ----- MySQL / MariaDB ------------------------------------------------------

pub fn from_mysql(json: &str) -> Option<PlanNode> {
    let v: Value = serde_json::from_str(json).ok()?;
    let qb = v.get("query_block")?;
    Some(my_node("query_block", qb))
}

fn my_node(name: &str, v: &Value) -> PlanNode {
    let mut n = PlanNode { label: pretty(name), ..Default::default() };
    if let Some(t) = v.get("table_name").and_then(|x| x.as_str()) {
        n.label = format!("Table: {}", t);
        n.sub = v.get("access_type").and_then(|x| x.as_str()).unwrap_or("").to_uppercase();
        if let Some(k) = v.get("key").and_then(|x| x.as_str()) {
            n.sub = format!("{} · key {}", n.sub, k);
        }
    }
    n.cost = num(v.get("cost_info").and_then(|c| c.get("query_cost").or(c.get("prefix_cost")).or(c.get("read_cost"))))
        .or(num(v.get("cost")))
        .or(num(v.get("query_cost")));
    n.rows = num(v.get("rows_examined_per_scan")).or(num(v.get("rows"))).or(num(v.get("r_rows")));
    if let Some(o) = v.as_object() {
        for (k, val) in o {
            match val {
                Value::Object(_) => {
                    if k == "cost_info" {
                        if let Some(ci) = val.as_object() {
                            for (ck, cv) in ci {
                                if let Some(s) = scalar(cv) {
                                    n.details.push((ck.clone(), s));
                                }
                            }
                        }
                    } else if k == "table" {
                        let mut child = my_node("table", val);
                        if child.label == "Table" {
                            child.label = "Table".into();
                        }
                        n.children.push(child);
                    } else {
                        n.children.push(my_node(k, val));
                    }
                }
                Value::Array(arr) if arr.iter().any(|x| x.is_object()) => {
                    let mut group = PlanNode { label: pretty(k), ..Default::default() };
                    for item in arr {
                        if let Some(io) = item.as_object() {
                            if io.len() == 1 {
                                let (ik, iv) = io.iter().next().unwrap();
                                group.children.push(my_node(ik, iv));
                            } else {
                                group.children.push(my_node(k, item));
                            }
                        }
                    }
                    if k == "nested_loop" {
                        group.label = "Nested Loop".into();
                    }
                    n.children.push(group);
                }
                _ => {
                    if let Some(s) = scalar(val) {
                        n.details.push((k.clone(), s));
                    }
                }
            }
        }
    }
    // collapse a single-child "table" wrapper
    if n.children.len() == 1 && n.label == "Table" {
        return n.children.remove(0);
    }
    n
}

fn pretty(s: &str) -> String {
    s.split('_').map(|w| {
        let mut c = w.chars();
        match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => String::new(),
        }
    }).collect::<Vec<_>>().join(" ")
}

// ----- SQLite ----------------------------------------------------------------

/// rows: (id, parent, detail)
pub fn from_sqlite(rows: &[(i64, i64, String)]) -> PlanNode {
    fn build(id: i64, rows: &[(i64, i64, String)]) -> Vec<PlanNode> {
        rows.iter()
            .filter(|r| r.1 == id)
            .map(|r| PlanNode { label: r.2.clone(), children: build(r.0, rows), ..Default::default() })
            .collect()
    }
    PlanNode { label: "Query".into(), children: build(0, rows), ..Default::default() }
}

// ----- drawing -----------------------------------------------------------------

pub struct ExplainView {
    pub root: PlanNode,
    pub selected: Vec<usize>,
}

const BW: f32 = 210.0;
const BH: f32 = 58.0;
const GX: f32 = 40.0;
const GY: f32 = 14.0;

fn layout(n: &PlanNode, depth: usize, y: &mut f32, path: Vec<usize>, out: &mut Vec<(Vec<usize>, Rect, Option<Vec<usize>>)>, parent: Option<Vec<usize>>) -> f32 {
    // children laid out right-to-left like Navicat's visual explain (root on the left)
    let x = depth as f32 * (BW + GX);
    if n.children.is_empty() {
        let r = Rect::from_min_size(pos2(x, *y), vec2(BW, BH));
        *y += BH + GY;
        out.push((path, r, parent));
        return r.center().y;
    }
    let mut centers = vec![];
    for (i, c) in n.children.iter().enumerate() {
        let mut p = path.clone();
        p.push(i);
        centers.push(layout(c, depth + 1, y, p, out, Some(path.clone())));
    }
    let cy = (centers[0] + centers[centers.len() - 1]) / 2.0;
    out.push((path, Rect::from_center_size(pos2(x + BW / 2.0, cy), vec2(BW, BH)), parent));
    cy
}

fn get<'a>(n: &'a PlanNode, path: &[usize]) -> &'a PlanNode {
    let mut cur = n;
    for i in path {
        cur = &cur.children[*i];
    }
    cur
}

impl ExplainView {
    pub fn new(root: PlanNode) -> Self {
        ExplainView { root, selected: vec![] }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let mut boxes = vec![];
        let mut y = 10.0;
        layout(&self.root, 0, &mut y, vec![], &mut boxes, None);
        let maxc = self.root.max_cost().max(1.0);
        let w = boxes.iter().map(|b| b.1.max.x).fold(0.0, f32::max) + 20.0;
        let h = y + 10.0;
        let dark = ui.visuals().dark_mode;
        egui::SidePanel::right(ui.id().with("explain_details")).resizable(true).default_width(300.0).show_inside(ui, |ui| {
            let n = get(&self.root, &self.selected);
            ui.heading(&n.label);
            if !n.sub.is_empty() {
                ui.label(&n.sub);
            }
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("plan_details").striped(true).num_columns(2).show(ui, |ui| {
                    for (k, v) in &n.details {
                        ui.label(egui::RichText::new(k).color(ui.visuals().weak_text_color()));
                        ui.add(egui::Label::new(v).wrap());
                        ui.end_row();
                    }
                });
            });
        });
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            let (resp, painter) = ui.allocate_painter(vec2(w.max(ui.available_width()), h.max(ui.available_height())), Sense::click());
            let o = resp.rect.min + vec2(10.0, 0.0);
            let find = |p: &Vec<usize>| boxes.iter().find(|b| &b.0 == p).map(|b| b.1);
            for (_, r, parent) in &boxes {
                if let Some(pp) = parent {
                    if let Some(pr) = find(pp) {
                        let a = pos2(o.x + pr.max.x, o.y + pr.center().y);
                        let b = pos2(o.x + r.min.x, o.y + r.center().y);
                        let mid = (a.x + b.x) / 2.0;
                        painter.add(egui::Shape::line(vec![a, pos2(mid, a.y), pos2(mid, b.y), b], Stroke::new(1.5_f32, Color32::from_gray(150))));
                    }
                }
            }
            for (path, r, _) in &boxes {
                let n = get(&self.root, path);
                let rr = r.translate(o.to_vec2());
                let frac = (n.cost.unwrap_or(0.0) / maxc) as f32;
                let heat = Color32::from_rgb((80.0 + 170.0 * frac) as u8, (180.0 - 110.0 * frac) as u8, 90);
                let sel = &self.selected == path;
                painter.rect_filled(rr, 6.0, if dark { Color32::from_rgb(45, 48, 54) } else { Color32::WHITE });
                painter.rect_filled(Rect::from_min_size(rr.min, vec2(6.0, rr.height())), egui::CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 }, heat);
                painter.rect_stroke(rr, 6.0, Stroke::new(if sel { 2.0_f32 } else { 1.0_f32 }, if sel { crate::theme::ACCENT } else { Color32::from_gray(170) }), egui::StrokeKind::Inside);
                let tc = ui.visuals().text_color();
                let clip = painter.with_clip_rect(rr.shrink(4.0));
                clip.text(rr.min + vec2(12.0, 8.0), Align2::LEFT_TOP, &n.label, FontId::proportional(13.0), tc);
                clip.text(rr.min + vec2(12.0, 26.0), Align2::LEFT_TOP, &n.sub, FontId::proportional(11.0), ui.visuals().weak_text_color());
                let mut info = vec![];
                if let Some(c) = n.cost {
                    info.push(format!("cost {:.2}", c));
                }
                if let Some(rw) = n.rows {
                    info.push(format!("rows {}", rw));
                }
                clip.text(rr.min + vec2(12.0, 41.0), Align2::LEFT_TOP, info.join("  ·  "), FontId::proportional(11.0), heat);
                if resp.clicked() {
                    if let Some(p) = resp.interact_pointer_pos() {
                        if rr.contains(p) {
                            self.selected = path.clone();
                        }
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pg_plan() {
        let j = r#"[{"Plan":{"Node Type":"Hash Join","Total Cost":10.5,"Plan Rows":3,"Plans":[{"Node Type":"Seq Scan","Relation Name":"a","Total Cost":1.0},{"Node Type":"Hash","Plans":[{"Node Type":"Seq Scan","Relation Name":"b"}]}]}}]"#;
        let n = from_pg(j).unwrap();
        assert_eq!(n.children.len(), 2);
        assert_eq!(n.children[0].sub, "a");
    }
    #[test]
    fn my_plan() {
        let j = r#"{"query_block":{"select_id":1,"nested_loop":[{"table":{"table_name":"c","access_type":"ALL","rows":4}},{"table":{"table_name":"o","access_type":"ref","key":"fk"}}]}}"#;
        let n = from_mysql(j).unwrap();
        assert_eq!(n.children[0].label, "Nested Loop");
        assert_eq!(n.children[0].children[0].label, "Table: c");
    }
}
