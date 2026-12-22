//! Native file dialogs (Windows via rfd); other platforms fall back to typed paths.

use std::path::PathBuf;

#[cfg(windows)]
pub fn save(default_name: &str, filter_name: &str, exts: &[&str]) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new().set_file_name(default_name);
    if !exts.is_empty() {
        d = d.add_filter(filter_name, exts);
    }
    d.add_filter("All files", &["*"]).save_file()
}

#[cfg(windows)]
pub fn open(filter_name: &str, exts: &[&str]) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new();
    if !exts.is_empty() {
        d = d.add_filter(filter_name, exts);
    }
    d.add_filter("All files", &["*"]).pick_file()
}

#[cfg(windows)]
pub fn folder() -> Option<PathBuf> {
    rfd::FileDialog::new().pick_folder()
}

#[cfg(not(windows))]
pub fn save(default_name: &str, _f: &str, _e: &[&str]) -> Option<PathBuf> {
    Some(dirs::document_dir().unwrap_or_else(|| PathBuf::from("/tmp")).join(default_name))
}

#[cfg(not(windows))]
pub fn open(_f: &str, _e: &[&str]) -> Option<PathBuf> {
    None
}

#[cfg(not(windows))]
pub fn folder() -> Option<PathBuf> {
    dirs::document_dir()
}

pub fn browse_supported() -> bool {
    cfg!(windows)
}

/// Open a file or URL with the OS default application.
pub fn open_external(path: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("cmd").args(["/C", "start", "", path]).creation_flags(0x08000000).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

/// A path text field with a Browse button.
pub fn path_field(ui: &mut eframe::egui::Ui, path: &mut String, save_mode: bool, default_name: &str, filter: &str, exts: &[&str]) {
    ui.horizontal(|ui| {
        ui.add(eframe::egui::TextEdit::singleline(path).desired_width(ui.available_width() - 80.0));
        if ui.add_enabled(browse_supported(), eframe::egui::Button::new("Browse…")).clicked() {
            let p = if save_mode { save(default_name, filter, exts) } else { open(filter, exts) };
            if let Some(p) = p {
                *path = p.to_string_lossy().to_string();
            }
        }
    });
}

pub fn folder_field(ui: &mut eframe::egui::Ui, path: &mut String) {
    ui.horizontal(|ui| {
        ui.add(eframe::egui::TextEdit::singleline(path).desired_width(ui.available_width() - 80.0));
        if ui.add_enabled(browse_supported(), eframe::egui::Button::new("Browse…")).clicked() {
            if let Some(p) = folder() {
                *path = p.to_string_lossy().to_string();
            }
        }
    });
}
