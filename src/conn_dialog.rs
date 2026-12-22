//! New / Edit Connection dialog.

use crate::app::{Action, Cx, Tool};
use crate::model::*;
use crate::theme::{self, Icon};
use crate::worker::{self, Pending};
use eframe::egui::{self, vec2, Color32, RichText, Ui};

pub struct ConnDialog {
    c: ConnConfig,
    is_new: bool,
    tab: u8,
    test: Option<Pending<String>>,
    test_msg: Option<(bool, String)>,
    uri: String,
    show_pw: bool,
    close: bool,
    picked_kind: bool,
    focused: bool,
}

impl ConnDialog {
    pub fn new(c: Option<ConnConfig>) -> Self {
        let is_new = c.is_none();
        ConnDialog {
            c: c.unwrap_or_default(),
            is_new,
            tab: 0,
            test: None,
            test_msg: None,
            uri: String::new(),
            show_pw: false,
            close: false,
            picked_kind: !is_new,
            focused: false,
        }
    }
    pub fn new_kind(c: ConnConfig) -> Self {
        let mut d = Self::new(None);
        d.c = c;
        d.picked_kind = true;
        d
    }

    fn kind_tiles(&mut self, ui: &mut Ui) {
        ui.heading("Choose a database type");
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            for k in DbKind::ALL {
                let (rect, resp) = ui.allocate_exact_size(vec2(150.0, 120.0), egui::Sense::click());
                let hovered = resp.hovered();
                ui.painter().rect_filled(rect, 10.0, if hovered { ui.visuals().widgets.hovered.weak_bg_fill } else { ui.visuals().faint_bg_color });
                ui.painter().rect_stroke(rect, 10.0, egui::Stroke::new(1.0_f32, theme::border(ui)), egui::StrokeKind::Inside);
                theme::paint(ui.painter(), egui::Rect::from_center_size(rect.center() - vec2(0.0, 14.0), vec2(56.0, 56.0)), Icon::Database(theme::rgb(k.color())), ui.visuals().dark_mode);
                ui.painter().text(rect.center_bottom() - vec2(0.0, 18.0), egui::Align2::CENTER_CENTER, k.label(), egui::FontId::proportional(15.0), ui.visuals().text_color());
                if resp.clicked() {
                    self.c.kind = k;
                    self.c.port = k.default_port();
                    if k == DbKind::Postgres {
                        self.c.user = "postgres".into();
                    }
                    self.picked_kind = true;
                }
            }
        });
        ui.add_space(16.0);
        ui.label("…or paste a connection URI:");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.uri).hint_text("mysql://user:pass@host:3306/db   postgres://…   sqlite:///C:/data/app.db").desired_width(ui.available_width() - 70.0));
            if ui.button("Use").clicked() {
                match ConnConfig::from_uri(&self.uri) {
                    Ok(mut c) => {
                        c.id = self.c.id.clone();
                        self.c = c;
                        self.picked_kind = true;
                    }
                    Err(e) => self.test_msg = Some((false, e)),
                }
            }
        });
        if let Some((false, m)) = &self.test_msg {
            ui.colored_label(Color32::from_rgb(200, 60, 50), m);
        }
    }
}

impl Tool for ConnDialog {
    fn title(&self) -> String {
        if self.is_new {
            format!("New Connection{}", if self.picked_kind { format!(" — {}", self.c.kind.label()) } else { String::new() })
        } else {
            format!("Edit Connection — {}", self.c.name)
        }
    }
    fn size(&self) -> [f32; 2] {
        [640.0, 500.0]
    }
    fn keep_open(&self) -> bool {
        !self.close
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if let Some(r) = worker::take(&mut self.test) {
            self.test_msg = Some(match r {
                Ok(v) => (true, format!("Connection successful\n{}", v)),
                Err(e) => (false, e),
            });
        }
        if !self.picked_kind {
            self.kind_tiles(ui);
            return;
        }
        ui.horizontal(|ui| {
            theme::icon(ui, Icon::Database(theme::rgb(self.c.kind.color())), 34.0);
            ui.vertical(|ui| {
                ui.heading(self.c.kind.label());
                if self.is_new && ui.small_button("Change type").clicked() {
                    self.picked_kind = false;
                }
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, 0, "General");
            ui.selectable_value(&mut self.tab, 1, "Advanced");
            if self.c.kind != DbKind::Sqlite {
                ui.selectable_value(&mut self.tab, 2, "SSL");
            }
        });
        ui.separator();
        let lw = 140.0;
        egui::Grid::new("connform").num_columns(2).spacing([12.0, 8.0]).min_col_width(lw).show(ui, |ui| match self.tab {
            0 => {
                ui.label("Connection name");
                let r = ui.add(egui::TextEdit::singleline(&mut self.c.name).desired_width(340.0).hint_text("My database"));
                if !self.focused {
                    r.request_focus();
                    self.focused = true;
                }
                ui.end_row();
                if self.c.kind == DbKind::Sqlite {
                    ui.label("Database file");
                    ui.vertical(|ui| {
                        ui.set_width(340.0);
                        crate::files::path_field(ui, &mut self.c.file, false, "database.db", "SQLite", &["db", "sqlite", "sqlite3", "db3"]);
                        ui.label(RichText::new("A new file is created if it doesn't exist.").small().color(theme::weak(ui)));
                    });
                    ui.end_row();
                } else {
                    ui.label("Host");
                    ui.add(egui::TextEdit::singleline(&mut self.c.host).desired_width(340.0));
                    ui.end_row();
                    ui.label("Port");
                    ui.add(egui::DragValue::new(&mut self.c.port).range(1..=65535));
                    ui.end_row();
                    ui.label("User name");
                    ui.add(egui::TextEdit::singleline(&mut self.c.user).desired_width(340.0));
                    ui.end_row();
                    ui.label("Password");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.c.password).password(!self.show_pw).desired_width(300.0));
                        if ui.small_button(if self.show_pw { "🙈" } else { "👁" }).clicked() {
                            self.show_pw = !self.show_pw;
                        }
                    });
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut self.c.save_password, "Save password");
                    ui.end_row();
                    ui.label(if self.c.kind == DbKind::Postgres { "Initial database" } else { "Default database" });
                    ui.add(egui::TextEdit::singleline(&mut self.c.database).desired_width(340.0).hint_text(if self.c.kind == DbKind::Postgres { "postgres" } else { "(optional)" }));
                    ui.end_row();
                }
                ui.label("Colour");
                ui.horizontal(|ui| {
                    for col in [[0, 0, 0], [230, 70, 60], [240, 150, 40], [50, 170, 80], [50, 120, 230], [150, 90, 210]] {
                        let (r, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::click());
                        if col == [0, 0, 0] {
                            ui.painter().rect_stroke(r, 4.0, egui::Stroke::new(1.0_f32, theme::border(ui)), egui::StrokeKind::Inside);
                            ui.painter().line_segment([r.left_bottom(), r.right_top()], egui::Stroke::new(1.0_f32, Color32::GRAY));
                        } else {
                            ui.painter().rect_filled(r, 4.0, theme::rgb(col));
                        }
                        if self.c.color == col {
                            ui.painter().rect_stroke(r.expand(2.0), 5.0, egui::Stroke::new(2.0_f32, theme::ACCENT), egui::StrokeKind::Outside);
                        }
                        if resp.clicked() {
                            self.c.color = col;
                        }
                    }
                });
                ui.end_row();
            }
            1 => {
                ui.label("Group");
                ui.add(egui::TextEdit::singleline(&mut self.c.group).desired_width(340.0));
                ui.end_row();
                if self.c.kind != DbKind::Sqlite {
                    ui.label("Only show databases");
                    ui.vertical(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.c.db_filter).desired_width(340.0).hint_text("db1, db2  (empty = all)"));
                    });
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut self.c.show_system_dbs, "Show system databases (mysql, information_schema…)");
                    ui.end_row();
                }
            }
            _ => {
                ui.label("");
                ui.checkbox(&mut self.c.ssl, "Use SSL / TLS");
                ui.end_row();
                ui.label("");
                ui.add_enabled(self.c.ssl, egui::Checkbox::new(&mut self.c.ssl_skip_verify, "Don't verify server certificate (self-signed certs)"));
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        if let Some((ok, m)) = &self.test_msg {
            let (fill, fg) = if *ok { (Color32::from_rgb(228, 245, 233), Color32::from_rgb(20, 110, 50)) } else { (Color32::from_rgb(253, 236, 234), Color32::from_rgb(170, 30, 30)) };
            egui::Frame::new().fill(fill).corner_radius(6).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(m).color(fg));
            });
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let valid = if self.c.kind == DbKind::Sqlite { !self.c.file.trim().is_empty() } else { !self.c.host.trim().is_empty() };
                    if ui.add_enabled(valid, egui::Button::new(RichText::new("  OK  ").color(Color32::WHITE)).fill(theme::ACCENT)).clicked() {
                        if self.c.name.trim().is_empty() {
                            self.c.name = if self.c.kind == DbKind::Sqlite {
                                std::path::Path::new(&self.c.file).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or("SQLite".into())
                            } else {
                                format!("{}@{}", self.c.user, self.c.host)
                            };
                        }
                        let id = self.c.id.clone();
                        if let Some(e) = cx.cfg.connections.iter_mut().find(|x| x.id == id) {
                            *e = self.c.clone();
                        } else {
                            cx.cfg.connections.push(self.c.clone());
                        }
                        cx.cfg.save();
                        // drop cached sessions so new settings are used
                        cx.sessions.retain(|(cid, _), _| *cid != id);
                        if !self.is_new {
                            cx.actions.push(Action::RefreshConn(id));
                        }
                        self.close = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.close = true;
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if ui.add_enabled(self.test.is_none() && valid, egui::Button::new("Test Connection")).clicked() {
                            let c = self.c.clone();
                            self.test_msg = None;
                            self.test = Some(worker::spawn(&cx.egui, move || crate::db::test_connection(&c)));
                        }
                        if self.test.is_some() {
                            ui.spinner();
                        }
                    });
                });
            });
        });
    }
}
