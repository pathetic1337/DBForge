//! ER diagram (model view): tables with columns and foreign-key links, drag to
//! arrange, pan/zoom, auto layout and SVG export.

use crate::app::{Action, Cx, Loc, Tab};
use crate::db::Db;
use crate::model::*;
use crate::theme::{self, Icon};
use crate::worker::{self, Pending};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::collections::HashMap;

type Model = (Vec<(String, Vec<ColumnDef>)>, Vec<(String, FkDef)>);

pub struct ErTab {
    db: Db,
    loc: Loc,
    model: Option<Model>,
    load: Option<Pending<Model>>,
    pos: HashMap<String, Pos2>,
    pan: Vec2,
    zoom: f32,
    drag: Option<String>,
    sel: Option<String>,
    compact: bool,
    err: Option<String>,
}

const W: f32 = 220.0;
const RH: f32 = 18.0;
const HH: f32 = 26.0;

impl ErTab {
    pub fn new(db: Db, loc: Loc) -> Self {
        ErTab { db, loc, model: None, load: None, pos: HashMap::new(), pan: vec2(20.0, 20.0), zoom: 1.0, drag: None, sel: None, compact: false, err: None }
    }

    fn height(&self, cols: usize) -> f32 {
        HH + if self.compact { 0.0 } else { cols as f32 * RH + 6.0 }
    }

    fn auto_layout(&mut self) {
        let Some((tables, fks)) = &self.model else { return };
        // order: most-referenced tables first, then grid layout by "layers"
        let mut score: HashMap<&str, i32> = HashMap::new();
        for (_, f) in fks {
            *score.entry(f.ref_table.as_str()).or_default() += 2;
        }
        for (t, _) in fks {
            *score.entry(t.as_str()).or_default() += 1;
        }
        let mut order: Vec<&(String, Vec<ColumnDef>)> = tables.iter().collect();
        order.sort_by(|a, b| score.get(b.0.as_str()).unwrap_or(&0).cmp(score.get(a.0.as_str()).unwrap_or(&0)).then(a.0.cmp(&b.0)));
        let per_row = ((tables.len() as f32).sqrt().ceil() as usize).max(1) + 1;
        let mut x = 0.0;
        let mut y = 0.0;
        let mut row_h: f32 = 0.0;
        for (i, (t, cols)) in order.iter().enumerate() {
            if i > 0 && i % per_row == 0 {
                x = 0.0;
                y += row_h + 50.0;
                row_h = 0.0;
            }
            let h = self.height(cols.len());
            self.pos.insert(t.clone(), pos2(x, y));
            x += W + 70.0;
            row_h = row_h.max(h);
        }
    }

    fn export_svg(&self) -> String {
        let Some((tables, fks)) = &self.model else { return String::new() };
        let mut maxx: f32 = 0.0;
        let mut maxy: f32 = 0.0;
        for (t, c) in tables {
            let p = self.pos.get(t).cloned().unwrap_or_default();
            maxx = maxx.max(p.x + W);
            maxy = maxy.max(p.y + self.height(c.len()));
        }
        let mut s = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" font-family=\"Segoe UI, Arial\" font-size=\"12\">\n<rect width=\"100%\" height=\"100%\" fill=\"#fff\"/>\n", maxx + 40.0, maxy + 40.0);
        for (t, f) in fks {
            if let (Some(a), Some(b)) = (self.pos.get(t), self.pos.get(&f.ref_table)) {
                s.push_str(&format!("<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#8a94a6\" stroke-width=\"1.5\"/>\n", a.x + W / 2.0 + 20.0, a.y + 33.0, b.x + W / 2.0 + 20.0, b.y + 33.0));
            }
        }
        for (t, cols) in tables {
            let p = self.pos.get(t).cloned().unwrap_or_default() + vec2(20.0, 20.0);
            let h = self.height(cols.len());
            s.push_str(&format!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"6\" fill=\"#fff\" stroke=\"#9fb3d9\"/>\n", p.x, p.y, W, h));
            s.push_str(&format!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"6\" fill=\"#2f6fed\"/>\n", p.x, p.y, W, HH));
            s.push_str(&format!("<text x=\"{}\" y=\"{}\" fill=\"#fff\" font-weight=\"bold\">{}</text>\n", p.x + 8.0, p.y + 17.0, crate::tools::export::html_esc(t)));
            if !self.compact {
                for (i, c) in cols.iter().enumerate() {
                    let y = p.y + HH + 14.0 + i as f32 * RH;
                    s.push_str(&format!(
                        "<text x=\"{}\" y=\"{}\" fill=\"{}\">{}{}</text><text x=\"{}\" y=\"{}\" fill=\"#888\" text-anchor=\"end\">{}</text>\n",
                        p.x + 8.0,
                        y,
                        if c.pk { "#b58900" } else { "#222" },
                        if c.pk { "🔑 " } else { "" },
                        crate::tools::export::html_esc(&c.name),
                        p.x + W - 8.0,
                        y,
                        crate::tools::export::html_esc(&c.full_type())
                    ));
                }
            }
        }
        s.push_str("</svg>\n");
        s
    }
}

impl Tab for ErTab {
    fn title(&self) -> String {
        format!("{} - ER Diagram", self.loc.label())
    }
    fn icon(&self) -> Icon {
        Icon::Model
    }
    fn conn_id(&self) -> Option<String> {
        Some(self.loc.conn_id.clone())
    }
    fn key(&self) -> Option<String> {
        Some(format!("er:{}:{}:{:?}", self.loc.conn_id, self.loc.db, self.loc.schema))
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let ctx = cx.egui.clone();
        if self.model.is_none() && self.load.is_none() && self.err.is_none() {
            let db = self.db.clone();
            let s = self.loc.schema.clone();
            self.load = Some(worker::spawn(&ctx, move || Ok((db.schema_columns(s.as_deref())?, db.schema_fks(s.as_deref())?))));
        }
        if let Some(r) = worker::take(&mut self.load) {
            match r {
                Ok(m) => {
                    self.model = Some(m);
                    if self.pos.is_empty() {
                        self.auto_layout();
                    }
                }
                Err(e) => self.err = Some(e),
            }
        }
        egui::Frame::new().fill(theme::toolbar_bg(ui)).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if theme::tool_button(ui, Icon::Refresh, "Reload").clicked() {
                    self.model = None;
                    self.err = None;
                }
                if theme::tool_button(ui, Icon::Grid, "Auto layout").clicked() {
                    self.auto_layout();
                }
                if ui.checkbox(&mut self.compact, "Names only").changed() {
                    self.auto_layout();
                }
                ui.label("Zoom");
                ui.add(egui::Slider::new(&mut self.zoom, 0.3..=2.0).show_value(false));
                if ui.button("100%").clicked() {
                    self.zoom = 1.0;
                    self.pan = vec2(20.0, 20.0);
                }
                if theme::tool_button(ui, Icon::Export, "Export SVG").clicked() {
                    if let Some(p) = crate::files::save(&format!("{}_er.svg", self.loc.db), "SVG", &["svg"]) {
                        match std::fs::write(&p, self.export_svg()) {
                            Ok(_) => cx.toast(format!("Saved {}", p.display()), false),
                            Err(e) => cx.toast(e.to_string(), true),
                        }
                    }
                }
                ui.label(egui::RichText::new("Drag tables to arrange · drag background to pan · Ctrl+wheel to zoom · double-click to design").small().color(theme::weak(ui)));
            });
        });
        if let Some(e) = &self.err {
            ui.colored_label(Color32::from_rgb(200, 60, 50), e);
            return;
        }
        let Some((tables, fks)) = self.model.clone() else {
            ui.spinner();
            return;
        };
        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = resp.rect;
        let dark = ui.visuals().dark_mode;
        painter.rect_filled(rect, 0.0, if dark { Color32::from_rgb(28, 29, 32) } else { Color32::from_rgb(250, 251, 253) });
        // grid dots
        let step = 24.0 * self.zoom;
        if step > 8.0 {
            let dot = if dark { Color32::from_gray(50) } else { Color32::from_gray(220) };
            let ox = (self.pan.x % step + step) % step;
            let oy = (self.pan.y % step + step) % step;
            let mut y = rect.min.y + oy;
            while y < rect.max.y {
                let mut x = rect.min.x + ox;
                while x < rect.max.x {
                    painter.circle_filled(pos2(x, y), 1.0, dot);
                    x += step;
                }
                y += step;
            }
        }
        if resp.hovered() {
            let (scroll, cmd) = ui.input(|i| (i.raw_scroll_delta.y, i.modifiers.command));
            if cmd && scroll != 0.0 {
                let old = self.zoom;
                self.zoom = (self.zoom * (1.0 + scroll * 0.0015)).clamp(0.3, 2.0);
                if let Some(m) = resp.hover_pos() {
                    let rel = m - rect.min - self.pan;
                    self.pan -= rel * (self.zoom / old - 1.0);
                }
            } else if scroll != 0.0 {
                self.pan.y += scroll;
            }
        }
        let z = self.zoom;
        let to_screen = |p: Pos2| rect.min + self.pan + p.to_vec2() * z;
        let boxes: HashMap<String, Rect> = tables
            .iter()
            .map(|(t, cols)| {
                let p = self.pos.get(t).cloned().unwrap_or_default();
                (t.clone(), Rect::from_min_size(to_screen(p), vec2(W, self.height(cols.len())) * z))
            })
            .collect();
        // interactions
        if resp.drag_started() {
            if let Some(m) = resp.interact_pointer_pos() {
                self.drag = boxes.iter().filter(|(_, r)| r.contains(m)).map(|(t, _)| t.clone()).last();
                if let Some(d) = &self.drag {
                    self.sel = Some(d.clone());
                }
            }
        }
        if resp.dragged() {
            let dlt = resp.drag_delta();
            match &self.drag {
                Some(t) => {
                    if let Some(p) = self.pos.get_mut(t) {
                        *p += dlt / z;
                    }
                }
                None => self.pan += dlt,
            }
        }
        if resp.drag_stopped() {
            self.drag = None;
        }
        if resp.clicked() {
            self.sel = resp.interact_pointer_pos().and_then(|m| boxes.iter().filter(|(_, r)| r.contains(m)).map(|(t, _)| t.clone()).last());
        }
        if resp.double_clicked() {
            if let Some(t) = resp.interact_pointer_pos().and_then(|m| boxes.iter().filter(|(_, r)| r.contains(m)).map(|(t, _)| t.clone()).last()) {
                cx.actions.push(Action::OpenDesigner(self.loc.clone(), Some(t)));
            }
        }
        // relations
        let col_y = |t: &str, c: &str, r: &Rect| -> f32 {
            if self.compact {
                return r.center().y;
            }
            let i = tables.iter().find(|x| x.0 == t).and_then(|x| x.1.iter().position(|cc| cc.name == c)).unwrap_or(0);
            r.min.y + (HH + 3.0 + i as f32 * RH + RH / 2.0) * z
        };
        for (t, f) in &fks {
            let (Some(a), Some(b)) = (boxes.get(t), boxes.get(&f.ref_table)) else { continue };
            let ya = col_y(t, f.columns.first().map(|s| s.as_str()).unwrap_or(""), a);
            let yb = col_y(&f.ref_table, f.ref_columns.first().map(|s| s.as_str()).unwrap_or(""), b);
            let (xa, xb, da, db) = if a.center().x < b.center().x { (a.max.x, b.min.x, 1.0, -1.0) } else { (a.min.x, b.max.x, -1.0, 1.0) };
            let hl = self.sel.as_deref() == Some(t.as_str()) || self.sel.as_deref() == Some(f.ref_table.as_str());
            let col = if hl { theme::ACCENT } else if dark { Color32::from_gray(120) } else { Color32::from_rgb(138, 148, 166) };
            let off = 24.0 * z;
            let pts = if t == &f.ref_table {
                vec![pos2(xa, ya), pos2(xa + off, ya), pos2(xa + off, yb + 10.0), pos2(xa, yb + 10.0)]
            } else {
                vec![pos2(xa, ya), pos2(xa + da * off, ya), pos2(xb + db * off, yb), pos2(xb, yb)]
            };
            painter.add(egui::Shape::line(pts.clone(), Stroke::new(if hl { 2.2_f32 } else { 1.4_f32 }, col)));
            // crow's foot on the many side
            let p0 = pts[0];
            painter.line_segment([p0 + vec2(da * 8.0 * z, 0.0), p0 + vec2(0.0, -5.0 * z)], Stroke::new(1.2_f32, col));
            painter.line_segment([p0 + vec2(da * 8.0 * z, 0.0), p0 + vec2(0.0, 5.0 * z)], Stroke::new(1.2_f32, col));
            let p3 = *pts.last().unwrap();
            painter.line_segment([p3 + vec2(db * 6.0 * z, -5.0 * z), p3 + vec2(db * 6.0 * z, 5.0 * z)], Stroke::new(1.2_f32, col));
        }
        // tables
        let fkcols: std::collections::HashSet<(String, String)> = fks.iter().flat_map(|(t, f)| f.columns.iter().map(move |c| (t.clone(), c.clone()))).collect();
        for (t, cols) in &tables {
            let r = boxes[t];
            if !r.intersects(rect) {
                continue;
            }
            let sel = self.sel.as_deref() == Some(t.as_str());
            painter.rect_filled(r.translate(vec2(2.0, 3.0)), 6.0 * z, Color32::from_black_alpha(25));
            painter.rect_filled(r, 6.0 * z, if dark { Color32::from_rgb(45, 48, 54) } else { Color32::WHITE });
            let hr = Rect::from_min_size(r.min, vec2(r.width(), HH * z));
            painter.rect_filled(hr, egui::CornerRadius { nw: (6.0 * z) as u8, ne: (6.0 * z) as u8, sw: 0, se: 0 }, if sel { Color32::from_rgb(30, 90, 210) } else { theme::ACCENT });
            painter.text(hr.left_center() + vec2(8.0 * z, 0.0), Align2::LEFT_CENTER, t, FontId::proportional(13.0 * z), Color32::WHITE);
            painter.rect_stroke(r, 6.0 * z, Stroke::new(if sel { 2.0_f32 } else { 1.0_f32 }, if sel { theme::ACCENT } else { Color32::from_rgb(159, 179, 217) }), egui::StrokeKind::Inside);
            if !self.compact && z > 0.45 {
                let clip = painter.with_clip_rect(r.shrink(2.0));
                for (i, c) in cols.iter().enumerate() {
                    let y = r.min.y + (HH + 3.0 + i as f32 * RH) * z;
                    let row = Rect::from_min_size(pos2(r.min.x, y), vec2(r.width(), RH * z));
                    let mut x = row.min.x + 6.0 * z;
                    if c.pk {
                        theme::paint(&clip, Rect::from_min_size(pos2(x, row.min.y + 2.0 * z), vec2(13.0, 13.0) * z), Icon::Key, dark);
                    } else if fkcols.contains(&(t.clone(), c.name.clone())) {
                        clip.text(pos2(x + 6.0 * z, row.center().y), Align2::CENTER_CENTER, "⇢", FontId::proportional(11.0 * z), theme::ACCENT);
                    }
                    x += 17.0 * z;
                    clip.text(pos2(x, row.center().y), Align2::LEFT_CENTER, &c.name, FontId::proportional(12.0 * z), if c.pk { Color32::from_rgb(181, 137, 0) } else { ui.visuals().text_color() });
                    clip.text(pos2(row.max.x - 6.0 * z, row.center().y), Align2::RIGHT_CENTER, c.full_type(), FontId::proportional(10.5 * z), ui.visuals().weak_text_color());
                }
            }
        }
        if tables.is_empty() {
            painter.text(rect.center(), Align2::CENTER_CENTER, "No tables in this database", FontId::proportional(14.0), ui.visuals().weak_text_color());
        }
    }
}
