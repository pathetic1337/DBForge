//! Query history, code snippets and keyboard shortcut reference.

use crate::app::{Action, Cx, Tool};
use crate::model::*;
use eframe::egui::{self, Color32, RichText, Ui};

#[derive(Default)]
pub struct HistoryTool {
    filter: String,
}

impl Tool for HistoryTool {
    fn title(&self) -> String {
        "Query History".into()
    }
    fn size(&self) -> [f32; 2] {
        [820.0, 520.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("🔍 search history").desired_width(300.0));
            ui.label(format!("{} entries", cx.cfg.history.len()));
            if ui.button("Clear history").clicked() {
                cx.cfg.history.clear();
                cx.cfg.save();
            }
        });
        ui.separator();
        let f = self.filter.to_lowercase();
        let entries: Vec<HistoryEntry> = cx.cfg.history.iter().rev().filter(|h| f.is_empty() || h.sql.to_lowercase().contains(&f) || h.conn.to_lowercase().contains(&f)).take(1000).cloned().collect();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for h in entries {
                egui::Frame::new().inner_margin(4).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if h.ok { "✔" } else { "✖" }).color(if h.ok { Color32::from_rgb(40, 150, 80) } else { Color32::from_rgb(200, 60, 50) }));
                        ui.label(RichText::new(format!("{}  ·  {} › {}  ·  {:.0} ms", h.time, h.conn, h.db, h.ms)).small().color(crate::theme::weak(ui)));
                        if ui.small_button("Copy").clicked() {
                            ui.ctx().copy_text(h.sql.clone());
                        }
                        if ui.small_button("Open in editor").clicked() {
                            if let Some(c) = cx.cfg.connections.iter().find(|c| c.name == h.conn) {
                                cx.actions.push(Action::OpenQuery(c.id.clone(), h.db.clone(), h.sql.clone()));
                            }
                        }
                    });
                    ui.label(RichText::new(h.sql.chars().take(400).collect::<String>()).monospace());
                });
                ui.separator();
            }
        });
    }
}

#[derive(Default)]
pub struct SnippetTool {
    sel: Option<usize>,
}

impl Tool for SnippetTool {
    fn scroll(&self) -> bool {
        false
    }
    fn title(&self) -> String {
        "Code Snippets".into()
    }
    fn size(&self) -> [f32; 2] {
        [760.0, 480.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui.horizontal(|ui| {
            if ui.button("➕ New snippet").clicked() {
                cx.cfg.snippets.push(Snippet { name: "New snippet".into(), sql: String::new() });
                self.sel = Some(cx.cfg.snippets.len() - 1);
                cx.cfg.save();
            }
            if let Some(i) = self.sel {
                if ui.button("🗑 Delete").clicked() && i < cx.cfg.snippets.len() {
                    cx.cfg.snippets.remove(i);
                    self.sel = None;
                    cx.cfg.save();
                }
            }
        });
        ui.separator();
        egui::SidePanel::left(ui.id().with("snips")).default_width(220.0).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (i, s) in cx.cfg.snippets.iter().enumerate() {
                    if ui.selectable_label(self.sel == Some(i), &s.name).clicked() {
                        self.sel = Some(i);
                    }
                }
            });
        });
        if let Some(i) = self.sel.filter(|i| *i < cx.cfg.snippets.len()) {
            let s = &mut cx.cfg.snippets[i];
            let mut ch = ui.text_edit_singleline(&mut s.name).changed();
            ch |= ui.add(egui::TextEdit::multiline(&mut s.sql).code_editor().desired_rows(14).desired_width(f32::INFINITY)).changed();
            if ch {
                cx.cfg.save();
            }
        } else {
            ui.label("Snippets are available from the { } Snippets menu in every query editor.");
        }
    }
}

pub struct ShortcutsTool;

impl Tool for ShortcutsTool {
    fn title(&self) -> String {
        "Keyboard Shortcuts".into()
    }
    fn size(&self) -> [f32; 2] {
        [520.0, 520.0]
    }
    fn ui(&mut self, ui: &mut Ui, _cx: &mut Cx) {
        egui::Grid::new("keys").striped(true).num_columns(2).spacing([20.0, 6.0]).show(ui, |ui| {
            for (k, v) in [
                ("Ctrl+Q", "New query"),
                ("Ctrl+W", "Close tab"),
                ("Query editor", ""),
                ("Ctrl+Enter", "Run statement at cursor / selection"),
                ("F9  or  Ctrl+R", "Run all"),
                ("Ctrl+Shift+F", "Beautify SQL"),
                ("Ctrl+/", "Toggle comment"),
                ("Ctrl+Space", "Code completion"),
                ("Ctrl+F", "Find / replace"),
                ("Ctrl+S", "Save query"),
                ("Data editor", ""),
                ("Double-click / F2 / Enter", "Edit cell"),
                ("Start typing", "Replace cell content"),
                ("Enter / Tab", "Commit edit and move"),
                ("Esc", "Cancel edit"),
                ("Insert", "Add record"),
                ("Ctrl+Delete", "Delete selected records"),
                ("Ctrl+S", "Apply all pending changes (one transaction)"),
                ("F5", "Refresh"),
                ("Ctrl+C", "Copy selection"),
                ("Shift/Ctrl+click", "Select multiple rows"),
            ] {
                if v.is_empty() {
                    ui.strong(k);
                    ui.label("");
                } else {
                    ui.label(RichText::new(k).monospace());
                    ui.label(v);
                }
                ui.end_row();
            }
        });
    }
}
