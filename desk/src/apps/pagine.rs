//! Documenti di Anteprima come Okular (KDE): PDF, Carta, Word, ODT, testo e codice a pagine A4
//! su fondo grigio. Pannello laterale (F9, isola di sistema) con Miniature, Sommario e Segnalibri; Cerca in fondo
//! (Ctrl+F, Invio e F3); segnalibri (Ctrl+B); zoom (Ctrl + e −, Ctrl+0 adatta alla larghezza);
//! presentazione a schermo intero (Ctrl+Maiusc+P); Ctrl+C copia il testo della pagina.
//! Sugli schermi stretti il pannello prende tutto il foglio e il testo non scende sotto il corpo
//! del sistema.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::lang::say;
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::ui::{self, TextField};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// Stili delle righe: 0 testo, 1-3 titoli, `MONO` codice, `PAGE` salto pagina.
pub(crate) const MONO: u8 = 4;
const PAGE: u8 = 9;
/// Pagina A4 in punti tipografici; spazio tra le pagine.
const A4: (i32, i32) = (595, 842);
const GAP: i32 = 16;

/// Riga a schermo dell'ultima impaginazione: pagina, y nella pagina, riga del documento, byte.
#[derive(Clone, Copy)]
struct Row {
    page: usize,
    y: i32,
    line: usize,
    a: usize,
    b: usize,
}

/// Dove portare la vista al prossimo disegno (serve l'impaginazione).
#[derive(Clone, Copy)]
enum Go {
    Page(usize),
    At(usize, usize),
}

/// Barra di Cerca: parola, risultato scelto (riga, byte), «k di n» (None finché non si cerca).
pub struct Find {
    pub text: TextField,
    pub hit: Option<(usize, usize)>,
    pub count: Option<(usize, usize)>,
}

pub struct Doc {
    pub lines: Vec<(String, u8)>,
    /// Pannello laterale: None chiuso; 0 miniature, 1 sommario, 2 segnalibri.
    pub side: Option<u8>,
    pub marks: Vec<usize>,
    pub find: Option<Find>,
    pub present: bool,
    /// Percento della larghezza adatta (100 = adatta alla larghezza).
    pub zoom: i32,
    pub scroll: i32,
    pub page: usize,
    pub pages: usize,
    rows: Vec<Row>,
    /// Larghezza della pagina e corpo dell'impaginazione; misure della pagina; spostamento laterale.
    key: (i32, i32),
    pg: (i32, i32),
    pan: i32,
    go: Option<Go>,
    hits: Vec<(Rect, Result<u8, Go>)>,
    /// I titoli del sommario piegati (le loro righe) e le frecce che li piegano.
    piegati: Vec<usize>,
    frecce: Vec<(Rect, usize)>,
    narrow: bool,
    grab: Option<(i32, i32, i32, i32)>,
    copied: Option<u32>,
    /// Elenco del pannello: rettangolo, scorrimento, linguetta e pagina a cui è allineato.
    side_r: Rect,
    side_off: i32,
    side_at: (u8, usize),
    pub stat: String,
}

/// Larghezza del testo dell'utente col carattere: mai tradotto, giusta anche col pittore rimpicciolito.
fn tw(p: &mut Painter, size: i32, s: &str, face: Face, wt: Weight) -> i32 {
    p.fonts.as_mut().map_or(s.chars().count() as i32 * size / 2, |f| f.width(face, size, wt, s))
}

/// Pezzi di `s` (in byte) larghi al massimo `w`, spezzati agli spazi; una parola lunga resta intera.
fn wrap(p: &mut Painter, s: &str, size: i32, face: Face, wt: Weight, w: i32) -> Vec<(usize, usize)> {
    let (mut v, mut a) = (Vec::new(), 0);
    loop {
        let rest = &s[a..];
        let mut cut = rest.len();
        if tw(p, size, rest, face, wt) > w {
            cut = rest.match_indices(' ').map(|(i, _)| i).take_while(|&i| tw(p, size, &rest[..i], face, wt) <= w).last().unwrap_or(cut);
        }
        v.push((a, a + cut));
        a += cut;
        a += s[a..].len() - s[a..].trim_start_matches(' ').len();
        if a >= s.len() {
            return v;
        }
    }
}

fn style(st: u8, body: i32) -> (i32, Face, Weight) {
    match st {
        1 => (body * 3 / 2, Face::Title, Weight::Bold),
        2 => (body * 5 / 4, Face::Title, Weight::Bold),
        3 => (body * 9 / 8, Face::Title, Weight::Bold),
        MONO => (body * 9 / 10, Face::Mono, Weight::Regular),
        _ => (body, Face::Ui, Weight::Regular),
    }
}

fn margin(pw: i32) -> i32 {
    (56 * pw / A4.0).max(10)
}

/// Righe di Carta (Documenti, Word, ODT): titoli e salti pagina dagli stili dei paragrafi.
fn carta(c: &haiku_carta::Carta) -> Vec<(String, u8)> {
    let mut v = Vec::new();
    for (l, &t) in c.t.lines.iter().zip(&c.t.side.tags) {
        if t & haiku_carta::rich::BREAK != 0 {
            v.push((String::new(), PAGE));
        }
        v.push((l.clone(), t & haiku_carta::rich::HEAD));
    }
    v
}

/// Righe di un PDF (`haiku_office::pdf`): una pagina per flusso; titoli la prima riga e quelle
/// brevi numerate («1. Benvenuto»), perché il testo del PDF non porta gli stili.
fn pdf(d: &[u8]) -> Option<Vec<(String, u8)>> {
    let (mut s, mut c, mut o) = (vec![0u8; 256 * 1024], vec![0u8; 64 * 1024], vec![0u8; 256 * 1024]);
    let n = haiku_office::pdf::read_text(d, &mut s, &mut c, &mut o)?;
    let mut v: Vec<(String, u8)> = Vec::new();
    for (k, pg) in core::str::from_utf8(&o[..n]).ok()?.split('\x0c').enumerate() {
        if k > 0 {
            v.push((String::new(), PAGE));
        }
        for l in pg.lines() {
            let num = l.len() < 48 && l.split_once(". ").is_some_and(|(a, _)| !a.is_empty() && a.bytes().all(|b| b.is_ascii_digit()));
            let st = (num || v.is_empty()) as u8;
            v.push((l.trim_end().into(), st));
        }
    }
    Some(v)
}

/// Nota Markdown (cuore `haiku_md`, lo stesso di Appunti) → righe: titoli, codice a spaziatura fissa,
/// voci col pallino, celle separate; la testata delle proprietà resta fuori.
pub(crate) fn markdown(t: &str) -> Vec<(String, u8)> {
    use haiku_md::Kind as K;
    let mut v: Vec<(String, u8)> = Vec::new();
    let mut prev = K::Rule;
    for b in haiku_md::parse(t).blocks {
        // Voci di fila e righe della stessa tabella restano attaccate.
        let tied = matches!((&prev, &b.kind), (K::Item(..), K::Item(..)) | (K::Row(..), K::Row(false, _)));
        if !v.is_empty() && !tied {
            v.push((String::new(), 0));
        }
        prev = b.kind.clone();
        match b.kind {
            K::H(l) => v.push((b.text(), l.min(3))),
            K::Code(_) | K::Math => v.extend(b.text().lines().map(|l| (String::from(l), MONO))),
            K::Item(d, n, task) => {
                let mark = match (task, n) {
                    (1, _) => String::from("[ ] "),
                    (2, _) => String::from("[x] "),
                    (_, 0) => String::from("• "),
                    _ => format!("{n}. "),
                };
                v.push((format!("{}{mark}{}", "    ".repeat(d as usize), b.text()), 0));
            }
            K::Row(..) => {
                let cells: Vec<String> = b.spans.iter().fold(Vec::new(), |mut c: Vec<String>, s| {
                    if s.st & haiku_md::CELL != 0 || c.is_empty() {
                        c.push(String::new());
                    }
                    c.last_mut().unwrap().push_str(&s.text);
                    c
                });
                v.push((cells.join("   ·   "), 0));
            }
            K::Rule => v.push((String::from("—"), 0)),
            K::Callout(ref k) => v.push((if b.text().is_empty() { k.clone() } else { b.text() }, 3)),
            K::P => v.push((if b.quote > 0 { format!("“{}”", b.text()) } else { b.text() }, 0)),
        }
    }
    v
}

impl Doc {
    /// Il documento del file, se Anteprima lo legge a pagine (non le immagini).
    pub fn load(fs: &Fs, f: Id) -> Option<Doc> {
        let n = fs.get(f)?;
        let low = n.name.to_ascii_lowercase();
        let lines: Vec<(String, u8)> = match &n.kind {
            Kind::Text(t) if low.ends_with(".md") => markdown(t),
            // Titoli alla Markdown: «# », «## », «### ».
            Kind::Text(t) => t
                .lines()
                .map(|l| match l.find(|c| c != '#') {
                    Some(k @ 1..=3) if l[k..].starts_with(' ') => (l[k + 1..].into(), k as u8),
                    _ => (l.into(), 0),
                })
                .collect(),
            Kind::Code(t) => t.lines().map(|l| (l.into(), MONO)).collect(),
            Kind::Rich(t) => carta(&haiku_carta::Carta::from_hdoc(t)),
            Kind::Office(d) if low.ends_with(".pdf") => pdf(d)?,
            Kind::Office(d) if low.ends_with(".docx") || low.ends_with(".odt") => carta(&super::documents::unpack(d, low.ends_with(".odt"))?),
            _ => return None,
        };
        Some(Doc {
            lines,
            side: None,
            marks: Vec::new(),
            find: None,
            present: false,
            zoom: 100,
            scroll: 0,
            page: 0,
            pages: 1,
            rows: Vec::new(),
            key: (0, 0),
            pg: (A4.0, A4.1),
            pan: 0,
            go: None,
            hits: Vec::new(),
            piegati: Vec::new(),
            frecce: Vec::new(),
            narrow: false,
            grab: None,
            copied: None,
            side_r: Rect::default(),
            side_off: 0,
            side_at: (0, usize::MAX),
            stat: String::new(),
        })
    }

    /// Impagina se sono cambiati larghezza o corpo: righe a capo, titoli più grandi e staccati,
    /// pagina nuova quando è piena o al salto pagina.
    fn layout(&mut self, p: &mut Painter, pw: i32, body: i32) {
        if self.key == (pw, body) {
            return;
        }
        let (ph, m) = (pw * A4.1 / A4.0, margin(pw));
        let (w, h) = (pw - 2 * m, ph - 2 * m);
        let (mut page, mut y) = (0, 0);
        self.rows.clear();
        for (i, (t, st)) in self.lines.iter().enumerate() {
            if *st == PAGE {
                if y > 0 {
                    (page, y) = (page + 1, 0);
                }
                continue;
            }
            let (size, face, wt) = style(*st, body);
            let lh = size * 4 / 3;
            if (1..MONO).contains(st) && y > 0 {
                y += lh / 2;
            }
            for (a, b) in wrap(p, t, size, face, wt, w) {
                if y + lh > h && y > 0 {
                    (page, y) = (page + 1, 0);
                }
                self.rows.push(Row { page, y, line: i, a, b });
                y += lh;
            }
        }
        (self.pages, self.key, self.pg) = (page + 1, (pw, body), (pw, ph));
        self.page = self.page.min(page);
    }

    /// Impagina per la carta: A4 a grandezza vera. Quante pagine.
    pub(crate) fn per_la_carta(&mut self, p: &mut Painter) -> usize {
        self.layout(p, A4.0, 11);
        self.pages
    }

    /// La pagina `k` di `per_la_carta` con l'angolo a (0, 0), solo quello che cade in `v`.
    pub(crate) fn stampa(&self, p: &mut Painter, th: &crate::theme::Theme, v: Rect, k: usize) {
        self.paint_rows(p, th, v, rgb(0), |n| (n == k).then(|| Rect::new(0, 0, A4.0, A4.1)));
    }

    /// Riga a schermo che contiene il byte `b` della riga `l` del documento.
    fn row_at(&self, l: usize, b: usize) -> Option<&Row> {
        self.rows.iter().rfind(|r| r.line == l && r.a <= b)
    }

    fn page_rect(&self, v: Rect, k: usize) -> Rect {
        let (pw, ph) = self.pg;
        Rect::new(v.x + (v.w - pw) / 2 + self.pan, v.y + GAP + k as i32 * (ph + GAP) - self.scroll, pw, ph)
    }

    /// Le righe delle pagine che `at` mette a schermo, con le parole trovate evidenziate.
    fn paint_rows(&self, p: &mut Painter, th: &crate::theme::Theme, v: Rect, ink: Color, at: impl Fn(usize) -> Option<Rect>) {
        let (m, body) = (margin(self.pg.0), self.key.1);
        let needle = self.find.as_ref().map(|f| f.text.text.to_ascii_lowercase()).unwrap_or_default();
        let hit = self.find.as_ref().and_then(|f| f.hit);
        for r in &self.rows {
            let Some(pr) = at(r.page) else { continue };
            let (x, y) = (pr.x + m, pr.y + m + r.y);
            if y > v.b() {
                break;
            }
            let (t, st) = &self.lines[r.line];
            let (size, face, wt) = style(*st, body);
            if y + size * 2 < v.y {
                continue;
            }
            let s = &t[r.a..r.b];
            if !needle.is_empty() {
                for (b, _) in s.to_ascii_lowercase().match_indices(&needle) {
                    let on = hit == Some((r.line, r.a + b));
                    let (x0, w) = (x + tw(p, size, &s[..b], face, wt), tw(p, size, &s[b..b + needle.len()], face, wt));
                    p.fill(Rect::new(x0, y, w, size * 4 / 3), fade(th.yellow, if on { 230 } else { 100 }));
                }
            }
            p.text_raw(x, y, size, s, ink, face, wt);
        }
    }

    pub fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        self.frecce.clear();
        if self.present {
            p.fill(r, rgb(0x000000));
            let pw = (r.w - 2 * GAP).min((r.h - 2 * GAP) * A4.0 / A4.1);
            // La pagina in scala se si legge; se no (schermi piccoli) il corpo del sistema, a capo.
            let b = 11 * pw / A4.0;
            self.layout(p, pw, if b < th.fs * 2 / 3 { th.fs - 1 } else { b });
            if let Some(g) = self.go.take() {
                self.page = match g {
                    Go::Page(k) => k,
                    Go::At(l, b) => self.row_at(l, b).map_or(self.page, |r| r.page),
                };
            }
            self.page = self.page.min(self.pages - 1);
            let pr = Rect::new(r.x + (r.w - pw) / 2, r.y + (r.h - self.pg.1) / 2, pw, self.pg.1);
            p.fill(pr, rgb(0xFFFDF8));
            let k = self.page;
            self.paint_rows(p, &th, r, rgb(0x102139), |i| (i == k).then_some(pr));
            self.stat = format!("{} {} / {}", say("Presentazione", "Presentation"), k + 1, self.pages);
            return;
        }
        // Il pannello a sinistra, a foglio intero sugli schermi stretti (Cerca sta nel titolo).
        let body = r;
        self.narrow = body.w < 560;
        let (side, v) = match self.side {
            Some(_) if self.narrow => (body, Rect::default()),
            Some(_) => body.split_left(ui::larghi(p, body.w, [true, false])[0]),
            None => (Rect::default(), body),
        };
        let vw = if v.is_empty() { body.w } else { v.w };
        let pw = ((vw - 2 * GAP).min(820) * self.zoom / 100).max(120);
        self.layout(p, pw, (11 * pw / A4.0).max(th.fs - 1));
        let (pw, ph) = self.pg;
        if let Some(g) = self.go.take() {
            self.scroll = match g {
                Go::Page(k) => k as i32 * (ph + GAP),
                // Una riga in cima alla pagina porta alla pagina; le altre a un terzo della vista.
                Go::At(l, b) => self.row_at(l, b).map_or(self.scroll, |r| r.page as i32 * (ph + GAP) + if r.y == 0 { 0 } else { margin(pw) + r.y - v.h.max(body.h) / 3 }),
            };
        }
        let vh = if v.is_empty() { body.h } else { v.h };
        self.scroll = self.scroll.clamp(0, (self.pages as i32 * (ph + GAP) + GAP - vh).max(0));
        self.pan = self.pan.clamp(-((pw - vw) / 2 + GAP).max(0), ((pw - vw) / 2 + GAP).max(0));
        self.page = (((self.scroll + vh / 2 - GAP) / (ph + GAP)).max(0) as usize).min(self.pages - 1);
        if !v.is_empty() {
            p.fill(v, th.sidebar);
            let oc = p.clip_to(v);
            for k in 0..self.pages {
                let pr = self.page_rect(v, k);
                if pr.b() >= v.y && pr.y <= v.b() {
                    p.fill(pr.inset(-1), th.sep);
                    p.fill(pr, th.window);
                    if self.marks.contains(&k) {
                        p.fill(Rect::new(pr.r() - margin(pw), pr.y, 10, 22), th.accent);
                    }
                }
            }
            self.paint_rows(p, &th, v, th.text, |k| Some(self.page_rect(v, k)));
            p.restore(oc);
        }
        if !side.is_empty() {
            self.draw_side(cx, p, side);
        }
        self.stat = if self.copied.is_some_and(|t| cx.now_ms.wrapping_sub(t) < 2500) {
            format!("{} {}", say("Copiato il testo della pagina", "Copied the text of page"), self.page + 1)
        } else {
            format!("{} {} {} {} · {}%", say("Pagina", "Page"), self.page + 1, say("di", "of"), self.pages, pw * 100 / A4.0)
        };
    }

    /// Pannello di Okular: le pagine in cima, poi miniature, sommario o segnalibri.
    fn draw_side(&mut self, cx: &mut Ctx, p: &mut Painter, s: Rect) {
        let th = *cx.th;
        let s = if self.narrow { ui::isola(p, s, &th) } else { ui::posto(p, 0, s, &th) };
        let tab = self.side.unwrap_or(0);
        let voci = [(Sym::Grid, "Miniature"), (Sym::List, say("Sommario", "Contents")), (Sym::Star, "Segnalibri")];
        for (i, r) in ui::segmenti_segni(p, Some(cx.icons), Rect::new(s.x + 6, s.y + 6, s.w - 12, th.row_h), &voci, tab as usize, &th).into_iter().enumerate() {
            self.hits.push((r, Ok(i as u8)));
        }
        let l = Rect::new(s.x, s.y + th.row_h + 12, s.w, s.h - th.row_h - 12);
        self.side_r = l;
        let (pw, body) = (self.pg.0, self.key.1);
        // Miniature intere anche sugli schermi bassi, a griglia se il pannello è largo.
        let mw = (l.w - 48).min(120).min((l.h - th.fs_small - 34) * A4.0 / A4.1).max(24);
        let (mh, step) = (mw * A4.1 / A4.0, mw * A4.1 / A4.0 + th.fs_small + 18);
        let cols = ((l.w - 16) / (mw + 24)).max(1);
        let heads: Vec<(usize, u8, usize)> = self.rows.iter().filter(|r| r.a == 0 && (1..MONO).contains(&self.lines[r.line].1)).map(|r| (r.line, self.lines[r.line].1, r.page)).collect();
        // Quello che sta sotto un titolo piegato non si vede; chi ha titoli sotto di sé ha la freccia.
        let padre: Vec<bool> = (0..heads.len()).map(|i| heads.get(i + 1).is_some_and(|h| h.1 > heads[i].1)).collect();
        let (mut sotto, mut k) = (u8::MAX, 0..);
        let heads: Vec<(usize, u8, usize, bool)> = heads
            .into_iter()
            .filter_map(|h| {
                let padre = padre[k.next()?];
                if h.1 > sotto {
                    return None;
                }
                sotto = if self.piegati.contains(&h.0) { h.1 } else { u8::MAX };
                Some((h.0, h.1, h.2, padre))
            })
            .collect();
        let cur = heads.iter().rposition(|h| h.2 <= self.page);
        let mut marks = self.marks.clone();
        marks.sort_unstable();
        // Altezza di una voce, voci e quella in corso: l'elenco la tiene in vista quando cambia
        // pagina o linguetta; la rotella sul pannello lo scorre.
        let (ih, n, at) = match tab {
            0 => (step, (self.pages as i32 + cols - 1) / cols, self.page as i32 / cols),
            1 => (th.row_h, heads.len() as i32, cur.unwrap_or(0) as i32),
            _ => (th.row_h, marks.len() as i32, marks.iter().position(|&k| k == self.page).unwrap_or(0) as i32),
        };
        if self.side_at != (tab, self.page) {
            (self.side_at, self.side_off) = ((tab, self.page), at * ih + ih / 2 - l.h / 2);
        }
        self.side_off = self.side_off.clamp(0, (n * ih + 8 - l.h).max(0));
        let y0 = l.y + 4 - self.side_off;
        let oc = p.clip_to(l);
        let row = |i: i32| Rect::new(l.x + 6, y0 + i * th.row_h, l.w - 12, th.row_h);
        let ty = |r: Rect| r.y + (r.h - th.fs * 5 / 4) / 2;
        match tab {
            0 => {
                // Miniature: la pagina in scala, le righe come tratti.
                let x0 = l.x + (l.w - cols * (mw + 24) + 24) / 2;
                let at = |k: usize| Rect::new(x0 + k as i32 % cols * (mw + 24), y0 + 4 + k as i32 / cols * step, mw, mh);
                for k in 0..self.pages {
                    let r = at(k);
                    if r.y > l.b() || r.b() + step < l.y {
                        continue;
                    }
                    if k == self.page {
                        p.rrect(r.inset(-3), 4, th.accent);
                    }
                    p.fill(r.inset(-1), th.sep);
                    p.fill(r, th.window);
                    if self.marks.contains(&k) {
                        p.fill(Rect::new(r.r() - 12, r.y, 5, 10), th.accent);
                    }
                    p.text_center(Rect::new(r.x, r.b() + 4, r.w, th.fs_small + 4), th.fs_small, &format!("{}", k + 1), th.text2, Weight::Regular);
                    self.hits.push((Rect::new(r.x, r.y, r.w, step).intersect(&l), Err(Go::Page(k))));
                }
                let (m, k) = (margin(pw), |v: i32| v * mw / pw);
                for rw in &self.rows {
                    let r = at(rw.page);
                    let (t, st) = &self.lines[rw.line];
                    let n = t[rw.a..rw.b].chars().count() as i32;
                    if n > 0 && r.y < l.b() && r.b() > l.y {
                        let size = style(*st, body).0;
                        let bar = Rect::new(r.x + k(m), r.y + k(m + rw.y), k(n * size / 2).min(k(pw - 2 * m)).max(2), (k(size) * 2 / 3).max(1));
                        p.fill(bar, fade(th.text, if (1..MONO).contains(st) { 140 } else { 60 }));
                    }
                }
            }
            1 => {
                // Sommario: i titoli rientrati per livello, la pagina a destra; acceso quello in corso.
                for (i, &(line, lv, pg, padre)) in heads.iter().enumerate() {
                    let r = row(i as i32);
                    if r.y > l.b() || r.b() < l.y {
                        continue;
                    }
                    let fg = ui::riga(p, r, cur == Some(i), false, &th);
                    let aperto = padre.then(|| !self.piegati.contains(&line));
                    let (freccia, x) = crate::elenco::ramo(p, cx.icons, r, lv as i32 - 1, aperto, cur == Some(i), if cur == Some(i) { fg } else { th.text2 }, &th);
                    let n = format!("{}", pg + 1);
                    let nw = p.text_w(th.fs_small, &n);
                    p.text_fit(x, ty(r), th.fs, &self.lines[line].0, fg, r.r() - x - 20 - nw, if lv == 1 { Weight::Bold } else { Weight::Regular });
                    p.text(r.r() - 12 - nw, ty(r), th.fs_small, &n, if cur == Some(i) { fg } else { th.text3 });
                    self.hits.push((r.intersect(&l), Err(Go::At(line, 0))));
                    if padre {
                        self.frecce.push((freccia.intersect(&l), line));
                    }
                }
                if heads.is_empty() {
                    p.text_fit(l.x + 16, l.y + 12, th.fs_small, say("Il documento non ha titoli", "The document has no headings"), th.text3, l.w - 32, Weight::Regular);
                }
            }
            _ => {
                for (i, &k) in marks.iter().enumerate() {
                    let r = row(i as i32);
                    let first = self.rows.iter().find(|r| r.page == k && r.b > r.a).map_or("", |r| &self.lines[r.line].0[r.a..r.b]);
                    let t = format!("{} {}", say("Pagina", "Page"), k + 1);
                    let x = r.x + 8 + p.text_ex(r.x + 8, ty(r), th.fs, &t, th.text, Face::Ui, Weight::Regular) + 8;
                    p.text_fit(x, ty(r), th.fs_small, first, th.text3, r.r() - x - 8, Weight::Regular);
                    self.hits.push((r.intersect(&l), Err(Go::Page(k))));
                }
                if marks.is_empty() {
                    p.text_fit(l.x + 16, l.y + 12, th.fs_small, say("Nessun segnalibro: Ctrl+B segna la pagina", "No bookmarks: Ctrl+B marks the page"), th.text3, l.w - 32, Weight::Regular);
                }
            }
        }
        p.restore(oc);
    }

    /// Cerca verso la fine o verso l'inizio dal risultato di prima, ricominciando dall'altra parte.
    fn find_step(&mut self, back: bool) {
        let Some(f) = &mut self.find else { return };
        let n = f.text.text.to_ascii_lowercase();
        let all: Vec<(usize, usize)> = self.lines.iter().enumerate().flat_map(|(i, l)| l.0.to_ascii_lowercase().match_indices(&n).map(|(b, _)| (i, b)).collect::<Vec<_>>()).filter(|_| !n.is_empty()).collect();
        let k = match f.hit {
            _ if all.is_empty() => {
                (f.hit, f.count) = (None, Some((0, 0)));
                return;
            }
            Some(h) if back => all.iter().rposition(|&x| x < h).unwrap_or(all.len() - 1),
            Some(h) => all.iter().position(|&x| x > h).unwrap_or(0),
            None if back => all.len() - 1,
            None => 0,
        };
        (f.hit, f.count, self.go) = (Some(all[k]), Some((k + 1, all.len())), Some(Go::At(all[k].0, all[k].1)));
    }

    pub fn head(&self) -> Vec<MenuItem> {
        vec![
            MenuItem::new("Segnalibro", "Ctrl B", 628).sym(Sym::Star).on(self.marks.contains(&self.page)),
        ]
    }

    /// La casella di Cerca del titolo: il testo e «k di n».
    pub fn cerca(&self) -> (TextField, String) {
        let f = self.find.as_ref();
        let stato = match f.and_then(|f| f.count) {
            Some((0, _)) => say("Nessun risultato", "No results").into(),
            Some((k, n)) => format!("{} {} {}", k, say("di", "of"), n),
            None => String::new(),
        };
        (f.map(|f| f.text.clone()).unwrap_or_default(), stato)
    }

    /// Mentre scrivi va al primo risultato; Invio al successivo, Maiusc+Invio al precedente, Esc chiude.
    pub fn cerca_key(&mut self, k: Key, m: Mods) {
        let f = self.find.get_or_insert_with(|| Find { text: TextField::default(), hit: None, count: None });
        match k {
            Key::Esc => self.find = None,
            Key::Enter => self.find_step(m.shift),
            _ if f.text.key(k, m) => {
                (f.hit, f.count) = (None, None);
                if !f.text.text.is_empty() {
                    self.find_step(false);
                }
            }
            _ => {}
        }
    }

    pub fn menus(&self) -> Vec<Menu> {
        let side = |k: u8| self.side == Some(k);
        vec![
            (
                "Vai",
                vec![
                    MenuItem::new("Pagina precedente", "←", 620).sym(Sym::Back),
                    MenuItem::new("Pagina successiva", "→", 621).sym(Sym::Forward),
                    MenuItem::new("Prima pagina", "Inizio", 622),
                    MenuItem::new("Ultima pagina", "Fine", 623),
                    MenuItem::sep(),
                    MenuItem::new("Segna la pagina", "Ctrl B", 628).sym(Sym::Star).on(self.marks.contains(&self.page)),
                ],
            ),
            (
                "Modifica",
                vec![
                    MenuItem::new("Copia il testo della pagina", "Ctrl C", 636).sym(Sym::Copy),
                    MenuItem::new("Cerca", "Ctrl F", 629).sym(Sym::Search),
                    MenuItem::new("Trova successivo", "F3", 630),
                    MenuItem::new("Trova precedente", "Maiusc F3", 631),
                ],
            ),
            (
                "Vista",
                vec![
                    MenuItem::new("Pannello laterale", "F9", 624).sym(Sym::Columns).on(self.side.is_some()),
                    MenuItem::new("Miniature", "", 625).on(side(0)),
                    MenuItem::new("Sommario", "", 626).on(side(1)),
                    MenuItem::new("Segnalibri", "", 627).on(side(2)),
                    MenuItem::sep(),
                    MenuItem::new("Zoom avanti", "Ctrl +", 632).sym(Sym::Plus),
                    MenuItem::new("Zoom indietro", "Ctrl -", 633).sym(Sym::Minus),
                    MenuItem::new("Adatta alla larghezza", "Ctrl 0", 634),
                    MenuItem::new("Presentazione", "Ctrl Maiusc P", 635).sym(Sym::Slideshow),
                    MenuItem::sep(),
                    MenuItem::new("Mostra nella cartella", "", 605).sym(Sym::Folder),
                ],
            ),
        ]
    }

    /// Voci del ☰ e dei tasti; `false` per quelle che non sono del documento.
    pub fn menu(&mut self, cx: &mut Ctx, id: u16) -> bool {
        let last = self.pages - 1;
        let to = |d: &mut Doc, k: usize| {
            if d.present {
                d.page = k.min(last);
            } else {
                d.go = Some(Go::Page(k.min(last)));
            }
        };
        match id {
            620 => to(self, self.page.saturating_sub(1)),
            621 => to(self, self.page + 1),
            622 => to(self, 0),
            623 => to(self, last),
            624 => self.side = if self.side.is_some() { None } else { Some(0) },
            625..=627 => self.side = Some((id - 625) as u8),
            628 => match self.marks.iter().position(|&k| k == self.page) {
                Some(i) => _ = self.marks.remove(i),
                None => self.marks.push(self.page),
            },
            629 => cx.reqs.push(Req::Cerca(true)),
            630 | 631 if self.find.is_some() => self.find_step(id == 631),
            632..=634 => {
                self.zoom = match id {
                    632 => (self.zoom * 5 / 4).min(400),
                    633 => (self.zoom * 4 / 5).max(40),
                    _ => 100,
                };
                self.go = Some(Go::Page(self.page));
            }
            635 => {
                // L'impaginazione cambia: si riparte dalla prima riga della pagina in corso.
                self.present = !self.present;
                self.go = self.rows.iter().find(|r| r.page == self.page).map(|r| Go::At(r.line, r.a));
                cx.reqs.push(Req::Full(self.present));
            }
            636 => {
                let mut ls: Vec<usize> = self.rows.iter().filter(|r| r.page == self.page).map(|r| r.line).collect();
                ls.dedup();
                let t: Vec<&str> = ls.iter().map(|&i| self.lines[i].0.as_str()).collect();
                (*cx.clip, self.copied) = (t.join("\n"), Some(cx.now_ms));
            }
            _ => return false,
        }
        true
    }

    /// Tasti di Okular; in presentazione frecce, spazio e Invio sfogliano, Esc esce.
    pub fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let lower = match k {
            Key::Char(c) => Key::Char(c.to_ascii_lowercase()),
            k => k,
        };
        let ctrl = m.ctrl && !m.sup;
        let id = match lower {
            Key::F(9) => 624,
            Key::Char('b') if ctrl => 628,
            Key::Char('f') if ctrl && !m.shift => 629,
            Key::F(3) => 630 + m.shift as u16,
            Key::Char('+') if ctrl => 632,
            Key::Char('-') if ctrl => 633,
            Key::Char('0') if ctrl => 634,
            Key::Char('p') if ctrl && m.shift => 635,
            Key::Char('c') if ctrl && !m.shift => 636,
            Key::Esc if self.present => 635,
            Key::Left | Key::Up | Key::PgUp | Key::Backspace if self.present => 620,
            Key::Right | Key::Down | Key::PgDn | Key::Char(' ') | Key::Enter if self.present => 621,
            Key::Left => 620,
            Key::Right => 621,
            Key::Home => 622,
            Key::End => 623,
            Key::Up | Key::Down | Key::PgUp | Key::PgDn | Key::Char(' ') => {
                let page = matches!(k, Key::PgUp | Key::PgDn | Key::Char(' ')) as i32 * (self.pg.1 / 2) + 48;
                self.scroll += if matches!(k, Key::Up | Key::PgUp) || k == Key::Char(' ') && m.shift { -page } else { page };
                return true;
            }
            _ => return false,
        };
        self.menu(cx, id)
    }

    pub fn down(&mut self, x: i32, y: i32) {
        if self.present {
            self.page = (self.page + 1).min(self.pages - 1);
            return;
        }
        if let Some(&(_, l)) = self.frecce.iter().find(|h| h.0.contains(x, y)) {
            match self.piegati.iter().position(|&p| p == l) {
                Some(i) => _ = self.piegati.remove(i),
                None => self.piegati.push(l),
            }
            return;
        }
        match self.hits.iter().find(|h| h.0.contains(x, y)).map(|h| h.1) {
            Some(Ok(t)) => self.side = Some(t),
            Some(Err(g)) => {
                self.go = Some(g);
                if self.narrow {
                    self.side = None;
                }
            }
            None => self.grab = Some((x, y, self.scroll, self.pan)),
        }
    }

    pub fn drag(&mut self, x: i32, y: i32) {
        if let Some((x0, y0, s, pan)) = self.grab {
            (self.scroll, self.pan) = (s - (y - y0), pan + x - x0);
        }
    }

    pub fn up(&mut self) {
        self.grab = None;
    }

    pub fn wheel(&mut self, x: i32, y: i32, d: i32) {
        if self.side.is_some() && self.side_r.contains(x, y) {
            self.side_off -= d * 48;
        } else if self.present {
            self.page = (self.page as i32 - d.signum()).clamp(0, self.pages as i32 - 1) as usize;
        } else {
            self.scroll -= d * 48;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn nota_markdown_a_pagine() {
        let v = super::markdown("---\nstato: x\n---\n# Alba\n\nUn **forte** [[Mercato]].\n\n- [ ] prova\n- uno\n\n```\nfn a()\n```\n\n| A | B |\n|---|---|\n| 1 | 2 |\n");
        let t: alloc::vec::Vec<(&str, u8)> = v.iter().map(|l| (l.0.as_str(), l.1)).collect();
        assert_eq!(t, [("Alba", 1), ("", 0), ("Un forte Mercato.", 0), ("", 0), ("[ ] prova", 0), ("• uno", 0), ("", 0), ("fn a()", super::MONO), ("", 0), ("A   ·   B", 0), ("1   ·   2", 0)]);
    }
}
