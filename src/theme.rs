//! Look & feel: fonts, light/dark visuals and hand-drawn vector icons.

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontFamily, FontId, Pos2, Rect, Response, Sense, Shape, Stroke, Ui};
use std::sync::Arc;

pub const ACCENT: Color32 = Color32::from_rgb(47, 111, 237);

pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut try_font = |name: &str, paths: &[&str], family: FontFamily, front: bool| {
        for p in paths {
            if let Ok(bytes) = std::fs::read(p) {
                fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
                let fam = fonts.families.entry(family.clone()).or_default();
                if front {
                    fam.insert(0, name.to_owned());
                } else {
                    fam.push(name.to_owned());
                }
                return;
            }
        }
    };
    // Windows system fonts (fall back to egui's built-ins elsewhere)
    try_font("ui", &["C:\\Windows\\Fonts\\segoeui.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"], FontFamily::Proportional, true);
    try_font("mono", &["C:\\Windows\\Fonts\\consola.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"], FontFamily::Monospace, true);
    try_font("sym", &["C:\\Windows\\Fonts\\seguisym.ttf"], FontFamily::Proportional, false);
    // CJK fallback so data in Chinese/Japanese/Korean renders
    try_font("cjk", &["C:\\Windows\\Fonts\\msyh.ttc", "C:\\Windows\\Fonts\\simsun.ttc"], FontFamily::Proportional, false);
    if let Some(cjk) = fonts.font_data.get("cjk").cloned() {
        let _ = cjk;
        fonts.families.entry(FontFamily::Monospace).or_default().push("cjk".to_owned());
    }
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context, dark: bool, font_size: f32) {
    let mut style = (*ctx.style()).clone();
    use egui::TextStyle::*;
    let fs = font_size.clamp(10.0, 22.0);
    style.text_styles = [
        (Heading, FontId::new(fs + 5.0, FontFamily::Proportional)),
        (Body, FontId::new(fs, FontFamily::Proportional)),
        (Monospace, FontId::new(fs, FontFamily::Monospace)),
        (Button, FontId::new(fs, FontFamily::Proportional)),
        (Small, FontId::new(fs - 2.5, FontFamily::Proportional)),
    ]
    .into();
    style.spacing.item_spacing = vec2(6.0, 4.0);
    style.spacing.button_padding = vec2(8.0, 3.0);
    style.spacing.interact_size.y = 22.0;
    style.spacing.scroll.bar_width = 9.0;
    style.spacing.scroll.floating = false;
    style.interaction.selectable_labels = false;

    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let r = egui::CornerRadius::same(4);
    v.window_corner_radius = egui::CornerRadius::same(8);
    v.menu_corner_radius = egui::CornerRadius::same(6);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    v.selection.bg_fill = if dark { Color32::from_rgb(38, 79, 160) } else { Color32::from_rgb(204, 224, 255) };
    v.selection.stroke = Stroke::new(1.0_f32, if dark { Color32::WHITE } else { Color32::from_rgb(20, 60, 140) });
    v.hyperlink_color = ACCENT;
    if dark {
        v.panel_fill = Color32::from_rgb(30, 31, 34);
        v.window_fill = Color32::from_rgb(43, 45, 48);
        v.extreme_bg_color = Color32::from_rgb(24, 25, 27);
        v.faint_bg_color = Color32::from_rgb(36, 38, 41);
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(52, 54, 58);
        v.widgets.inactive.bg_fill = Color32::from_rgb(52, 54, 58);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(64, 67, 72);
    } else {
        v.panel_fill = Color32::from_rgb(246, 247, 249);
        v.window_fill = Color32::WHITE;
        v.extreme_bg_color = Color32::WHITE;
        v.faint_bg_color = Color32::from_rgb(244, 247, 251);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(222, 225, 230));
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(255, 255, 255);
        v.widgets.inactive.bg_fill = Color32::from_rgb(236, 238, 242);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(208, 212, 218));
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(234, 241, 255);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(140, 170, 230));
        v.widgets.active.weak_bg_fill = Color32::from_rgb(214, 228, 255);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(40, 44, 52));
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(40, 44, 52));
    }
    style.visuals = v;
    ctx.set_style(style);
}

pub fn weak(ui: &Ui) -> Color32 {
    ui.visuals().weak_text_color()
}

pub fn border(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(60, 63, 68)
    } else {
        Color32::from_rgb(222, 225, 230)
    }
}

pub fn toolbar_bg(ui: &Ui) -> Color32 {
    toolbar_fill(ui.visuals().dark_mode)
}

pub fn toolbar_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(37, 39, 42)
    } else {
        Color32::from_rgb(252, 252, 253)
    }
}

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Icon {
    Connection,
    Query,
    Table,
    View,
    Function,
    Procedure,
    Trigger,
    Event,
    Sequence,
    User,
    Backup,
    Restore,
    Automation,
    Model,
    Database(Color32),
    DatabaseClosed,
    Schema,
    Folder,
    Key,
    Import,
    Export,
    Monitor,
    Search,
    Sync,
    Transfer,
    Generate,
    Dictionary,
    Refresh,
    Add,
    Remove,
    Save,
    Run,
    RunOne,
    Stop,
    Explain,
    Beautify,
    Filter,
    Sort,
    Form,
    Grid,
    Settings,
    Theme,
    History,
    Star,
    Close,
    Check,
    Undo,
    Copy,
    Open,
    Design,
    Text,
    ArrowUp,
    ArrowDown,
    First,
    Prev,
    Next,
    Last,
    Snippet,
    Info,
    Objects,
    Heart,
}

fn mix(c: Color32, k: f32) -> Color32 {
    Color32::from_rgb(
        (c.r() as f32 + (255.0 - c.r() as f32) * k) as u8,
        (c.g() as f32 + (255.0 - c.g() as f32) * k) as u8,
        (c.b() as f32 + (255.0 - c.b() as f32) * k) as u8,
    )
}

/// Paint an icon into `rect` (square-ish).
pub fn paint(p: &egui::Painter, rect: Rect, icon: Icon, dark: bool) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), vec2(s, s));
    let u = s / 16.0; // unit
    let at = |x: f32, y: f32| -> Pos2 { pos2(r.min.x + x * u, r.min.y + y * u) };
    let line = if dark { Color32::from_gray(200) } else { Color32::from_rgb(70, 76, 88) };
    let st = |c: Color32| Stroke::new((1.2 * u).max(1.0), c);
    let blue = Color32::from_rgb(52, 120, 230);
    let green = Color32::from_rgb(46, 170, 90);
    let orange = Color32::from_rgb(240, 140, 40);
    let purple = Color32::from_rgb(140, 90, 210);
    let teal = Color32::from_rgb(20, 160, 160);
    let red = Color32::from_rgb(220, 70, 60);
    let yellow = Color32::from_rgb(240, 190, 30);
    let cyl = |p: &egui::Painter, top: f32, bot: f32, x0: f32, x1: f32, col: Color32| {
        let rx = (x1 - x0) / 2.0 * u;
        let ry = 1.6 * u;
        let cx = r.min.x + (x0 + x1) / 2.0 * u;
        let body = Rect::from_min_max(pos2(cx - rx, r.min.y + top * u), pos2(cx + rx, r.min.y + bot * u));
        p.rect_filled(body, 0.0, col);
        p.add(Shape::ellipse_filled(pos2(cx, body.max.y), vec2(rx, ry), col));
        p.add(Shape::ellipse_filled(pos2(cx, body.min.y), vec2(rx, ry), mix(col, 0.35)));
        p.add(Shape::ellipse_stroke(pos2(cx, body.min.y), vec2(rx, ry), Stroke::new(0.8 * u, col)));
        let mid = body.min.y + body.height() * 0.5;
        p.add(Shape::line(
            (0..=12).map(|i| {
                let a = std::f32::consts::PI * i as f32 / 12.0;
                pos2(cx - rx * a.cos(), mid + ry * a.sin())
            }).collect(),
            Stroke::new(0.8 * u, mix(col, 0.45)),
        ));
    };
    let table = |p: &egui::Painter, x0: f32, y0: f32, x1: f32, y1: f32, col: Color32| {
        let tr = Rect::from_min_max(at(x0, y0), at(x1, y1));
        p.rect_filled(tr, 1.5 * u, if dark { Color32::from_gray(50) } else { Color32::WHITE });
        let hdr = Rect::from_min_max(tr.min, pos2(tr.max.x, tr.min.y + (y1 - y0) * u * 0.3));
        p.rect_filled(hdr, 1.5 * u, col);
        let gs = Stroke::new(0.7 * u, mix(col, 0.3));
        let h = tr.height() - hdr.height();
        for i in 1..3 {
            let y = hdr.max.y + h * i as f32 / 3.0;
            p.line_segment([pos2(tr.min.x, y), pos2(tr.max.x, y)], gs);
        }
        let x = tr.min.x + tr.width() * 0.4;
        p.line_segment([pos2(x, hdr.max.y), pos2(x, tr.max.y)], gs);
        p.rect_stroke(tr, 1.5 * u, Stroke::new(0.8 * u, col), egui::StrokeKind::Inside);
    };
    match icon {
        Icon::Connection => {
            // plug
            let c = green;
            p.rect_filled(Rect::from_min_max(at(4.0, 6.0), at(12.0, 11.0)), 2.0 * u, c);
            p.line_segment([at(6.0, 6.0), at(6.0, 2.5)], Stroke::new(1.6 * u, line));
            p.line_segment([at(10.0, 6.0), at(10.0, 2.5)], Stroke::new(1.6 * u, line));
            p.line_segment([at(8.0, 11.0), at(8.0, 14.5)], Stroke::new(2.0 * u, c));
        }
        Icon::Query => {
            let pg = Rect::from_min_max(at(3.0, 1.5), at(12.5, 14.5));
            p.rect_filled(pg, 1.5 * u, if dark { Color32::from_gray(60) } else { Color32::WHITE });
            p.rect_stroke(pg, 1.5 * u, st(orange), egui::StrokeKind::Inside);
            for i in 0..4 {
                let y = 4.5 + i as f32 * 2.4;
                p.line_segment([at(5.0, y), at(if i % 2 == 0 { 10.5 } else { 9.0 }, y)], Stroke::new(1.0 * u, orange));
            }
            p.add(Shape::convex_polygon(vec![at(10.0, 9.0), at(15.0, 12.0), at(10.0, 15.0)], green, Stroke::NONE));
        }
        Icon::Table | Icon::Objects => table(p, 1.5, 2.5, 14.5, 13.5, blue),
        Icon::View => {
            table(p, 1.5, 2.5, 14.5, 13.5, purple);
            p.circle_filled(at(11.5, 11.5), 3.2 * u, if dark { Color32::from_gray(40) } else { Color32::WHITE });
            p.circle_stroke(at(11.5, 11.5), 2.6 * u, Stroke::new(1.0 * u, purple));
            p.circle_filled(at(11.5, 11.5), 1.1 * u, purple);
        }
        Icon::Function | Icon::Procedure => {
            let c = if icon == Icon::Function { teal } else { Color32::from_rgb(200, 100, 160) };
            p.rect_filled(Rect::from_min_max(at(1.5, 1.5), at(14.5, 14.5)), 3.0 * u, c);
            p.text(r.center(), Align2::CENTER_CENTER, if icon == Icon::Function { "ƒx" } else { "P" }, FontId::proportional(8.5 * u), Color32::WHITE);
        }
        Icon::Trigger => {
            p.add(Shape::convex_polygon(vec![at(9.5, 1.0), at(3.5, 9.0), at(8.0, 9.0)], yellow, Stroke::NONE));
            p.add(Shape::convex_polygon(vec![at(8.0, 7.0), at(12.5, 7.0), at(6.5, 15.0)], yellow, Stroke::NONE));
        }
        Icon::Event | Icon::Automation | Icon::History => {
            let c = if icon == Icon::Automation { blue } else if icon == Icon::History { line } else { orange };
            p.circle_filled(r.center(), 6.5 * u, if dark { Color32::from_gray(50) } else { Color32::WHITE });
            p.circle_stroke(r.center(), 6.5 * u, st(c));
            p.line_segment([r.center(), at(8.0, 4.0)], Stroke::new(1.3 * u, c));
            p.line_segment([r.center(), at(11.0, 9.5)], Stroke::new(1.3 * u, c));
            if icon == Icon::Automation {
                p.add(Shape::convex_polygon(vec![at(12.0, 11.0), at(16.0, 13.0), at(12.0, 15.5)], green, Stroke::NONE));
            }
        }
        Icon::Sequence => {
            p.text(r.center(), Align2::CENTER_CENTER, "123", FontId::proportional(6.5 * u), orange);
        }
        Icon::User => {
            p.circle_filled(at(8.0, 5.0), 3.0 * u, blue);
            p.add(Shape::convex_polygon(
                (0..=16).map(|i| {
                    let a = std::f32::consts::PI * i as f32 / 16.0;
                    pos2(r.min.x + (8.0 - 6.0 * a.cos()) * u, r.min.y + (15.0 - 6.0 * a.sin()) * u)
                }).collect(),
                blue,
                Stroke::NONE,
            ));
        }
        Icon::Backup | Icon::Restore => {
            cyl(p, 3.0, 13.0, 1.5, 10.5, Color32::from_rgb(120, 130, 150));
            let c = if icon == Icon::Backup { green } else { orange };
            p.circle_filled(at(12.0, 11.5), 4.0 * u, c);
            let (a, b) = if icon == Icon::Backup { (at(12.0, 9.0), at(12.0, 14.0)) } else { (at(12.0, 14.0), at(12.0, 9.0)) };
            p.line_segment([a, b], Stroke::new(1.3 * u, Color32::WHITE));
            let dir = if icon == Icon::Backup { 1.0 } else { -1.0 };
            p.line_segment([b, pos2(b.x - 1.6 * u, b.y - 1.6 * u * dir)], Stroke::new(1.3 * u, Color32::WHITE));
            p.line_segment([b, pos2(b.x + 1.6 * u, b.y - 1.6 * u * dir)], Stroke::new(1.3 * u, Color32::WHITE));
        }
        Icon::Model => {
            table(p, 0.5, 1.0, 7.5, 7.5, blue);
            table(p, 8.5, 8.5, 15.5, 15.0, green);
            p.add(Shape::line(vec![at(7.5, 4.0), at(11.5, 4.0), at(11.5, 8.5)], Stroke::new(1.1 * u, line)));
        }
        Icon::Database(c) => cyl(p, 3.0, 13.0, 2.5, 13.5, c),
        Icon::DatabaseClosed => cyl(p, 3.0, 13.0, 2.5, 13.5, Color32::from_gray(160)),
        Icon::Schema => {
            for (i, c) in [(0, Color32::from_rgb(120, 160, 230)), (1, Color32::from_rgb(90, 130, 210)), (2, blue)] {
                let y = 3.0 + i as f32 * 3.5;
                p.add(Shape::convex_polygon(vec![at(8.0, y), at(14.5, y + 2.5), at(8.0, y + 5.0), at(1.5, y + 2.5)], c, Stroke::new(0.6 * u, Color32::WHITE)));
            }
        }
        Icon::Folder => {
            let c = Color32::from_rgb(232, 180, 60);
            p.rect_filled(Rect::from_min_max(at(1.5, 3.0), at(7.0, 6.0)), 1.0 * u, c);
            p.rect_filled(Rect::from_min_max(at(1.5, 4.5), at(14.5, 13.5)), 1.5 * u, mix(c, 0.15));
        }
        Icon::Key => {
            let c = Color32::from_rgb(220, 170, 20);
            p.circle_stroke(at(5.0, 8.0), 3.0 * u, Stroke::new(1.8 * u, c));
            p.line_segment([at(8.0, 8.0), at(15.0, 8.0)], Stroke::new(1.8 * u, c));
            p.line_segment([at(13.0, 8.0), at(13.0, 11.0)], Stroke::new(1.8 * u, c));
            p.line_segment([at(10.5, 8.0), at(10.5, 10.5)], Stroke::new(1.8 * u, c));
        }
        Icon::Import | Icon::Export => {
            let c = if icon == Icon::Import { green } else { blue };
            p.add(Shape::line(vec![at(2.0, 10.0), at(2.0, 14.0), at(14.0, 14.0), at(14.0, 10.0)], st(line)));
            let (a, b) = if icon == Icon::Import { (at(8.0, 1.5), at(8.0, 11.0)) } else { (at(8.0, 11.0), at(8.0, 1.5)) };
            p.line_segment([a, b], Stroke::new(1.8 * u, c));
            let d = if icon == Icon::Import { -1.0 } else { 1.0 };
            p.line_segment([b, pos2(b.x - 3.0 * u, b.y + 3.0 * u * d)], Stroke::new(1.8 * u, c));
            p.line_segment([b, pos2(b.x + 3.0 * u, b.y + 3.0 * u * d)], Stroke::new(1.8 * u, c));
        }
        Icon::Monitor => {
            let rr = Rect::from_min_max(at(1.5, 2.0), at(14.5, 12.0));
            p.rect_stroke(rr, 1.5 * u, st(line), egui::StrokeKind::Inside);
            p.add(Shape::line(vec![at(3.0, 9.5), at(6.0, 6.5), at(8.5, 8.5), at(13.0, 4.0)], Stroke::new(1.4 * u, green)));
            p.line_segment([at(5.0, 14.5), at(11.0, 14.5)], st(line));
        }
        Icon::Search => {
            p.circle_stroke(at(6.5, 6.5), 4.5 * u, Stroke::new(1.6 * u, line));
            p.line_segment([at(10.0, 10.0), at(14.5, 14.5)], Stroke::new(2.0 * u, line));
        }
        Icon::Sync | Icon::Refresh => {
            let c = if icon == Icon::Sync { purple } else { line };
            let arc = |a0: f32, a1: f32| -> Vec<Pos2> {
                (0..=10).map(|i| {
                    let a = a0 + (a1 - a0) * i as f32 / 10.0;
                    pos2(r.center().x + 5.5 * u * a.cos(), r.center().y + 5.5 * u * a.sin())
                }).collect()
            };
            use std::f32::consts::PI;
            p.add(Shape::line(arc(PI * 1.1, PI * 1.9), Stroke::new(1.5 * u, c)));
            p.add(Shape::line(arc(PI * 0.1, PI * 0.9), Stroke::new(1.5 * u, c)));
            let t1 = pos2(r.center().x + 5.5 * u * (PI * 1.9).cos(), r.center().y + 5.5 * u * (PI * 1.9).sin());
            p.add(Shape::convex_polygon(vec![t1 + vec2(-2.5 * u, -1.0 * u), t1 + vec2(1.5 * u, -2.0 * u), t1 + vec2(1.0 * u, 2.0 * u)], c, Stroke::NONE));
            let t2 = pos2(r.center().x + 5.5 * u * (PI * 0.9).cos(), r.center().y + 5.5 * u * (PI * 0.9).sin());
            p.add(Shape::convex_polygon(vec![t2 + vec2(2.5 * u, 1.0 * u), t2 + vec2(-1.5 * u, 2.0 * u), t2 + vec2(-1.0 * u, -2.0 * u)], c, Stroke::NONE));
        }
        Icon::Transfer => {
            cyl(p, 3.0, 12.0, 0.5, 6.0, blue);
            cyl(p, 3.0, 12.0, 10.0, 15.5, green);
            p.line_segment([at(6.5, 8.0), at(9.5, 8.0)], Stroke::new(1.5 * u, line));
            p.add(Shape::convex_polygon(vec![at(9.5, 6.3), at(10.0, 8.0), at(9.5, 9.7)], line, Stroke::new(1.0 * u, line)));
        }
        Icon::Generate => {
            let c = Color32::from_rgb(230, 120, 200);
            let star = |cx: f32, cy: f32, rr: f32| {
                let pts: Vec<Pos2> = (0..8)
                    .map(|i| {
                        let a = std::f32::consts::PI * i as f32 / 4.0;
                        let rad = if i % 2 == 0 { rr } else { rr * 0.35 };
                        pos2(r.min.x + (cx + rad * a.cos()) * u, r.min.y + (cy + rad * a.sin()) * u)
                    })
                    .collect();
                p.add(Shape::convex_polygon(pts, c, Stroke::NONE));
            };
            star(6.0, 9.0, 5.5);
            star(12.5, 4.0, 3.0);
        }
        Icon::Dictionary => {
            let c = Color32::from_rgb(180, 90, 60);
            p.rect_filled(Rect::from_min_max(at(3.0, 1.5), at(13.0, 14.5)), 1.5 * u, c);
            p.rect_filled(Rect::from_min_max(at(4.5, 1.5), at(13.0, 12.5)), 1.0 * u, mix(c, 0.25));
            p.line_segment([at(6.5, 5.0), at(11.0, 5.0)], Stroke::new(1.0 * u, Color32::WHITE));
            p.line_segment([at(6.5, 7.5), at(11.0, 7.5)], Stroke::new(1.0 * u, Color32::WHITE));
        }
        Icon::Add => {
            p.line_segment([at(8.0, 3.0), at(8.0, 13.0)], Stroke::new(1.8 * u, green));
            p.line_segment([at(3.0, 8.0), at(13.0, 8.0)], Stroke::new(1.8 * u, green));
        }
        Icon::Remove => {
            p.line_segment([at(3.0, 8.0), at(13.0, 8.0)], Stroke::new(1.8 * u, red));
        }
        Icon::Close => {
            p.line_segment([at(4.0, 4.0), at(12.0, 12.0)], Stroke::new(1.6 * u, red));
            p.line_segment([at(12.0, 4.0), at(4.0, 12.0)], Stroke::new(1.6 * u, red));
        }
        Icon::Check => {
            p.add(Shape::line(vec![at(3.0, 8.5), at(6.5, 12.0), at(13.0, 4.5)], Stroke::new(1.9 * u, green)));
        }
        Icon::Undo => {
            p.add(Shape::line(
                (0..=10).map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / 10.0 * 1.1);
                    pos2(r.center().x + 5.0 * u * a.cos(), r.center().y + 1.0 * u + 5.0 * u * a.sin())
                }).collect(),
                Stroke::new(1.5 * u, orange),
            ));
            p.add(Shape::convex_polygon(vec![at(0.8, 9.0), at(5.0, 9.0), at(3.0, 5.5)], orange, Stroke::NONE));
        }
        Icon::Save => {
            let rr = Rect::from_min_max(at(2.0, 2.0), at(14.0, 14.0));
            p.rect_filled(rr, 1.5 * u, blue);
            p.rect_filled(Rect::from_min_max(at(4.5, 2.0), at(11.5, 6.5)), 0.5 * u, Color32::WHITE);
            p.rect_filled(Rect::from_min_max(at(4.0, 9.0), at(12.0, 14.0)), 0.5 * u, mix(blue, 0.7));
        }
        Icon::Run | Icon::RunOne => {
            p.add(Shape::convex_polygon(vec![at(4.0, 2.5), at(13.5, 8.0), at(4.0, 13.5)], green, Stroke::NONE));
            if icon == Icon::RunOne {
                p.line_segment([at(14.5, 3.0), at(14.5, 13.0)], Stroke::new(1.5 * u, green));
            }
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_min_max(at(3.5, 3.5), at(12.5, 12.5)), 1.5 * u, red);
        }
        Icon::Explain => {
            p.rect_filled(Rect::from_min_max(at(1.0, 2.0), at(6.0, 6.0)), 1.0 * u, teal);
            p.rect_filled(Rect::from_min_max(at(10.0, 1.0), at(15.0, 5.0)), 1.0 * u, orange);
            p.rect_filled(Rect::from_min_max(at(10.0, 11.0), at(15.0, 15.0)), 1.0 * u, blue);
            p.add(Shape::line(vec![at(6.0, 4.0), at(8.0, 4.0), at(8.0, 3.0), at(10.0, 3.0)], st(line)));
            p.add(Shape::line(vec![at(8.0, 4.0), at(8.0, 13.0), at(10.0, 13.0)], st(line)));
        }
        Icon::Beautify => {
            p.line_segment([at(2.0, 14.0), at(11.0, 5.0)], Stroke::new(2.0 * u, Color32::from_rgb(150, 110, 70)));
            for (x, y) in [(12.5, 2.0), (14.5, 6.0), (9.5, 1.5)] {
                p.circle_filled(at(x, y), 1.0 * u, yellow);
            }
        }
        Icon::Filter => {
            p.add(Shape::convex_polygon(vec![at(1.5, 2.5), at(14.5, 2.5), at(9.5, 8.5), at(9.5, 14.0), at(6.5, 12.5), at(6.5, 8.5)], blue, Stroke::NONE));
        }
        Icon::Sort => {
            p.line_segment([at(5.0, 2.0), at(5.0, 14.0)], st(line));
            p.add(Shape::convex_polygon(vec![at(2.0, 5.0), at(5.0, 1.5), at(8.0, 5.0)], line, Stroke::NONE));
            for (i, w) in [6.0, 4.5, 3.0].iter().enumerate() {
                let y = 5.0 + i as f32 * 3.5;
                p.line_segment([at(9.0, y), at(9.0 + w, y)], Stroke::new(1.4 * u, blue));
            }
        }
        Icon::Form => {
            for i in 0..3 {
                let y = 3.0 + i as f32 * 4.0;
                p.rect_filled(Rect::from_min_max(at(1.5, y), at(5.5, y + 2.2)), 0.5 * u, line);
                p.rect_stroke(Rect::from_min_max(at(7.0, y - 0.3), at(14.5, y + 2.5)), 0.5 * u, Stroke::new(1.0 * u, blue), egui::StrokeKind::Inside);
            }
        }
        Icon::Grid => table(p, 1.5, 2.5, 14.5, 13.5, Color32::from_rgb(100, 110, 130)),
        Icon::Settings => {
            p.circle_stroke(r.center(), 4.2 * u, Stroke::new(2.4 * u, line));
            for i in 0..8 {
                let a = std::f32::consts::PI * i as f32 / 4.0;
                let c = r.center();
                p.line_segment([c + vec2(a.cos(), a.sin()) * 5.0 * u, c + vec2(a.cos(), a.sin()) * 7.0 * u], Stroke::new(2.0 * u, line));
            }
        }
        Icon::Theme => {
            p.circle_filled(r.center(), 6.0 * u, line);
            p.circle_filled(r.center() + vec2(2.6 * u, -2.2 * u), 5.0 * u, if dark { Color32::from_rgb(37, 39, 42) } else { Color32::WHITE });
        }
        Icon::Star => {
            let pts: Vec<Pos2> = (0..10)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 5.0;
                    let rad = if i % 2 == 0 { 7.0 } else { 3.0 };
                    pos2(r.center().x + rad * u * a.cos(), r.center().y + 0.5 * u + rad * u * a.sin())
                })
                .collect();
            // non-convex: draw as fan of triangles
            let c = r.center() + vec2(0.0, 0.5 * u);
            for i in 0..10 {
                p.add(Shape::convex_polygon(vec![c, pts[i], pts[(i + 1) % 10]], yellow, Stroke::NONE));
            }
        }
        Icon::Copy => {
            p.rect_stroke(Rect::from_min_max(at(2.0, 2.0), at(10.0, 11.0)), 1.0 * u, st(line), egui::StrokeKind::Inside);
            p.rect_filled(Rect::from_min_max(at(6.0, 5.5), at(14.0, 14.5)), 1.0 * u, if dark { Color32::from_gray(60) } else { Color32::WHITE });
            p.rect_stroke(Rect::from_min_max(at(6.0, 5.5), at(14.0, 14.5)), 1.0 * u, st(blue), egui::StrokeKind::Inside);
        }
        Icon::Open => {
            table(p, 1.5, 2.5, 12.5, 12.5, blue);
            p.add(Shape::convex_polygon(vec![at(9.0, 8.0), at(15.5, 11.5), at(9.0, 15.0)], green, Stroke::NONE));
        }
        Icon::Design => {
            table(p, 1.5, 2.5, 12.5, 12.5, blue);
            p.line_segment([at(8.0, 15.0), at(15.0, 8.0)], Stroke::new(2.2 * u, orange));
        }
        Icon::Text => {
            p.text(r.center(), Align2::CENTER_CENTER, "T", FontId::proportional(13.0 * u), line);
        }
        Icon::ArrowUp | Icon::ArrowDown => {
            let (a, b, c) = if icon == Icon::ArrowUp { (at(3.0, 11.0), at(8.0, 4.0), at(13.0, 11.0)) } else { (at(3.0, 5.0), at(8.0, 12.0), at(13.0, 5.0)) };
            p.add(Shape::line(vec![a, b, c], Stroke::new(1.8 * u, line)));
        }
        Icon::First | Icon::Last => {
            let flip = icon == Icon::Last;
            let x = |v: f32| if flip { 16.0 - v } else { v };
            p.line_segment([at(x(3.5), 3.0), at(x(3.5), 13.0)], Stroke::new(1.6 * u, line));
            p.add(Shape::line(vec![at(x(12.0), 3.5), at(x(6.5), 8.0), at(x(12.0), 12.5)], Stroke::new(1.6 * u, line)));
        }
        Icon::Prev | Icon::Next => {
            let flip = icon == Icon::Next;
            let x = |v: f32| if flip { 16.0 - v } else { v };
            p.add(Shape::line(vec![at(x(10.5), 3.5), at(x(5.0), 8.0), at(x(10.5), 12.5)], Stroke::new(1.6 * u, line)));
        }
        Icon::Snippet => {
            p.text(r.center(), Align2::CENTER_CENTER, "{ }", FontId::monospace(8.0 * u), teal);
        }
        Icon::Heart => {
            let c = Color32::from_rgb(235, 70, 100);
            p.circle_filled(at(5.3, 6.0), 3.4 * u, c);
            p.circle_filled(at(10.7, 6.0), 3.4 * u, c);
            p.add(Shape::convex_polygon(vec![at(2.0, 7.2), at(14.0, 7.2), at(8.0, 14.2)], c, Stroke::NONE));
        }
        Icon::Info => {
            p.circle_filled(r.center(), 6.5 * u, blue);
            p.text(r.center(), Align2::CENTER_CENTER, "i", FontId::proportional(10.0 * u), Color32::WHITE);
        }
    }
}

/// Small inline icon of `size` px.
pub fn icon(ui: &mut Ui, ic: Icon, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint(ui.painter(), rect, ic, ui.visuals().dark_mode);
    resp
}

/// Big Navicat-style toolbar button: icon above label.
pub fn big_button(ui: &mut Ui, ic: Icon, label: &str) -> Response {
    let w = (ui.fonts(|f| f.layout_no_wrap(label.to_string(), FontId::proportional(12.0), Color32::WHITE).size().x) + 16.0).max(54.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 58.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let ir = Rect::from_center_size(pos2(rect.center().x, rect.min.y + 20.0), vec2(28.0, 28.0));
    paint(ui.painter(), ir, ic, ui.visuals().dark_mode);
    ui.painter().text(pos2(rect.center().x, rect.max.y - 10.0), Align2::CENTER_CENTER, label, FontId::proportional(12.0), ui.visuals().text_color());
    resp
}

/// Compact toolbar button: small icon + label.
pub fn tool_button(ui: &mut Ui, ic: Icon, label: &str) -> Response {
    tool_button_enabled(ui, ic, label, true)
}

pub fn tool_button_enabled(ui: &mut Ui, ic: Icon, label: &str, enabled: bool) -> Response {
    let font = FontId::proportional(ui.style().text_styles[&egui::TextStyle::Body].size - 0.5);
    let tw = if label.is_empty() { 0.0 } else { ui.fonts(|f| f.layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE).size().x) + 6.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(16.0 + 10.0 + tw, 24.0), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let ir = Rect::from_center_size(pos2(rect.min.x + 13.0, rect.center().y), vec2(16.0, 16.0));
    paint(ui.painter(), ir, ic, ui.visuals().dark_mode);
    let col = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    if !label.is_empty() {
        ui.painter().text(pos2(rect.min.x + 24.0, rect.center().y), Align2::LEFT_CENTER, label, font, col);
    }
    if !enabled {
        ui.painter().rect_filled(ir, 0.0, ui.visuals().panel_fill.gamma_multiply(0.6));
    }
    resp
}

/// Row with icon + selectable label (tree items).
pub fn icon_selectable(ui: &mut Ui, ic: Icon, text: &str, selected: bool) -> Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, ui.visuals().text_color()));
    let w = (ui.available_width()).max(galley.size().x + 26.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, 3.0, ui.visuals().selection.bg_fill);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    paint(ui.painter(), Rect::from_center_size(pos2(rect.min.x + 10.0, rect.center().y), vec2(16.0, 16.0)), ic, ui.visuals().dark_mode);
    ui.painter().galley(pos2(rect.min.x + 22.0, rect.center().y - galley.size().y / 2.0), galley, ui.visuals().text_color());
    resp
}

pub fn separator_v(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 22.0), Sense::hover());
    ui.painter().line_segment([pos2(rect.center().x, rect.min.y + 3.0), pos2(rect.center().x, rect.max.y - 3.0)], Stroke::new(1.0_f32, border(ui)));
}

/// Generates the application window icon (RGBA).
pub fn app_icon() -> egui::IconData {
    let n = 64u32;
    let mut rgba = vec![0u8; (n * n * 4) as usize];
    let blue = [47u8, 111, 237];
    let light = [130u8, 170, 250];
    for y in 0..n {
        for x in 0..n {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let cx = 32.0;
            let rx = 22.0;
            let ry = 7.0;
            let inside_body = (fx - cx).abs() <= rx && fy >= 14.0 && fy <= 50.0;
            let top = ((fx - cx) / rx).powi(2) + ((fy - 14.0) / ry).powi(2) <= 1.0;
            let bot = ((fx - cx) / rx).powi(2) + ((fy - 50.0) / ry).powi(2) <= 1.0;
            let band = |yy: f32| ((fx - cx) / rx).powi(2) + ((fy - yy) / ry).powi(2) <= 1.0 && ((fx - cx) / rx).powi(2) + ((fy - yy) / ry).powi(2) >= 0.75 && fy > yy;
            let i = ((y * n + x) * 4) as usize;
            let c = if top {
                Some(light)
            } else if band(26.0) || band(38.0) {
                Some(light)
            } else if inside_body || bot {
                Some(blue)
            } else {
                None
            };
            if let Some(c) = c {
                rgba[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
    }
    egui::IconData { rgba, width: n, height: n }
}
