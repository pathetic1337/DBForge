//! A fast virtualized data grid used by the table data editor and query results.

use crate::model::{Cell, ColMeta};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Key, Rect, Sense, Stroke, Ui};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowMark {
    Clean,
    Modified,
    New,
    Deleted,
}

#[derive(Default)]
pub struct GridState {
    pub widths: Vec<f32>,
    /// focused cell (row, col)
    pub cur: Option<(usize, usize)>,
    pub sel_rows: BTreeSet<usize>,
    anchor_row: Option<usize>,
    pub editing: Option<(usize, usize, String, bool)>,
    pub sort: Option<(usize, bool)>,
    pub scroll_to_row: Option<usize>,
    ctx_cell: Option<(usize, usize)>,
    resizing: Option<(usize, f32, f32)>,
    pub has_focus: bool,
}

pub enum GridEvent {
    Sort(usize, bool),
    Commit(usize, usize, String),
    SetNull(usize, usize),
    DeleteRows(Vec<usize>),
    AddRow,
    DuplicateRow(usize),
    FilterBy(usize, usize, bool),
    CopyAs(&'static str, Vec<usize>),
    PickFk(usize, usize),
    RowDoubleClick(usize),
    Custom(&'static str, usize, usize),
}

pub struct GridOpts<'a> {
    pub editable: bool,
    pub marks: Option<&'a [RowMark]>,
    pub modified: &'a dyn Fn(usize, usize) -> bool,
    pub fk_cols: &'a [bool],
    pub pk_cols: &'a [bool],
    pub row_offset: usize,
}

impl GridState {
    pub fn reset(&mut self) {
        self.widths.clear();
        self.cur = None;
        self.sel_rows.clear();
        self.editing = None;
        self.anchor_row = None;
    }
    pub fn selected_rows(&self) -> Vec<usize> {
        if !self.sel_rows.is_empty() {
            self.sel_rows.iter().cloned().collect()
        } else if let Some((r, _)) = self.cur {
            vec![r]
        } else {
            vec![]
        }
    }
}

const ROW_H: f32 = 23.0;
const HDR_H: f32 = 38.0;

fn auto_width(ui: &Ui, col: &ColMeta, rows: &[Vec<Cell>], ci: usize) -> f32 {
    let font = FontId::proportional(13.0);
    let mut w = ui.fonts(|f| f.layout_no_wrap(col.name.clone(), FontId::proportional(13.5), Color32::WHITE).size().x) + 30.0;
    w = w.max(ui.fonts(|f| f.layout_no_wrap(col.type_name.clone(), FontId::proportional(11.0), Color32::WHITE).size().x) + 16.0);
    for r in rows.iter().take(60) {
        if let Some(c) = r.get(ci) {
            let s = c.display();
            let s: String = s.chars().take(60).collect();
            let tw = ui.fonts(|f| f.layout_no_wrap(s, font.clone(), Color32::WHITE).size().x) + 16.0;
            w = w.max(tw);
        }
    }
    w.clamp(60.0, 380.0)
}

/// Draw the grid. Returns events for the owner to apply.
pub fn show(ui: &mut Ui, id: egui::Id, st: &mut GridState, cols: &[ColMeta], rows: &[Vec<Cell>], o: &GridOpts) -> Vec<GridEvent> {
    let mut ev = Vec::new();
    let dark = ui.visuals().dark_mode;
    if st.widths.len() != cols.len() {
        st.widths = cols.iter().enumerate().map(|(i, c)| auto_width(ui, c, rows, i)).collect();
    }
    let n = rows.len();
    let gutter_w = {
        let digits = ((n + o.row_offset).max(1) as f32).log10().floor() + 1.0;
        (digits * 8.0 + 26.0).max(40.0)
    };
    let total_w: f32 = st.widths.iter().sum::<f32>();
    let total_h = n as f32 * ROW_H;
    let full = ui.available_rect_before_wrap();
    let (full, outer) = ui.allocate_exact_size(full.size(), Sense::click());
    let hdr_rect = Rect::from_min_max(pos2(full.min.x + gutter_w, full.min.y), pos2(full.max.x, full.min.y + HDR_H));
    let gutter_rect = Rect::from_min_max(pos2(full.min.x, full.min.y + HDR_H), pos2(full.min.x + gutter_w, full.max.y));
    let body_rect = Rect::from_min_max(pos2(full.min.x + gutter_w, full.min.y + HDR_H), full.max);
    let bg = ui.visuals().extreme_bg_color;
    let grid_line = if dark { Color32::from_gray(55) } else { Color32::from_rgb(228, 231, 236) };
    let hdr_bg = if dark { Color32::from_rgb(40, 42, 46) } else { Color32::from_rgb(243, 245, 248) };
    let text_col = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();
    ui.painter().rect_filled(full, 0.0, bg);
    // keyboard focus follows the last pointer press: pressing anywhere else
    // (another panel, a dialog window on top) stops the grid from taking keys
    if let Some(p) = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None }) {
        st.has_focus = full.contains(p) && ui.ctx().layer_id_at(p) == Some(ui.layer_id());
    }

    // ---- keyboard ------------------------------------------------------------
    let editing_now = st.editing.is_some();
    if st.has_focus && !editing_now && n > 0 && ui.memory(|m| m.focused().is_none()) {
        let (mut r, mut c) = st.cur.unwrap_or((0, 0));
        let mut moved = false;
        ui.input(|i| {
            let page = ((body_rect.height() / ROW_H) as usize).max(1);
            if i.key_pressed(Key::ArrowDown) {
                r = (r + 1).min(n - 1);
                moved = true;
            }
            if i.key_pressed(Key::ArrowUp) {
                r = r.saturating_sub(1);
                moved = true;
            }
            if i.key_pressed(Key::ArrowRight) || (i.key_pressed(Key::Tab) && !i.modifiers.shift) {
                c = (c + 1).min(cols.len().saturating_sub(1));
                moved = true;
            }
            if i.key_pressed(Key::ArrowLeft) || (i.key_pressed(Key::Tab) && i.modifiers.shift) {
                c = c.saturating_sub(1);
                moved = true;
            }
            if i.key_pressed(Key::PageDown) {
                r = (r + page).min(n - 1);
                moved = true;
            }
            if i.key_pressed(Key::PageUp) {
                r = r.saturating_sub(page);
                moved = true;
            }
            if i.key_pressed(Key::Home) && i.modifiers.command {
                r = 0;
                moved = true;
            }
            if i.key_pressed(Key::End) && i.modifiers.command {
                r = n - 1;
                moved = true;
            }
        });
        if moved {
            let shift = ui.input(|i| i.modifiers.shift);
            if shift {
                let a = st.anchor_row.unwrap_or(r);
                st.sel_rows = (a.min(r)..=a.max(r)).collect();
            } else {
                st.sel_rows.clear();
                st.anchor_row = Some(r);
            }
            st.cur = Some((r, c));
            st.scroll_to_row = Some(r);
        }
        if let Some((r, c)) = st.cur {
            if o.editable && ui.input(|i| i.key_pressed(Key::F2) || i.key_pressed(Key::Enter)) && r < n {
                st.editing = Some((r, c, rows[r][c].as_text().to_string(), true));
            }
            if o.editable && ui.input(|i| i.key_pressed(Key::Delete) && i.modifiers.command) {
                ev.push(GridEvent::DeleteRows(st.selected_rows()));
            }
            if ui.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, Key::C)))
                || ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)))
            {
                let txt = copy_text(cols, rows, st, false);
                ui.ctx().copy_text(txt);
            }
            // typing starts editing (like a spreadsheet)
            if o.editable {
                let typed: Option<String> = ui.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        egui::Event::Text(t) if !i.modifiers.command => Some(t.clone()),
                        _ => None,
                    })
                });
                if typed.is_some() && r < n {
                    // the editor collects this frame's typed text itself (avoids losing or doubling keys)
                    st.editing = Some((r, c, String::new(), true));
                }
            }
        }
    }

    // ---- body (scrollable) ---------------------------------------------------
    let mut scroll_offset = vec2(0.0, 0.0);
    let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body_rect).id_salt(id.with("body")));
    let mut sa = egui::ScrollArea::both().id_salt(id.with("scroll")).auto_shrink([false, false]);
    if let Some(r) = st.scroll_to_row.take() {
        let cur_off = egui::scroll_area::State::load(ui.ctx(), body_ui.make_persistent_id(id.with("scroll"))).map(|s| s.offset.y).unwrap_or(0.0);
        let top = r as f32 * ROW_H;
        let vis_h = body_rect.height() - 12.0;
        if top < cur_off {
            sa = sa.vertical_scroll_offset(top);
        } else if top + ROW_H > cur_off + vis_h {
            sa = sa.vertical_scroll_offset(top + ROW_H - vis_h);
        }
    }
    let out = sa.show_viewport(&mut body_ui, |ui, vp| {
        ui.set_min_size(vec2(total_w.max(vp.width()), total_h.max(vp.height())));
        let origin = ui.min_rect().min;
        let content = Rect::from_min_size(origin, vec2(total_w.max(vp.width()), total_h.max(vp.height())));
        let resp = ui.interact(content, id.with("cells"), Sense::click());
        let first = (vp.min.y / ROW_H).floor().max(0.0) as usize;
        let last = ((vp.max.y / ROW_H).ceil() as usize + 1).min(n);
        let painter = ui.painter().clone();
        let clip = ui.clip_rect();
        // column x positions
        let mut xs = Vec::with_capacity(cols.len() + 1);
        let mut x = 0.0;
        for w in &st.widths {
            xs.push(x);
            x += *w;
        }
        xs.push(x);
        let font = FontId::proportional(13.0);
        for r in first..last {
            let y = origin.y + r as f32 * ROW_H;
            let mark = o.marks.and_then(|m| m.get(r)).copied().unwrap_or(RowMark::Clean);
            let row_rect = Rect::from_min_size(pos2(origin.x, y), vec2(total_w, ROW_H));
            let selected_row = st.sel_rows.contains(&r) || st.cur.map(|c| c.0 == r).unwrap_or(false);
            let row_bg = match mark {
                RowMark::New => Some(if dark { Color32::from_rgb(30, 60, 40) } else { Color32::from_rgb(230, 248, 234) }),
                RowMark::Deleted => Some(if dark { Color32::from_rgb(70, 35, 35) } else { Color32::from_rgb(253, 232, 232) }),
                _ => {
                    if selected_row {
                        Some(if dark { Color32::from_rgb(40, 58, 92) } else { Color32::from_rgb(226, 237, 255) })
                    } else if r % 2 == 1 {
                        Some(ui.visuals().faint_bg_color)
                    } else {
                        None
                    }
                }
            };
            if let Some(b) = row_bg {
                painter.rect_filled(row_rect, 0.0, b);
            }
            for (ci, col) in cols.iter().enumerate() {
                let cx0 = origin.x + xs[ci];
                if cx0 > clip.max.x || cx0 + st.widths[ci] < clip.min.x {
                    continue;
                }
                let cr = Rect::from_min_size(pos2(cx0, y), vec2(st.widths[ci], ROW_H));
                if (o.modified)(r, ci) {
                    painter.rect_filled(cr.shrink(0.5), 0.0, if dark { Color32::from_rgb(90, 80, 30) } else { Color32::from_rgb(255, 243, 196) });
                }
                if let Some(Some(cell)) = rows.get(r).map(|row| row.get(ci)) {
                    let is_null = cell.is_null();
                    let s = cell.display();
                    let color = if is_null || matches!(cell, Cell::Bytes(_)) { weak } else { text_col };
                    let right = col.numeric && !is_null;
                    let p = painter.with_clip_rect(cr.shrink2(vec2(4.0, 0.0)).intersect(clip));
                    let pos = if right { pos2(cr.max.x - 6.0, cr.center().y) } else { pos2(cr.min.x + 6.0, cr.center().y) };
                    let g = p.layout_no_wrap(s.to_string(), if is_null { FontId::proportional(12.0) } else { font.clone() }, color);
                    let gpos = if right { pos2(pos.x - g.size().x, pos.y - g.size().y / 2.0) } else { pos2(pos.x, pos.y - g.size().y / 2.0) };
                    if mark == RowMark::Deleted {
                        p.line_segment([pos2(gpos.x, cr.center().y), pos2(gpos.x + g.size().x, cr.center().y)], Stroke::new(1.0_f32, color));
                    }
                    p.galley(gpos, g, color);
                }
                painter.line_segment([pos2(cr.max.x - 0.5, cr.min.y), pos2(cr.max.x - 0.5, cr.max.y)], Stroke::new(1.0_f32, grid_line));
            }
            painter.line_segment([pos2(origin.x, y + ROW_H - 0.5), pos2(origin.x + total_w, y + ROW_H - 0.5)], Stroke::new(1.0_f32, grid_line));
        }
        // focused cell border
        if let Some((r, c)) = st.cur {
            if r < n && c < cols.len() {
                let cr = Rect::from_min_size(pos2(origin.x + xs[c], origin.y + r as f32 * ROW_H), vec2(st.widths[c], ROW_H));
                painter.rect_stroke(cr.shrink(0.5), 0.0, Stroke::new(1.6_f32, crate::theme::ACCENT), egui::StrokeKind::Inside);
            }
        }
        // hit testing
        let hit = |p: egui::Pos2| -> Option<(usize, usize)> {
            let lx = p.x - origin.x;
            let ly = p.y - origin.y;
            if lx < 0.0 || ly < 0.0 {
                return None;
            }
            let r = (ly / ROW_H) as usize;
            let c = xs.windows(2).position(|w| lx >= w[0] && lx < w[1])?;
            if r < n {
                Some((r, c))
            } else {
                None
            }
        };
        if let Some(pos) = resp.interact_pointer_pos() {
            if resp.clicked() || resp.secondary_clicked() || resp.double_clicked() {
                st.has_focus = true;
                ui.memory_mut(|m| {
                    if let Some(f) = m.focused() {
                        m.surrender_focus(f)
                    }
                });
                if let Some((r, c)) = hit(pos) {
                    // commit pending edit first
                    if let Some((er, ec, txt, _)) = st.editing.take() {
                        ev.push(GridEvent::Commit(er, ec, txt));
                    }
                    let mods = ui.input(|i| i.modifiers);
                    if resp.secondary_clicked() {
                        if !st.sel_rows.contains(&r) {
                            st.sel_rows.clear();
                        }
                        st.ctx_cell = Some((r, c));
                        st.cur = Some((r, c));
                    } else if mods.shift {
                        let a = st.anchor_row.unwrap_or(r);
                        st.sel_rows = (a.min(r)..=a.max(r)).collect();
                        st.cur = Some((r, c));
                    } else if mods.command {
                        if !st.sel_rows.insert(r) {
                            st.sel_rows.remove(&r);
                        }
                        st.cur = Some((r, c));
                        st.anchor_row = Some(r);
                    } else {
                        st.sel_rows.clear();
                        st.cur = Some((r, c));
                        st.anchor_row = Some(r);
                    }
                    if resp.double_clicked() {
                        if o.editable {
                            st.editing = Some((r, c, rows[r][c].as_text().to_string(), true));
                        } else {
                            ev.push(GridEvent::RowDoubleClick(r));
                        }
                    }
                } else if o.editable && resp.double_clicked() {
                    ev.push(GridEvent::AddRow);
                }
            }
        }
        // inline editor
        let mut finish: Option<bool> = None; // Some(true)=commit
        if let Some((r, c, txt, first_frame)) = &mut st.editing {
            if *r < n && *c < cols.len() {
                let cr = Rect::from_min_size(pos2(origin.x + xs[*c], origin.y + *r as f32 * ROW_H), vec2(st.widths[*c].max(120.0), ROW_H));
                ui.painter().rect_filled(cr, 0.0, ui.visuals().extreme_bg_color);
                let te = egui::TextEdit::singleline(txt).id(id.with("cell_editor")).frame(true).margin(vec2(4.0, 2.0)).desired_width(cr.width());
                let resp = ui.put(cr, te);
                if *first_frame {
                    if resp.has_focus() {
                        *first_frame = false;
                        // put the cursor at the end of the text
                        if let Some(mut s) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
                            let n = txt.chars().count();
                            s.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(n))));
                            s.store(ui.ctx(), resp.id);
                        }
                    } else {
                        // keep characters typed before the editor got focus
                        let typed: String = ui.input(|i| {
                            i.events
                                .iter()
                                .filter_map(|e| match e {
                                    egui::Event::Text(t) => Some(t.clone()),
                                    _ => None,
                                })
                                .collect()
                        });
                        txt.push_str(&typed);
                        resp.request_focus();
                        ui.ctx().request_repaint();
                    }
                } else if resp.lost_focus() || !resp.has_focus() {
                    let esc = ui.input(|i| i.key_pressed(Key::Escape));
                    finish = Some(!esc);
                }
            } else {
                finish = Some(false);
            }
        }
        if let Some(commit) = finish {
            if let Some((r, c, txt, _)) = st.editing.take() {
                if commit {
                    ev.push(GridEvent::Commit(r, c, txt));
                    // Enter moves down like a spreadsheet, Tab moves right
                    if ui.input(|i| i.key_pressed(Key::Tab)) {
                        st.cur = Some((r, (c + 1).min(cols.len() - 1)));
                    } else if ui.input(|i| i.key_pressed(Key::Enter)) && r + 1 < n {
                        st.cur = Some((r + 1, c));
                    }
                }
            }
        }
        resp
    });
    scroll_offset = out.state.offset;
    let cells_resp = out.inner;

    // ---- context menu ----------------------------------------------------------
    cells_resp.context_menu(|ui| {
        let Some((r, c)) = st.ctx_cell else {
            ui.label("No cell");
            return;
        };
        let sel = st.selected_rows();
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(copy_text(cols, rows, st, false));
            ui.close_menu();
        }
        if ui.button("Copy with column names").clicked() {
            ui.ctx().copy_text(copy_text(cols, rows, st, true));
            ui.close_menu();
        }
        ui.menu_button("Copy as", |ui| {
            for (k, l) in [("insert", "INSERT statement"), ("update", "UPDATE statement"), ("csv", "CSV"), ("json", "JSON"), ("markdown", "Markdown table")] {
                if ui.button(l).clicked() {
                    ev.push(GridEvent::CopyAs(k, sel.clone()));
                    ui.close_menu();
                }
            }
        });
        ui.separator();
        if o.editable {
            if ui.button("Set to NULL").clicked() {
                ev.push(GridEvent::SetNull(r, c));
                ui.close_menu();
            }
            if ui.button("Set to empty string").clicked() {
                ev.push(GridEvent::Custom("empty", r, c));
                ui.close_menu();
            }
            if o.fk_cols.get(c).copied().unwrap_or(false) && ui.button("Choose from referenced table…").clicked() {
                ev.push(GridEvent::PickFk(r, c));
                ui.close_menu();
            }
            ui.separator();
            if ui.button("Add record").clicked() {
                ev.push(GridEvent::AddRow);
                ui.close_menu();
            }
            if ui.button("Duplicate record").clicked() {
                ev.push(GridEvent::DuplicateRow(r));
                ui.close_menu();
            }
            if ui.button(format!("Delete {} record(s)", sel.len().max(1))).clicked() {
                ev.push(GridEvent::DeleteRows(if sel.is_empty() { vec![r] } else { sel.clone() }));
                ui.close_menu();
            }
            ui.separator();
        }
        if ui.button("Filter: column = this value").clicked() {
            ev.push(GridEvent::FilterBy(r, c, false));
            ui.close_menu();
        }
        if ui.button("Filter: column <> this value").clicked() {
            ev.push(GridEvent::FilterBy(r, c, true));
            ui.close_menu();
        }
        ui.separator();
        if ui.button("View cell in editor").clicked() {
            ev.push(GridEvent::Custom("cell_viewer", r, c));
            ui.close_menu();
        }
        if ui.button("Auto-size columns").clicked() {
            st.widths.clear();
            ui.close_menu();
        }
    });

    // ---- header ------------------------------------------------------------------
    let p = ui.painter().with_clip_rect(hdr_rect);
    p.rect_filled(hdr_rect, 0.0, hdr_bg);
    let mut x = hdr_rect.min.x - scroll_offset.x;
    for (ci, col) in cols.iter().enumerate() {
        let w = st.widths[ci];
        let r = Rect::from_min_size(pos2(x, hdr_rect.min.y), vec2(w, HDR_H));
        if r.max.x >= hdr_rect.min.x && r.min.x <= hdr_rect.max.x {
            let resp = ui.interact(r.intersect(hdr_rect), id.with(("h", ci)), Sense::click());
            if resp.hovered() {
                p.rect_filled(r, 0.0, ui.visuals().widgets.hovered.weak_bg_fill);
            }
            let mut tx = r.min.x + 6.0;
            if o.pk_cols.get(ci).copied().unwrap_or(false) {
                crate::theme::paint(&p, Rect::from_min_size(pos2(tx, r.min.y + 4.0), vec2(14.0, 14.0)), crate::theme::Icon::Key, dark);
                tx += 16.0;
            }
            p.text(pos2(tx, r.min.y + 11.0), Align2::LEFT_CENTER, &col.name, FontId::proportional(13.5), text_col);
            if !col.type_name.is_empty() {
                p.text(pos2(r.min.x + 6.0, r.min.y + 28.0), Align2::LEFT_CENTER, &col.type_name, FontId::proportional(11.0), weak);
            }
            if let Some((sc, asc)) = st.sort {
                if sc == ci {
                    p.text(pos2(r.max.x - 10.0, r.min.y + 11.0), Align2::CENTER_CENTER, if asc { "▲" } else { "▼" }, FontId::proportional(10.0), crate::theme::ACCENT);
                }
            }
            if resp.clicked() {
                let asc = match st.sort {
                    Some((sc, a)) if sc == ci => !a,
                    _ => true,
                };
                st.sort = Some((ci, asc));
                ev.push(GridEvent::Sort(ci, asc));
            }
            resp.on_hover_text(format!("{}  {}", col.name, col.type_name));
        }
        // resize handle
        let hr = Rect::from_min_max(pos2(r.max.x - 4.0, r.min.y), pos2(r.max.x + 4.0, r.max.y));
        if hr.intersects(hdr_rect) {
            let hresp = ui.interact(hr, id.with(("rs", ci)), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if hresp.drag_started() {
                st.resizing = Some((ci, w, hresp.interact_pointer_pos().map(|p| p.x).unwrap_or(0.0)));
            }
            if hresp.dragged() {
                if let (Some((rc, w0, x0)), Some(pp)) = (st.resizing, hresp.interact_pointer_pos()) {
                    if rc == ci {
                        st.widths[ci] = (w0 + pp.x - x0).max(30.0);
                    }
                }
            }
            if hresp.drag_stopped() {
                st.resizing = None;
            }
            if hresp.double_clicked() {
                st.widths[ci] = auto_width(ui, col, rows, ci);
            }
        }
        p.line_segment([pos2(r.max.x - 0.5, r.min.y + 4.0), pos2(r.max.x - 0.5, r.max.y - 4.0)], Stroke::new(1.0_f32, grid_line));
        x += w;
    }
    p.line_segment([pos2(hdr_rect.min.x, hdr_rect.max.y - 0.5), pos2(hdr_rect.max.x, hdr_rect.max.y - 0.5)], Stroke::new(1.0_f32, grid_line));

    // ---- gutter ------------------------------------------------------------------
    let corner = Rect::from_min_max(full.min, pos2(full.min.x + gutter_w, full.min.y + HDR_H));
    ui.painter().rect_filled(corner, 0.0, hdr_bg);
    let gp = ui.painter().with_clip_rect(gutter_rect);
    gp.rect_filled(gutter_rect, 0.0, hdr_bg);
    let first = (scroll_offset.y / ROW_H).floor().max(0.0) as usize;
    let visible = (gutter_rect.height() / ROW_H).ceil() as usize + 2;
    for r in first..(first + visible).min(n) {
        let y = gutter_rect.min.y + r as f32 * ROW_H - scroll_offset.y;
        let rr = Rect::from_min_size(pos2(gutter_rect.min.x, y), vec2(gutter_w, ROW_H));
        let mark = o.marks.and_then(|m| m.get(r)).copied().unwrap_or(RowMark::Clean);
        let is_cur = st.cur.map(|c| c.0 == r).unwrap_or(false);
        if is_cur || st.sel_rows.contains(&r) {
            gp.rect_filled(rr, 0.0, ui.visuals().selection.bg_fill);
        }
        let (sym, col) = match mark {
            RowMark::Modified => ("✎", Color32::from_rgb(220, 150, 20)),
            RowMark::New => ("✚", Color32::from_rgb(40, 160, 80)),
            RowMark::Deleted => ("✖", Color32::from_rgb(210, 60, 60)),
            RowMark::Clean => {
                if is_cur {
                    ("▶", crate::theme::ACCENT)
                } else {
                    ("", weak)
                }
            }
        };
        if !sym.is_empty() {
            gp.text(pos2(rr.min.x + 9.0, rr.center().y), Align2::CENTER_CENTER, sym, FontId::proportional(10.0), col);
        }
        gp.text(pos2(rr.max.x - 5.0, rr.center().y), Align2::RIGHT_CENTER, (r + 1 + o.row_offset).to_string(), FontId::proportional(11.5), weak);
        let gresp = ui.interact(rr.intersect(gutter_rect), id.with(("g", r)), Sense::click());
        if gresp.clicked() {
            st.has_focus = true;
            let mods = ui.input(|i| i.modifiers);
            if mods.shift {
                let a = st.anchor_row.unwrap_or(r);
                st.sel_rows = (a.min(r)..=a.max(r)).collect();
            } else if mods.command {
                if !st.sel_rows.insert(r) {
                    st.sel_rows.remove(&r);
                }
            } else {
                st.sel_rows = [r].into_iter().collect();
                st.anchor_row = Some(r);
            }
            st.cur = Some((r, st.cur.map(|c| c.1).unwrap_or(0)));
        }
    }
    ui.painter().line_segment([pos2(gutter_rect.max.x - 0.5, full.min.y), pos2(gutter_rect.max.x - 0.5, full.max.y)], Stroke::new(1.0_f32, grid_line));
    if n == 0 {
        ui.painter().text(body_rect.center_top() + vec2(0.0, 30.0), Align2::CENTER_CENTER, "No records", FontId::proportional(13.0), weak);
    }
    ev
}

/// Tab-separated copy of the selection (selected rows or current cell).
pub fn copy_text(cols: &[ColMeta], rows: &[Vec<Cell>], st: &GridState, with_header: bool) -> String {
    let mut out = String::new();
    if with_header {
        out.push_str(&cols.iter().map(|c| c.name.clone()).collect::<Vec<_>>().join("\t"));
        out.push('\n');
    }
    if !st.sel_rows.is_empty() {
        for r in &st.sel_rows {
            if let Some(row) = rows.get(*r) {
                out.push_str(&row.iter().map(|c| if c.is_null() { "NULL".to_string() } else { c.as_text().replace(['\t', '\n'], " ") }).collect::<Vec<_>>().join("\t"));
                out.push('\n');
            }
        }
        out.pop();
    } else if let Some((r, c)) = st.cur {
        if let Some(cell) = rows.get(r).and_then(|row| row.get(c)) {
            if with_header {
                out.clear();
                out.push_str(&format!("{}\n", cols[c].name));
            }
            out.push_str(&cell.as_text());
        }
    }
    out
}

/// Render rows in various text formats (used by "Copy as").
pub fn format_rows(kind: &str, d: crate::model::Dialect, table: &str, cols: &[ColMeta], rows: &[&Vec<Cell>], pk: &[usize]) -> String {
    match kind {
        "insert" => rows
            .iter()
            .map(|r| {
                format!(
                    "INSERT INTO {} ({}) VALUES ({});",
                    d.q(table),
                    cols.iter().map(|c| d.q(&c.name)).collect::<Vec<_>>().join(", "),
                    r.iter().map(|c| d.cell_lit(c)).collect::<Vec<_>>().join(", ")
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        "update" => rows
            .iter()
            .map(|r| {
                let keys: Vec<usize> = if pk.is_empty() { (0..cols.len()).collect() } else { pk.to_vec() };
                let set: Vec<String> = (0..cols.len()).filter(|i| !pk.contains(i)).map(|i| format!("{} = {}", d.q(&cols[i].name), d.cell_lit(&r[i]))).collect();
                let wh: Vec<String> = keys
                    .iter()
                    .map(|i| if r[*i].is_null() { format!("{} IS NULL", d.q(&cols[*i].name)) } else { format!("{} = {}", d.q(&cols[*i].name), d.cell_lit(&r[*i])) })
                    .collect();
                format!("UPDATE {} SET {} WHERE {};", d.q(table), set.join(", "), wh.join(" AND "))
            })
            .collect::<Vec<_>>()
            .join("\n"),
        "csv" => {
            let mut w = csv::Writer::from_writer(vec![]);
            let _ = w.write_record(cols.iter().map(|c| c.name.as_str()));
            for r in rows {
                let _ = w.write_record(r.iter().map(|c| c.as_text().to_string()));
            }
            String::from_utf8(w.into_inner().unwrap_or_default()).unwrap_or_default()
        }
        "json" => {
            let arr: Vec<serde_json::Value> = rows
                .iter()
                .map(|r| {
                    let mut m = serde_json::Map::new();
                    for (i, c) in cols.iter().enumerate() {
                        m.insert(c.name.clone(), r[i].to_json());
                    }
                    serde_json::Value::Object(m)
                })
                .collect();
            serde_json::to_string_pretty(&arr).unwrap_or_default()
        }
        _ => {
            let mut s = format!("| {} |\n|{}|\n", cols.iter().map(|c| c.name.clone()).collect::<Vec<_>>().join(" | "), cols.iter().map(|_| "---").collect::<Vec<_>>().join("|"));
            for r in rows {
                s.push_str(&format!("| {} |\n", r.iter().map(|c| c.as_text().replace('|', "\\|")).collect::<Vec<_>>().join(" | ")));
            }
            s
        }
    }
}
