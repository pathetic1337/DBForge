//! Project links, About / Support dialog and the GitHub release update checker.

use crate::theme::{self, Icon};
use eframe::egui::{self, Color32, RichText, Ui};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO: &str = "https://github.com/pathetic1337/DBForge";
pub const RELEASES: &str = "https://github.com/pathetic1337/DBForge/releases";
pub const LATEST: &str = "https://github.com/pathetic1337/DBForge/releases/latest";
pub const ISSUES: &str = "https://github.com/pathetic1337/DBForge/issues/new/choose";
pub const DONATE: &str = "https://nowpayments.io/donation/pathetticleet";
pub const DISCORD: &str = "pathetic1337";
const API_LATEST: &str = "https://api.github.com/repos/pathetic1337/DBForge/releases/latest";

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub latest: String,
    pub url: String,
    pub download: Option<String>,
    pub notes: String,
    pub newer: bool,
}

/// "v1.2.3" / "1.2" / "1.2.3-beta" -> (1, 2, 3)
pub fn parse_version(s: &str) -> (u64, u64, u64) {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+', ' ']).next().unwrap_or("");
    let mut it = core.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    parse_version(latest) > parse_version(current)
}

/// Ask GitHub for the latest published release.
pub fn check_latest() -> Result<UpdateInfo, String> {
    let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(12)).build();
    let resp = agent
        .get(API_LATEST)
        .set("User-Agent", &format!("DBForge/{}", VERSION))
        .set("Accept", "application/vnd.github+json")
        .call();
    let resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::Status(404, _)) => return Err("No releases have been published on GitHub yet.".into()),
        Err(ureq::Error::Status(403, _)) => return Err("GitHub refused the request (HTTP 403). This is usually a rate limit, so try again in a few minutes.".into()),
        Err(ureq::Error::Status(code, _)) => return Err(format!("GitHub answered with HTTP {}", code)),
        Err(e) => return Err(format!("Could not reach GitHub: {}", e)),
    };
    let v: serde_json::Value = resp.into_json().map_err(|e| format!("Unexpected answer from GitHub: {}", e))?;
    parse_release(&v, VERSION)
}

/// Turn a GitHub "latest release" JSON document into UpdateInfo.
pub fn parse_release(v: &serde_json::Value, current: &str) -> Result<UpdateInfo, String> {
    let tag = v.get("tag_name").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if tag.is_empty() {
        return Err("Could not read the latest release version.".into());
    }
    let url = v.get("html_url").and_then(|x| x.as_str()).unwrap_or(LATEST).to_string();
    let notes = v.get("body").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let download = v
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|a| {
            a.iter()
                .filter_map(|x| x.get("browser_download_url").and_then(|u| u.as_str()))
                .find(|u| u.to_ascii_lowercase().ends_with(".exe"))
                .map(|s| s.to_string())
        });
    Ok(UpdateInfo { newer: is_newer(&tag, current), latest: tag, url, download, notes })
}

/// Open a web page in the default browser.
pub fn open_url(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).creation_flags(0x08000000).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

/// The application icon as a texture (decoded once and cached by egui).
fn app_icon_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::new("dbforge_app_icon_tex");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).ok()?;
    let img = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
    let tex = ctx.load_texture("dbforge_app_icon", img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// What the About dialog wants the app to do.
pub enum AboutAction {
    None,
    Close,
    CheckUpdates,
}

/// Draws the About / Support dialog body.
pub fn about_ui(ui: &mut Ui, check_on_start: &mut bool, update_state: &UpdateState) -> (AboutAction, bool) {
    let mut action = AboutAction::None;
    let mut setting_changed = false;
    ui.set_width(460.0);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(64.0, 64.0), egui::Sense::hover());
        match app_icon_texture(ui.ctx()) {
            Some(tex) => {
                ui.painter().image(tex.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => theme::paint(ui.painter(), r, Icon::Database(theme::ACCENT), ui.visuals().dark_mode),
        }
        ui.vertical(|ui| {
            ui.heading(RichText::new("DBForge").size(26.0).strong());
            ui.label(RichText::new(format!("Version {}  ·  beta", VERSION)).color(theme::weak(ui)));
            ui.label("Free, open-source database GUI for MySQL, MariaDB, PostgreSQL and SQLite.");
        });
    });
    ui.add_space(6.0);
    ui.label(RichText::new("Made by pathetic, with a little help from Claude.").italics());
    ui.add_space(8.0);
    ui.separator();

    // --- links -------------------------------------------------------------
    ui.strong("Project");
    ui.horizontal_wrapped(|ui| {
        if ui.button("🌐 GitHub repository").on_hover_text(REPO).clicked() {
            open_url(REPO);
        }
        if ui.button("⬇ Releases").on_hover_text(RELEASES).clicked() {
            open_url(RELEASES);
        }
        if ui.button("🐛 Report a bug / request a feature").on_hover_text(ISSUES).clicked() {
            open_url(ISSUES);
        }
    });
    ui.label(RichText::new("Like it? Star the repo on GitHub. Pull requests are welcome!").small().color(theme::weak(ui)));
    ui.add_space(6.0);

    ui.strong("Need help?");
    ui.horizontal(|ui| {
        ui.label(RichText::new("Discord:").color(Color32::from_rgb(88, 101, 242)).strong());
        ui.label(RichText::new(DISCORD).monospace());
        if ui.small_button("Copy").on_hover_text("Copy the Discord username").clicked() {
            ui.ctx().copy_text(DISCORD.to_string());
        }
        ui.label(RichText::new("(add me as a friend)").small().color(theme::weak(ui)));
    });
    ui.add_space(6.0);

    ui.strong("Support the project");
    ui.horizontal(|ui| {
        let b = egui::Button::new(RichText::new("💖  Donate with crypto").color(Color32::WHITE).strong()).fill(Color32::from_rgb(240, 140, 30)).min_size(egui::vec2(190.0, 30.0));
        if ui.add(b).on_hover_text(DONATE).clicked() {
            open_url(DONATE);
        }
        ui.label(RichText::new("BTC, ETH, USDT, SOL, LTC and more").small().color(theme::weak(ui)));
    });
    ui.add_space(8.0);
    ui.separator();

    // --- updates -----------------------------------------------------------
    ui.strong("Updates");
    ui.horizontal(|ui| {
        let busy = matches!(update_state, UpdateState::Checking);
        if ui.add_enabled(!busy, egui::Button::new("🔄 Check for updates")).clicked() {
            action = AboutAction::CheckUpdates;
        }
        if busy {
            ui.spinner();
            ui.label("Checking GitHub…");
        }
    });
    match update_state {
        UpdateState::Idle | UpdateState::Checking => {}
        UpdateState::Error(e) => {
            ui.label(RichText::new(e).color(Color32::from_rgb(200, 80, 60)));
        }
        UpdateState::Done(info) => {
            if info.newer {
                egui::Frame::new().fill(Color32::from_rgb(228, 245, 233)).corner_radius(6).inner_margin(8).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("A new version is available: {}  (you have {})", info.latest, VERSION)).color(Color32::from_rgb(20, 110, 50)).strong());
                    ui.horizontal(|ui| {
                        if let Some(d) = &info.download {
                            if ui.button("⬇ Download DBForge.exe").clicked() {
                                open_url(d);
                            }
                        }
                        if ui.button("What's new").clicked() {
                            open_url(&info.url);
                        }
                    });
                });
            } else {
                ui.label(RichText::new(format!("✔ You're up to date (latest release: {}).", info.latest)).color(Color32::from_rgb(40, 150, 80)));
            }
        }
    }
    if ui.checkbox(check_on_start, "Check for updates when DBForge starts").changed() {
        setting_changed = true;
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Settings: {}", crate::model::config_dir().display())).small().color(theme::weak(ui)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("  Close  ").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                action = AboutAction::Close;
            }
        });
    });
    ui.label(RichText::new("MIT License · Not affiliated with Navicat / PremiumSoft or HeidiSQL.").small().color(theme::weak(ui)));
    (action, setting_changed)
}

pub enum UpdateState {
    Idle,
    Checking,
    Done(UpdateInfo),
    Error(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(is_newer("v1.0.1", "1.0.0"));
        assert!(is_newer("v1.1", "1.0.9"));
        assert!(is_newer("2.0.0-beta", "1.9.9"));
        assert!(!is_newer("v1.0.0", "1.0.0"));
        assert!(!is_newer("v0.9.0", "1.0.0"));
        assert_eq!(parse_version("V3.2.1+build"), (3, 2, 1));
    }
    #[test]
    fn release_json() {
        let j = serde_json::json!({
            "tag_name": "v1.2.0",
            "html_url": "https://github.com/pathetic1337/DBForge/releases/tag/v1.2.0",
            "body": "notes",
            "assets": [
                {"browser_download_url": "https://github.com/pathetic1337/DBForge/releases/download/v1.2.0/DBForge-source.zip"},
                {"browser_download_url": "https://github.com/pathetic1337/DBForge/releases/download/v1.2.0/DBForge.exe"}
            ]
        });
        let u = parse_release(&j, "1.0.0").unwrap();
        assert!(u.newer);
        assert!(u.download.unwrap().ends_with("DBForge.exe"));
        let same = parse_release(&serde_json::json!({"tag_name": "v1.0.0"}), "1.0.0").unwrap();
        assert!(!same.newer);
        assert!(parse_release(&serde_json::json!({}), "1.0.0").is_err());
    }
}

#[cfg(test)]
mod net {
    #[test]
    #[ignore]
    fn live_check() {
        println!("{:?}", super::check_latest());
    }
}
