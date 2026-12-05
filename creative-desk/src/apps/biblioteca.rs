//! Biblioteca, come Apple Books. La logica (documenti EPUB/PDF/Markdown, scaffale, note) sta in
//! `suite::biblioteca`; qui il disegno.
//!  - Libreria: barra laterale con i cataloghi (Libri, Documenti, Fumetti e Manga, Riviste,
//!    Manuali), Tutti, Da leggere, Finiti e le raccolte proprie; griglia o elenco di copertine
//!    (vere per EPUB e fumetti, disegnate per gli altri), ordine e filtri, ricerca, pannello
//!    Informazioni, menu contestuale.
//!  - Home: Continua a leggere (di tutti i cataloghi), Da leggere, Fumetti, Manuali, il resto.
//!  - Fumetti e manga (`fumetti`): serie, capitoli, lettore a pagine o a striscia, cataloghi
//!    OPDS e download.
//!  - Lettura: pagine impaginate sulla finestra (due affiancate se larga), sette temi, quattro
//!    caratteri, corpo e interlinea, giustificato, voltapagina a scorrimento o arricciato,
//!    indice/segnalibri/note nella barra laterale, ricerca, sottolineature colorate con note,
//!    avanzamento con il tempo che resta.
//!
//! Lo stato (posizioni, segnalibri, note, preferenze) si salva in `~/.biblioteca`.
use crate::app::*;
use crate::fs::{genre, Fs, Genre, Id, Kind as FKind};
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use crate::text::{Face, Weight};
use crate::ui::{self, TextField};
use alloc::{collections::BTreeMap, format, rc::Rc, string::String, vec, vec::Vec};
use suite::biblioteca::doc::{Span, BOLD, CELL, CODE, ITALIC, SUP};
use suite::biblioteca::{self as lib, Doc, Kind, Shelf};

/// File dello stato nella cartella Inizio.
const STATE: &str = ".biblioteca";
/// Caratteri del testo: con grazie per leggere (il predefinito, come Libri) e Inter.
const FACES: [Face; 2] = [Face::Serif, Face::Ui];
/// Sezioni fisse della barra laterale: (simbolo, nome). Le raccolte proprie seguono.
const SECTIONS: [(Sym, &str); 9] = [
    (Sym::Home, "Home"),
    (Sym::Book, "Libri"),
    (Sym::Doc, "Documenti"),
    (Sym::Comic, "Fumetti e Manga"),
    (Sym::Magazine, "Riviste"),
    (Sym::Info, "Manuali di HaikuOS"),
    (Sym::Books, "Tutti"),
    (Sym::Glasses, "Da leggere"),
    (Sym::Done, "Finiti"),
];
const S_DOCS: usize = 2;
const S_COMICS: usize = 3;
const S_MAGS: usize = 4;
const S_MANUALS: usize = 5;
const S_ALL: usize = 6;
const S_WANT: usize = 7;
const S_DONE: usize = 8;

mod fumetti;
mod sorgenti;
const TURN_MS: u32 = 320;

/// Libro della libreria: percorso (chiave), file o cartella sul disco, documento letto o
/// fumetto (o errore), data del file (per le Novità).
struct Item {
    path: String,
    id: Option<Id>,
    sig: u64,
    doc: Option<Rc<Doc>>,
    comic: Option<Rc<lib::comics::Comic>>,
    err: Option<String>,
    mtime: u32,
}

/// Colori della pagina per tema.
#[derive(Clone, Copy)]
struct Look {
    bg: Color,
    fg: Color,
    fg2: Color,
    link: Color,
    wt: Weight,
}

fn look(t: u8, dark: bool) -> Look {
    let (bg, fg) = match (t, dark) {
        (0, false) => (0xFFFFFF, 0x1D1D1F),
        (0, true) => (0x1C1C1E, 0xE6E6E8),
        (1, _) => (0x4A4A4D, 0xD9D9DB),
        (2, false) => (0xF6F0E3, 0x3B3229),
        (2, true) => (0x2A2621, 0xD8CCB8),
        (3, false) => (0xFFFFFF, 0x000000),
        (3, true) => (0x000000, 0xFFFFFF),
        (4, false) => (0xEEDFC1, 0x463625),
        (4, true) => (0x3A3226, 0xE7D7B6),
        (5, false) => (0xFFFCF2, 0x232323),
        (5, true) => (0x1B1B1B, 0xF3EAD2),
        _ => (0x0B0B0C, 0xB8B8BA),
    };
    let (bg, fg) = (rgb(bg), rgb(fg));
    Look { bg, fg, fg2: mix(fg, bg, 115), link: if luma(bg) > 128 { rgb(0x1D64D0) } else { rgb(0x72AEFF) }, wt: if t == 3 { Weight::Medium } else { Weight::Regular } }
}

// ---------------------------------------------------------------- impaginazione

#[derive(Clone, Copy, PartialEq, Debug)]
enum Deco {
    None,
    Quote,
    Code,
    Rule,
    /// Filetto sotto il titolo di un capitolo.
    Title,
    /// Immagine `i` di larghezza e altezza date (centrata).
    Image(u32, i32, i32),
    /// Riga di tabella: intestazione, ultima riga visiva, colonne.
    Row(bool, bool, u8),
}

#[derive(Clone, Debug)]
struct Frag {
    x: i32,
    w: i32,
    text: String,
    st: u8,
    at: u32,
    link: String,
}

#[derive(Clone, Debug)]
struct Line {
    y: i32,
    h: i32,
    /// Rientro dal bordo della colonna.
    x: i32,
    size: i32,
    bold: bool,
    dim: bool,
    frags: Vec<Frag>,
    deco: Deco,
    at: u32,
    /// Spazio tra blocchi (si salta in cima alla pagina), pagina nuova prima, titolo da
    /// tenere con la riga dopo.
    gap: bool,
    brk: bool,
    keep: bool,
    bullet: String,
}

impl Line {
    fn new(h: i32, at: u32) -> Line {
        Line { y: 0, h, x: 0, size: 0, bold: false, dim: false, frags: Vec::new(), deco: Deco::None, at, gap: false, brk: false, keep: false, bullet: String::new() }
    }
    fn gap(h: i32, at: u32) -> Line {
        Line { gap: true, ..Line::new(h, at) }
    }
}

/// Impaginazione di un libro per una colonna: righe, pagine (prima riga) e posizione
/// del primo carattere di ogni pagina.
struct Lay {
    key: (String, u64, i32, i32, i32, u8, u8, u8),
    lines: Vec<Line>,
    pages: Vec<usize>,
    at: Vec<u32>,
}

impl Lay {
    fn page_of(&self, pos: u32) -> usize {
        self.at.partition_point(|&a| a <= pos).saturating_sub(1)
    }
    fn range(&self, pg: usize) -> core::ops::Range<usize> {
        self.pages.get(pg).copied().unwrap_or(self.lines.len())..self.pages.get(pg + 1).copied().unwrap_or(self.lines.len())
    }
}

fn face_of(st: u8, face: Face, size: i32, wt: Weight) -> (Face, i32, Weight) {
    if st & CODE != 0 {
        (Face::Mono, size * 88 / 100, Weight::Regular)
    } else if st & SUP != 0 {
        // richiamo di nota: piccolo, sollevato al disegno
        (face, size * 62 / 100, if wt == Weight::Bold { wt } else { Weight::Medium })
    } else {
        let wt = if st & BOLD != 0 { Weight::Bold } else { wt };
        // il medio del monospaziato si scontra nella cache con un altro carattere
        (face, size, if face == Face::Mono && wt == Weight::Medium { Weight::Regular } else { wt })
    }
}

fn measure(p: &mut Painter, t: &str, st: u8, face: Face, size: i32, wt: Weight) -> i32 {
    let (f, s, w) = face_of(st, face, size, wt);
    p.text_w_ex(s, t, f, w)
}

/// A capo sulle parole. Le parole attaccate (stili diversi senza spazio) non si separano.
/// Ritorna le righe (frammenti con x relativa) e se ogni riga finisce il paragrafo.
#[allow(clippy::too_many_arguments)]
fn wrap(p: &mut Painter, spans: &[Span], at0: u32, size: i32, face: Face, wt: Weight, w: i32, justify: bool, center: bool, hyph: bool) -> Vec<Vec<Frag>> {
    // gruppi di frammenti senza spazi in mezzo; `true` = a capo forzato dopo
    let mut groups: Vec<(Vec<Frag>, bool)> = Vec::new();
    let (mut cur, mut word, mut at, mut wat) = (Vec::<Frag>::new(), String::new(), at0, at0);
    for sp in spans {
        for ch in sp.text.chars() {
            if ch == ' ' || ch == '\n' || ch == '\t' {
                if !word.is_empty() {
                    cur.push(Frag { x: 0, w: measure(p, &word, sp.st, face, size, wt), text: core::mem::take(&mut word), st: sp.st, at: wat, link: sp.link.clone() });
                }
                if !cur.is_empty() || ch == '\n' {
                    groups.push((core::mem::take(&mut cur), ch == '\n'));
                }
                at += 1;
                continue;
            }
            if word.is_empty() {
                wat = at;
            }
            word.push(ch);
            at += 1;
        }
        if !word.is_empty() {
            cur.push(Frag { x: 0, w: measure(p, &word, sp.st, face, size, wt), text: core::mem::take(&mut word), st: sp.st, at: wat, link: sp.link.clone() });
        }
    }
    if !cur.is_empty() {
        groups.push((cur, false));
    }
    let space = measure(p, " ", 0, face, size, wt);
    let mut out: Vec<Vec<Frag>> = Vec::new();
    let (mut line, mut gid, mut x, mut ng) = (Vec::<Frag>::new(), Vec::<i32>::new(), 0, 0);
    let finish = |out: &mut Vec<Vec<Frag>>, line: &mut Vec<Frag>, gid: &mut Vec<i32>, x: i32, ng: i32, just: bool| {
        // oltre due spazi per buco la riga resta a bandiera: niente fiumi bianchi
        if just && ng > 1 && x < w && (w - x) / (ng - 1) <= space * 2 {
            for (f, g) in line.iter_mut().zip(gid.iter()) {
                f.x += (w - x) * g / (ng - 1);
            }
        } else if center {
            for f in line.iter_mut() {
                f.x += (w - x) / 2;
            }
        }
        out.push(core::mem::take(line));
        gid.clear();
    };
    let dash = measure(p, "-", 0, face, size, wt);
    for (mut g, br) in groups {
        let gw: i32 = g.iter().map(|f| f.w).sum();
        if !line.is_empty() && x + space + gw > w {
            // a capo con il trattino: il pezzo più lungo che sta ancora nella riga
            if hyph && g.len() == 1 && g[0].st & (CODE | SUP) == 0 && g[0].link.is_empty() {
                let f = &g[0];
                let chars: Vec<char> = f.text.chars().collect();
                let cut = lib::hyph::points(&f.text).into_iter().rev().find_map(|k| {
                    let pre: String = chars[..k].iter().collect();
                    let pw = measure(p, &pre, f.st, face, size, wt);
                    (x + space + pw + dash <= w).then_some((k, pre, pw))
                });
                if let Some((k, pre, pw)) = cut {
                    let post: String = chars[k..].iter().collect();
                    let (st, at, link) = (f.st, f.at, f.link.clone());
                    line.push(Frag { x: x + space, w: pw, text: pre, st, at, link: link.clone() });
                    line.push(Frag { x: x + space + pw, w: dash, text: "-".into(), st, at: at + k as u32, link: link.clone() });
                    gid.push(ng);
                    gid.push(ng);
                    ng += 1;
                    x += space + pw + dash;
                    g = vec![Frag { x: 0, w: measure(p, &post, st, face, size, wt), text: post, st, at: at + k as u32, link }];
                }
            }
            finish(&mut out, &mut line, &mut gid, x, ng, justify);
            (x, ng) = (0, 0);
        }
        let mut gx = if line.is_empty() || g.is_empty() { x } else { x + space };
        for mut f in g {
            f.x = gx;
            gx += f.w;
            line.push(f);
            gid.push(ng);
        }
        x = gx;
        ng += 1;
        if br {
            finish(&mut out, &mut line, &mut gid, x, ng, false);
            (x, ng) = (0, 0);
        }
    }
    if !line.is_empty() || out.is_empty() {
        finish(&mut out, &mut line, &mut gid, x, ng, false);
    }
    out
}

struct Style {
    size: i32,
    face: Face,
    wt: Weight,
    /// Interlinea in percento.
    lh: i32,
    justify: bool,
    /// A capo con il trattino (sillabazione italiana).
    hyph: bool,
}

/// Il libro in righe per una colonna larga `w`, poi in pagine alte `ph`.
fn layout(p: &mut Painter, d: &Doc, st: &Style, w: i32, ph: i32, key: (String, u64, i32, i32, i32, u8, u8, u8)) -> Lay {
    let s = st.size;
    let mut lines: Vec<Line> = Vec::new();
    let mut brk = false;
    let mut prev = Kind::P;
    let text_lines = |p: &mut Painter, lines: &mut Vec<Line>, spans: &[Span], at: u32, size: i32, bold: bool, indent: i32, center: bool, just: bool| -> usize {
        let wt = if bold { Weight::Bold } else { st.wt };
        let first = lines.len();
        for fr in wrap(p, spans, at, size, st.face, wt, w - indent, just, center, st.hyph && !center && !bold) {
            let at = fr.first().map_or(at, |f| f.at);
            lines.push(Line { x: indent, size, bold, frags: fr, at, ..Line::new(size * st.lh / 100, at) });
        }
        first
    };
    for (bi, b) in d.blocks.iter().enumerate() {
        let at = d.at(bi);
        let first = lines.len();
        match b.kind {
            Kind::Page(_) => {
                brk = bi > 0;
                continue;
            }
            Kind::H(1) => {
                let mut sp = Line::new(s * 2, at);
                sp.brk = bi > 0 && !matches!(prev, Kind::Page(_));
                lines.push(sp);
                let f = text_lines(p, &mut lines, &b.spans, at, s * 17 / 10, true, 0, true, false);
                for l in &mut lines[f..] {
                    l.keep = true;
                    l.h = l.size * 125 / 100;
                }
                lines.push(Line { deco: Deco::Title, keep: true, ..Line::new(s * 2, at) });
            }
            Kind::H(l) => {
                lines.push(Line::gap(s * if l == 2 { 15 } else { 11 } / 10, at));
                let size = match l {
                    2 => s * 13 / 10,
                    3 => s * 11 / 10,
                    _ => s,
                };
                let f = text_lines(p, &mut lines, &b.spans, at, size, true, 0, false, false);
                for k in &mut lines[f..] {
                    k.keep = true;
                }
                lines.push(Line::gap(s * 3 / 10, at));
            }
            Kind::P | Kind::Quote => {
                let q = b.kind == Kind::Quote;
                lines.push(Line::gap(if q { s * 8 / 10 } else { s * 55 / 100 }, at));
                let f = text_lines(p, &mut lines, &b.spans, at, s, false, if q { s * 3 / 2 } else { 0 }, false, st.justify);
                for k in &mut lines[f..] {
                    k.dim = q;
                    if q {
                        k.deco = Deco::Quote;
                    }
                }
            }
            Kind::Item(depth, n) => {
                lines.push(Line::gap(if matches!(prev, Kind::Item(..)) { s / 5 } else { s * 55 / 100 }, at));
                let indent = s * 3 / 2 * (depth as i32 + 1);
                let f = text_lines(p, &mut lines, &b.spans, at, s, false, indent, false, st.justify);
                if let Some(l) = lines.get_mut(f) {
                    l.bullet = if n > 0 { format!("{n}.") } else if depth % 2 == 0 { "•".into() } else { "◦".into() };
                }
            }
            Kind::Code => {
                lines.push(Line::gap(s * 7 / 10, at));
                let cs = s * 85 / 100;
                lines.push(Line { deco: Deco::Code, ..Line::new(s / 2, at) });
                let mut a = at;
                for t in b.text().split('\n') {
                    let fr = Frag { x: 0, w: 0, text: t.into(), st: CODE, at: a, link: String::new() };
                    lines.push(Line { x: s, size: s, deco: Deco::Code, frags: vec![fr], ..Line::new(cs * 150 / 100, a) });
                    a += t.chars().count() as u32 + 1;
                }
                lines.push(Line { deco: Deco::Code, ..Line::new(s / 2, at) });
            }
            Kind::Row(head) => {
                if !matches!(prev, Kind::Row(_)) {
                    lines.push(Line::gap(s * 7 / 10, at));
                }
                // celle: a capo ognuna nella sua colonna, la riga alta quanto la più alta
                let mut cells: Vec<(Vec<Span>, u32)> = Vec::new();
                let mut a = at;
                for sp in &b.spans {
                    if sp.st & CELL != 0 || cells.is_empty() {
                        cells.push((Vec::new(), a));
                    }
                    cells.last_mut().unwrap().0.push(Span { st: sp.st & !CELL | if head { BOLD } else { 0 }, ..sp.clone() });
                    a += sp.text.chars().count() as u32;
                }
                let n = cells.len().max(1) as i32;
                let (cw, pad, cs) = (w / n, s / 2, s * 92 / 100);
                let wrapped: Vec<Vec<Vec<Frag>>> = cells.iter().map(|(sp, a)| wrap(p, sp, *a, cs, st.face, st.wt, cw - 2 * pad, false, false, false)).collect();
                let rows = wrapped.iter().map(|c| c.len()).max().unwrap_or(1).max(1);
                for r in 0..rows {
                    let mut l = Line { size: cs, deco: Deco::Row(head, r + 1 == rows, n as u8), ..Line::new(cs * 150 / 100 + if r + 1 == rows { pad } else { 0 }, at) };
                    for (c, cell) in wrapped.iter().enumerate() {
                        for mut f in cell.get(r).cloned().unwrap_or_default() {
                            f.x += c as i32 * cw + pad;
                            l.frags.push(f);
                        }
                    }
                    l.at = l.frags.first().map_or(at, |f| f.at);
                    lines.push(l);
                }
            }
            Kind::Image(i) => {
                let Some(im) = d.images.get(i as usize) else { continue };
                lines.push(Line::gap(s, at));
                let (iw, ih) = (im.w.max(1) as i32, im.h.max(1) as i32);
                let mw = w.min(iw * 2);
                let (mut dw, mut dh) = (mw, mw * ih / iw);
                if dh > ph * 7 / 10 {
                    (dw, dh) = (ph * 7 / 10 * iw / ih, ph * 7 / 10);
                }
                lines.push(Line { deco: Deco::Image(i, dw, dh), keep: true, ..Line::new(dh + s / 2, at) });
                let f = text_lines(p, &mut lines, &b.spans, at, s * 85 / 100, false, 0, true, false);
                for k in &mut lines[f..] {
                    k.dim = true;
                    for fr in &mut k.frags {
                        fr.st |= ITALIC;
                    }
                }
            }
            Kind::Rule => {
                lines.push(Line { deco: Deco::Rule, ..Line::new(s * 2, at) });
            }
        }
        if brk {
            // la pagina nuova (PDF) parte dalla prima riga vera del blocco
            if let Some(l) = lines[first..].iter_mut().find(|l| !l.gap) {
                l.brk = true;
            }
            brk = false;
        }
        prev = b.kind;
    }
    // pagine
    let (mut pages, mut y, mut start) = (vec![0usize], 0, 0usize);
    let n = lines.len();
    for i in 0..n {
        let need = lines[i].h + if lines[i].keep { lines[i + 1..].iter().find(|l| !l.gap && !l.keep).map_or(0, |l| l.h) } else { 0 };
        if i > start && (lines[i].brk || (y + need > ph && y > 0)) {
            pages.push(i);
            (start, y) = (i, 0);
        }
        if y == 0 && lines[i].gap {
            lines[i].h = 0;
        }
        lines[i].y = y;
        y += lines[i].h;
    }
    let at = pages.iter().map(|&i| lines.get(i).map_or(d.len(), |l| l.at)).collect();
    Lay { key, lines, pages, at }
}

// ---------------------------------------------------------------- copertine

fn hash(s: &str) -> u32 {
    s.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619))
}

/// Copertina disegnata: tela colorata dal titolo, quattro impaginazioni tipografiche.
fn draw_cover(p: &mut Painter, c: Rect, title: &str, author: &str, manual: bool) {
    const C: [u32; 10] = [0x2E4A7D, 0x8E2F3C, 0x2F6B4F, 0xB5652E, 0x4B3F7A, 0x1F6A73, 0x8A6A1F, 0x3B4255, 0x7A3E64, 0x5C6B2E];
    let h = hash(title);
    // i manuali hanno i colori di sistema, i libri tinte da rilegatura
    const M: [u32; 6] = [0x0A84FF, 0x5E5CE6, 0xBF5AF2, 0x30B0C7, 0xFF9F0A, 0x34C759];
    let base = rgb(if manual { M[h as usize % M.len()] } else { C[h as usize % C.len()] });
    let style = if manual { 4 } else { (h / 7) % 4 };
    let light = rgb(0xFFF8EC);
    let k = (c.w / 9).max(4);
    let old = p.clip_to(c);
    p.rrect_grad(c, 3, mix(base, rgb(0xFFFFFF), 30), mix(base, rgb(0), 60));
    let tf = (c.w / 8).clamp(7, 40);
    let af = (c.w / 13).clamp(6, 20);
    // titolo a capo, al più 4 righe
    let mut rows: Vec<String> = Vec::new();
    for w in title.split_whitespace() {
        match rows.last_mut() {
            Some(l) if p.text_w_ex(tf, &format!("{l} {w}"), Face::Ui, Weight::Bold) <= c.w - 2 * k => {
                l.push(' ');
                l.push_str(w);
            }
            _ => rows.push(w.into()),
        }
    }
    rows.truncate(4);
    let th = rows.len() as i32 * tf * 6 / 5;
    let text = |p: &mut Painter, y: i32, center: bool, col: Color| {
        for (i, l) in rows.iter().enumerate() {
            let lw = p.text_w_ex(tf, l, Face::Ui, Weight::Bold).min(c.w - 2 * k);
            let x = if center { c.x + (c.w - lw) / 2 } else { c.x + k + 2 };
            p.text_fit(x, y + i as i32 * tf * 6 / 5, tf, l, col, c.w - 2 * k, Weight::Bold);
        }
    };
    let aw = p.text_w(af, author).min(c.w - 2 * k);
    match style {
        0 => {
            // classica: cornice doppia, titolo centrato, filetto, autore
            p.stroke(c.inset(k / 2 + 1), 2, 1, fade(light, 150));
            p.stroke(c.inset(k / 2 + 4), 1, 1, fade(light, 90));
            let y = c.y + c.h * 30 / 100;
            text(p, y, true, light);
            p.fill(Rect::new(c.cx() - k, y + th + k / 2, 2 * k, 1), fade(light, 170));
            p.text_fit(c.x + (c.w - aw) / 2, y + th + k, af, author, fade(light, 210), c.w - 2 * k, Weight::Regular);
        }
        1 => {
            // fascia chiara in alto con il titolo scuro
            let band = Rect::new(c.x, c.y + c.h * 12 / 100, c.w, th + k * 2);
            p.fill(band, fade(light, 235));
            text(p, band.y + k, false, mix(base, rgb(0), 120));
            p.text_fit(c.x + k + 2, c.b() - k - af * 3 / 2, af, author, fade(light, 220), c.w - 2 * k, Weight::Medium);
        }
        2 => {
            // geometrica: cerchi concentrici, titolo in basso
            let (cx0, cy0) = (c.x + c.w * 70 / 100, c.y + c.h * 32 / 100);
            for i in (1..5).rev() {
                p.circle(cx0, cy0, c.w * i / 9, mix(base, if i % 2 == 0 { rgb(0xFFFFFF) } else { rgb(0) }, 40 + i as u32 * 8));
            }
            p.text_fit(c.x + k + 2, c.y + k, af, &author.to_uppercase(), fade(light, 220), c.w - 2 * k, Weight::Medium);
            text(p, c.b() - th - k, false, light);
        }
        3 => {
            // iniziale grande
            let ini: String = title.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
            p.text_ex(c.x + k, c.y + c.h * 8 / 100, c.w * 7 / 10, &ini, fade(light, 70), Face::Ui, Weight::Bold);
            text(p, c.y + c.h * 52 / 100, false, light);
            p.text_fit(c.x + k + 2, c.b() - k - af * 3 / 2, af, author, fade(light, 210), c.w - 2 * k, Weight::Regular);
        }
        _ => {
            // manuale di HaikuOS: griglia leggera, marchio, titolo
            for i in 1..6 {
                p.fill(Rect::new(c.x + c.w * i / 6, c.y, 1, c.h), fade(light, 18));
            }
            p.circle(c.x + k + k / 2, c.y + k + k / 2, k / 2 + 1, fade(light, 230));
            p.text_fit(c.x + k * 2 + 4, c.y + k + k / 2 - af * 5 / 8, af, "HaikuOS", fade(light, 230), c.w - 3 * k, Weight::Medium);
            text(p, c.y + c.h * 40 / 100, false, light);
            p.text_fit(c.x + k + 2, c.b() - k - af * 3 / 2, af, "Manuale", fade(light, 190), c.w - 2 * k, Weight::Regular);
        }
    }
    // dorso: ombra e luce a sinistra, come una rilegatura
    p.fill(Rect::new(c.x, c.y, (c.w / 28).max(2), c.h), rgba(0, 45));
    p.fill(Rect::new(c.x + (c.w / 28).max(2), c.y, 1, c.h), rgba(0xFFFFFF, 40));
    p.restore(old);
}

/// Prima pagina di un PDF: foglio bianco con titolo e righe di testo.
fn draw_pdf_cover(p: &mut Painter, c: Rect, d: Option<&Doc>, title: &str) {
    p.rrect(c, 2, rgb(0xFFFFFF));
    p.stroke(c, 2, 1, rgba(0, 30));
    let k = (c.w / 10).max(3);
    let tf = (c.w / 11).clamp(6, 22);
    p.text_fit(c.x + k, c.y + k, tf, title, rgb(0x1D1D1F), c.w - 2 * k, Weight::Bold);
    let mut y = c.y + k + tf * 2;
    let words = d.map_or(String::new(), |d| d.blocks.iter().filter(|b| b.kind == Kind::P).take(6).map(|b| b.text()).collect::<Vec<_>>().join(" "));
    let mut wi = words.split_whitespace();
    let fs = (c.w / 24).clamp(4, 11);
    while y + fs < c.b() - k {
        let mut l = String::new();
        for w in wi.by_ref() {
            l.push_str(w);
            l.push(' ');
            if p.text_w(fs, &l) > c.w - 2 * k {
                break;
            }
        }
        if l.is_empty() {
            p.fill(Rect::new(c.x + k, y + fs / 2, (c.w - 2 * k) * (3 + (y as i32 % 2)) / 5, (fs / 3).max(1)), rgba(0, 40));
        } else {
            p.text_fit(c.x + k, y, fs, &l, rgb(0x6E6E73), c.w - 2 * k, Weight::Regular);
        }
        y += fs * 3 / 2;
    }
}

fn to_bitmap(im: &prisma::Image, w: i32, h: i32) -> Bitmap {
    Bitmap { w: im.w as i32, h: im.h as i32, px: im.px.clone() }.downscale(w.max(1), h.max(1))
}

/// Tipo di file da mostrare.
fn kind_of(path: &str, comic: bool) -> &'static str {
    let e = lib::ext(path).to_ascii_lowercase();
    match e.as_str() {
        _ if lib::is_manual(path) => "Manuale",
        "cbz" => "Fumetto CBZ",
        "cbr" => "Fumetto CBR",
        "cb7" => "Fumetto CB7",
        "pdf" if comic => "PDF a immagini",
        "pdf" => "PDF",
        "epub" if comic => "EPUB a immagini",
        "epub" => "EPUB",
        "docx" => "Word",
        "odt" => "OpenDocument",
        "txt" => "Testo",
        "md" => "Markdown",
        _ if comic => "Cartella di immagini",
        _ => "Documento",
    }
}

/// Autore, o il tipo di documento se manca.
fn byline(b: &lib::Book) -> &str {
    match (b.author.is_empty(), lib::is_pdf(&b.path)) {
        (false, _) => &b.author,
        (true, true) => "Documento PDF",
        _ => "Documento",
    }
}

/// Riquadro fluttuante (popover): ombra, fondo e bordo.
/// Margini sopra e sotto la pagina: stretti sugli schermi bassi.
fn margins(s: i32, h: i32) -> (i32, i32) {
    if h < s * 18 { (s * 2, s) } else { (s * 3, s * 3) }
}

fn popover(p: &mut Painter, r: Rect, th: &crate::theme::Theme) {
    p.shadow(r, 12, 24, 8, rgba(0, if th.dark { 150 } else { 70 }));
    p.rrect(r, 12, if th.dark { rgb(0x2C2C2E) } else { rgb(0xFFFFFF) });
    p.stroke(r, 12, 1, if th.dark { rgba(0xFFFFFF, 30) } else { rgba(0, 22) });
}

// ---------------------------------------------------------------- app

#[derive(Clone, Copy, PartialEq, Debug)]
enum Panel {
    None,
    Look,
    Search,
    /// Menu della selezione o di una sottolineatura (indice in `notes`).
    Mark(Option<usize>),
    /// Nota della sottolineatura.
    Note(usize),
    /// Nota a piè di pagina (testo in `foot`), vicino al punto del clic.
    Foot(i32, i32),
    /// Parola cercata nel Dizionario (`word`).
    Dict,
    /// Lettura ad alta voce: non c'è ancora, e lo si dice.
    Speak,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Section(usize),
    NewColl,
    Book(usize),
    SeeAll(usize),
    Tool(u8),
    Toc(u32),
    Tab(u8),
    Theme(u8),
    Font(u8),
    Size(i32),
    Spacing(u8),
    Justify,
    Hyph,
    Speak,
    Close,
    Curl,
    Result(u32),
    Color(u8),
    MarkNote,
    MarkDel,
    MarkCopy,
    NoteDone,
    InfoToggle(u8),
    InfoColl(usize),
    InfoRead,
    InfoClose,
    InfoShow,
    Filter(u8),
    SortMenu,
    Sort(u8),
    MarkDict,
    DictOpen,
    // fumetti
    Series(usize),
    SeriesBack,
    Chapter(usize),
    Cat(usize),
    NewCat,
    SerCat(usize),
    SerMode(u8),
    ReadAll,
    Src(usize),
    SrcAdd,
    SrcKind(u8),
    SrcField(u8),
    SrcCancel,
    SrcSave,
    FeedBack,
    FeedSearch,
    Entry(usize),
    Get(usize),
    ClearDone,
    DlOpen(usize),
    SrvOn(usize),
    SrvOpen(usize),
    SrvFlag(u8),
    SrvLang(u8),
    SrvSec(u8),
    Follow,
    GetAll,
    Refresh,
    FreshOpen(usize),
    CNav(i32),
    CSlider,
    CSet(u8, u8),
}

pub struct Biblioteca {
    pub file: Option<Id>,
    pub doc: Shelf,
    items: Vec<Item>,
    seen_gen: u32,
    /// Libro aperto (percorso) e sezione della libreria.
    open: Option<String>,
    sec: usize,
    grid: bool,
    scroll: i32,
    content_h: i32,
    /// Ricerca nella libreria e nel libro, nome della raccolta nuova.
    query: TextField,
    find: TextField,
    coll_name: Option<TextField>,
    note: TextField,
    focus_query: bool,
    results: Vec<(u32, String)>,
    /// Pannelli.
    toc: bool,
    tab: u8,
    panel: Panel,
    info: Option<String>,
    info_t: u32,
    /// Selezione (inizio, fine) in caratteri e trascinamento in corso.
    sel: Option<(u32, u32)>,
    dragging: bool,
    /// Punti del trascinamento da tradurre in caratteri al prossimo disegno.
    press: Option<(i32, i32)>,
    drag_to: Option<(i32, i32)>,
    want_mark: bool,
    flash: Option<(u32, u32)>,
    ctx_book: Option<usize>,
    lay: Option<Lay>,
    /// Pagine per vista (1 o 2), pagina mostrata, animazione (inizio, direzione, pagina di prima).
    span: usize,
    page: usize,
    anim: Option<(u32, i32, usize)>,
    now: u32,
    mouse: (i32, i32),
    dirty: bool,
    narrow: bool,
    // rettangoli dell'ultimo disegno
    hits: Vec<(Rect, Hit)>,
    words: Vec<(Rect, usize, usize)>,
    page_r: Rect,
    bmps: BTreeMap<(String, u32, i32, i32), Bitmap>,
    /// Ordine e filtro delle viste dei cataloghi, menu dell'ordine aperto (e dove).
    sort: u8,
    filter: u8,
    sort_menu: Option<Rect>,
    /// Nota a piè di pagina e parola del dizionario mostrate.
    foot: String,
    word: String,
    // fumetti: scheda, serie aperta, categoria scelta, categoria nuova, lettore, Esplora
    ctab: u8,
    series: Option<String>,
    cat: Option<String>,
    new_cat: Option<TextField>,
    cr: fumetti::Reader,
    ex: sorgenti::Explore,
}

fn sig(b: &[u8]) -> u64 {
    let step = (b.len() / 4096).max(1);
    b.iter().step_by(step).fold(b.len() as u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001B3))
}

fn bytes<'a>(fs: &'a Fs, it: &Item) -> Option<&'a [u8]> {
    match &fs.get(it.id?)?.kind {
        FKind::Blob(b) | FKind::Office(b) => Some(b),
        FKind::Text(t) | FKind::Code(t) => Some(t.as_bytes()),
        _ => None,
    }
}

/// Immagini dirette di una cartella (nome, byte): un capitolo di fumetto se sono almeno due.
fn folder_images(fs: &Fs, dir: Id) -> Vec<(String, &[u8])> {
    fs.children(dir).into_iter().filter_map(|c| match &fs.node(c).kind {
        FKind::Blob(b) if lib::comics::is_image(&fs.node(c).name) => Some((fs.node(c).name.clone(), &b[..])),
        _ => None,
    }).collect()
}

/// Testi e documenti Office che Biblioteca legge come documenti (le note di testo incluse).
fn is_doc_file(name: &str, k: &FKind) -> bool {
    let e = lib::ext(name);
    let is = |l: &[&str]| l.iter().any(|x| x.eq_ignore_ascii_case(e));
    (is(&["txt"]) && matches!(k, FKind::Text(_) | FKind::Blob(_))) || (is(&["docx", "odt"]) && matches!(k, FKind::Blob(_) | FKind::Office(_)))
}

impl Biblioteca {
    pub fn new(fs: &Fs, file: Option<Id>) -> Biblioteca {
        let doc = fs.lookup(fs.home, STATE).and_then(|f| fs.text(f)).map(Shelf::from_text).unwrap_or_default();
        let mut s = Biblioteca {
            file: None,
            doc,
            items: Vec::new(),
            seen_gen: u32::MAX,
            open: None,
            sec: 0,
            grid: true,
            scroll: 0,
            content_h: 0,
            query: TextField::default(),
            find: TextField::default(),
            coll_name: None,
            note: TextField::default(),
            focus_query: false,
            results: Vec::new(),
            toc: false,
            tab: 0,
            panel: Panel::None,
            info: None,
            info_t: 0,
            sel: None,
            dragging: false,
            press: None,
            drag_to: None,
            want_mark: false,
            flash: None,
            ctx_book: None,
            lay: None,
            span: 1,
            page: 0,
            anim: None,
            now: 0,
            mouse: (-1, -1),
            dirty: false,
            narrow: false,
            hits: Vec::new(),
            words: Vec::new(),
            page_r: Rect::default(),
            bmps: BTreeMap::new(),
            sort: 0,
            filter: 0,
            sort_menu: None,
            foot: String::new(),
            word: String::new(),
            ctab: 0,
            series: None,
            cat: None,
            new_cat: None,
            cr: Default::default(),
            ex: Default::default(),
        };
        s.refresh(fs);
        if let Some(f) = file {
            let path = fs.path(f);
            if let Some(i) = s.items.iter().position(|it| it.path == path) {
                s.read(fs, i);
            }
            s.file = Some(f);
        }
        s
    }

    /// Elenco dei libri: quelli compresi e i file della cartella Inizio (EPUB, PDF, Markdown,
    /// fumetti CBZ/CBR, testi e documenti Office) più le cartelle di immagini dentro Fumetti.
    fn refresh(&mut self, fs: &Fs) {
        if self.seen_gen == fs.gen {
            return;
        }
        self.seen_gen = fs.gen;
        let mut want: Vec<(String, Option<Id>)> = lib::builtin().into_iter().map(|p| (p, None)).collect();
        for id in fs.all_of(fs.home, |_| true) {
            let nd = fs.node(id);
            if nd.name.starts_with('.') || fs.is_within(id, fs.trash) {
                continue;
            }
            let chapter = matches!(nd.kind, FKind::Folder) && lib::catalog(&fs.path(id)) == 2 && folder_images(fs, id).len() >= 2;
            if genre(&nd.name) == Genre::Book || is_doc_file(&nd.name, &nd.kind) || chapter {
                want.push((fs.path(id), Some(id)));
            }
        }
        let mut old = core::mem::take(&mut self.items);
        for (path, id) in want {
            let it = old.iter().position(|o| o.path == path).map(|i| old.swap_remove(i));
            let mut it = it.unwrap_or(Item { path, id, sig: 0, doc: None, comic: None, err: None, mtime: 0 });
            it.id = id;
            it.mtime = id.map_or(0, |i| fs.node(i).mtime);
            let sg = match id {
                None => 1,
                Some(d) if matches!(fs.node(d).kind, FKind::Folder) => folder_images(fs, d).iter().fold(7, |h, (n, b)| h ^ sig(b) ^ sig(n.as_bytes()).rotate_left(7)),
                Some(_) => bytes(fs, &it).map_or(0, sig),
            };
            if sg != it.sig {
                (it.sig, it.doc, it.comic, it.err) = (sg, None, None, None);
            }
            self.items.push(it);
        }
        // documenti letti alla prima richiesta
        for i in 0..self.items.len() {
            self.load(fs, i);
        }
    }

    fn load(&mut self, fs: &Fs, i: usize) -> Option<Rc<Doc>> {
        let it = &self.items[i];
        // fumetti e riviste: pagine di immagini (i PDF di sola grafica anche altrove)
        if it.doc.is_none() && it.comic.is_none() && it.err.is_none() {
            let cat = lib::catalog(&it.path);
            let folder = it.id.is_some_and(|d| matches!(fs.node(d).kind, FKind::Folder));
            let comic = match (folder, cat) {
                (true, _) => Some(Ok(lib::comics::from_images(&fs.node(it.id.unwrap()).name, folder_images(fs, it.id.unwrap()).into_iter().map(|(n, b)| (n, b.to_vec())).collect()))),
                (_, 2 | 3) => bytes(fs, it).map(|b| lib::comics::open(&it.path, b)),
                _ => None,
            };
            match comic {
                Some(Ok(c)) => return self.set_comic(i, c),
                Some(Err(e)) if lib::comics::is_comic(&it.path) => self.items[i].err = Some(e),
                _ => {}
            }
        }
        let it = &self.items[i];
        if it.doc.is_none() && it.comic.is_none() && it.err.is_none() {
            let r = match it.id {
                None => lib::builtin_bytes(&it.path).ok_or_else(|| String::from("assente")).and_then(|b| lib::open(&it.path, b, &mut |_| None)),
                Some(_) => match bytes(fs, it) {
                    None => Err("Il file è vuoto o non si legge".into()),
                    Some(b) => {
                        let dir = String::from(it.path.rsplit_once('/').map_or("", |d| d.0));
                        lib::open(&it.path, b, &mut |src| fs.resolve(fs.home, &format!("{dir}/{src}")).or_else(|| fs.resolve(fs.home, src)).and_then(|f| fs.bytes(f)).map(|b| b.to_vec()))
                    }
                },
            };
            let path = it.path.clone();
            // un PDF senza testo è fatto di immagini: si sfoglia come una rivista
            let r = match r {
                Err(e) if lib::is_pdf(&path) => match bytes(fs, &self.items[i]).map(|b| lib::comics::open(&path, b)) {
                    Some(Ok(c)) => return self.set_comic(i, c),
                    _ => Err(e),
                },
                r => r,
            };
            match r {
                Ok(d) => {
                    let before = self.doc.get(&path).map(|b| (b.title.clone(), b.len));
                    let b = self.doc.ensure(&path, &d);
                    self.dirty |= before != Some((b.title.clone(), b.len));
                    self.items[i].doc = Some(Rc::new(d));
                }
                Err(e) => self.items[i].err = Some(e),
            }
        }
        self.items[i].doc.clone()
    }

    /// Mette il fumetto letto nell'elemento `i` e sullo scaffale (pagine come lunghezza).
    fn set_comic(&mut self, i: usize, c: lib::comics::Comic) -> Option<Rc<Doc>> {
        let path = self.items[i].path.clone();
        let before = self.doc.get(&path).map(|b| (b.title.clone(), b.len));
        let b = self.doc.ensure(&path, &Doc::named(&c.title, &c.writer));
        b.len = c.pages.len() as u32;
        b.pos = b.pos.min(b.len.saturating_sub(1));
        self.dirty |= before != Some((b.title.clone(), b.len));
        self.items[i].comic = Some(Rc::new(c));
        None
    }

    fn item(&self, path: &str) -> Option<usize> {
        self.items.iter().position(|i| i.path == path)
    }

    /// Apre il libro `i` alla sua posizione.
    fn read(&mut self, fs: &Fs, i: usize) {
        if self.load(fs, i).is_none() && self.items[i].comic.is_none() {
            self.info = Some(self.items[i].path.clone());
            return;
        }
        let path = self.items[i].path.clone();
        self.doc.touch(&path);
        self.file = self.items[i].id;
        (self.open, self.panel, self.sel, self.anim, self.dirty) = (Some(path), Panel::None, None, None, true);
        self.lay = None;
        self.results.clear();
        self.find = TextField::default();
        self.open_comic();
    }

    fn close_book(&mut self) {
        (self.open, self.toc, self.panel, self.sel, self.lay) = (None, false, Panel::None, None, None);
    }

    fn reading(&self) -> bool {
        self.open.is_some()
    }

    fn cur(&self) -> Option<(Rc<Doc>, &lib::Book)> {
        let p = self.open.as_ref()?;
        let d = self.items.iter().find(|i| &i.path == p)?.doc.clone()?;
        Some((d, self.doc.get(p)?))
    }

    fn book_mut(&mut self) -> Option<&mut lib::Book> {
        let p = self.open.clone()?;
        self.dirty = true;
        self.doc.find(&p).ok()
    }

    /// Libri di una sezione; in quella mostrata con l'ordine e il filtro scelti, altrimenti
    /// gli ultimi letti prima.
    fn shelf_of(&self, sec: usize) -> Vec<usize> {
        let name = self.section_name(sec);
        let q = crate::fs::lower(&self.query.text);
        let (sort, filter) = if sec == self.sec { (self.sort, self.filter) } else { (0, 0) };
        let mut v: Vec<usize> = (0..self.items.len())
            .filter(|&i| {
                let Some(b) = self.doc.get(&self.items[i].path) else { return self.items[i].err.is_some() && sec == S_ALL };
                (sec == S_ALL || Shelf::in_collection(b, &name)) && lib::keep(b, filter) && (q.is_empty() || crate::fs::lower(&b.title).contains(&q) || crate::fs::lower(&b.author).contains(&q))
            })
            .collect();
        let none = lib::Book::default();
        v.sort_by(|&a, &b| lib::order(self.doc.get(&self.items[a].path).unwrap_or(&none), self.doc.get(&self.items[b].path).unwrap_or(&none), sort));
        v
    }

    /// Griglia o elenco: i Documenti partono in elenco, gli altri in griglia.
    fn is_grid(&self) -> bool {
        self.grid ^ (self.sec == S_DOCS)
    }

    fn sections(&self) -> usize {
        SECTIONS.len() + self.doc.colls.len()
    }

    fn section_name(&self, s: usize) -> String {
        match SECTIONS.get(s) {
            Some(x) => x.1.into(),
            None => self.doc.colls.get(s - SECTIONS.len()).cloned().unwrap_or_default(),
        }
    }

    fn save(&mut self, fs: &mut Fs, now: u32) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let t = self.doc.to_text().into_bytes();
        let gen = fs.gen;
        match fs.lookup(fs.home, STATE) {
            Some(f) => fs.write(f, t),
            None => {
                let n = t.len() as u64;
                fs.add(fs.home, STATE, FKind::Blob(t), n, now);
            }
        }
        // il nostro salvataggio non deve far rileggere la libreria
        if self.seen_gen == gen {
            self.seen_gen = fs.gen;
        }
    }

    fn style(&self, th: &crate::theme::Theme) -> Style {
        let pr = self.doc.prefs;
        Style { size: lib::SIZES[pr.size as usize % lib::SIZES.len()] * th.fs / 13, face: FACES[pr.font as usize % FACES.len()], wt: look(pr.theme, th.dark).wt, lh: [128, 148, 172][pr.spacing as usize % 3], justify: pr.justify, hyph: pr.hyphen }
    }

    /// Va alla posizione `pos` del libro aperto (la pagina si ricalcola al disegno).
    fn goto_pos(&mut self, pos: u32, animate: bool) {
        let from = self.page;
        if let Some(b) = self.book_mut() {
            b.pos = pos;
        }
        if let Some(l) = &self.lay {
            let to = l.page_of(pos) / self.span * self.span;
            if animate && to != from {
                self.anim = Some((self.now, if to > from { 1 } else { -1 }, from));
            }
            self.page = to;
        }
    }

    fn turn(&mut self, d: i32) {
        let Some(l) = &self.lay else { return };
        let n = l.pages.len() as i32;
        let to = (self.page as i32 + d * self.span as i32).clamp(0, (n - 1).max(0)) as usize / self.span * self.span;
        if to == self.page {
            return;
        }
        let pos = l.at[to];
        let last = to + self.span >= l.pages.len();
        self.goto_pos(pos, true);
        if last {
            if let Some(b) = self.book_mut() {
                (b.done, b.want) = (true, false);
            }
        } else if d > 0 {
            if let Some(b) = self.book_mut() {
                b.done = false;
            }
        }
        (self.sel, self.panel) = (None, Panel::None);
    }

    fn toggle_mark(&mut self) {
        let Some(l) = &self.lay else { return };
        let (a, b) = (l.at[self.page], l.at.get(self.page + self.span).copied().unwrap_or(u32::MAX));
        if let Some(bk) = self.book_mut() {
            match bk.marks.iter().position(|&m| m >= a && m < b) {
                Some(i) => _ = bk.marks.remove(i),
                None => _ = bk.toggle_mark(a),
            }
        }
    }

    fn marked(&self) -> bool {
        let (Some(l), Some((_, b))) = (&self.lay, self.cur()) else { return false };
        let (a, e) = (l.at[self.page.min(l.at.len() - 1)], l.at.get(self.page + self.span).copied().unwrap_or(u32::MAX));
        b.marks.iter().any(|&m| m >= a && m < e)
    }

    fn set_size(&mut self, d: i32) {
        let p = &mut self.doc.prefs;
        p.size = (p.size as i32 + d).clamp(0, lib::SIZES.len() as i32 - 1) as u8;
        self.dirty = true;
    }

    /// Posizione del carattere sotto il punto (per selezionare e sottolineare).
    fn pos_at(&self, p: &mut Painter, x: i32, y: i32, st: &Style) -> Option<u32> {
        let lay = self.lay.as_ref()?;
        let &(r, li, fi) = self.words.iter().find(|(r, ..)| r.contains(x, y)).or_else(|| self.words.iter().filter(|(r, ..)| y >= r.y && y < r.b()).min_by_key(|(r, ..)| (r.x - x).abs().min((r.r() - x).abs())))?;
        let f = &lay.lines[li].frags[fi];
        let (face, size, wt) = face_of(f.st, st.face, lay.lines[li].size, if lay.lines[li].bold { Weight::Bold } else { st.wt });
        let mut k = 0;
        let mut acc = String::new();
        for ch in f.text.chars() {
            acc.push(ch);
            if r.x + p.text_w_ex(size, &acc, face, wt) > x + 2 {
                break;
            }
            k += 1;
        }
        Some(f.at + k.min(f.text.chars().count()) as u32)
    }

    // ------------------------------------------------------------ libreria

    fn draw_sidebar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, sb: i32) {
        let th = *cx.th;
        let mut y = r.y + 6;
        let rh = th.row_h;
        let n = self.sections();
        for s in 0..n {
            if let Some(h) = [(1, "Cataloghi"), (S_ALL, "Libreria"), (SECTIONS.len(), "Raccolte")].iter().find(|h| h.0 == s) {
                y += 8;
                ui::sidebar_header(p, r.x + 14, y, h.1, &th);
                y += th.fs_small + 8;
            }
            let ir = Rect::new(r.x + 8, y, sb - 16, rh);
            let (sym, name) = SECTIONS.get(s).map_or((Sym::Folder, self.section_name(s)), |x| (x.0, x.1.into()));
            if ir.contains(self.mouse.0, self.mouse.1) && self.sec != s {
                p.rrect(ir, 6, th.hover);
            }
            ui::sidebar_item(p, cx.icons, ir, sym, &name, self.sec == s && self.info.is_none(), &th);
            if s > 0 {
                let c = if s == S_COMICS { self.series_list().len() } else { self.shelf_of(s).len() };
                if c > 0 {
                    let t = format!("{c}");
                    let tw = p.text_w(th.fs_small, &t);
                    p.text(ir.r() - tw - 8, ir.y + (ir.h - th.fs_small * 5 / 4) / 2, th.fs_small, &t, th.text3);
                }
            }
            self.hits.push((ir, Hit::Section(s)));
            y += rh;
        }
        if n == SECTIONS.len() {
            y += 8;
            ui::sidebar_header(p, r.x + 14, y, "Raccolte", &th);
            y += th.fs_small + 8;
        }
        let ir = Rect::new(r.x + 8, y, sb - 16, rh);
        match &self.coll_name {
            Some(f) => f.draw(p, ir.inset_xy(4, 3), true, &th),
            None => {
                let k = th.fs + 2;
                draw_sym(p, cx.icons, Sym::Plus, Rect::new(ir.x + 8, ir.y + (ir.h - k) / 2, k, k), th.text3);
                p.text(ir.x + 14 + k, ir.y + (ir.h - th.fs * 5 / 4) / 2, th.fs, "Nuova raccolta", th.text3);
                self.hits.push((ir, Hit::NewColl));
            }
        }
    }

    /// Una copertina nel riquadro `c` (allineata in basso), con ombra e sollevamento al passaggio.
    fn draw_book(&mut self, p: &mut Painter, i: usize, c: Rect, lift: bool) -> Rect {
        let it = &self.items[i];
        let (path, doc, comic) = (it.path.clone(), it.doc.clone(), it.comic.clone());
        let b = self.doc.get(&path);
        let (title, author) = b.map_or_else(|| (String::from(lib::stem(&path)), String::new()), |b| (b.title.clone(), b.author.clone()));
        // proporzioni: copertina vera (la prima pagina dei fumetti), A4 per i PDF, 2:3 gli altri
        let first = comic.as_ref().and_then(|c| c.pages.first()).and_then(|p| lib::comics::dims(p)).map(|(w, h)| (w as i32, (h as i32).min(w as i32 * 2)));
        let cover = first.or_else(|| doc.as_ref().and_then(|d| d.cover.map(|k| (d.images[k as usize].w as i32, d.images[k as usize].h as i32))));
        let (aw, ah) = if let Some(a) = cover { a } else if lib::is_pdf(&path) { (210, 297) } else { (2, 3) };
        let (mut w, mut h) = (c.w, c.w * ah / aw.max(1));
        if h > c.h {
            (w, h) = (c.h * aw / ah.max(1), c.h);
        }
        let hot = lift && Rect::new(c.x + (c.w - w) / 2, c.b() - h, w, h).contains(self.mouse.0, self.mouse.1);
        let r = Rect::new(c.x + (c.w - w) / 2, c.b() - h - if hot { 3 } else { 0 }, w, h);
        p.shadow(r, 3, if hot { 18 } else { 10 }, if hot { 8 } else { 4 }, rgba(0, if hot { 90 } else { 60 }));
        let old = p.opacity;
        if it.err.is_some() {
            p.opacity = 120;
        }
        match (cover, &doc) {
            (Some(_), _) if comic.is_some() => self.draw_page_cover(p, &path, r),
            (Some(_), Some(d)) => {
                let k = (path.clone(), u32::MAX, r.w, r.h);
                if !self.bmps.contains_key(&k) {
                    let d2 = p.dev(r);
                    let bm = to_bitmap(&d.images[d.cover.unwrap() as usize], d2.w, d2.h);
                    self.bmps.insert(k.clone(), bm);
                }
                p.image(&self.bmps[&k], r, 3);
                p.fill(Rect::new(r.x, r.y, (r.w / 28).max(2), r.h), rgba(0, 40));
            }
            _ if lib::is_pdf(&path) => draw_pdf_cover(p, r, doc.as_deref(), &title),
            _ => draw_cover(p, r, &title, &author, lib::is_manual(&path)),
        }
        p.opacity = old;
        r
    }

    /// Didascalia sotto la copertina: titolo, autore, avanzamento.
    fn caption(&mut self, cx: &mut Ctx, p: &mut Painter, i: usize, x: i32, y: i32, w: i32) {
        let th = *cx.th;
        let path = self.items[i].path.clone();
        let b = self.doc.get(&path).cloned().unwrap_or_default();
        let title = if b.title.is_empty() { lib::stem(&path).into() } else { b.title.clone() };
        p.text_fit(x, y, th.fs, &title, th.text, w, Weight::Medium);
        let y2 = y + th.fs * 5 / 4 + 1;
        if self.items[i].err.is_some() {
            p.text_fit(x, y2, th.fs_small, "Non si legge", th.red, w, Weight::Regular);
            return;
        }
        p.text_fit(x, y2, th.fs_small, byline(&b), th.text2, w, Weight::Regular);
        let y3 = y2 + th.fs_small * 5 / 4 + 3;
        if b.done {
            draw_sym(p, cx.icons, Sym::Done, Rect::new(x, y3, th.fs_small + 1, th.fs_small + 1), th.green);
            p.text(x + th.fs_small + 5, y3, th.fs_small, "Finito", th.text2);
        } else if b.opened == 0 {
            // un punto, non una pillola: dieci pillole uguali sono rumore
            p.circle(x + 4, y3 + th.fs_small * 5 / 8, 4, th.accent);
            p.text(x + 12, y3, th.fs_small, "Nuovo", th.text2);
        } else {
            let pc = b.progress();
            let bar = Rect::new(x, y3 + th.fs_small / 2 - 1, (w - p.text_w(th.fs_small, "100%") - 8).min(60), 3);
            p.rrect(bar, 1, th.sel_soft);
            p.rrect(Rect::new(bar.x, bar.y, (bar.w * pc as i32 / 100).max(3), 3), 1, th.accent);
            p.text(bar.r() + 6, y3, th.fs_small, &format!("{pc}%"), th.text2);
        }
    }

    fn draw_grid(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, books: &[usize]) -> i32 {
        let th = *cx.th;
        let compact = area.w < 520;
        let cw = if compact { 84 } else { 132 };
        let gap = if compact { 16 } else { 30 };
        let cols = ((area.w - 2 * gap + gap) / (cw + gap)).max(1);
        let cw = (area.w - 2 * gap - (cols - 1) * gap) / cols;
        let ch = cw * 3 / 2;
        let cap = th.fs * 5 / 4 + th.fs_small * 5 / 2 + 14;
        let mut y = area.y;
        for (k, &i) in books.iter().enumerate() {
            let (col, row) = (k as i32 % cols, k as i32 / cols);
            let c = Rect::new(area.x + gap + col * (cw + gap), y + row * (ch + cap + gap), cw, ch);
            if c.b() + cap < area.y - 400 || c.y > area.b() + 400 {
                continue;
            }
            let r = self.draw_book(p, i, c, true);
            self.caption(cx, p, i, r.x, c.b() + 8, cw);
            self.hits.push((Rect::new(c.x, c.y, cw, ch + cap), Hit::Book(i)));
            if self.info.as_deref() == Some(&self.items[i].path) {
                p.stroke(r.inset(-4), 6, 3, th.accent);
            }
        }
        let rows = (books.len() as i32 + cols - 1) / cols;
        y += rows * (ch + cap + gap);
        y - area.y
    }

    fn draw_list(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, books: &[usize]) -> i32 {
        let th = *cx.th;
        let rh = th.row_h * 2 + 8;
        let x0 = area.x + 16;
        let wide = area.w > 640;
        let cols = [x0 + rh, area.x + area.w * 46 / 100, area.x + area.w * 68 / 100, area.r() - 70];
        p.text(cols[0], area.y, th.fs_small, "Titolo", th.text2);
        if wide {
            p.text(cols[1], area.y, th.fs_small, "Autore", th.text2);
            p.text(cols[2], area.y, th.fs_small, "Tipo", th.text2);
        }
        p.text(cols[3], area.y, th.fs_small, "Letto", th.text2);
        let mut y = area.y + th.fs_small * 2;
        p.fill(Rect::new(x0, y - 4, area.w - 32, 1), th.sep);
        for (k, &i) in books.iter().enumerate() {
            let row = Rect::new(x0 - 8, y, area.w - 16, rh);
            if k % 2 == 1 {
                p.rrect(row, 6, if th.dark { rgba(0xFFFFFF, 8) } else { rgba(0, 7) });
            }
            if row.contains(self.mouse.0, self.mouse.1) {
                p.rrect(row, 6, th.hover);
            }
            self.draw_book(p, i, Rect::new(x0, y + 4, rh * 2 / 3, rh - 8), false);
            let path = self.items[i].path.clone();
            let b = self.doc.get(&path).cloned().unwrap_or_default();
            let ty = y + (rh - th.fs * 5 / 4) / 2;
            p.text_fit(cols[0], ty, th.fs, &b.title, th.text, if wide { cols[1] - cols[0] - 12 } else { cols[3] - cols[0] - 12 }, Weight::Medium);
            if wide {
                p.text_fit(cols[1], ty, th.fs, byline(&b), th.text2, cols[2] - cols[1] - 12, Weight::Regular);
                p.text(cols[2], ty, th.fs, kind_of(&path, self.items[i].comic.is_some()), th.text2);
            }
            let pr = if b.done { "Finito".into() } else if b.opened == 0 { "Nuovo".into() } else { format!("{}%", b.progress()) };
            p.text(cols[3], ty, th.fs, &pr, if b.opened == 0 && !b.done { th.accent } else { th.text2 });
            self.hits.push((row, Hit::Book(i)));
            y += rh;
        }
        y - area.y
    }

    /// Stato vuoto: simbolo grande, titolo e spiegazione.
    fn empty(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, sym: Sym, title: &str, sub: &str) {
        let th = *cx.th;
        let k = (r.h / 5).clamp(28, 64);
        let y = r.y + (r.h - k - th.fs_title * 3 - th.fs * 2) / 2;
        draw_sym(p, cx.icons, sym, Rect::new(r.cx() - k / 2, y, k, k), th.text3);
        p.text_center(Rect::new(r.x, y + k + 14, r.w, th.fs_title * 3 / 2), th.fs_title, title, th.text, Weight::Bold);
        p.text_center(Rect::new(r.x + 20, y + k + 18 + th.fs_title * 3 / 2, r.w - 40, th.fs * 3 / 2), th.fs, sub, th.text2, Weight::Regular);
    }

    /// Riga dei filtri (Tutti, Da iniziare, In corso, Finiti) e dell'ordine. Ritorna l'altezza.
    fn draw_filters(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) -> i32 {
        let th = *cx.th;
        let pad = if self.narrow { 12 } else { 30 };
        let fw = (r.w - 2 * pad - 150).clamp(200, 420);
        let fr = Rect::new(r.x + pad, r.y, fw, th.row_h);
        let names = if self.narrow { ["Tutti", "Nuovi", "In corso", "Finiti"] } else { lib::FILTERS };
        ui::segmented_text(p, fr, &names, self.filter as usize, &th);
        for i in 0..4 {
            self.hits.push((ui::seg_rect(fr, 4, i), Hit::Filter(i as u8)));
        }
        let t = if self.narrow { String::from(lib::SORTS[self.sort as usize]) } else { format!("Ordina: {}", lib::SORTS[self.sort as usize]) };
        let tw = p.text_w(th.fs, &t);
        let sr = Rect::new(r.r() - pad - tw - 22, r.y, tw + 22, th.row_h);
        if sr.x > fr.r() + 8 {
            if sr.contains(self.mouse.0, self.mouse.1) || self.sort_menu.is_some() {
                p.rrect(sr, 6, th.hover);
            }
            p.text(sr.x + 4, sr.y + (sr.h - th.fs * 5 / 4) / 2, th.fs, &t, th.text);
            draw_sym(p, cx.icons, Sym::ChevronDown, Rect::new(sr.r() - 15, sr.y + (sr.h - 10) / 2, 10, 10), th.text2);
            self.hits.push((sr, Hit::SortMenu));
            if self.sort_menu.is_some() {
                self.sort_menu = Some(sr);
            }
        }
        r.h
    }

    /// Menu dell'ordine, sotto il suo pulsante.
    fn draw_sort_menu(&mut self, cx: &mut Ctx, p: &mut Painter) {
        let Some(a) = self.sort_menu else { return };
        let th = *cx.th;
        let w = 190;
        let m = Rect::new(a.r() - w, a.b() + 4, w, lib::SORTS.len() as i32 * th.row_h + 12);
        popover(p, m, &th);
        for (i, s) in lib::SORTS.iter().enumerate() {
            let row = Rect::new(m.x + 6, m.y + 6 + i as i32 * th.row_h, m.w - 12, th.row_h);
            if row.contains(self.mouse.0, self.mouse.1) {
                p.rrect(row, 6, th.hover);
            }
            if self.sort as usize == i {
                draw_sym(p, cx.icons, Sym::Check, Rect::new(row.x + 8, row.y + (row.h - 12) / 2, 12, 12), th.accent);
            }
            p.text(row.x + 28, row.y + (row.h - th.fs * 5 / 4) / 2, th.fs, s, th.text);
            self.hits.push((row, Hit::Sort(i as u8)));
        }
    }

    fn draw_home(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect) -> i32 {
        let th = *cx.th;
        let compact = area.w < 520;
        let pad = if compact { 14 } else { 30 };
        let mut y = area.y;
        let big = th.fs_title * 3 / 2;
        // Continua a leggere: schede larghe con copertina, titolo, avanzamento e tempo
        let mut recent: Vec<usize> = (0..self.items.len()).filter(|&i| self.doc.get(&self.items[i].path).is_some_and(|b| b.opened > 0 && !b.done) && (self.items[i].doc.is_some() || self.items[i].comic.is_some())).collect();
        recent.sort_by_key(|&i| core::cmp::Reverse(self.doc.get(&self.items[i].path).map_or(0, |b| b.opened)));
        p.text_ex(area.x + pad, y, big, "Continua a leggere", th.text, Face::Ui, Weight::Bold);
        y += big * 3 / 2;
        if recent.is_empty() {
            let r = Rect::new(area.x + pad, y, area.w - 2 * pad, if compact { 60 } else { 96 });
            ui::group(p, r, &th);
            let k = r.h / 2;
            draw_sym(p, cx.icons, Sym::Book, Rect::new(r.x + 18, r.y + (r.h - k) / 2, k, k), th.accent);
            p.text_ex(r.x + 30 + k, r.y + r.h / 2 - th.fs * 3 / 2, th.fs_title, "Inizia un libro", th.text, Face::Ui, Weight::Bold);
            p.text_fit(r.x + 30 + k, r.y + r.h / 2 + 2, th.fs, "Scegli dalla libreria qui sotto: Biblioteca ricorda la pagina, i segnalibri e le note.", th.text2, r.w - k - 44, Weight::Regular);
            y = r.b() + big;
        } else {
            let cw = if compact { area.w - 2 * pad } else { ((area.w - 2 * pad - 20) / 2).min(460) };
            let chh = if compact { 92 } else { 150 };
            let per = ((area.w - 2 * pad + 20) / (cw + 20)).max(1) as usize;
            for (k, &i) in recent.iter().take(per * if compact { 1 } else { 2 }).enumerate() {
                let r = Rect::new(area.x + pad + (k % per) as i32 * (cw + 20), y + (k / per) as i32 * (chh + 16), cw, chh);
                let hot = r.contains(self.mouse.0, self.mouse.1);
                p.shadow(r, 12, if hot { 18 } else { 10 }, 3, rgba(0, if th.dark { 120 } else { 30 }));
                p.rrect(r, 12, if th.dark { rgb(0x2A2A2D) } else { rgb(0xFFFFFF) });
                let cov = Rect::new(r.x + 14, r.y + 12, (chh - 24) * 2 / 3, chh - 24);
                self.draw_book(p, i, cov, false);
                let tx = cov.r() + 16;
                let tw = r.r() - tx - 14;
                let Some(b) = self.doc.get(&self.items[i].path).cloned() else { continue };
                // fumetti: la serie al posto dell'autore, le pagine al posto dei minuti
                let (chap, left) = match (&self.items[i].doc, &self.items[i].comic) {
                    (Some(doc), _) => (doc.chapter(b.pos).map(|c| doc.toc[c].title.clone()).unwrap_or_default(), doc.minutes(b.pos, doc.len())),
                    (_, Some(c)) => (format!("Pagina {} di {}", b.pos + 1, c.pages.len()), u32::MAX),
                    _ => continue,
                };
                let who = match &self.items[i].comic {
                    Some(c) if !c.series.is_empty() => c.series.clone(),
                    _ => String::from(byline(&b)),
                };
                let mut ty = r.y + 16;
                p.text_fit(tx, ty, th.fs_title, &b.title, th.text, tw, Weight::Bold);
                ty += th.fs_title * 5 / 4 + 2;
                p.text_fit(tx, ty, th.fs, &who, th.text2, tw, Weight::Regular);
                if !compact && !chap.is_empty() {
                    ty += th.fs * 5 / 4 + 10;
                    p.text_fit(tx, ty, th.fs_small, &chap, th.text3, tw, Weight::Regular);
                }
                let by = r.b() - 18 - th.fs_small;
                let pc = b.progress() as i32;
                let bar = Rect::new(tx, by - 8, tw, 4);
                p.rrect(bar, 2, th.sel_soft);
                p.rrect(Rect::new(bar.x, bar.y, (bar.w * pc / 100).max(4), 4), 2, th.accent);
                p.text(tx, by, th.fs_small, &format!("{pc}%"), th.text2);
                let lt = match left {
                    u32::MAX => match b.len.saturating_sub(b.pos + 1) {
                        0 => "Ultima pagina".into(),
                        1 => "1 pagina rimasta".into(),
                        n => format!("{n} pagine rimaste"),
                    },
                    0 => "Quasi finito".into(),
                    60.. => format!("{} h {} min rimasti", left / 60, left % 60),
                    _ => format!("{left} min rimasti"),
                };
                let lw = p.text_w(th.fs_small, &lt);
                p.text(r.r() - 14 - lw, by, th.fs_small, &lt, th.text2);
                self.hits.push((r, Hit::Book(i)));
            }
            let rows = recent.len().min(per * if compact { 1 } else { 2 }).div_ceil(per) as i32;
            y += rows * (chh + 16) + big;
        }
        // scaffali: Da leggere, Manuali, Dalla tua libreria
        for (sec, title) in [(S_WANT, "Da leggere"), (S_COMICS, "Fumetti e Manga"), (S_MANUALS, "Manuali di HaikuOS"), (S_ALL, "Dalla tua libreria")] {
            let mut books = self.shelf_of(sec);
            if sec == S_ALL {
                books.retain(|&i| !matches!(lib::catalog(&self.items[i].path), 2 | 4) && self.doc.get(&self.items[i].path).is_none_or(|b| b.opened == 0));
            }
            if sec == S_COMICS {
                // una copertina per serie, il primo capitolo da leggere
                books = self.series_list().iter().map(|s| s.next).collect();
            }
            if books.is_empty() && sec != S_WANT {
                continue;
            }
            p.text_ex(area.x + pad, y, th.fs_title * 5 / 4, title, th.text, Face::Ui, Weight::Bold);
            if !books.is_empty() {
                let t = "Vedi tutti";
                let tw = p.text_w(th.fs, t);
                let lr = Rect::new(area.r() - pad - tw - th.fs, y, tw + th.fs, th.fs_title * 3 / 2);
                p.text(lr.x, y + 2, th.fs, t, th.accent);
                draw_sym(p, cx.icons, Sym::Chevron, Rect::new(lr.r() - th.fs + 2, y + 3, th.fs - 2, th.fs - 2), th.accent);
                self.hits.push((lr, Hit::SeeAll(sec)));
            }
            y += th.fs_title * 2;
            if books.is_empty() {
                let r = Rect::new(area.x + pad, y, area.w - 2 * pad, 70);
                ui::group(p, r, &th);
                draw_sym(p, cx.icons, Sym::Glasses, Rect::new(r.x + 18, r.y + 19, 32, 32), th.text3);
                p.text_fit(r.x + 66, r.y + 18, th.fs, "Nessun libro da leggere", th.text, r.w - 80, Weight::Medium);
                p.text_fit(r.x + 66, r.y + 20 + th.fs * 5 / 4, th.fs_small, "Clic destro su un libro e «Da leggere» per ritrovarlo qui.", th.text2, r.w - 80, Weight::Regular);
                y = r.b() + big;
                continue;
            }
            let cw = if compact { 70 } else { 112 };
            let gap = if compact { 14 } else { 26 };
            let ch = cw * 3 / 2;
            let n = ((area.w - 2 * pad + gap) / (cw + gap)).max(1) as usize;
            for (k, &i) in books.iter().take(n).enumerate() {
                let c = Rect::new(area.x + pad + k as i32 * (cw + gap), y, cw, ch);
                self.draw_book(p, i, c, true);
                self.caption(cx, p, i, c.x, c.b() + 8, cw);
                self.hits.push((Rect::new(c.x, c.y, cw, ch + 40), Hit::Book(i)));
            }
            y += ch + th.fs * 5 / 4 + th.fs_small * 5 / 2 + 20 + big;
        }
        y - area.y
    }

    /// Pannello Informazioni a destra (scorre dentro).
    fn draw_info(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let Some(i) = self.info.as_ref().and_then(|p| self.item(p)) else { return };
        let path = self.items[i].path.clone();
        let b = self.doc.get(&path).cloned().unwrap_or_default();
        let doc = self.items[i].doc.clone();
        p.fill(r, if th.dark { rgb(0x232325) } else { rgb(0xFAFAFB) });
        p.fill(Rect::new(r.x, r.y, 1, r.h), th.sep);
        let pad = 20;
        let x = r.x + pad;
        let w = r.w - 2 * pad;
        let cb = Rect::new(r.r() - 30, r.y + 10, 20, 20);
        draw_sym(p, cx.icons, Sym::Close, cb.inset(4), th.text2);
        self.hits.push((cb, Hit::InfoClose));
        let cov_h = (r.h * 32 / 100).clamp(90, 240);
        let c = Rect::new(r.x + (r.w - cov_h * 2 / 3) / 2, r.y + 26, cov_h * 2 / 3, cov_h);
        self.draw_book(p, i, c, false);
        let mut y = c.b() + 18;
        let title = if b.title.is_empty() { lib::stem(&path).into() } else { b.title.clone() };
        for l in wrap(p, &[Span { text: title, st: 0, link: String::new() }], 0, th.fs_title * 6 / 5, Face::Ui, Weight::Bold, w, false, true, false).iter().take(3) {
            for f in l {
                p.text_ex(x + f.x, y, th.fs_title * 6 / 5, &f.text, th.text, Face::Ui, Weight::Bold);
            }
            y += th.fs_title * 3 / 2;
        }
        p.text_center(Rect::new(x, y, w, th.fs * 3 / 2), th.fs, byline(&b), th.text2, Weight::Regular);
        y += th.fs * 2 + 6;
        if let Some(e) = &self.items[i].err {
            p.text_center(Rect::new(x, y, w, th.fs * 3 / 2), th.fs, e, th.red, Weight::Regular);
            y += th.fs * 2;
        } else {
            let btn = Rect::new(x + w / 2 - 70, y, 140, th.row_h + 4);
            ui::button(p, btn, if b.opened > 0 && !b.done { "Continua" } else { "Leggi" }, true, &th);
            self.hits.push((btn, Hit::InfoRead));
            y = btn.b() + 18;
        }
        p.fill(Rect::new(x, y, w, 1), th.sep);
        y += 12;
        let kind = kind_of(&path, self.items[i].comic.is_some());
        let mut rows: Vec<(&str, String)> = vec![("Formato", kind.into())];
        if let Some(c) = &self.items[i].comic {
            if !c.series.is_empty() {
                rows.push(("Serie", c.series.clone()));
            }
            rows.push(("Pagine", format!("{}", c.pages.len())));
            rows.push(("Avanzamento", if b.done { "Letto".into() } else if b.opened == 0 { "Non ancora aperto".into() } else { format!("Pagina {} di {}", b.pos + 1, c.pages.len()) }));
            if !c.genres.is_empty() {
                rows.push(("Generi", c.genres.join(", ")));
            }
        }
        if let Some(d) = &doc {
            let words = d.words(0, d.len());
            rows.push(("Lunghezza", format!("{} parole · circa {} min", words, d.minutes(0, d.len()))));
            rows.push(("Capitoli", format!("{}", d.toc.len())));
            rows.push(("Avanzamento", if b.done { "Finito".into() } else if b.opened == 0 { "Non ancora aperto".into() } else { format!("{}%", b.progress()) }));
            rows.push(("Segnalibri e note", format!("{} · {}", b.marks.len(), b.notes.len())));
        }
        if self.items[i].id.is_some() {
            rows.push(("Posizione", path.clone()));
        }
        for (k, v) in rows {
            p.text(x, y, th.fs_small, k, th.text2);
            p.text_fit(x + w * 42 / 100, y, th.fs_small, &v, th.text, w * 58 / 100, Weight::Regular);
            y += th.fs_small * 5 / 4 + 8;
        }
        y += 6;
        p.fill(Rect::new(x, y, w, 1), th.sep);
        y += 12;
        for (k, (name, on)) in [("Da leggere", b.want), ("Finito", b.done)].into_iter().enumerate() {
            p.text(x, y + 2, th.fs, name, th.text);
            let t = Rect::new(x + w - 36, y, 36, 22);
            ui::toggle(p, t, on, &th);
            self.hits.push((Rect::new(x, y, w, 22), Hit::InfoToggle(k as u8)));
            y += 30;
        }
        if !self.doc.colls.is_empty() {
            y += 6;
            p.text_m(x, y, th.fs_small, "Raccolte", th.text2);
            y += th.fs_small + 10;
            for (k, c) in self.doc.colls.clone().iter().enumerate() {
                let on = b.colls.contains(c);
                let cr = Rect::new(x, y, w, 22);
                ui::checkbox(p, cx.icons, cr, on, &th);
                p.text_fit(x + 24, y + 3, th.fs, c, th.text, w - 24, Weight::Regular);
                self.hits.push((cr, Hit::InfoColl(k)));
                y += 26;
            }
        }
        if self.items[i].id.is_some() && y + 40 < r.b() {
            let br = Rect::new(x, r.b() - 46, w, th.row_h + 4);
            ui::button(p, br, "Mostra nella cartella", false, &th);
            self.hits.push((br, Hit::InfoShow));
        }
    }

    fn draw_library(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.narrow = r.w < 520;
        let sb = if self.narrow { 0 } else { self.sidebar() };
        if sb > 0 {
            self.draw_sidebar(cx, p, r, sb);
        }
        let iw = if self.info.is_some() && !self.narrow { (300 * self.info_t as i32 / 100).min(r.w / 2) } else { 0 };
        let body = Rect::new(r.x + sb + 1, r.y, r.w - sb - 1 - iw, r.h);
        p.fill(body, th.window);
        let old = p.clip_to(body);
        let mut top = body.y + if self.narrow { 10 } else { 18 } - self.scroll;
        let books = if self.sec == 0 { Vec::new() } else { self.shelf_of(self.sec) };
        // ordine e filtro in cima alle viste dei cataloghi (i fumetti hanno la loro barra)
        let bar = self.sec != 0 && self.sec != S_COMICS || !self.query.text.is_empty();
        if bar {
            top += self.draw_filters(cx, p, Rect::new(body.x, top, body.w, th.row_h + 16));
        }
        let h = if self.sec == 0 && self.query.text.is_empty() {
            self.draw_home(cx, p, Rect::new(body.x, top, body.w, body.h))
        } else if self.sec == S_COMICS && self.query.text.is_empty() {
            self.draw_comics(cx, p, Rect::new(body.x, top, body.w, body.h))
        } else if books.is_empty() {
            let (sym, t, s) = match (self.query.text.is_empty(), self.filter, self.sec) {
                (false, ..) => (Sym::Search, format!("Nessun risultato per «{}»", self.query.text), "Prova con un'altra parola del titolo o dell'autore.".into()),
                (_, 1..=3, _) => (Sym::Filters, format!("Niente in «{}»", lib::FILTERS[self.filter as usize]), String::from("Scegli «Tutti» per vedere l'intero catalogo.")),
                (_, _, S_WANT) => (Sym::Glasses, "Niente da leggere".into(), String::from("Clic destro su un libro e «Da leggere» per metterlo qui.")),
                (_, _, S_DONE) => (Sym::Done, "Nessun libro finito".into(), String::from("I libri letti fino in fondo arrivano qui da soli.")),
                (_, _, S_DOCS) => (Sym::Doc, "Nessun documento".into(), String::from("PDF, Word, OpenDocument e testi della cartella Inizio arrivano qui.")),
                (_, _, S_MAGS) => (Sym::Magazine, "Nessuna rivista".into(), String::from("Metti i PDF delle riviste in una cartella «Riviste».")),
                _ => (Sym::Books, "Raccolta vuota".into(), String::from("Aggiungi libri dal pannello Informazioni o dal clic destro.")),
            };
            self.empty(cx, p, Rect::new(body.x, top, body.w, body.b() - top), sym, &t, &s);
            0
        } else if self.sec == S_MAGS && self.is_grid() {
            self.draw_magazines(cx, p, Rect::new(body.x, top, body.w, body.h), &books)
        } else if self.is_grid() {
            self.draw_grid(cx, p, Rect::new(body.x, top, body.w, body.h), &books)
        } else {
            self.draw_list(cx, p, Rect::new(body.x, top, body.w, body.h), &books)
        } + if bar { th.row_h + 16 } else { 0 };
        self.content_h = h + 30;
        ui::scrollbar(p, body, self.content_h, body.h, self.scroll, &th);
        self.draw_sort_menu(cx, p);
        p.restore(old);
        if iw > 0 {
            let ir = Rect::new(body.r(), r.y, r.r() - body.r(), r.h);
            let old = p.clip_to(ir);
            self.draw_info(cx, p, Rect::new(ir.x, ir.y, 300.min(r.w / 2), ir.h));
            p.restore(old);
        } else if self.info.is_some() && self.narrow {
            // finestra stretta: Informazioni a tutta finestra
            self.draw_info(cx, p, r);
        }
    }

    // ------------------------------------------------------------ lettura

    /// Disegna le pagine `pg..pg+span` nell'area `a`.
    #[allow(clippy::too_many_arguments)]
    fn draw_pages(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, pg: usize, lk: &Look, st: &Style, doc: &Doc, live: bool) {
        let th = *cx.th;
        let lay = self.lay.take().unwrap();
        let book = self.open.as_ref().and_then(|o| self.doc.get(o)).cloned().unwrap_or_default();
        p.fill(a, lk.bg);
        let s = st.size;
        let (mt, mb) = margins(s, a.h);
        let compact = mb < s * 3;
        let colw = lay.key.2;
        let ph = lay.key.3;
        let gutter = (a.w / self.span as i32 - colw) / 2;
        for k in 0..self.span {
            let n = pg + k;
            let px = a.x + k as i32 * a.w / self.span as i32 + gutter;
            let top = a.y + mt;
            if self.span == 2 && k == 1 {
                // piega tra le due pagine
                let gx = a.x + a.w / 2;
                for i in 0..18 {
                    p.fill(Rect::new(gx - 18 + i, a.y, 1, a.h), rgba(0, (i as u32 * i as u32 / 12) as u8));
                    p.fill(Rect::new(gx + i, a.y, 1, a.h), rgba(0, ((18 - i) as u32 * (18 - i) as u32 / 18) as u8));
                }
            }
            if n >= lay.pages.len() {
                continue;
            }
            // testatina: titolo del libro a sinistra, capitolo a destra
            let head = if k == 0 && self.span == 2 || lay.pages.len() == 1 { book.title.clone() } else { doc.chapter(lay.at[n]).map(|c| doc.toc[c].title.clone()).unwrap_or(book.title.clone()) };
            if n > 0 {
                p.text_center(Rect::new(px, a.y + if compact { s / 4 } else { s }, colw, s * 3 / 2), (s * 72 / 100).max(8), &head.to_uppercase(), lk.fg2, Weight::Medium);
            }
            // sugli schermi bassi il numero di pagina sta solo nella barra in basso
            if !compact {
                p.text_center(Rect::new(px, a.b() - mb + s / 2, colw, s * 3 / 2), (s * 75 / 100).max(8), &format!("{}", n + 1), lk.fg2, Weight::Regular);
            }
            let range = lay.range(n);
            for li in range {
                let l = &lay.lines[li];
                let y = top + l.y;
                if y > top + ph + s {
                    break;
                }
                let lx = px + l.x;
                match l.deco {
                    Deco::Quote => p.fill(Rect::new(px + s / 3, y, 3, l.h), fade(lk.fg2, 120)),
                    Deco::Code => p.fill(Rect::new(px, y, colw, l.h), mix(lk.bg, lk.fg, 14)),
                    Deco::Rule => {
                        for d in -1..=1 {
                            p.circle(px + colw / 2 + d * s, y + l.h / 2, 2, lk.fg2);
                        }
                    }
                    Deco::Title => p.fill(Rect::new(px + colw / 2 - s, y + s * 3 / 4, 2 * s, 1), lk.fg2),
                    Deco::Image(i, w, h) => {
                        let ir = Rect::new(px + (colw - w) / 2, y, w, h);
                        let key = (self.open.clone().unwrap_or_default(), i, w, h);
                        if !self.bmps.contains_key(&key) {
                            if self.bmps.len() > 48 {
                                self.bmps.clear();
                            }
                            let dv = p.dev(ir);
                            if let Some(im) = doc.images.get(i as usize) {
                                self.bmps.insert(key.clone(), to_bitmap(im, dv.w, dv.h));
                            }
                        }
                        if let Some(b) = self.bmps.get(&key) {
                            p.image(b, ir, 4);
                        }
                    }
                    Deco::Row(head, last, n) => {
                        if head {
                            p.fill(Rect::new(px, y, colw, l.h), mix(lk.bg, lk.fg, 10));
                        }
                        if last {
                            p.fill(Rect::new(px, y + l.h - 1, colw, 1), fade(lk.fg2, if head { 160 } else { 70 }));
                        }
                        for c in 1..n as i32 {
                            p.fill(Rect::new(px + colw * c / n as i32, y, 1, l.h), fade(lk.fg2, 40));
                        }
                    }
                    Deco::None => {}
                }
                if !l.bullet.is_empty() {
                    let bw = p.text_w_ex(l.size, &l.bullet, st.face, st.wt);
                    p.text_ex(lx - bw - s / 2, y + (l.h - l.size * 5 / 4) / 2, l.size, &l.bullet, lk.fg2, st.face, st.wt);
                }
                // sottolineature, ricerca e selezione sotto il testo
                let sel = self.sel.map(|(a, b)| (a.min(b), a.max(b)));
                let mut bands: Vec<(u32, u32, Color)> = book.notes.iter().map(|nt| (nt.from, nt.to, rgba(lib::COLORS[nt.color as usize].0, if luma(lk.bg) > 128 { 105 } else { 120 }))).collect();
                if let Some((a, b)) = self.flash {
                    bands.push((a, b, rgba(0xFFB800, 170)));
                }
                if let Some((a, b)) = sel.filter(|(a, b)| b > a) {
                    bands.push((a, b, fade(th.accent, 110)));
                }
                for (fi, f) in l.frags.iter().enumerate() {
                    let n = f.text.chars().count() as u32;
                    let (face, size, wt) = face_of(f.st, st.face, if l.size > 0 { l.size } else { s }, if l.bold { Weight::Bold } else { st.wt });
                    let fr = Rect::new(lx + f.x, y, f.w, l.h);
                    for &(a0, b0, c) in &bands {
                        if a0 < f.at + n && b0 > f.at {
                            let pre: String = f.text.chars().take(a0.saturating_sub(f.at) as usize).collect();
                            let upto: String = f.text.chars().take((b0 - f.at).min(n) as usize).collect();
                            let x0 = fr.x + if a0 > f.at { p.text_w_ex(size, &pre, face, wt) } else { 0 };
                            // fino alla parola dopo se la banda continua
                            let x1 = if b0 > f.at + n { l.frags.get(fi + 1).map_or(fr.r(), |g| lx + g.x) } else { fr.x + p.text_w_ex(size, &upto, face, wt) };
                            p.fill(Rect::new(x0, y + 1, x1 - x0, l.h - 2), c);
                        }
                    }
                    if live {
                        self.words.push((fr, li, fi));
                    }
                }
                for f in &l.frags {
                    let (face, size, wt) = face_of(f.st, st.face, if l.size > 0 { l.size } else { s }, if l.bold { Weight::Bold } else { st.wt });
                    let base = if l.size > 0 { l.size } else { s };
                    let ty = y + (l.h - l.size.max(s) * 5 / 4) / 2 + if f.st & SUP != 0 { -base / 8 } else if l.size > 0 { (l.size - size) * 3 / 4 } else { 0 };
                    let col = if !f.link.is_empty() { lk.link } else if l.dim { lk.fg2 } else { lk.fg };
                    if f.st & CODE != 0 && l.deco != Deco::Code {
                        p.rrect(Rect::new(lx + f.x - 2, y + 2, f.w + 4, l.h - 4), 4, mix(lk.bg, lk.fg, 18));
                    }
                    if f.st & ITALIC != 0 {
                        ui::text_italic(p, lx + f.x, ty, size, &f.text, col, face, wt);
                    } else {
                        p.text_ex(lx + f.x, ty, size, &f.text, col, face, wt);
                    }
                    if !f.link.is_empty() {
                        p.fill(Rect::new(lx + f.x, ty + size * 115 / 100, f.w, 1), fade(lk.link, 140));
                    }
                }
                // nota: segno nel margine
                if let Some(nt) = book.notes.iter().find(|nt| !nt.text.is_empty() && nt.from >= l.at && l.frags.last().is_some_and(|f| nt.from <= f.at + f.text.chars().count() as u32)) {
                    let nr = Rect::new(px + colw + s / 2, y + (l.h - s) / 2, s, s);
                    p.rrect(nr, 3, rgb(lib::COLORS[nt.color as usize].0));
                    draw_sym(p, cx.icons, Sym::Note, nr.inset(2), rgb(0x1D1D1F));
                }
            }
        }
        // nastro del segnalibro
        let (a0, b0) = (lay.at.get(pg).copied().unwrap_or(0), lay.at.get(pg + self.span).copied().unwrap_or(u32::MAX));
        if book.marks.iter().any(|&m| m >= a0 && m < b0) {
            let rx = a.r() - gutter / 2 - s * 2;
            let rw = (s * 9 / 10).max(10);
            p.path(Rect::new(rx, a.y, rw, rw * 22 / 10), 10.0, &[crate::raster::Seg::M(0.0, 0.0), crate::raster::Seg::L(10.0, 0.0), crate::raster::Seg::L(10.0, 10.0), crate::raster::Seg::L(5.0, 7.5), crate::raster::Seg::L(0.0, 10.0), crate::raster::Seg::Z], rgb(0xE5484D));
        }
        self.lay = Some(lay);
    }

    fn draw_reader(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let Some((doc, _)) = self.cur() else {
            self.close_book();
            return self.draw_library(cx, p, r);
        };
        let pr = self.doc.prefs;
        let lk = look(pr.theme, th.dark);
        self.narrow = r.w < 520;
        let sb = if self.toc && !self.narrow { self.sidebar() } else { 0 };
        let bar_h = if self.narrow { 22 } else { 34 };
        let a = Rect::new(r.x + sb + (sb > 0) as i32, r.y, r.w - sb - (sb > 0) as i32, r.h - bar_h);
        let path = self.open.clone().unwrap();
        // un PDF resta una pagina per volta e senza giustificare: fedele all'originale
        let pdf = lib::is_pdf(&path);
        let mut st = self.style(&th);
        st.justify &= !pdf;
        st.hyph &= !pdf;
        let s = st.size;
        self.span = if !pdf && a.w >= 860 && a.w * 10 > a.h * 13 { 2 } else { 1 };
        let colw = ((a.w / self.span as i32) - s * if self.narrow { 3 } else { 5 }).min(s * 36);
        let ph = a.h - margins(s, a.h).0 - margins(s, a.h).1;
        let key = (path.clone(), self.items[self.item(&path).unwrap()].sig, colw, ph, s, pr.font, pr.spacing, pr.justify as u8 | (pr.hyphen as u8) << 1);
        if self.lay.as_ref().is_none_or(|l| l.key != key) {
            self.lay = Some(layout(p, &doc, &st, colw, ph.max(s * 4), key));
            let pos = self.doc.get(&path).map_or(0, |b| b.pos);
            self.page = self.lay.as_ref().unwrap().page_of(pos) / self.span * self.span;
            self.anim = None;
        }
        self.page_r = a;
        if sb > 0 {
            self.draw_toc(cx, p, Rect::new(r.x, r.y, sb, r.h), &doc, &lk);
        }
        // selezione col trascinamento: i punti diventano caratteri con le parole già disegnate
        if let (Some(a0), Some(b0)) = (self.press, self.drag_to) {
            if let (Some(x), Some(y)) = (self.pos_at(p, a0.0, a0.1, &st), self.pos_at(p, b0.0, b0.1, &st)) {
                self.sel = Some((x, y));
            }
            if !self.dragging {
                (self.press, self.drag_to) = (None, None);
                if self.want_mark && self.sel.is_some_and(|(a, b)| a.abs_diff(b) >= 2) {
                    self.panel = Panel::Mark(None);
                }
                self.want_mark = false;
            }
        }
        self.words.clear();
        let old = p.clip_to(a);
        match self.anim {
            Some((t0, dir, from)) if self.now.wrapping_sub(t0) < TURN_MS => {
                let t = (self.now.wrapping_sub(t0) * 1000 / TURN_MS) as i32;
                let e = 1000 - (1000 - t) * (1000 - t) / 1000; // rallenta alla fine
                if pr.curl {
                    // arricciata: la pagina che se ne va si piega verso il lato opposto
                    let (under, over) = if dir > 0 { (self.page, from) } else { (from, self.page) };
                    let e = if dir > 0 { e } else { 1000 - e };
                    self.draw_pages(cx, p, a, under, &lk, &st, &doc, false);
                    // il bordo destro si ripiega sulla pagina: piega a metà strada tra bordo e
                    // margine; con due pagine si gira solo quella di destra
                    let leaf = if self.span == 2 { Rect::new(a.cx(), a.y, a.r() - a.cx(), a.h) } else { a };
                    let edge = leaf.r() - leaf.w * e / 1000;
                    let fold = (edge + leaf.r()) / 2;
                    let o2 = p.clip_to(Rect::new(a.x, a.y, (edge - a.x).max(0), a.h));
                    self.draw_pages(cx, p, a, over, &lk, &st, &doc, false);
                    p.restore(o2);
                    // ombra sulla pagina che resta sotto, oltre la piega: cala in curva
                    for i in 0..24 {
                        let k = 24 - i;
                        p.fill(Rect::new(fold + i, a.y, 1, a.h), rgba(0, (k * k * 60 / 576) as u8));
                    }
                    // retro della pagina: chiaro al bordo, più scuro verso la piega che curva
                    let w = (fold - edge).max(0);
                    let paper = mix(lk.bg, rgb(0xffffff), 90);
                    for i in 0..w {
                        let k = i * 1000 / w.max(1);
                        p.fill(Rect::new(edge + i, a.y, 1, a.h), mix(paper, rgb(0), (k * k / 1000 * k / 1000 * 50 / 1000) as u32));
                    }
                    for i in 0..10 {
                        p.fill(Rect::new(edge - 1 - i, a.y, 1, a.h), rgba(0, (36 - i * 36 / 10) as u8));
                    }
                } else {
                    let off = a.w * e / 1000 * dir;
                    let (ox, nx) = (-off, a.w * dir - off);
                    p.ox += p.d(ox);
                    self.draw_pages(cx, p, a, from, &lk, &st, &doc, false);
                    p.ox += p.d(nx - ox);
                    self.draw_pages(cx, p, a, self.page, &lk, &st, &doc, false);
                    p.ox -= p.d(nx);
                    // ombra sul bordo della pagina che entra
                    let ex = if dir > 0 { a.x + nx } else { a.x + nx + a.w };
                    for i in 0..16 {
                        p.fill(Rect::new(ex - dir * (i + 1) + (dir < 0) as i32, a.y, 1, a.h), rgba(0, (40 - i * 40 / 16) as u8));
                    }
                }
            }
            _ => {
                self.anim = None;
                self.draw_pages(cx, p, a, self.page, &lk, &st, &doc, true);
            }
        }
        p.restore(old);
        // barra in basso: avanzamento e tempo che resta
        let br = Rect::new(a.x, a.b(), a.w, bar_h);
        p.fill(br, lk.bg);
        let lay = self.lay.as_ref().unwrap();
        let pos = lay.at[self.page.min(lay.at.len() - 1)];
        let pct = if self.page + self.span >= lay.pages.len() { 100 } else { pos as u64 * 100 / doc.len().max(1) as u64 };
        let track = Rect::new(br.x + br.w / 6, br.y + 4, br.w * 2 / 3, 3);
        p.rrect(track, 1, fade(lk.fg2, 60));
        p.rrect(Rect::new(track.x, track.y, (track.w * pct as i32 / 100).max(3), 3), 1, fade(lk.fg2, 200));
        let chap_end = doc.chapter(pos).and_then(|c| doc.toc.get(c + 1)).map_or(doc.len(), |t| doc.at(t.block as usize));
        let left = doc.minutes(pos, chap_end);
        let total = doc.minutes(pos, doc.len());
        let n = lay.pages.len();
        let pages_txt = if self.span == 2 && self.page + 1 < n { format!("{}–{} di {n}", self.page + 1, self.page + 2) } else { format!("{} di {n}", self.page + 1) };
        let (fs, fc) = (th.fs_small.max(11), mix(lk.fg, lk.bg, 150));
        let tl = if self.page + self.span >= lay.pages.len() { "Fine del libro".into() } else if left == 0 { "Ultima pagina del capitolo".into() } else if self.narrow { format!("{left} min nel capitolo") } else { format!("{left} min rimasti nel capitolo · {total} min al termine") };
        let fy = track.b() + (bar_h - 7 - fs * 5 / 4) / 2;
        p.text_fit(track.x, fy, fs, &tl, fc, track.w * 3 / 4, Weight::Regular);
        let pw = p.text_w(fs, &pages_txt);
        p.text(track.r() - pw, fy, fs, &pages_txt, fc);
        // sugli schermi stretti l'indice copre la pagina
        if self.toc && self.narrow {
            p.fill(r, th.window);
            self.hits.push((r, Hit::Tab(self.tab)));
            self.draw_toc(cx, p, r, &doc, &lk);
        }
        // pannelli
        self.draw_panel(cx, p, r, &doc, &lk);
    }

    fn draw_toc(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, doc: &Doc, _lk: &Look) {
        let th = *cx.th;
        let tabs = Rect::new(r.x + 12, r.y + 8, r.w - 24, th.row_h);
        ui::segmented_text(p, tabs, &["Indice", "Segnalibri", "Note"], self.tab as usize, &th);
        for i in 0..3 {
            self.hits.push((ui::seg_rect(tabs, 3, i), Hit::Tab(i as u8)));
        }
        let Some(book) = self.open.as_ref().and_then(|o| self.doc.get(o)).cloned() else { return };
        let lay_at = self.lay.as_ref().map(|l| l.at.clone()).unwrap_or_default();
        let page_of = |pos: u32| lay_at.partition_point(|&a| a <= pos).max(1);
        let mut y = tabs.b() + 12;
        let x = r.x + 10;
        let w = r.w - 20;
        let old = p.clip_to(Rect::new(r.x, y, r.w, r.b() - y));
        let pos = book.pos;
        match self.tab {
            0 => {
                let cur = doc.chapter(pos);
                if doc.toc.is_empty() {
                    p.text_center(Rect::new(x, y + 20, w, 20), th.fs, "Questo libro non ha indice", th.text3, Weight::Regular);
                }
                for (i, t) in doc.toc.iter().enumerate() {
                    let ind = (t.level.saturating_sub(1) as i32).min(3) * 12;
                    let row = Rect::new(x, y, w, th.row_h);
                    if Some(i) == cur {
                        p.rrect(row, 6, fade(th.accent, 50));
                    } else if row.contains(self.mouse.0, self.mouse.1) {
                        p.rrect(row, 6, th.hover);
                    }
                    let n = format!("{}", page_of(doc.at(t.block as usize)));
                    let nw = p.text_w(th.fs_small, &n);
                    let wt = if t.level <= 1 { Weight::Medium } else { Weight::Regular };
                    p.text_fit(row.x + 8 + ind, row.y + (row.h - th.fs * 5 / 4) / 2, th.fs, &t.title, if Some(i) == cur { th.accent } else { th.text }, row.w - nw - 24 - ind, wt);
                    p.text(row.r() - nw - 8, row.y + (row.h - th.fs_small * 5 / 4) / 2, th.fs_small, &n, th.text3);
                    self.hits.push((row, Hit::Toc(doc.at(t.block as usize))));
                    y += th.row_h;
                }
            }
            1 => {
                if book.marks.is_empty() {
                    self.empty(cx, p, Rect::new(r.x, y, r.w, 200), Sym::Bookmark, "Nessun segnalibro", "⌘D o il nastro in alto");
                }
                for &m in &book.marks {
                    let row = Rect::new(x, y, w, th.row_h * 2);
                    if row.contains(self.mouse.0, self.mouse.1) {
                        p.rrect(row, 6, th.hover);
                    }
                    draw_sym(p, cx.icons, Sym::BookmarkFull, Rect::new(row.x + 6, row.y + 8, 14, 14), rgb(0xE5484D));
                    let chap = doc.chapter(m).map_or(String::from("Inizio"), |c| doc.toc[c].title.clone());
                    p.text_fit(row.x + 28, row.y + 6, th.fs, &chap, th.text, w - 36, Weight::Medium);
                    p.text_fit(row.x + 28, row.y + 8 + th.fs * 5 / 4, th.fs_small, &format!("Pagina {} · {}%", page_of(m), m as u64 * 100 / doc.len().max(1) as u64), th.text2, w - 36, Weight::Regular);
                    self.hits.push((row, Hit::Toc(m)));
                    y += row.h + 2;
                }
            }
            _ => {
                if book.notes.is_empty() {
                    self.empty(cx, p, Rect::new(r.x, y, r.w, 200), Sym::Pen, "Nessuna nota", "Trascina sul testo per sottolineare");
                }
                for n in &book.notes {
                    let quote = doc.slice(n.from, n.to);
                    let lines = wrap(p, &[Span { text: quote, st: 0, link: String::new() }], 0, th.fs_small, Face::Ui, Weight::Regular, w - 24, false, false, false);
                    let nl = lines.len().min(3) as i32;
                    let extra = if n.text.is_empty() { 0 } else { th.fs * 3 / 2 };
                    let row = Rect::new(x, y, w, nl * th.fs_small * 5 / 4 + extra + th.fs_small * 2 + 14);
                    if row.contains(self.mouse.0, self.mouse.1) {
                        p.rrect(row, 6, th.hover);
                    }
                    p.rrect(Rect::new(row.x + 4, row.y + 6, 4, row.h - 12), 2, rgb(lib::COLORS[n.color as usize].0));
                    let mut ty = row.y + 6;
                    p.text(row.x + 16, ty, th.fs_small, &format!("Pagina {}", page_of(n.from)), th.text3);
                    ty += th.fs_small * 5 / 4 + 2;
                    for (k, l) in lines.iter().take(3).enumerate() {
                        let t: Vec<&str> = l.iter().map(|f| f.text.as_str()).collect();
                        let mut t = t.join(" ");
                        if k == 2 && lines.len() > 3 {
                            t.push('…');
                        }
                        p.text_fit(row.x + 16, ty, th.fs_small, &t, th.text2, w - 24, Weight::Regular);
                        ty += th.fs_small * 5 / 4;
                    }
                    if !n.text.is_empty() {
                        p.text_fit(row.x + 16, ty + 4, th.fs, &n.text, th.text, w - 24, Weight::Medium);
                    }
                    self.hits.push((row, Hit::Toc(n.from)));
                    y += row.h + 4;
                }
            }
        }
        p.restore(old);
    }

    /// «Leggi ad alta voce…» nel pannello dell'aspetto.
    fn speak_row(&mut self, cx: &mut Ctx, p: &mut Painter, vr: Rect) {
        let th = *cx.th;
        if vr.contains(self.mouse.0, self.mouse.1) {
            p.rrect(vr, 6, th.hover);
        }
        draw_sym(p, cx.icons, Sym::Speak, Rect::new(vr.x + 4, vr.y + (vr.h - 16) / 2, 16, 16), th.text2);
        p.text(vr.x + 28, vr.y + (vr.h - th.fs * 5 / 4) / 2, th.fs, "Leggi ad alta voce…", th.text);
        self.hits.push((vr, Hit::Speak));
    }

    fn draw_panel(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, doc: &Doc, lk: &Look) {
        let th = *cx.th;
        match self.panel {
            Panel::None => {}
            Panel::Look => {
                let pr = self.doc.prefs;
                // sugli schermi bassi due colonne: corpo e temi a sinistra, il resto a destra
                let two = r.h < 360 && r.w >= 400;
                let w = if two { (r.w - 16).min(560) } else { 300.min(r.w - 16) };
                let tile_h = if self.narrow { 34 } else { 58 };
                // la voce sta sotto i temi a due colonne, in fondo altrimenti
                let left = 12 + th.row_h + 14 + 2 * (tile_h + 8) + 4 + if two { th.row_h + 4 } else { 0 };
                let right = lib::FONTS.len() as i32 * th.row_h + 6 + th.row_h + 8 + (3 + !two as i32) * (th.row_h + 2) + 10;
                let h = if two { left.max(right + 12) } else { left + right };
                let pr_r = Rect::new(r.r() - w - 8, r.y + 6, w, h.min(r.h - 12));
                popover(p, pr_r, &th);
                let old = p.clip_to(pr_r);
                let iw = if two { (pr_r.w - 36) / 2 } else { pr_r.w - 24 };
                let mut x = pr_r.x + 12;
                let mut y = pr_r.y + 12;
                // corpo: A piccola e A grande
                let half = (iw - 8) / 2;
                for (k, (lab, d)) in [("A", -1), ("A", 1)].into_iter().enumerate() {
                    let b = Rect::new(x + k as i32 * (half + 8), y, half, th.row_h + 4);
                    p.rrect(b, 8, th.sel_soft);
                    p.text_center(b, if d < 0 { th.fs_small } else { th.fs_title * 5 / 4 }, lab, th.text, Weight::Medium);
                    self.hits.push((b, Hit::Size(d)));
                }
                y += th.row_h + 14;
                // temi: tessere con «Aa» nei colori e nel peso del tema
                let cols = 4;
                let tw = (iw - (cols - 1) * 8) / cols;
                for t in 0..lib::THEMES.len() {
                    let tr = Rect::new(x + (t as i32 % cols) * (tw + 8), y + (t as i32 / cols) * (tile_h + 8), tw, tile_h);
                    let l = look(t as u8, th.dark);
                    p.rrect(tr, 10, l.bg);
                    p.stroke(tr, 10, if pr.theme as usize == t { 2 } else { 1 }, if pr.theme as usize == t { th.accent } else { th.sep });
                    let big = (tile_h * 4 / 10).min(tw / 3);
                    p.text_center(Rect::new(tr.x, tr.y + 4, tr.w, tr.h - th.fs_small - 6), big, "Aa", l.fg, if t == 3 { Weight::Bold } else { Weight::Regular });
                    if !self.narrow {
                        p.text_center(Rect::new(tr.x, tr.b() - th.fs_small - 8, tr.w, th.fs_small + 4), th.fs_small * 9 / 10, lib::THEMES[t], l.fg2, Weight::Regular);
                    }
                    self.hits.push((tr, Hit::Theme(t as u8)));
                }
                y += 2 * (tile_h + 8) + 4;
                if two {
                    self.speak_row(cx, p, Rect::new(x, y, iw, th.row_h));
                    (x, y) = (x + iw + 12, pr_r.y + 12);
                }
                // caratteri
                for (i, name) in lib::FONTS.iter().enumerate() {
                    let row = Rect::new(x, y, iw, th.row_h);
                    if pr.font as usize == i {
                        draw_sym(p, cx.icons, Sym::Check, Rect::new(row.r() - 20, row.y + (row.h - 12) / 2, 12, 12), th.accent);
                    }
                    p.text_ex(row.x + 4, row.y + (row.h - th.fs * 5 / 4) / 2, th.fs, name, th.text, FACES[i], Weight::Regular);
                    self.hits.push((row, Hit::Font(i as u8)));
                    y += th.row_h;
                }
                y += 6;
                let seg = Rect::new(x, y, iw, th.row_h);
                ui::segmented_text(p, seg, &lib::SPACINGS, pr.spacing as usize, &th);
                for i in 0..3 {
                    self.hits.push((ui::seg_rect(seg, 3, i), Hit::Spacing(i as u8)));
                }
                y += th.row_h + 8;
                for (lab, on, h) in [("Giustifica il testo", pr.justify, Hit::Justify), ("A capo con il trattino", pr.hyphen, Hit::Hyph), ("Pagina arricciata", pr.curl, Hit::Curl)] {
                    p.text(x + 4, y + (th.row_h - th.fs * 5 / 4) / 2, th.fs, lab, th.text);
                    ui::toggle(p, Rect::new(x + iw - 36, y, 36, th.row_h), on, &th);
                    self.hits.push((Rect::new(x, y, iw, th.row_h), h));
                    y += th.row_h + 2;
                }
                if !two {
                    self.speak_row(cx, p, Rect::new(x, y, iw, th.row_h));
                }
                p.restore(old);
            }
            Panel::Search => {
                let w = 340.min(r.w - 16);
                let rows = self.results.len().min(8) as i32;
                let h = th.row_h + 28 + if self.find.text.is_empty() { 0 } else { rows.max(1) * (th.fs * 3 + 4) + 8 };
                let pr_r = Rect::new(r.r() - w - 8, r.y + 6, w, h.min(r.h - 12));
                popover(p, pr_r, &th);
                let old = p.clip_to(pr_r);
                let fr = Rect::new(pr_r.x + 12, pr_r.y + 12, pr_r.w - 24, th.row_h + 2);
                ui::search_field(p, cx.icons, fr, &self.find.text, true, "Cerca nel libro", &th);
                let mut y = fr.b() + 8;
                if !self.find.text.is_empty() && self.results.is_empty() {
                    p.text_center(Rect::new(pr_r.x, y, pr_r.w, th.fs * 2), th.fs, "Nessun risultato", th.text3, Weight::Regular);
                }
                let lay_at = self.lay.as_ref().map(|l| l.at.clone()).unwrap_or_default();
                for (at, ctx) in self.results.clone().iter().take(8) {
                    let row = Rect::new(pr_r.x + 6, y, pr_r.w - 12, th.fs * 3);
                    if row.contains(self.mouse.0, self.mouse.1) {
                        p.rrect(row, 6, th.hover);
                    }
                    let chap = doc.chapter(*at).map_or(String::new(), |c| doc.toc[c].title.clone());
                    let pg = lay_at.partition_point(|&a| a <= *at).max(1);
                    p.text_fit(row.x + 8, row.y + 3, th.fs_small, &format!("{chap} · pag. {pg}"), th.text3, row.w - 16, Weight::Regular);
                    p.text_fit(row.x + 8, row.y + 5 + th.fs_small * 5 / 4, th.fs, ctx, th.text, row.w - 16, Weight::Regular);
                    self.hits.push((row, Hit::Result(*at)));
                    y += row.h + 4;
                }
                p.restore(old);
            }
            Panel::Mark(note) => {
                let span = match note {
                    Some(i) => self.cur().and_then(|(_, b)| b.notes.get(i).map(|n| (n.from, n.to))),
                    None => self.sel.map(|(a, b)| (a.min(b), a.max(b))),
                };
                let Some((from, to)) = span else { return };
                let (ax, top, bot) = self.anchor(from, to);
                let n = lib::COLORS.len() as i32;
                let k = th.row_h;
                let mut btns = vec![("Nota", Hit::MarkNote), ("Cerca", Hit::MarkCopy), ("Dizionario", Hit::MarkDict)];
                if note.is_some() {
                    btns.push(("Elimina", Hit::MarkDel));
                }
                let bws: Vec<i32> = btns.iter().map(|(t, _)| p.text_w(th.fs, t) + 20).collect();
                let w = n * (k + 4) + bws.iter().sum::<i32>() + 26;
                let x = (ax - w / 2).clamp(r.x + 8, r.r() - w - 8);
                // sopra la selezione, come in Libri; sotto se in alto non c'è posto
                let y = if top - k - 26 > r.y { top - k - 24 } else { (bot + 8).min(r.b() - k - 24) };
                let mr = Rect::new(x, y, w, k + 16);
                popover(p, mr, &th);
                let cur_col = note.and_then(|i| self.cur().and_then(|(_, b)| b.notes.get(i).map(|n| n.color)));
                for (i, c) in lib::COLORS.iter().enumerate() {
                    let cr = Rect::new(mr.x + 10 + i as i32 * (k + 4), mr.y + 8, k, k);
                    p.circle(cr.cx(), cr.cy(), k / 2 - 3, rgb(c.0));
                    if cur_col == Some(i as u8) {
                        p.ring(cr.cx(), cr.cy(), k / 2 - 1, 2, th.text);
                    }
                    self.hits.push((cr, Hit::Color(i as u8)));
                }
                let mut bx = mr.x + 14 + n * (k + 4);
                p.fill(Rect::new(bx - 4, mr.y + 10, 1, k - 4), th.sep);
                for ((t, h), bw) in btns.into_iter().zip(bws) {
                    let br = Rect::new(bx, mr.y + 8, bw, k);
                    if br.contains(self.mouse.0, self.mouse.1) {
                        p.rrect(br, 6, th.hover);
                    }
                    p.text_center(br, th.fs, t, if h == Hit::MarkDel { th.red } else { th.text }, Weight::Medium);
                    self.hits.push((br, h));
                    bx += bw;
                }
            }
            Panel::Foot(fx, fy) => {
                let (fx, fy) = if fx < 0 { (r.cx(), r.y + r.h / 4) } else { (fx, fy) };
                let w = 340.min(r.w - 16);
                let lines = ui::wrap(p, &self.foot, th.fs, w - 28);
                let shown = lines.len().min(12) as i32;
                let h = 20 + th.fs_small * 3 / 2 + shown * th.fs * 3 / 2 + 8;
                let x = (fx - w / 2).clamp(r.x + 8, r.r() - w - 8);
                let y = if fy + 14 + h < r.b() { fy + 14 } else { (fy - h - 10).max(r.y + 6) };
                let fr = Rect::new(x, y, w, h);
                popover(p, fr, &th);
                p.text(fr.x + 14, fr.y + 10, th.fs_small, "Nota", th.text3);
                let mut ly = fr.y + 12 + th.fs_small * 3 / 2;
                for (k, l) in lines.iter().take(12).enumerate() {
                    let l = if k == 11 && lines.len() > 12 { format!("{l}…") } else { l.clone() };
                    p.text(fr.x + 14, ly, th.fs, &l, th.text);
                    ly += th.fs * 3 / 2;
                }
                self.hits.push((fr, Hit::Close));
            }
            Panel::Dict => {
                // la parola, o la sua radice (vecchi → vecchio, case → casa)
                let w = self.word.to_lowercase();
                let stem: String = w.chars().take(w.chars().count().saturating_sub(1).max(3)).collect();
                let mut found = crate::apps::dict::lookup(&w, true, 6);
                if found.is_empty() {
                    found = crate::apps::dict::lookup(&stem, true, 6);
                }
                let w = 320.min(r.w - 16);
                let rows = found.len().max(1) as i32;
                let h = 16 + th.fs_title * 3 / 2 + rows * (th.fs * 3 / 2 + 2) + 12 + th.row_h + 14;
                let (ax, top, bot) = self.sel.map(|(a, b)| self.anchor(a.min(b), a.max(b))).unwrap_or((r.cx(), r.cy(), r.cy()));
                let x = (ax - w / 2).clamp(r.x + 8, r.r() - w - 8);
                let y = if bot + 10 + h < r.b() { bot + 10 } else { (top - h - 10).max(r.y + 6) };
                let dr = Rect::new(x, y, w, h);
                popover(p, dr, &th);
                draw_sym(p, cx.icons, Sym::Book, Rect::new(dr.x + 14, dr.y + 14, 16, 16), th.accent);
                p.text_ex(dr.x + 38, dr.y + 12, th.fs_title, &self.word, th.text, Face::Ui, Weight::Bold);
                let mut ly = dr.y + 16 + th.fs_title * 3 / 2;
                if found.is_empty() {
                    p.text_fit(dr.x + 14, ly, th.fs, "Nessuna voce nel Dizionario.", th.text3, w - 28, Weight::Regular);
                    ly += th.fs * 3 / 2 + 2;
                }
                for (it, en) in &found {
                    let iw = p.text_w_ex(th.fs, it, Face::Ui, Weight::Medium);
                    p.text_ex(dr.x + 14, ly, th.fs, it, th.text, Face::Ui, Weight::Medium);
                    p.text_fit(dr.x + 14 + iw + 10, ly, th.fs, en, th.text2, w - iw - 38, Weight::Regular);
                    ly += th.fs * 3 / 2 + 2;
                }
                let br = Rect::new(dr.x + 14, ly + 10, w - 28, th.row_h);
                ui::button(p, br, "Apri il Dizionario", false, &th);
                self.hits.push((dr, Hit::Close));
                self.hits.push((br, Hit::DictOpen));
            }
            Panel::Speak => {
                let w = 360.min(r.w - 16);
                let body = "HaikuOS non ha ancora una voce sintetica, quindi Biblioteca non può leggere ad alta voce. Quando ci sarà, la lettura partirà da qui, dalla pagina aperta, e seguirà il testo evidenziandolo.";
                let lines = ui::wrap(p, body, th.fs, w - 40);
                let full = 24 + 36 + th.fs_title * 2 + lines.len() as i32 * th.fs * 3 / 2 + 16 + th.row_h + 18;
                // senza l'icona se lo schermo è basso
                let icon = full <= r.h - 12;
                let h = if icon { full } else { full - 40 };
                let sr = Rect::new(r.x + (r.w - w) / 2, r.y + ((r.h - h) / 3).max(6), w, h);
                p.fill(r, rgba(0, 70));
                popover(p, sr, &th);
                let ic = Rect::new(sr.cx() - 18, sr.y + if icon { 20 } else { -20 }, 36, 36);
                if icon {
                    p.circle(ic.cx(), ic.cy(), 20, th.sel_soft);
                    draw_sym(p, cx.icons, Sym::Speak, ic.inset(8), th.accent);
                }
                p.text_center(Rect::new(sr.x, ic.b() + 8, w, th.fs_title * 3 / 2), th.fs_title, "Lettura ad alta voce", th.text, Weight::Bold);
                let mut ly = ic.b() + 10 + th.fs_title * 2;
                for l in &lines {
                    p.text_center(Rect::new(sr.x + 20, ly, w - 40, th.fs * 3 / 2), th.fs, l, th.text2, Weight::Regular);
                    ly += th.fs * 3 / 2;
                }
                let br = Rect::new(sr.cx() - 70, ly + 14, 140, th.row_h);
                ui::button(p, br, "Ho capito", true, &th);
                self.hits.push((sr, Hit::Speak));
                self.hits.push((br, Hit::Close));
            }
            Panel::Note(i) => {
                let Some(n) = self.cur().and_then(|(_, b)| b.notes.get(i).cloned()) else { return };
                let w = 320.min(r.w - 16);
                let quote = doc.slice(n.from, n.to);
                let ql = wrap(p, &[Span { text: quote, st: ITALIC, link: String::new() }], 0, th.fs_small, Face::Ui, Weight::Regular, w - 40, false, false, false);
                let tl = wrap(p, &[Span { text: format!("{}|", self.note.text), st: 0, link: String::new() }], 0, th.fs, Face::Ui, Weight::Regular, w - 32, false, false, false);
                let h = 40 + ql.len().min(3) as i32 * th.fs_small * 5 / 4 + tl.len().max(2) as i32 * th.fs * 3 / 2 + th.row_h + 24;
                let nr = Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 3, w, h);
                p.fill(r, rgba(0, 70));
                popover(p, nr, &th);
                p.text_b(nr.x + 16, nr.y + 12, th.fs, "Nota", th.text);
                let mut y = nr.y + 16 + th.fs * 3 / 2;
                p.rrect(Rect::new(nr.x + 16, y, 3, ql.len().min(3) as i32 * th.fs_small * 5 / 4), 1, rgb(lib::COLORS[n.color as usize].0));
                for l in ql.iter().take(3) {
                    for f in l {
                        ui::text_italic(p, nr.x + 26 + f.x, y, th.fs_small, &f.text, th.text2, Face::Ui, Weight::Regular);
                    }
                    y += th.fs_small * 5 / 4;
                }
                y += 10;
                let box_r = Rect::new(nr.x + 12, y, nr.w - 24, tl.len().max(2) as i32 * th.fs * 3 / 2 + 8);
                p.rrect(box_r, 6, th.field);
                p.stroke(box_r, 6, 1, th.accent);
                let mut ty = box_r.y + 4;
                for l in &tl {
                    for f in l {
                        let t = f.text.replace('|', "");
                        p.text(box_r.x + 8 + f.x, ty, th.fs, &t, th.text);
                        if f.text.ends_with('|') {
                            let cw = p.text_w(th.fs, &t);
                            p.fill(Rect::new(box_r.x + 8 + f.x + cw + 1, ty + 1, 1, th.fs * 5 / 4), th.accent);
                        }
                    }
                    ty += th.fs * 3 / 2;
                }
                if self.note.text.is_empty() {
                    p.text(box_r.x + 12, box_r.y + 4, th.fs, "Scrivi una nota…", th.text3);
                }
                let br = Rect::new(nr.r() - 90, nr.b() - th.row_h - 12, 78, th.row_h + 2);
                ui::button(p, br, "Fine", true, &th);
                self.hits.push((br, Hit::NoteDone));
            }
        }
        let _ = lk;
    }

    /// Centro, cima e fondo del tratto `from..to` nella pagina mostrata (per ancorare i menu).
    fn anchor(&self, from: u32, to: u32) -> (i32, i32, i32) {
        let pr = self.page_r;
        let Some(lay) = &self.lay else { return (pr.cx(), pr.cy(), pr.cy()) };
        let at = |w: &(Rect, usize, usize)| lay.lines[w.1].frags[w.2].at;
        let first = self.words.iter().filter(|w| at(w) <= from).last().or(self.words.first());
        let last = self.words.iter().filter(|w| at(w) <= to).last();
        let (Some((f, ..)), Some((l, ..))) = (first, last) else { return (pr.cx(), pr.cy(), pr.cy()) };
        ((f.x.min(l.x) + f.r().max(l.r())) / 2, f.y, l.b())
    }

    fn close_note(&mut self) {
        if let Panel::Note(i) = self.panel {
            let t = self.note.text.clone();
            if let Some(n) = self.book_mut().and_then(|b| b.notes.get_mut(i)) {
                n.text = t;
            }
        }
        self.panel = Panel::None;
    }

    fn click_hit(&mut self, cx: &mut Ctx, h: Hit, x: i32) {
        match h {
            Hit::Section(s) => {
                (self.sec, self.scroll, self.info) = (s, 0, None);
                self.query = TextField::default();
            }
            Hit::NewColl => self.coll_name = Some(TextField::default()),
            Hit::Book(i) => self.read(cx.fs, i),
            Hit::SeeAll(s) => (self.sec, self.scroll) = (s, 0),
            Hit::Tool(t) => self.tool(cx, t),
            Hit::Toc(pos) => {
                self.goto_pos(pos, true);
                self.flash = None;
                if self.narrow {
                    self.toc = false;
                }
            }
            Hit::Tab(t) => self.tab = t,
            Hit::Theme(t) => (self.doc.prefs.theme, self.dirty) = (t, true),
            Hit::Font(f) => (self.doc.prefs.font, self.dirty) = (f, true),
            Hit::Size(d) => self.set_size(d),
            Hit::Spacing(s) => (self.doc.prefs.spacing, self.dirty) = (s, true),
            Hit::Justify => (self.doc.prefs.justify, self.dirty) = (!self.doc.prefs.justify, true),
            Hit::Hyph => (self.doc.prefs.hyphen, self.dirty) = (!self.doc.prefs.hyphen, true),
            Hit::Speak => self.panel = Panel::Speak,
            Hit::Close => self.panel = Panel::None,
            Hit::Curl => (self.doc.prefs.curl, self.dirty) = (!self.doc.prefs.curl, true),
            Hit::Result(at) => {
                let n = self.find.text.chars().count() as u32;
                self.goto_pos(at, false);
                (self.flash, self.panel) = (Some((at, at + n)), Panel::None);
            }
            Hit::Color(c) => {
                let target = match self.panel {
                    Panel::Mark(Some(i)) => Some(i),
                    _ => self.sel.filter(|(a, b)| a != b).map(|(a, b)| self.book_mut().map_or(0, |bk| bk.highlight(a, b, c))),
                };
                if let (Some(i), Some(bk)) = (target, self.book_mut()) {
                    if let Some(n) = bk.notes.get_mut(i) {
                        n.color = c;
                    }
                }
                (self.sel, self.panel) = (None, Panel::None);
            }
            Hit::MarkNote => {
                let i = match self.panel {
                    Panel::Mark(Some(i)) => Some(i),
                    _ => self.sel.filter(|(a, b)| a != b).and_then(|(a, b)| self.book_mut().map(|bk| bk.highlight(a, b, 0))),
                };
                if let Some(i) = i {
                    let t = self.cur().and_then(|(_, b)| b.notes.get(i).map(|n| n.text.clone())).unwrap_or_default();
                    self.note = TextField::new(&t);
                    self.panel = Panel::Note(i);
                }
                self.sel = None;
            }
            Hit::MarkDel => {
                if let Panel::Mark(Some(i)) = self.panel {
                    if let Some(bk) = self.book_mut() {
                        if i < bk.notes.len() {
                            bk.notes.remove(i);
                        }
                    }
                }
                self.panel = Panel::None;
            }
            Hit::MarkCopy => {
                // niente appunti di sistema: la citazione diventa la ricerca nel libro
                let rng = match self.panel {
                    Panel::Mark(Some(i)) => self.cur().and_then(|(_, b)| b.notes.get(i).map(|n| (n.from, n.to))),
                    _ => self.sel.map(|(a, b)| (a.min(b), a.max(b))),
                };
                if let (Some((a, b)), Some((d, _))) = (rng, self.cur()) {
                    self.find = TextField::new(&d.slice(a, b));
                    self.results = d.find(&self.find.text, 50);
                }
                (self.sel, self.panel) = (None, Panel::Search);
            }
            Hit::NoteDone => self.close_note(),
            Hit::InfoToggle(k) => {
                if let Some(path) = self.info.clone() {
                    let on = self.doc.get(&path).is_some_and(|b| if k == 0 { !b.want } else { !b.done });
                    let _ = self.doc.set_collection(&path, if k == 0 { "Da leggere" } else { "Finiti" }, on);
                    self.dirty = true;
                }
            }
            Hit::InfoColl(k) => {
                if let (Some(path), Some(c)) = (self.info.clone(), self.doc.colls.get(k).cloned()) {
                    let on = self.doc.get(&path).is_some_and(|b| !b.colls.contains(&c));
                    let _ = self.doc.set_collection(&path, &c, on);
                    self.dirty = true;
                }
            }
            Hit::InfoRead => {
                if let Some(i) = self.info.take().and_then(|p| self.item(&p)) {
                    self.read(cx.fs, i);
                }
            }
            Hit::InfoClose => self.info = None,
            Hit::Filter(f) => (self.filter, self.scroll) = (f, 0),
            Hit::SortMenu => self.sort_menu = if self.sort_menu.is_some() { None } else { Some(Rect::default()) },
            Hit::Sort(k) => (self.sort, self.sort_menu) = (k, None),
            Hit::MarkDict => {
                let rng = match self.panel {
                    Panel::Mark(Some(i)) => self.cur().and_then(|(_, b)| b.notes.get(i).map(|n| (n.from, n.to))),
                    _ => self.sel.map(|(a, b)| (a.min(b), a.max(b))),
                };
                if let (Some((a, b)), Some((d, _))) = (rng, self.cur()) {
                    self.word = d.slice(a, b).trim_matches(|c: char| !c.is_alphanumeric()).into();
                    self.panel = Panel::Dict;
                }
            }
            Hit::DictOpen => {
                cx.reqs.push(Req::Launch(AppKind::Dictionary));
                self.panel = Panel::None;
            }
            Hit::CNav(_) | Hit::CSlider | Hit::CSet(..) => self.comic_hit(cx, h, x),
            Hit::Series(_) | Hit::SeriesBack | Hit::Chapter(_) | Hit::Cat(_) | Hit::NewCat | Hit::SerCat(_) | Hit::SerMode(_) | Hit::ReadAll => self.comics_hit(cx, h),
            Hit::Src(_) | Hit::SrcAdd | Hit::SrcKind(_) | Hit::SrcField(_) | Hit::SrcCancel | Hit::SrcSave | Hit::FeedBack | Hit::FeedSearch | Hit::Entry(_) | Hit::Get(_) | Hit::ClearDone | Hit::DlOpen(_) | Hit::SrvOn(_) | Hit::SrvOpen(_) | Hit::SrvFlag(_) | Hit::SrvLang(_) | Hit::SrvSec(_) | Hit::Follow | Hit::GetAll | Hit::Refresh | Hit::FreshOpen(_) => self.sources_hit(cx, h),
            Hit::InfoShow => {
                if let Some(id) = self.info.as_ref().and_then(|p| self.item(p)).and_then(|i| self.items[i].id) {
                    cx.reqs.push(Req::Open(cx.fs.node(id).parent));
                }
            }
        }
        let _ = x;
    }

    fn tool(&mut self, cx: &mut Ctx, t: u8) {
        match t {
            1 => self.close_book(),
            2 => self.toc = !self.toc,
            3 => self.panel = if self.panel == Panel::Look { Panel::None } else { Panel::Look },
            4 => {
                self.close_note();
                self.panel = if self.panel == Panel::Search { Panel::None } else { Panel::Search };
            }
            5 => self.toggle_mark(),
            6 | 7 => self.grid = (t == 6) ^ (self.sec == S_DOCS),
            8 => self.focus_query = true,
            20..=25 => (self.sec, self.scroll, self.info, self.series) = (t as usize - 20, 0, None, None),
            30..=34 => (self.ctab, self.scroll, self.series) = (t - 30, 0, None),
            40..=60 => self.comic_tool(cx, t),
            _ => {}
        }
        let _ = cx;
    }

    /// Clic sul testo: link, sottolineatura esistente o voltapagina ai margini.
    fn click_text(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        let Some(lay) = &self.lay else { return };
        let hit = self.words.iter().find(|(r, ..)| r.contains(x, y)).map(|&(_, li, fi)| lay.lines[li].frags[fi].clone());
        if let Some(f) = &hit {
            if !f.link.is_empty() {
                // nota a piè di pagina: in un riquadro, senza perdere la pagina
                if let Some(t) = self.cur().and_then(|(d, _)| d.footnote(&f.link, &f.text)) {
                    self.foot = t;
                    self.panel = Panel::Foot(x, y);
                    return;
                }
                return self.follow(cx, &f.link.clone());
            }
            let n = self.cur().and_then(|(_, b)| b.notes.iter().position(|n| n.from <= f.at && f.at < n.to));
            if let Some(i) = n {
                self.panel = Panel::Mark(Some(i));
                return;
            }
        }
        let a = self.page_r;
        if x < a.x + a.w / 4 {
            self.turn(-1);
        } else if x > a.r() - a.w / 4 || hit.is_none() {
            self.turn(1);
        }
    }

    /// Collegamento: ancora nel libro, altro manuale, file del disco.
    fn follow(&mut self, cx: &mut Ctx, link: &str) {
        let Some((doc, _)) = self.cur() else { return };
        if let Some(&b) = doc.anchors.get(link) {
            return self.goto_pos(doc.at(b as usize), true);
        }
        if link.contains("://") {
            return;
        }
        // un altro libro: manuale (relativo a docs/manuali) o file vicino
        let (file, frag) = link.split_once('#').unwrap_or((link, ""));
        let name = file.rsplit('/').next().unwrap_or(file);
        let cand = self.items.iter().position(|it| it.path.ends_with(&format!("/{name}")) && (lib::is_manual(&it.path) == self.open.as_deref().is_some_and(lib::is_manual)));
        if let Some(i) = cand {
            self.read(cx.fs, i);
            if !frag.is_empty() {
                if let Some(d) = self.items[i].doc.clone() {
                    if let Some(&b) = d.anchors.get(&format!("#{frag}")) {
                        self.goto_pos(d.at(b as usize), false);
                    }
                }
            }
        }
    }
}

impl App for Biblioteca {
    fn kind(&self) -> AppKind {
        AppKind::Biblioteca
    }
    fn title(&self, _fs: &Fs) -> String {
        match &self.open {
            Some(p) => self.doc.get(p).map_or_else(|| lib::stem(p).into(), |b| b.title.clone()),
            None => "Biblioteca".into(),
        }
    }
    fn size(&self) -> (i32, i32) {
        (1080, 720)
    }
    fn min_size(&self) -> (i32, i32) {
        (360, 240)
    }
    fn sidebar(&self) -> i32 {
        if self.reading() {
            if self.toc {
                250
            } else {
                0
            }
        } else {
            210
        }
    }
    fn has_toolbar(&self) -> bool {
        true
    }

    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.hits.retain(|h| !matches!(h.1, Hit::Tool(_)));
        let b = (th.title_h * 7 / 10).max(18);
        let y = r.y + (r.h - b) / 2;
        let mut x = r.x + 8;
        let ty = r.y + (r.h - th.fs * 5 / 4) / 2;
        let mut rx = r.r() - 8;
        let tool = |s: &mut Self, p: &mut Painter, cx: &mut Ctx, rr: Rect, sym: Sym, on: bool, id: u8, col: Option<Color>| {
            if rr.contains(s.mouse.0, s.mouse.1 + 0) && !on {
                p.rrect(rr, 6, th.hover);
            }
            ui::icon_button(p, cx.icons, rr, sym, on, &th);
            if let Some(c) = col {
                draw_sym(p, cx.icons, sym, rr.centered(b * 60 / 100, b * 60 / 100), c);
            }
            s.hits.push((rr, Hit::Tool(id)));
        };
        if self.comic_open() {
            return self.comic_toolbar(cx, p, r);
        }
        if self.reading() {
            let lk = look(self.doc.prefs.theme, th.dark);
            // barra nel colore della pagina, come un unico foglio
            if !self.toc || self.narrow {
                p.fill(Rect::new(r.x - 400, r.y, r.w + 800, r.h), lk.bg);
            }
            let fg = lk.fg;
            let br = Rect::new(x, y, b, b);
            tool(self, p, cx, br, Sym::Back, false, 1, Some(fg));
            x += b + 4;
            tool(self, p, cx, Rect::new(x, y, b, b), Sym::Sidebar, self.toc, 2, Some(fg));
            x += b + 8;
            let marked = self.marked();
            for (s, id, on) in [(if marked { Sym::BookmarkFull } else { Sym::Bookmark }, 5u8, marked), (Sym::Search, 4, self.panel == Panel::Search), (Sym::Note, 3, self.panel == Panel::Look)] {
                rx -= b + 4;
                let rr = Rect::new(rx, y, b, b);
                if id == 3 {
                    if on {
                        p.rrect(rr, 6, th.sel_soft);
                    }
                    p.text_center(rr, th.fs, "Aa", fg, Weight::Medium);
                    self.hits.push((rr, Hit::Tool(3)));
                } else {
                    tool(self, p, cx, rr, s, on, id, Some(if s == Sym::BookmarkFull { rgb(0xE5484D) } else { fg }));
                }
            }
            let t = self.title(cx.fs);
            let tw = p.text_w_ex(th.fs, &t, Face::Ui, Weight::Medium).min(rx - x - 16);
            let cxm = (r.x + r.r()) / 2;
            let tx = (cxm - tw / 2).clamp(x + 8, (rx - 8 - tw).max(x + 8));
            p.text_fit(tx, ty, th.fs, &t, lk.fg2, rx - 8 - tx, Weight::Medium);
            return;
        }
        if self.narrow {
            // al posto della barra laterale: sezioni principali a icone
            let items = [Sym::Home, Sym::Book, Sym::Doc, Sym::Comic, Sym::Magazine, Sym::Info];
            let sel = self.sec.min(5);
            let sw = (items.len() as i32 * (b + 10)).min(r.w - b - 40);
            let sr = Rect::new(x, y, sw, b);
            ui::segmented(p, cx.icons, sr, &items, sel, &th);
            for i in 0..items.len() {
                self.hits.push((ui::seg_rect(sr, items.len(), i), Hit::Tool(20 + i as u8)));
            }
            let fr = Rect::new(sr.r() + 8, y, rx - sr.r() - 8, b);
            ui::search_field(p, cx.icons, fr, &self.query.text, self.focus_query, "Cerca", &th);
            self.hits.push((fr, Hit::Tool(8)));
            return;
        }
        let title = self.section_name(self.sec);
        p.text_ex(x + 6, r.y + (r.h - th.fs_title * 5 / 4) / 2, th.fs_title, if self.sec == 0 { "Home" } else { &title }, th.text, Face::Ui, Weight::Bold);
        let fw = 200.min(r.w / 3);
        rx -= fw;
        let fr = Rect::new(rx, y, fw, b);
        ui::search_field(p, cx.icons, fr, &self.query.text, self.focus_query, "Cerca", &th);
        self.hits.push((fr, Hit::Tool(8)));
        if self.sec == S_COMICS {
            // le schede dei fumetti, al centro come in Komikku
            let tabs = fumetti::TABS;
            let tw = (tabs.len() as i32 * 92).min(rx - x - 180);
            let tr = Rect::new((r.x + r.r() - tw) / 2, y, tw, b);
            ui::segmented_text(p, tr, &tabs, self.ctab as usize, &th);
            for i in 0..tabs.len() {
                self.hits.push((ui::seg_rect(tr, tabs.len(), i), Hit::Tool(30 + i as u8)));
            }
        } else if self.sec != 0 {
            rx -= 2 * (b + 6) + 10;
            let sr = Rect::new(rx, y, 2 * (b + 6), b);
            ui::segmented(p, cx.icons, sr, &[Sym::Grid, Sym::List], if self.is_grid() { 0 } else { 1 }, &th);
            self.hits.push((ui::seg_rect(sr, 2, 0), Hit::Tool(6)));
            self.hits.push((ui::seg_rect(sr, 2, 1), Hit::Tool(7)));
        }
        let _ = x;
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(_, h)) = self.hits.iter().rev().find(|(r, h)| matches!(h, Hit::Tool(_)) && r.contains(x, y)) else { return false };
        if let Hit::Tool(t) = h {
            if t != 8 {
                self.focus_query = false;
            }
            self.tool(cx, t);
        }
        true
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        self.now = cx.now_ms;
        self.refresh(cx.fs);
        self.hits.retain(|h| matches!(h.1, Hit::Tool(_)));
        // aperto da uno script: il fumetto si carica qui, dove c'è il disco
        if let Some(i) = self.open.as_ref().and_then(|p| self.item(p)) {
            if self.items[i].doc.is_none() && self.items[i].comic.is_none() && self.items[i].err.is_none() {
                self.load(cx.fs, i);
            }
        }
        if self.comic_open() {
            self.draw_comic(cx, p, r);
        } else if self.reading() {
            self.draw_reader(cx, p, r);
        } else {
            self.draw_library(cx, p, r);
        }
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        self.now = cx.now_ms;
        let t = cx.now_min;
        self.save(cx.fs, t);
        // un download o una pagina dopo per volta: la finestra resta pronta
        let mut redraw = self.download_step(cx.fs, t);
        if self.comic_open() {
            // le pagine dopo non si vedono ancora: niente da ridisegnare
            self.comic_preload();
        }
        redraw |= self.anim.is_some_and(|(t0, ..)| self.now.wrapping_sub(t0) < TURN_MS + 40);
        let target = if self.info.is_some() { 100 } else { 0 };
        if self.info_t != target {
            self.info_t = if target > self.info_t { (self.info_t + 25).min(100) } else { self.info_t.saturating_sub(25) };
            redraw = true;
        }
        redraw
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        self.mouse = (x, y);
        if self.coll_name.is_some() {
            self.key(cx, Key::Enter, Mods::NONE);
        }
        self.focus_query = false;
        if self.new_cat.is_some() && !matches!(self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|e| e.1), Some(Hit::NewCat)) {
            self.comics_typing(Key::Enter, Mods::NONE);
        }
        self.ex.typing = false;
        let hit = self.hits.iter().rev().find(|(r, h)| !matches!(h, Hit::Tool(_)) && r.contains(x, y)).map(|e| e.1);
        if self.sort_menu.is_some() && !matches!(hit, Some(Hit::Sort(_) | Hit::SortMenu)) {
            self.sort_menu = None;
            return;
        }
        if let Some(h) = hit {
            // nei pannelli i clic restano nel pannello
            return self.click_hit(cx, h, x);
        }
        if self.comic_open() {
            if self.cr.view.contains(x, y) {
                (self.cr.press, self.cr.moved) = (Some((x, y, self.cr.panx, self.cr.scroll.max(0))), false);
            }
            return;
        }
        if !self.reading() {
            return;
        }
        if self.panel != Panel::None {
            self.close_note();
            self.sel = None;
            return;
        }
        if !self.page_r.contains(x, y) {
            return;
        }
        self.flash = None;
        if clicks >= 2 {
            // doppio clic: la parola, pronta per nota, ricerca o Dizionario
            let w = self.words.iter().find(|(r, ..)| r.contains(x, y)).and_then(|&(_, li, fi)| self.lay.as_ref().map(|l| l.lines[li].frags[fi].clone()));
            if let Some(f) = w.filter(|f| f.link.is_empty()) {
                let cs: Vec<char> = f.text.chars().collect();
                let a = cs.iter().position(|c| c.is_alphanumeric()).unwrap_or(0);
                let b = cs.iter().rposition(|c| c.is_alphanumeric()).map_or(cs.len(), |k| k + 1);
                if b > a {
                    (self.sel, self.press, self.dragging) = (Some((f.at + a as u32, f.at + b as u32)), None, false);
                    self.panel = Panel::Mark(None);
                }
            }
            return;
        }
        if m.shift {
            return;
        }
        // forse l'inizio di una selezione: si decide al rilascio
        (self.press, self.drag_to, self.dragging, self.sel) = (Some((x, y)), None, true, None);
    }

    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        self.mouse = (x, y);
        if self.comic_open() {
            return self.comic_drag(x, y);
        }
        if self.dragging {
            self.drag_to = Some((x, y));
        }
    }

    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        if let Some((_, _, px, _)) = self.cr.press.take() {
            if px >= 0 && !self.cr.moved && self.comic_open() {
                self.comic_click(x);
            }
            return;
        }
        if !self.dragging {
            return;
        }
        self.dragging = false;
        match (self.press, self.drag_to) {
            (Some(a), Some(b)) if (a.0 - b.0).abs() + (a.1 - b.1).abs() > 4 => self.want_mark = true,
            _ => {
                (self.press, self.drag_to, self.sel) = (None, None, None);
                self.click_text(cx, x, y);
            }
        }
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        self.mouse = (x, y);
        if self.reading() && self.panel == Panel::None {
            if let Some(l) = &self.lay {
                if self.words.iter().any(|(r, li, fi)| r.contains(x, y) && !l.lines[*li].frags[*fi].link.is_empty()) {
                    return Cursor::Hand;
                }
                if self.words.iter().any(|(r, ..)| r.contains(x, y)) {
                    return Cursor::Text;
                }
            }
        }
        if self.hits.iter().any(|(r, h)| r.contains(x, y) && matches!(h, Hit::Book(_) | Hit::SeeAll(_) | Hit::Toc(_) | Hit::Result(_) | Hit::Series(_) | Hit::Chapter(_) | Hit::Entry(_) | Hit::SeriesBack)) {
            return Cursor::Hand;
        }
        Cursor::Arrow
    }

    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if self.comic_open() {
            return self.comic_wheel(d);
        }
        if self.reading() {
            if self.page_r.contains(x, y) && self.panel == Panel::None {
                self.turn(if d > 0 { -1 } else { 1 });
            }
            return;
        }
        self.scroll = (self.scroll - d * 40).clamp(0, (self.content_h - 200).max(0));
    }

    fn typing(&self) -> bool {
        self.focus_query || self.coll_name.is_some() || matches!(self.panel, Panel::Search | Panel::Note(_)) || self.comics_typing_active()
    }

    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.comics_typing(k, m) {
            return true;
        }
        if self.comic_open() && !m.cmd() {
            return self.comic_key(k, m);
        }
        if let Some(f) = self.coll_name.as_mut() {
            match k {
                Key::Enter => {
                    let n = f.text.trim().replace(['|', '\t'], " ");
                    if !n.is_empty() && !lib::COLLECTIONS.contains(&n.as_str()) && !self.doc.colls.contains(&n) {
                        self.doc.colls.push(n);
                        self.sec = self.sections() - 1;
                        self.dirty = true;
                    }
                    self.coll_name = None;
                }
                Key::Esc => self.coll_name = None,
                _ => _ = f.key(k, m),
            }
            return true;
        }
        if let Panel::Note(_) = self.panel {
            match k {
                Key::Esc | Key::Enter if !m.shift => self.close_note(),
                _ => _ = self.note.key(k, m),
            }
            return true;
        }
        if self.panel == Panel::Search {
            match k {
                Key::Esc => self.panel = Panel::None,
                Key::Enter => {
                    let from = self.flash.map_or_else(|| self.lay.as_ref().map_or(0, |l| l.at.get(self.page).copied().unwrap_or(0)), |f| f.0 + 1);
                    if let Some(&(at, _)) = self.results.iter().find(|(a, _)| *a >= from).or(self.results.first()) {
                        let n = self.find.text.chars().count() as u32;
                        self.goto_pos(at, false);
                        self.flash = Some((at, at + n));
                    }
                }
                _ => {
                    if self.find.key(k, m) {
                        self.results = self.cur().map(|(d, _)| d.find(&self.find.text, 200)).unwrap_or_default();
                    }
                }
            }
            return true;
        }
        if self.focus_query && !self.reading() {
            match k {
                Key::Esc => {
                    self.query = TextField::default();
                    self.focus_query = false;
                }
                Key::Enter => self.focus_query = false,
                _ => {
                    if self.query.key(k, m) {
                        self.scroll = 0;
                        if self.sec == 0 {
                            self.sec = 1;
                        }
                    }
                }
            }
            return true;
        }
        if m.cmd() {
            match k {
                Key::Char('f' | 'F') => {
                    if self.reading() {
                        self.panel = Panel::Search;
                    } else {
                        self.focus_query = true;
                    }
                }
                Key::Char('d' | 'D') if self.reading() => self.toggle_mark(),
                Key::Char('+' | '=') => self.set_size(1),
                Key::Char('-') => self.set_size(-1),
                Key::Char(c @ '1'..='7') if self.reading() => (self.doc.prefs.theme, self.dirty) = (c as u8 - b'1', true),
                Key::Char('i' | 'I') if !self.reading() => self.info = None,
                _ => return false,
            }
            return true;
        }
        if !self.reading() {
            if k == Key::Esc && self.info.is_some() {
                self.info = None;
                return true;
            }
            return false;
        }
        match k {
            Key::Left | Key::PgUp | Key::Up => self.turn(-1),
            Key::Right | Key::PgDn | Key::Down | Key::Char(' ') => self.turn(1),
            Key::Home => self.goto_pos(0, true),
            Key::End => {
                let last = self.lay.as_ref().and_then(|l| l.at.last().copied()).unwrap_or(0);
                self.goto_pos(last, true);
            }
            Key::Char('b' | 'B') => self.toggle_mark(),
            Key::Char('t' | 'T') => self.toc = !self.toc,
            Key::Esc => {
                if self.panel != Panel::None || self.sel.is_some() || self.flash.is_some() {
                    (self.panel, self.sel, self.flash) = (Panel::None, None, None);
                } else {
                    self.close_book();
                }
            }
            _ => return false,
        }
        true
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let r = self.reading();
        vec![
            ("Archivio", vec![MenuItem::new("Libreria", "Esc", 800).enabled(r), MenuItem::new("Mostra nella cartella", "", 801).enabled(self.file.is_some()), MenuItem::sep(), MenuItem::new("Nuova raccolta", "", 802)]),
            (
                "Vista",
                vec![
                    MenuItem::new("Home", "", 820).on(!r && self.sec == 0),
                    MenuItem::new("Griglia", "", 821).on(self.grid).enabled(!r),
                    MenuItem::new("Elenco", "", 822).on(!self.grid).enabled(!r),
                    MenuItem::sep(),
                    MenuItem::new("Indice e note", "T", 810).on(self.toc).enabled(r),
                    MenuItem::new("Aspetto", "", 811).on(self.panel == Panel::Look).enabled(r),
                    MenuItem::new("Testo più grande", "⌘+", 813),
                    MenuItem::new("Testo più piccolo", "⌘-", 814),
                ],
            ),
            (
                "Libro",
                vec![
                    MenuItem::new("Cerca nel libro", "⌘F", 830).enabled(r),
                    MenuItem::new("Segnalibro", "⌘D", 812).on(self.marked()).enabled(r),
                    MenuItem::sep(),
                    MenuItem::new("Pagina successiva", "→", 831).enabled(r),
                    MenuItem::new("Pagina precedente", "←", 832).enabled(r),
                    MenuItem::new("Vai all'inizio", "Home", 833).enabled(r),
                ],
            ),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            800 => self.close_book(),
            801 => {
                if let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) {
                    cx.reqs.push(Req::Open(cx.fs.node(f).parent));
                }
            }
            802 => {
                self.close_book();
                self.coll_name = Some(TextField::default());
            }
            820 => {
                self.close_book();
                self.sec = 0;
            }
            821 | 822 => self.grid = id == 821,
            810 => self.toc = !self.toc,
            811 => self.panel = Panel::Look,
            812 => self.toggle_mark(),
            813 => self.set_size(1),
            814 => self.set_size(-1),
            830 => self.panel = Panel::Search,
            831 => self.turn(1),
            832 => self.turn(-1),
            833 => self.goto_pos(0, true),
            // menu contestuale di un libro
            900 => {
                if let Some(i) = self.ctx_book {
                    self.read(cx.fs, i);
                }
            }
            901 => self.info = self.ctx_book.map(|i| self.items[i].path.clone()),
            902 | 903 => {
                if let Some(path) = self.ctx_book.map(|i| self.items[i].path.clone()) {
                    let b = self.doc.get(&path).cloned().unwrap_or_default();
                    let _ = if id == 902 { self.doc.set_collection(&path, "Da leggere", !b.want) } else { self.doc.set_collection(&path, "Finiti", !b.done) };
                    self.dirty = true;
                }
            }
            904 => {
                if let Some(f) = self.ctx_book.and_then(|i| self.items[i].id) {
                    cx.reqs.push(Req::Open(cx.fs.node(f).parent));
                }
            }
            905 => {
                if let Some(path) = self.ctx_book.map(|i| self.items[i].path.clone()) {
                    if let Ok(b) = self.doc.find(&path) {
                        (b.pos, b.done, b.opened, b.marks, b.notes) = (0, false, 0, Vec::new(), Vec::new());
                        self.dirty = true;
                    }
                }
            }
            906 => {
                // il capitolo e tutti quelli prima, come in Komikku
                let Some(i) = self.ctx_book else { return };
                let key = lib::comics::series_key(&self.items[i].path);
                if let Some(s) = self.series_list().into_iter().find(|s| s.key == key) {
                    for &c in s.chapters.iter().take_while(|&&c| c != i).chain(core::iter::once(&i)) {
                        let p = self.items[c].path.clone();
                        let _ = self.doc.set_collection(&p, "Finiti", true);
                    }
                    self.dirty = true;
                }
            }
            910..=999 => {
                if let (Some(path), Some(c)) = (self.ctx_book.map(|i| self.items[i].path.clone()), self.doc.colls.get(id as usize - 910).cloned()) {
                    let on = self.doc.get(&path).is_some_and(|b| !b.colls.contains(&c));
                    let _ = self.doc.set_collection(&path, &c, on);
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    fn context(&mut self, _cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        let i = self.hits.iter().rev().find_map(|(r, h)| match h {
            Hit::Book(i) | Hit::Chapter(i) if r.contains(x, y) => Some(*i),
            _ => None,
        })?;
        self.ctx_book = Some(i);
        let b = self.doc.get(&self.items[i].path).cloned().unwrap_or_default();
        let mut v = vec![
            MenuItem::new("Apri", "", 900).sym(Sym::Book),
            MenuItem::new("Informazioni", "", 901).sym(Sym::Info),
            MenuItem::sep(),
            MenuItem::new(if b.want { "Togli da Da leggere" } else { "Aggiungi a Da leggere" }, "", 902).sym(Sym::Glasses),
            MenuItem::new(if b.done { "Segna come non finito" } else { "Segna come finito" }, "", 903).sym(Sym::Done),
            MenuItem::new("Ricomincia da capo", "", 905).enabled(b.opened > 0 || b.done),
        ];
        if self.items[i].comic.is_some() && lib::catalog(&self.items[i].path) == 2 {
            v.insert(5, MenuItem::new("Segna come letti fin qui", "", 906).sym(Sym::Done));
        }
        if !self.doc.colls.is_empty() {
            v.push(MenuItem::sep());
            for (k, c) in self.doc.colls.iter().enumerate() {
                v.push(MenuItem::new(&format!("Raccolta «{c}»"), "", 910 + k as u16).on(b.colls.contains(c)));
            }
        }
        if self.items[i].id.is_some() {
            v.push(MenuItem::sep());
            v.push(MenuItem::new("Mostra nella cartella", "", 904).sym(Sym::Folder));
        }
        Some(v)
    }

    fn goto(&mut self, what: &str) {
        // per le anteprime e gli script: «home», «sezione:N», «elenco», «info:percorso»,
        // «leggi:percorso», «pagina:N», «tema:N», «pannello:aspetto|cerca:testo|indice|note»
        let (k, v) = what.split_once(':').unwrap_or((what, ""));
        match k {
            "home" => (self.sec, self.open) = (0, None),
            "sezione" => (self.sec, self.open) = (v.parse().unwrap_or(1), None),
            "elenco" => self.grid = false,
            "info" => self.info = Some(v.into()),
            "info_t" => self.info_t = 100,
            "leggi" => {
                // percorso intero o la sua fine («Fumetti/Pixel e il faro.cbz»)
                let hit = self.items.iter().find(|i| i.path == v).or_else(|| self.items.iter().find(|i| i.path.ends_with(v))).map(|i| i.path.clone());
                if let Some(v) = hit {
                    self.open = Some(v.clone());
                    self.lay = None;
                    self.doc.touch(&v);
                    let page = self.doc.get(&v).map_or(0, |b| b.pos as usize);
                    self.cr = fumetti::Reader { page, scroll: -1, zoom: 100, decoded: core::mem::take(&mut self.cr.decoded), ..Default::default() };
                }
            }
            // fumetti: «fumetti:scheda», «serie:nome», «categoria:nome», «cpagina:N», «cmodo:N»
            // (0 manga, 1 fumetto, 2 verticale, 3 webtoon), «cdoppia:0|1», «cimpostazioni»,
            // «esplora:url», «scarica:N» (voce del catalogo aperto)
            "fumetti" => (self.sec, self.open, self.series, self.ctab, self.scroll) = (S_COMICS, None, None, v.parse().unwrap_or(0), 0),
            "serie" => {
                let key = self.all_series().into_iter().find(|s| s.title == v || s.key.ends_with(v)).map(|s| s.key);
                (self.sec, self.open, self.ctab, self.series) = (S_COMICS, None, 0, key);
            }
            "categoria" => {
                if !self.doc.cats.iter().any(|c| c == v) {
                    self.doc.cats.push(v.into());
                }
                self.cat = Some(v.into());
            }
            "serie_categoria" => {
                // «serie_categoria:nome serie|categoria»
                let (sv, c) = v.split_once('|').unwrap_or((v, ""));
                if let Some(key) = self.all_series().into_iter().find(|s| s.title == sv).map(|s| s.key) {
                    if !self.doc.cats.iter().any(|x| x == c) {
                        self.doc.cats.push(c.into());
                    }
                    let _ = self.doc.set_category(&key, c, true);
                }
            }
            "cpagina" => (self.cr.page, self.cr.scroll) = (v.parse().unwrap_or(0), -1),
            "cmodo" => {
                if let Some(p) = self.open.clone() {
                    self.doc.series_mut(&lib::comics::series_key(&p)).mode = v.parse().ok();
                }
            }
            "cdoppia" => self.doc.comic.double = v != "0",
            "cimpostazioni" => self.cr.settings = true,
            // sorgenti: «esplora», «esplora:impostazioni», «esplora:mangadex», «manga:N» (voce della
            // lista), «scarica:N» (capitolo della scheda), «registrate» (risposte registrate), «lingua:it»
            "esplora" => {
                (self.sec, self.open, self.series, self.ctab, self.scroll) = (S_COMICS, None, None, 3, 0);
                match v {
                    "" => self.ex.view = 0,
                    "impostazioni" => self.ex.view = 1,
                    id => self.open_server(id),
                }
            }
            "aperta" => self.ex.open = lib::servers::IDS.iter().position(|x| *x == v),
            "registrate" => self.ex.recorded = true,
            "lingua" => self.doc.lang = lib::Lang(v.into()),
            "manga" => self.open_manga(v.parse().unwrap_or(0)),
            "segui" => {
                if let Some(m) = self.ex.manga.clone() {
                    let ch = self.ex.chapters.clone();
                    self.doc.follow(&self.ex.server.clone(), &m, true);
                    if let Some(f) = self.doc.follows.last_mut() {
                        f.update(&ch[..ch.len().saturating_sub(1)]);
                        f.update(&ch);
                    }
                }
            }
            "scarica" => {
                if let Some(k) = v.parse::<usize>().ok().filter(|&k| k < self.ex.chapters.len()) {
                    let m = self.ex.manga.clone().unwrap_or_default();
                    let books = lib::servers::server(&self.ex.server).is_some_and(|s| s.info().books);
                    self.ex.jobs.push(lib::servers::Job::new(&self.ex.server.clone(), &m, &self.ex.chapters[k], books));
                }
            }
            "filtro" => self.filter = v.parse().unwrap_or(0),
            "ordine" => self.sort = v.parse().unwrap_or(0),
            "sillaba" => self.doc.prefs.hyphen = v != "0",
            "piede" => {
                // la prima nota a piè di pagina del libro, come dopo un clic sul richiamo
                // «piede:frase|nota»: la pagina della frase, con il riquadro della nota aperto
                let (v, id) = v.split_once('|').unwrap_or((v, ""));
                if let Some(at) = self.cur().and_then(|(d, _)| d.find(v, 1).first().map(|r| r.0)) {
                    if let Some(b) = self.book_mut() {
                        b.pos = at;
                    }
                    self.lay = None;
                }
                if let Some(t) = self.cur().and_then(|(d, _)| d.notes.get(&format!("#fn-{id}")).or(d.notes.values().next()).cloned()) {
                    self.foot = t;
                    self.panel = Panel::Foot(-1, -1);
                }
            }
            "dizionario" => {
                if let Some(at) = self.cur().and_then(|(d, _)| d.find(v, 1).first().map(|r| r.0)) {
                    self.sel = Some((at, at + v.chars().count() as u32));
                }
                self.word = v.into();
                self.panel = Panel::Dict;
            }
            "voce" => self.panel = Panel::Speak,
            "pos" => {
                if let (Some(n), Some(b)) = (v.parse().ok(), self.book_mut()) {
                    b.pos = n;
                    self.lay = None;
                }
            }
            "tema" => self.doc.prefs.theme = v.parse().unwrap_or(0),
            "font" => self.doc.prefs.font = v.parse().unwrap_or(0),
            "giustifica" => self.doc.prefs.justify = true,
            "aspetto" => self.panel = Panel::Look,
            "indice" => (self.toc, self.tab) = (true, v.parse().unwrap_or(0)),
            "cerca" => {
                self.find = TextField::new(v);
                self.results = self.cur().map(|(d, _)| d.find(v, 200)).unwrap_or_default();
                self.panel = Panel::Search;
            }
            "evidenzia" => {
                // «evidenzia:frase|colore|nota»
                let mut it = v.split('|');
                let (q, c, n) = (it.next().unwrap_or(""), it.next().and_then(|c| c.parse().ok()).unwrap_or(0), it.next().unwrap_or(""));
                if let Some(at) = self.cur().and_then(|(d, _)| d.find(q, 1).first().map(|r| r.0)) {
                    let len = q.chars().count() as u32;
                    if let Some(b) = self.book_mut() {
                        let i = b.highlight(at, at + len, c);
                        b.notes[i].text = n.into();
                    }
                }
            }
            "segno" => {
                if let Some(b) = self.book_mut() {
                    let p = b.pos;
                    b.toggle_mark(p);
                }
            }
            "seleziona" => {
                if let Some(at) = self.cur().and_then(|(d, _)| d.find(v, 1).first().map(|r| r.0)) {
                    self.sel = Some((at, at + v.chars().count() as u32));
                    self.panel = Panel::Mark(None);
                }
            }
            "nota" => {
                if let Some(i) = v.parse::<usize>().ok().filter(|&i| self.cur().is_some_and(|(_, b)| i < b.notes.len())) {
                    let t: String = self.cur().map(|(_, b)| b.notes[i].text.clone()).unwrap_or_default();
                    self.note = TextField::new(&t);
                    self.panel = Panel::Note(i);
                }
            }
            "raccolta" => {
                if !self.doc.colls.iter().any(|c| c == v) {
                    self.doc.colls.push(v.into());
                }
            }
            "da_leggere" => {
                let _ = self.doc.set_collection(v, "Da leggere", true);
            }
            "finito" => {
                let _ = self.doc.set_collection(v, "Finiti", true);
            }
            "voltando" => self.anim = Some((self.now.wrapping_sub(v.parse().unwrap_or(120)), 1, self.page.saturating_sub(self.span))),
            "arriccia" => self.doc.prefs.curl = true,
            _ => {}
        }
    }

    fn selected(&self) -> Option<Id> {
        self.file
    }
}
