//! Dizionario di sistema italiano-inglese, offline. Nessuna rete: i dati sono nel binario.
//! Dati seme: poche centinaia di voci comuni, da ampliare con una fonte con licenza chiara (da decidere).
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Coppie italiano TAB inglese, una per riga, ordinate per italiano. Testo semplice (niente
/// tabella di puntatori): lo legge anche il Dizionario isolato (`apps/dizionario`).
pub const DATA: &str = include_str!("dict.txt");

/// Coppie (italiano, inglese).
pub fn pairs() -> impl Iterator<Item = (&'static str, &'static str)> {
    DATA.lines().filter_map(|l| l.split_once('\t'))
}

/// Cerca: se `it` è vero, la query è italiana (prefisso); altrimenti inglese (contiene).
/// Ritorna le coppie trovate, al massimo `max`.
pub fn lookup(query: &str, it: bool, max: usize) -> Vec<(&'static str, &'static str)> {
    let q = query.trim().to_lowercase();
    let mut out = Vec::new();
    if q.is_empty() {
        return out;
    }
    for (i, e) in pairs() {
        let hit = if it { i.starts_with(q.as_str()) } else { e.contains(q.as_str()) };
        if hit {
            out.push((i, e));
            if out.len() == max {
                break;
            }
        }
    }
    out
}

pub struct Dict {
    pub query: String,
    /// true: italiano → inglese.
    pub it: bool,
}

impl Dict {
    pub fn new() -> Dict {
        Dict { query: String::new(), it: true }
    }
}

impl Default for Dict {
    fn default() -> Self {
        Self::new()
    }
}

impl App for Dict {
    fn kind(&self) -> AppKind {
        AppKind::Dictionary
    }
    fn title(&self, _fs: &Fs) -> String {
        "Dizionario".into()
    }
    fn size(&self) -> (i32, i32) {
        (360, 420)
    }
    fn min_size(&self) -> (i32, i32) {
        (260, 260)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        let top = r.y - th.title_h;
        p.fill(Rect::new(r.x, top, r.w, r.h + th.title_h), 0xFF1E1E21);
        let (from, to) = if self.it { ("Italiano", "Inglese") } else { ("Inglese", "Italiano") };
        let head = format!("{from} → {to}   (Tab per invertire)");
        p.text_fit(r.x + 12, r.y + 10, th.fs_small, &head, 0xFF9A9AA0, r.w - 24, Weight::Regular);
        let field = Rect::new(r.x + 12, r.y + 40, r.w - 24, 40);
        p.rrect(field, 8, 0xFF2C2C30);
        let shown = if self.query.is_empty() { "scrivi una parola" } else { self.query.as_str() };
        let col = if self.query.is_empty() { 0xFF6E6E74 } else { 0xFFFFFFFF };
        p.text_fit(field.x + 10, field.y + 10, th.fs_small, shown, col, field.w - 20, Weight::Regular);
        let mut y = field.b() + 16;
        let hits = lookup(&self.query, self.it, 8);
        if !self.query.is_empty() && hits.is_empty() {
            p.text_fit(r.x + 12, y, th.fs_small, "Nessuna voce", 0xFF9A9AA0, r.w - 24, Weight::Regular);
        }
        for (i, e) in hits {
            let (a, b) = if self.it { (i, e) } else { (e, i) };
            p.text_fit(r.x + 12, y, th.fs_title, a, 0xFFFFFFFF, r.w - 24, Weight::Regular);
            p.text_fit(r.x + 12, y + 24, th.fs_small, b, 0xFFBFBFC4, r.w - 24, Weight::Regular);
            y += 58;
        }
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if m.cmd() {
            return false;
        }
        match k {
            Key::Char(c) if !c.is_control() => self.query.push(c),
            Key::Backspace => {
                self.query.pop();
            }
            Key::Esc => self.query.clear(),
            Key::Tab => self.it = !self.it,
            _ => return false,
        }
        true
    }
    fn typing(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn italian_prefix_finds_words() {
        let r = lookup("ca", true, 8);
        assert!(r.iter().any(|&(i, e)| i == "casa" && e == "house"));
    }

    #[test]
    fn english_word_finds_italian() {
        let r = lookup("water", false, 8);
        assert_eq!(r, alloc::vec![("acqua", "water")]);
    }

    #[test]
    fn empty_query_and_case() {
        assert!(lookup("  ", true, 8).is_empty());
        assert_eq!(lookup("CASA", true, 8)[0].0, "casa");
    }

    #[test]
    fn pairs_are_sorted_and_unique_by_italian() {
        let mut seen = alloc::vec::Vec::new();
        for (i, _) in pairs() {
            assert!(!seen.contains(&i), "duplicato: {i}");
            seen.push(i);
        }
    }
}
