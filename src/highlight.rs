//! SQL syntax highlighting for egui text editors.

use crate::model::Dialect;
use crate::sqlutil::{is_function, is_keyword, tokenize, Tok};
use eframe::egui::{self, text::LayoutJob, Color32, FontId, TextFormat, Ui};

pub fn highlight(ui: &Ui, s: &str, _d: Dialect) -> LayoutJob {
    let dark = ui.visuals().dark_mode;
    let size = ui.style().text_styles.get(&egui::TextStyle::Monospace).map(|f| f.size).unwrap_or(14.0);
    let font = FontId::monospace(size);
    let (kw, st, num, com, func, qid, par, txt) = if dark {
        (
            Color32::from_rgb(204, 120, 50),
            Color32::from_rgb(106, 171, 115),
            Color32::from_rgb(104, 151, 187),
            Color32::from_rgb(128, 128, 128),
            Color32::from_rgb(255, 198, 109),
            Color32::from_rgb(152, 118, 170),
            Color32::from_rgb(230, 160, 60),
            Color32::from_rgb(212, 212, 212),
        )
    } else {
        (
            Color32::from_rgb(0, 51, 179),
            Color32::from_rgb(6, 125, 23),
            Color32::from_rgb(23, 80, 235),
            Color32::from_rgb(140, 140, 140),
            Color32::from_rgb(0, 98, 122),
            Color32::from_rgb(135, 16, 148),
            Color32::from_rgb(200, 110, 0),
            Color32::from_rgb(30, 30, 30),
        )
    };
    let mut job = LayoutJob::default();
    // tokenize is fast; for very large texts skip highlighting to stay responsive
    if s.len() > 400_000 {
        job.append(s, 0.0, TextFormat::simple(font, txt));
        return job;
    }
    let toks = tokenize(s);
    let mut prev_word_end = 0usize;
    for (k, a, b) in toks {
        let t = &s[a..b];
        let (color, italics) = match k {
            Tok::Word => {
                let next_is_paren = s[b..].trim_start().starts_with('(');
                if is_keyword(t) && !(next_is_paren && is_function(t)) {
                    (kw, false)
                } else if is_function(t) && next_is_paren {
                    (func, false)
                } else {
                    (txt, false)
                }
            }
            Tok::Str => (st, false),
            Tok::Number => (num, false),
            Tok::Comment => (com, true),
            Tok::QuotedIdent => (qid, false),
            Tok::Param => (par, false),
            Tok::Punct | Tok::Space => (txt, false),
        };
        let _ = prev_word_end;
        prev_word_end = b;
        let mut f = TextFormat::simple(font.clone(), color);
        f.italics = italics;
        job.append(t, 0.0, f);
    }
    job
}
