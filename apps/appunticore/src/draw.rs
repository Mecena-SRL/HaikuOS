//! Disegno a comandi (formato di `desk/src/apps/iso.rs`) e dichiarazione.
use super::*;
use haiku_md::vault::{Layout, View};
use haiku_md::{Block, Span, Val, BOLD, CELL, CODE, EMBED, IMAGE, ITALIC, LINK, MARK, MATH, STRIKE, TAG, WIKI};
use haiku_testo::draw::{onda, vuoto, cerca, item, menu, nums, put_str, suggeriti, suggerito, unisci, verb, Lato, P_LETTERE, S_CARTELLA, S_CERCA, S_ETICHETTA, S_LEGAMI, S_SPUNTA, S_TESTO};

// Le coordinate negative si fermano a 0: quel che esce in alto si taglia qui.
pub(crate) fn rect(o: &mut Vec<u8>, mut r: [i32; 4], rad: u8, c: u8) {
    if r[1] < 0 {
        r[3] += r[1];
        r[1] = 0;
    }
    haiku_testo::draw::rect(o, r, rad, c);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn label(o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: u8, c: u8, st: u8, s: &str) {
    if y >= 0 {
        haiku_testo::draw::label(o, x, y, w, fs, c, st, s);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn line(o: &mut Vec<u8>, x: i32, y: i32, fs: u8, c: u8, st: u8, caret: u16, s: &str) {
    if y >= 0 {
        haiku_testo::draw::line(o, x, y, fs, c, st, caret, s);
    }
}

pub(crate) const WINDOW: u8 = 0;
pub(crate) const TEXT: u8 = 1;
pub(crate) const TEXT2: u8 = 2;
pub(crate) const SEP: u8 = 3;
pub(crate) const ACCENT: u8 = 5;
pub(crate) const FIELD: u8 = 8;
pub(crate) const SIDEBAR: u8 = 11;
pub(crate) const TEXT3: u8 = 12;
pub(crate) const YELLOW: u8 = 13;
pub(crate) const PICK: u8 = 14;
pub(crate) const GOOD: u8 = 19;
pub(crate) const GOOD_SOFT: u8 = 22;
pub(crate) const SEAL: u8 = 20;

pub(crate) fn circle(o: &mut Vec<u8>, x: i32, y: i32, r: i32, c: u8) {
    if y < r {
        return;
    }
    o.push(4);
    nums(o, &[x, y]);
    o.extend_from_slice(&[r.clamp(1, 255) as u8, c]);
}

/// Valore a schermo; i numeri all'italiana (1.234,5), al più due decimali.
pub(crate) fn numero(v: &Val) -> String {
    let Val::Num(n) = v else { return v.show() };
    let c = (n.abs() * 100.0 + 0.5) as u64;
    let (int, dec) = (c / 100, c % 100);
    let mut s = String::new();
    for (k, ch) in format!("{int}").chars().rev().enumerate() {
        if k > 0 && k % 3 == 0 {
            s.push('.');
        }
        s.push(ch);
    }
    let mut s: String = s.chars().rev().collect();
    if *n < 0.0 && c > 0 {
        s.insert(0, '-');
    }
    if dec > 0 {
        s.push_str(&format!(",{:02}", dec).trim_end_matches('0'));
    }
    s
}

/// Testo dell'utente: mai tradotto (bit 2), tagliato coi puntini in `w` (bit 3).
pub(crate) fn user(o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32, c: u8, bold: bool, s: &str) {
    label(o, x, y, w, fs as u8, c, 4 | if w > 0 { 8 } else { 0 } | bold as u8, s);
}

/// Un pezzo di riga da disegnare: testo, stile della riga (bit di `line`), colore, sfondo, link.
struct Piece {
    s: String,
    st: u8,
    c: u8,
    bg: u8,
    link: String,
    size: i32,
}

impl Appunti {
    fn width(&self, p: &Piece) -> i32 {
        if p.st & 1 != 0 {
            let m = self.t.m;
            return p.s.chars().count() as i32 * m.adv64 * p.size / (m.fs.max(1) * 64);
        }
        self.tw((p.st & 32 != 0) as usize, p.size, p.st & 4 != 0, &p.s)
    }

    /// Tratti → pezzi a parole (lo spazio resta attaccato alla parola prima).
    fn pieces(&self, spans: &[Span], size: i32, st0: u8, c0: u8) -> Vec<Piece> {
        let mut v = Vec::new();
        for sp in spans {
            let mut st = if sp.st & CODE != 0 { 1 } else { st0 };
            st |= if sp.st & BOLD != 0 { 4 } else { 0 } | if sp.st & (ITALIC | MATH) != 0 { 8 } else { 0 } | if sp.st & (LINK | WIKI | EMBED) != 0 { 16 } else { 0 };
            let link = sp.st & (LINK | WIKI | EMBED | TAG) != 0;
            let c = if link { ACCENT } else if sp.st & STRIKE != 0 { TEXT3 } else { c0 };
            let bg = if sp.st & MARK != 0 { YELLOW } else if sp.st & CODE != 0 { FIELD } else if sp.st & TAG != 0 { PICK } else { 255 };
            let size = if sp.st & CODE != 0 { size * 9 / 10 } else { size };
            let mut w = String::new();
            for ch in sp.text.chars() {
                w.push(ch);
                if ch == ' ' || ch == '\n' {
                    v.push(Piece { s: core::mem::take(&mut w), st, c, bg, link: if link { sp.link.clone() } else { String::new() }, size });
                }
            }
            if !w.is_empty() {
                v.push(Piece { s: w, st, c, bg, link: if link { sp.link.clone() } else { String::new() }, size });
            }
        }
        v
    }

    /// Testo a capo per parole in `[x, x+w)` da `y`: torna la y sotto l'ultima riga.
    pub(crate) fn flow(&mut self, o: &mut Vec<u8>, spans: &[Span], x: i32, mut y: i32, w: i32, size: i32, st0: u8, c0: u8, strike: bool) -> i32 {
        let lh = size * 16 / 10;
        let ps = self.pieces(spans, size, st0, c0);
        let vh = self.t.m.h;
        let mut i = 0;
        while i < ps.len() {
            // Pezzi che entrano nella riga.
            let (mut j, mut lw) = (i, 0);
            while j < ps.len() {
                let pw = self.width(&ps[j]);
                if j > i && lw + pw - self.tw(0, size, false, " ") * ps[j].s.ends_with(' ') as i32 > w || j > i && ps[j - 1].s.ends_with('\n') {
                    break;
                }
                lw += pw;
                j += 1;
            }
            if y + lh > 0 && y < vh {
                let mut cx = x;
                let mut k = i;
                while k < j {
                    // Pezzi di fila con lo stesso stile: un comando solo.
                    let mut s = String::new();
                    let mut e = k;
                    while e < j && ps[e].st == ps[k].st && ps[e].c == ps[k].c && ps[e].bg == ps[k].bg && ps[e].link == ps[k].link && ps[e].size == ps[k].size {
                        s.push_str(ps[e].s.trim_end_matches('\n'));
                        e += 1;
                    }
                    let p = Piece { s, st: ps[k].st, c: ps[k].c, bg: ps[k].bg, link: ps[k].link.clone(), size: ps[k].size };
                    let pw = self.width(&p);
                    let tw = self.width(&Piece { s: String::from(p.s.trim_end()), link: String::new(), ..p });
                    let ty = y + (lh - size * 5 / 4) / 2 + (size - p.size) / 2;
                    if p.bg != 255 {
                        let pill = if p.bg == PICK { (p.size * 5 / 8 + 1) as u8 } else { 4 };
                        rect(o, [cx - 3, ty - 1, tw + 6, p.size * 5 / 4 + 2], pill, p.bg);
                    }
                    line(o, cx, ty, p.size.clamp(1, 255) as u8, p.c, p.st, u16::MAX, &p.s);
                    if strike {
                        rect(o, [cx, ty + p.size * 2 / 3, tw, 1], 0, TEXT3);
                    }
                    if !p.link.is_empty() {
                        self.hits.push(([cx, y, pw, lh], Hit::Link(p.link.trim_start_matches('#').into())));
                        if p.st & 16 == 0 && p.link.starts_with(char::is_alphanumeric) && p.bg == PICK {
                            // Etichetta: si apre il filtro.
                            let t = p.s.trim().trim_start_matches('#').to_lowercase();
                            self.hits.pop();
                            self.hits.push(([cx, y, pw, lh], Hit::Filter(Filter::Tag(t))));
                        }
                    }
                    cx += pw;
                    k = e;
                }
            }
            y += lh;
            i = j;
        }
        if ps.is_empty() { y + lh } else { y }
    }

    /// Righe del sorgente a vista, a capo per lettere, col cursore e la selezione.
    pub(crate) fn raw_rows(&mut self, o: &mut Vec<u8>, rows: core::ops::Range<usize>, x: i32, mut y: i32, w: i32, size: i32) -> i32 {
        let lh = size * 16 / 10;
        let sel = self.t.sel();
        for r in rows {
            let l: Vec<char> = self.t.lines[r].chars().collect();
            // Pezzi a capo: inizio di ogni riga a video.
            let mut cuts = alloc::vec![0];
            let mut acc = 0;
            for (i, ch) in l.iter().enumerate() {
                let cw = self.tw(0, size, false, ch.encode_utf8(&mut [0; 4]));
                let from = *cuts.last().unwrap();
                if acc + cw > w && i > from {
                    // A capo dopo l'ultimo spazio, se c'è; altrimenti nella parola.
                    let at = l[from..i].iter().rposition(|&c| c == ' ').map_or(i, |p| from + p + 1);
                    cuts.push(at);
                    acc = self.tw(0, size, false, &l[at..i].iter().collect::<String>());
                }
                acc += cw;
            }
            let sbagli = self.t.sbagli(r);
            for (k, &a) in cuts.iter().enumerate() {
                let b = cuts.get(k + 1).copied().unwrap_or(l.len());
                let s: String = l[a..b].iter().collect();
                let base = self.tw(0, size, false, &l[..a].iter().collect::<String>());
                let ty = y + (lh - size * 5 / 4) / 2;
                if let Some((p, q)) = sel {
                    let from = if (p.row, p.col) <= (r, a) { a } else if p.row == r { p.col.min(b) } else { b };
                    let to = if (q.row, q.col) >= (r, b) { b } else if q.row == r { q.col.max(a) } else { a };
                    if from < to {
                        let x0 = self.tw(0, size, false, &l[a..from].iter().collect::<String>());
                        let x1 = self.tw(0, size, false, &l[a..to].iter().collect::<String>());
                        let r = [x + x0, y, (x1 - x0).max(3), lh];
                        rect(o, r, 0, PICK);
                        self.scelta = Some(unisci(self.scelta, r));
                    }
                }
                let here = self.t.cur.row == r && (self.t.cur.col >= a && self.t.cur.col < b || self.t.cur.col == b && k + 1 == cuts.len());
                let caret = if here { (self.t.cur.col - a) as u16 } else { u16::MAX };
                if here {
                    self.caret_y = Some((y, lh));
                    if let Some(p) = self.slash.filter(|p| p.row == r && p.col >= a) {
                        self.slash_r = [x + self.tw(0, size, false, &l[a..p.col.min(l.len())].iter().collect::<String>()), y, 1, lh];
                    }
                }
                if y + lh > 0 && y < self.t.m.h {
                    line(o, x, ty, size as u8, TEXT, 0, caret, &s);
                    for n in &sbagli {
                        let (c0, c1) = (n.da.max(a), n.a.min(b));
                        if c0 < c1 {
                            let x0 = self.tw(0, size, false, &l[a..c0].iter().collect::<String>());
                            let x1 = self.tw(0, size, false, &l[a..c1].iter().collect::<String>());
                            onda(o, x + x0, y + lh - 2, x1 - x0);
                        }
                    }
                }
                self.hits.push(([x - 40, y, w + 80, lh], Hit::Row(r, base, size)));
                y += lh;
            }
        }
        y
    }

    /// Disegno dell'area.
    pub fn paint(&mut self, o: &mut Vec<u8>) {
        self.paint_once(o);
        // Il cursore resta in vista dopo un tasto (non dopo la rotella).
        let key = (self.t.ver, self.t.cur.row, self.t.cur.col, self.cur.unwrap_or(usize::MAX));
        if key != self.followed {
            self.followed = key;
            if let Some((y, h)) = self.caret_y {
                let vh = self.t.m.h;
                // Con «Trova» aperto il cursore resta sopra la sua riga.
                let low = if self.find.is_some() { self.t.m.fs * 2 + 30 } else { 8 };
                let d = if y < 8 { y - 8 } else if y + h > vh - low { y + h - vh + low } else { 0 };
                if d != 0 {
                    self.scroll[1] = (self.scroll[1] + d).max(0);
                    self.paint_once(o);
                }
            }
        }
    }

    fn paint_once(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        self.images.clear();
        (self.caret_y, self.scelta) = (None, None);
        let m = self.t.m;
        let (w, h, fs) = (m.w, m.h, m.fs.max(8));
        rect(o, [0, 0, w, h], 0, WINDOW);
        let narrow = self.narrow();
        let side = self.posti().larghi(&m)[0];
        let list = if self.focus { 0 } else if narrow { if self.page_note && self.cur.is_some() { 0 } else { w } } else { fs * 19 };
        if side > 0 {
            self.side(o, [0, 0, side, h], fs);
        }
        if list > 0 {
            self.list_pane(o, [side, 0, list, h], fs);
        }
        let x = side + list;
        if x < w {
            if list > 0 {
                rect(o, [x, 0, 1, h], 0, SEP);
            }
            let pane = [x + (list > 0) as i32, 0, w - x - (list > 0) as i32, h];
            self.note_pane(o, pane, fs);
            self.find_bar(o, pane, fs);
        }
        if let Some((_, col)) = self.posti().sopra(&m) {
            self.posti.velo(o, &m);
            self.hits.clear();
            self.images.clear();
            self.side(o, col, fs);
        }
    }

    fn side(&mut self, o: &mut Vec<u8>, col: [i32; 4], fs: i32) {
        let n = self.hits.len();
        let mut l = self.posti.barra(o, col, &self.t.m);
        let (x, w) = (l.r[0] + 6, l.r[2] - 12);
        // Il Diario di oggi: la porta d'ingresso.
        let card = [x, l.y, w, fs * 4 + 6];
        rect(o, card, 8, ACCENT);
        let day = self.today.get(8..10).unwrap_or("").trim_start_matches('0');
        label(o, x + 12, l.y + 6, 0, (fs * 2 + 2) as u8, WINDOW, 4, day);
        label(o, x + 12, l.y + fs * 2 + 12, 0, fs as u8, WINDOW, 1, "Diario di oggi");
        self.hits.push((card, Hit::Today));
        l.y += card[3] + 8;
        // La Cerca è quella del titolo; qui solo dove il titolo non ce l'ha.
        if !self.cerca {
            let r = l.voce(o, (S_CERCA, 0), "Cerca", "Ctrl K", 0);
            self.hits.push((r, Hit::Filter(Filter::Search(String::new()))));
        }
        let fl = self.filter.clone();
        let mut voce = |o: &mut Vec<u8>, l: &mut Lato, s: u8, t: &str, n: usize, f: Filter, st: u8| {
            let r = l.voce(o, (s, 0), t, &format!("{n}"), st | (fl == f) as u8);
            self.hits.push((r, Hit::Filter(f)));
        };
        let tasks = self.vault.notes.iter().filter(|e| e.open > 0).count();
        voce(o, &mut l, S_TESTO, "Tutte le note", self.notes.len(), Filter::All, 0);
        voce(o, &mut l, S_SPUNTA, "Task", tasks, Filter::Tasks, 0);
        // Grafo: una vista, non un filtro.
        let r = l.voce(o, (S_LEGAMI, 0), "Grafo", "Ctrl G", self.show_graph as u8);
        self.hits.push((r, Hit::Graph));
        let folders = self.folders();
        let tags = self.vault.tags();
        let mut voce = |o: &mut Vec<u8>, l: &mut Lato, s: u8, t: &str, n: usize, f: Filter| {
            let r = l.voce(o, (s, 0), t, &format!("{n}"), 2 | (fl == f) as u8);
            self.hits.push((r, Hit::Filter(f)));
        };
        if !folders.is_empty() {
            l.occhiello("Cartelle");
            for (d, n) in folders {
                voce(o, &mut l, S_CARTELLA, &d, n, Filter::Folder(d.clone()));
            }
        }
        if !tags.is_empty() {
            l.occhiello("Etichette");
            for (t, n) in tags.iter().filter(|t| !t.0.contains('/')) {
                voce(o, &mut l, S_ETICHETTA, t, *n as usize, Filter::Tag(t.clone()));
            }
        }
        self.posti.fine(o, l, &mut self.hits[n..]);
    }

    fn list_pane(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        let (x, w) = (r[0], r[2]);
        let title = match &self.filter {
            Filter::All => String::from("Tutte le note"),
            Filter::Tasks => String::from("Task"),
            Filter::Folder(f) => f.clone(),
            Filter::Tag(t) => format!("#{t}"),
            Filter::Search(_) => String::from("Cerca"),
        };
        let items = self.list();
        let mut y = 12;
        user(o, x + 16, y, w - 32, fs + 5, TEXT, true, &title);
        y += fs * 2 + 8;
        if let (Filter::Search(q), false) = (&self.filter, self.cerca) {
            let f = [x + 12, y, w - 24, fs * 2 + 4];
            rect(o, f, (fs + 2) as u8, FIELD);
            let shown = if q.is_empty() && !self.searching { "Scrivi per cercare" } else { q };
            line(o, x + 24, y + fs / 2, fs as u8, if q.is_empty() { TEXT3 } else { TEXT }, 0, if self.searching { q.chars().count() as u16 } else { u16::MAX }, shown);
            y += f[3] + 8;
        }
        let ih = fs * 4 + 20;
        let top = y;
        let sel = if self.narrow() || self.searching { items.get(self.sel_list).copied() } else { self.cur };
        self.scroll[0] = self.scroll[0].min((items.len() as i32 * ih - (r[3] - top)).max(0));
        for (k, &i) in items.iter().enumerate() {
            let yy = top + k as i32 * ih - self.scroll[0];
            if yy + ih < top || yy > r[3] {
                continue;
            }
            let e = &self.vault.notes[i];
            let card = [x + 8, yy, w - 16, ih - 4];
            // In alto, a metà sotto il bordo, la carta comincia dal bordo.
            let su = card[1].min(0);
            haiku_testo::draw::scelta(o, [card[0], card[1] - su, card[2], card[3] + su], sel == Some(i));
            let t = e.note.title();
            let name = if t.is_empty() { e.name().trim_end_matches(".canvas") } else { &t };
            let pin = self.pinned(i);
            user(o, x + 20, yy + 8, w - 40 - if pin { 14 } else { 0 }, fs + 1, TEXT, true, name);
            if pin {
                circle(o, x + w - 24, yy + 8 + fs * 5 / 8, 4, ACCENT);
            }
            let board = e.path.ends_with(".canvas");
            let src = self.notes.iter().find(|n| n.0 == e.path).map_or("", |n| n.1.as_str());
            let snip = if locked(src) {
                String::from("Cifrata")
            } else if board {
                let c = haiku_md::canvas::Canvas::parse(src);
                format!("Lavagna · {} schede, {} frecce", c.nodes.len(), c.edges.len())
            } else {
                e.note.blocks.iter().find(|b| matches!(b.kind, BK::P | BK::Item(..))).map(Block::text).unwrap_or_default()
            };
            user(o, x + 20, yy + fs * 2 + 2, w - 40, fs - 1, if board { ACCENT } else { TEXT2 }, false, &snip);
            let mut bx = x + 20;
            let by = yy + fs * 3 + 9;
            if let Some(tag) = e.tags.first() {
                let tw = self.tw(0, fs - 2, true, tag) + 14;
                rect(o, [bx, by - 1, tw, fs + 3], 6, PICK);
                user(o, bx + 7, by, tw, fs - 2, ACCENT, true, tag);
                bx += tw + 8;
            }
            let tasks = e.note.tasks();
            if !tasks.is_empty() {
                user(o, bx, by, 0, fs - 2, TEXT3, false, &format!("task {} di {}", tasks.iter().filter(|t| t.1).count(), tasks.len()));
            } else if e.path.contains('/') {
                user(o, bx, by, w - 40 - (bx - x), fs - 2, TEXT3, false, e.path.rsplit_once('/').map_or("", |p| p.0));
            }
            let j = self.notes.iter().position(|n| n.0 == e.path).unwrap_or(i);
            self.hits.push((card, Hit::Note(j)));
        }
        if items.is_empty() {
            let (k, t, f) = if matches!(self.filter, Filter::Search(_)) { (S_CERCA, "Nessuna nota trovata", "Prova con un'altra parola.") } else { (S_TESTO, "Nessuna nota qui", "") };
            vuoto(o, &self.t.m, [x, top, w, r[3] - top], k, t, f, "");
        }
    }

    /// La riga di «Trova», ferma in fondo alla nota.
    fn find_bar(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        let Some(q) = self.find.clone() else { return };
        let h = fs * 2 + 10;
        let w = (r[2] - 24).min(fs * 30);
        let [x, y] = [r[0] + (r[2] - w) / 2, r[1] + r[3] - h - 8];
        rect(o, [x, y, w, h], 12, SEP);
        rect(o, [x + 1, y + 1, w - 2, h - 2], 11, FIELD);
        let ty = y + (h - fs * 5 / 4) / 2;
        line(o, x + 14, ty, fs as u8, TEXT, 0, q.chars().count() as u16, &q);
        let v = self.found();
        let count = match v.iter().position(|&m| m == self.here()) {
            _ if q.is_empty() => String::from("Trova nella nota"),
            Some(k) => format!("{} di {}", k + 1, v.len()),
            None => String::from("Nessun risultato"),
        };
        label(o, x + w / 2, ty, w / 2 - 14, (fs - 1) as u8, TEXT3, 2 | 4, &count);
        self.hits.push(([x, y, w, h], Hit::Find));
    }

    fn note_pane(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        if self.show_graph {
            return self.graph_pane(o, r, fs);
        }
        if self.is_board() {
            return self.board_pane(o, r, fs);
        }
        let Some(ci) = self.cur else {
            let b = vuoto(o, &self.t.m, r, S_TESTO, "Nessuna nota aperta", "Scegline una dall'elenco, o comincia da un foglio bianco.", "Nuova nota");
            self.hits.push((b, Hit::New));
            return;
        };
        let narrow = self.narrow();
        if let Some((mode, s)) = &self.pw {
            return self.pw_card(o, r, fs, *mode, s.chars().count());
        }
        let colw = (r[2] - if narrow { 32 } else { 64 }).min(fs * if self.focus { 44 } else { 52 });
        let x = r[0] + (r[2] - colw) / 2;
        let mut y = 20 - self.scroll[1];
        if narrow && !self.focus {
            label(o, r[0] + 14, y, 0, (fs + 1) as u8, ACCENT, 1, "‹ Note");
            self.hits.push(([r[0], y - 8, fs * 7, fs * 2 + 8], Hit::Back));
            y += fs * 2 + 4;
        }
        let y0 = y;
        if self.focus {
            label(o, x, y, colw, (fs - 1) as u8, TEXT3, 0, "Focus · Esc per uscire");
        } else if let Some(s) = &self.ren {
            rect(o, [x, y - 4, colw, fs * 2 + 4], (fs + 2) as u8, FIELD);
            line(o, x + 12, y + fs / 2 - 4, fs as u8, TEXT, 0, s.chars().count() as u16, s);
            y += fs * 2 + 6;
            let help = if self.ren_err { "Nome già usato o non valido" } else { "Invio conferma · Esc annulla · con / va in una cartella" };
            label(o, x, y, colw, (fs - 2) as u8, if self.ren_err { SEAL } else { TEXT3 }, 0, help);
        } else {
            user(o, x, y, colw, fs - 1, TEXT3, false, &format!("{} · {}", self.notes[ci].0.replace('/', " › "), self.status()));
            self.hits.push(([x, y - 4, colw, fs * 2], Hit::Rename));
        }
        y += fs * 2 + 4;
        // Righe del sorgente: inizio di ogni riga in byte.
        let src = self.notes[ci].1.clone();
        let starts: Vec<usize> = core::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect();
        let row_of = |b: usize| starts.partition_point(|&s| s <= b).saturating_sub(1);
        let cr = self.t.cur.row;
        let body = fs + 4;
        let mut next = 0;
        // Testata: biglietto dei campi, o il sorgente se il cursore è lì.
        let head = self.note.blocks.first().map_or(starts.len(), |b| row_of(b.at.start));
        let fm = src.starts_with("---") && !self.note.props.is_empty();
        if fm {
            let end = (1..starts.len()).find(|&i| src[starts[i]..].starts_with("---")).map_or(0, |i| i + 1).min(head);
            if self.raw || cr < end {
                y = self.raw_rows(o, 0..end, x, y, colw, body - 2) + 8;
            } else {
                let rh = fs * 2 + 6;
                // `fissata` si vede nell'elenco, non nel biglietto dei campi.
                let props: Vec<_> = self.note.props.iter().filter(|p| p.0 != "fissata").cloned().collect();
                let card = [x, y, colw, props.len() as i32 * rh + 2];
                if !props.is_empty() {
                    rect(o, card, 10, SEP);
                    rect(o, [x + 1, y + 1, colw - 2, card[3] - 2], 9, WINDOW);
                }
                for (k, (key, v)) in props.iter().enumerate() {
                    let ry = y + 1 + k as i32 * rh;
                    if k > 0 {
                        rect(o, [x + 1, ry, colw - 2, 1], 0, SEP);
                    }
                    user(o, x + 14, ry + (rh - fs * 5 / 4) / 2, fs * 9, fs, TEXT3, false, key);
                    let vx = x + 14 + fs * 9;
                    let ty = ry + (rh - fs * 5 / 4) / 2;
                    match v {
                        Val::List(l) => {
                            let mut px = vx;
                            for t in l {
                                let tw = self.tw(0, fs - 1, true, t) + 16;
                                rect(o, [px, ty - 2, tw, fs * 5 / 4 + 4], 8, PICK);
                                user(o, px + 8, ty, tw, fs - 1, ACCENT, true, t);
                                px += tw + 6;
                            }
                        }
                        Val::Text(t) if t.starts_with("[[") => user(o, vx, ty, colw - fs * 9 - 28, fs, ACCENT, false, t.trim_matches(['[', ']'])),
                        v => user(o, vx, ty, colw - fs * 9 - 28, fs, TEXT, false, &v.show()),
                    }
                }
                if !props.is_empty() {
                    self.hits.push((card, Hit::Row(1, -1, 0)));
                    y += card[3] + fs + 4;
                }
            }
            next = end;
        }
        let blocks = self.note.blocks.clone();
        let mut in_call = false;
        for (bi, b) in blocks.iter().enumerate() {
            let (a, e) = (row_of(b.at.start), row_of(b.at.end.saturating_sub(1)).max(row_of(b.at.start)));
            // Righe vuote prima del blocco: spazio, o il sorgente se il cursore è lì.
            for rr in next..a {
                if cr == rr || self.raw {
                    y = self.raw_rows(o, rr..rr + 1, x, y, colw, body - 2);
                } else if src[starts[rr]..].starts_with('\n') || rr + 1 == starts.len() {
                    self.hits.push(([x - 40, y, colw + 80, fs / 2 + 4], Hit::Row(rr, -1, 0)));
                    y += fs / 2 + 4;
                }
            }
            next = e + 1;
            if self.raw || (a..=e).contains(&cr) {
                // La riga col cursore tiene la misura del titolo: il «# » compare, la pagina non salta.
                let sz = if let BK::H(l) = &b.kind { [fs * 2 + 8, fs + 9, fs + 5, fs + 3, fs + 2, fs + 1][*l as usize - 1] } else { body - 2 };
                y = self.raw_rows(o, a..e + 1, x, y, colw, sz);
                in_call = false;
                continue;
            }
            let top = y;
            let qx = if b.quote > 0 { fs + 4 } else { 0 };
            if b.quote == 0 {
                in_call = false;
            }
            match &b.kind {
                BK::H(l) => {
                    let size = [fs * 2 + 8, fs + 9, fs + 5, fs + 3, fs + 2, fs + 1][*l as usize - 1];
                    y += if bi == 0 { 0 } else { size / 2 };
                    let spans: Vec<Span> = b.spans.iter().map(|s| Span { st: s.st | BOLD, ..s.clone() }).collect();
                    y = self.flow(o, &spans, x, y, colw, size, 0, TEXT, false) + 2;
                }
                BK::P if b.spans.iter().filter(|s| !s.text.trim().is_empty() || !s.link.is_empty()).count() == 1 && b.spans.iter().any(|s| s.st & IMAGE != 0 || s.st & EMBED != 0 && s.link.contains('.') && !s.link.ends_with(".md")) => {
                    // Immagine o allegato da solo nella riga: riquadro (la scrivania ci disegna la foto) o biglietto.
                    let sp = b.spans.iter().find(|s| s.st & (IMAGE | EMBED) != 0).unwrap();
                    let path = haiku_md::import::unescape(&sp.link);
                    let name = String::from(path.rsplit('/').next().unwrap_or(&path));
                    if is_image(&name) {
                        let h = (colw * 9 / 16).min(fs * 22);
                        rect(o, [x, y, colw, h], 12, SIDEBAR);
                        label(o, x, y + h / 2 - fs, colw, fs as u8, TEXT3, 4, &name);
                        self.images.push(([x, y, colw, h], name.clone()));
                        self.hits.push(([x, y, colw, h], Hit::Attach(name.clone())));
                        y += h + 6;
                        let cap = if sp.text.is_empty() || sp.text == sp.link { name } else { sp.text.clone() };
                        user(o, x, y, colw, fs - 1, TEXT3, false, &cap);
                        y += fs * 2;
                    } else {
                        let h = fs * 3 + 4;
                        rect(o, [x, y, colw, h], 10, SIDEBAR);
                        rect(o, [x + 12, y + 10, fs * 2 - 4, h - 20], 4, ACCENT);
                        let ext = name.rsplit('.').next().unwrap_or("").to_uppercase();
                        label(o, x + 12, y + h / 2 - fs / 2 - 1, fs * 2 - 4, (fs - 5).max(7) as u8, WINDOW, 1 | 4, &ext);
                        user(o, x + fs * 2 + 22, y + (h - fs * 5 / 4) / 2, colw - fs * 7, fs, TEXT, true, &name);
                        label(o, x, y + (h - fs * 5 / 4) / 2, colw - 16, fs as u8, ACCENT, 1 | 2, "Apri");
                        self.hits.push(([x, y, colw, h], Hit::Attach(name)));
                        y += h + fs / 2;
                    }
                }
                BK::P => {
                    let c = if b.quote > 0 && !in_call { TEXT2 } else { TEXT };
                    let mark = o.len();
                    y = self.flow(o, &b.spans, x + qx + in_call as i32 * 8, y, colw - qx - 16 * in_call as i32, body, 32, c, false) + fs / 2;
                    if in_call {
                        // Il fondo va sotto il testo: si mette prima, a misura.
                        let mut bg = Vec::new();
                        rect(&mut bg, [x, top, colw, y - top], 0, GOOD_SOFT);
                        o.splice(mark..mark, bg);
                    }
                    if b.quote > 0 {
                        rect(o, [x, top, 3, y - top - if in_call { 0 } else { fs / 2 }], 1, if in_call { GOOD } else { SEP });
                    }
                }
                BK::Item(d, n, task) => {
                    let ix = x + *d as i32 * fs * 2 + qx;
                    let size = fs + 3;
                    let lh = size * 16 / 10;
                    let tx = ix + fs * 2;
                    match task {
                        0 if *n > 0 => user(o, ix, y + (lh - size * 5 / 4) / 2, fs * 2 - 4, size, TEXT2, false, &format!("{n}.")),
                        0 => circle(o, ix + fs / 2, y + lh / 2, 3, TEXT2),
                        _ => {
                            let (cx, cy, rr) = (ix + fs / 2 + 2, y + lh / 2, fs / 2 + 2);
                            if *task == 2 {
                                circle(o, cx, cy, rr, ACCENT);
                                circle(o, cx, cy, 2, WINDOW);
                            } else {
                                circle(o, cx, cy, rr, TEXT3);
                                circle(o, cx, cy, rr - 2, WINDOW);
                            }
                            self.hits.push(([ix - 6, y, fs * 2 + 2, lh], Hit::Task(a)));
                        }
                    }
                    let c = if *task == 2 { TEXT3 } else { TEXT };
                    self.hits.push(([tx, y, colw - (tx - x), lh], Hit::Row(e, -1, 0)));
                    y = self.flow(o, &b.spans, tx, y, colw - (tx - x), size, 0, c, *task == 2) + 2;
                    if blocks.get(bi + 1).is_none_or(|nb| !matches!(nb.kind, BK::Item(..))) {
                        y += fs / 2;
                    }
                    continue;
                }
                BK::Code(lang) if lang == "view" => y = self.view(o, &b.text(), x, y, colw, fs),
                BK::Code(lang) => {
                    let text = b.text();
                    // A capo per lettere: sul telefono il codice non esce dalla pagina.
                    let m = self.t.m;
                    let per = ((colw - 28) * m.fs.max(1) * 64 / (m.adv64.max(1) * (fs - 1))).max(8) as usize;
                    let rows: Vec<String> = text.lines().flat_map(|l| {
                        let c: Vec<char> = l.chars().collect();
                        if c.is_empty() { alloc::vec![String::new()] } else { c.chunks(per).map(|p| p.iter().collect()).collect() }
                    }).collect();
                    let n = rows.len().max(1) as i32;
                    let lh = fs * 3 / 2;
                    // La lingua in alto a destra; se la prima riga ci arriva, il codice scende di una riga.
                    let top = if !lang.is_empty() && rows.first().map_or(0, |r| r.chars().count()) + lang.len() + 3 > per { fs } else { 0 };
                    rect(o, [x, y + 4, colw, n * lh + 20 + top], 8, FIELD);
                    if !lang.is_empty() {
                        label(o, x + colw - 110, y + 10, 100, (fs - 3) as u8, TEXT3, 2 | 4 | 1, &lang.to_uppercase());
                    }
                    for (k, l) in rows.iter().enumerate() {
                        let ly = y + 14 + top + k as i32 * lh;
                        if ly > -lh && ly < self.t.m.h {
                            line(o, x + 14, ly, (fs - 1) as u8, TEXT, 1, u16::MAX, l);
                        }
                    }
                    y += n * lh + 32 + top;
                }
                BK::Math => {
                    let sp = [Span { text: b.text(), st: MATH, link: String::new() }];
                    y = self.flow(o, &sp, x + fs * 2, y + 4, colw - fs * 4, body + 1, 32, TEXT, false) + fs / 2;
                }
                BK::Rule => {
                    rect(o, [x, y + fs, colw, 1], 0, SEP);
                    y += fs * 2 + 2;
                }
                BK::Callout(k) => {
                    in_call = true;
                    let rh = fs * 2 + 8;
                    rect(o, [x, y, colw, rh], 0, GOOD_SOFT);
                    rect(o, [x, y, 3, rh], 1, GOOD);
                    let t = b.text();
                    let kind = match k.as_str() {
                        "tip" | "hint" => "Consiglio",
                        "warning" | "caution" | "danger" => "Attenzione",
                        "important" => "Importante",
                        "question" | "faq" => "Domanda",
                        "todo" => "Da fare",
                        "example" => "Esempio",
                        "quote" => "Citazione",
                        _ => "Nota",
                    };
                    let head = if t.is_empty() { kind } else { t.as_str() };
                    user(o, x + fs + 12, y + (rh - fs * 5 / 4) / 2 + 2, colw - fs - 20, fs, GOOD, true, head);
                    y += rh;
                }
                BK::Row(head_row, al) => {
                    let cells: Vec<Vec<Span>> = b.spans.iter().fold(Vec::new(), |mut v: Vec<Vec<Span>>, s| {
                        if s.st & CELL != 0 || v.is_empty() {
                            v.push(Vec::new());
                        }
                        v.last_mut().unwrap().push(s.clone());
                        v
                    });
                    let n = cells.len().max(1) as i32;
                    let cw = (colw - qx) / n;
                    let rh = fs * 2 + 8;
                    if *head_row {
                        rect(o, [x + qx, y, colw - qx, rh], 6, SIDEBAR);
                    }
                    for (k, c) in cells.iter().enumerate() {
                        let t: String = c.iter().map(|s| s.text.as_str()).collect();
                        let a = (al >> (2 * k.min(15))) & 3;
                        let st = 4 | 8 | (*head_row as u8) | if a == 3 { 2 } else { 0 };
                        label(o, x + qx + k as i32 * cw + 10, y + (rh - fs * 5 / 4) / 2, cw - 20, (fs + 1) as u8, if *head_row { TEXT2 } else { TEXT }, st, &t);
                    }
                    rect(o, [x + qx, y + rh - 1, colw - qx, 1], 0, SEP);
                    y += rh;
                    if blocks.get(bi + 1).is_none_or(|nb| !matches!(nb.kind, BK::Row(false, _))) {
                        y += fs;
                    }
                }
            }
            self.hits.push(([x - 40, top, colw + 80, (y - top).max(4)], Hit::Row(e, -1, 0)));
        }
        // Righe vuote in fondo (anche la nota vuota): il cursore deve potersi vedere.
        for rr in next..self.t.lines.len() {
            if cr == rr || self.raw {
                y = self.raw_rows(o, rr..rr + 1, x, y, colw, body - 2);
            }
        }
        self.hits.push(([r[0], y, r[2], (r[3] - y).max(0)], Hit::Row(self.t.lines.len() - 1, -1, 0)));
        // Chi porta qui.
        let back = self.backlinks();
        if !back.is_empty() {
            y += fs * 2;
            rect(o, [x, y, colw, 1], 0, SEP);
            y += fs;
            label(o, x, y, 0, (fs - 2) as u8, ACCENT, 1, &format!("COLLEGATA DA {} NOT{}", back.len(), if back.len() == 1 { "A" } else { "E" }));
            y += fs + 10;
            for (j, l) in back {
                let card = [x, y, colw, fs * 4];
                rect(o, card, 10, SIDEBAR);
                let t = self.vault.notes.iter().find(|e| e.path == self.notes[j].0).map(|e| e.note.title()).filter(|t| !t.is_empty()).unwrap_or_else(|| self.notes[j].0.clone());
                user(o, x + 14, y + 8, colw - 28, fs, TEXT, true, &t);
                user(o, x + 14, y + fs * 2 + 4, colw - 28, fs - 1, TEXT2, false, &l);
                self.hits.push((card, Hit::Note(j)));
                y += card[3] + 6;
            }
        }
        self.pick_card(o, r, fs);
        self.doc_h = y + self.scroll[1] - y0 + fs * 4;
        let max = (self.doc_h - r[3] + y0).max(0);
        self.scroll[1] = self.scroll[1].min(max);
    }

    /// Elenco dei file da allegare (dalla scrivania).
    fn pick_card(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        let Some(files) = self.pick.clone() else { return };
        let w = (r[2] - 40).min(fs * if self.models { 34 } else { 28 });
        let rh = fs * 2 + 6;
        let n = files.len().min(((self.t.m.h - fs * 10) / rh).max(1) as usize);
        let h = fs * 5 + n.max(1) as i32 * rh + 16;
        let (x, y) = (r[0] + (r[2] - w) / 2, 40);
        rect(o, [x - 1, y - 1, w + 2, h + 2], 14, SEP);
        rect(o, [x, y, w, h], 13, WINDOW);
        let (t, say) = if self.models { ("Nuova nota da modello", "I tuoi modelli vanno nella cartella Modelli. Esc chiude.") } else { ("Allega un file", "Immagini, Scaricati e Documenti. Esc chiude.") };
        label(o, x + 20, y + 14, w - 40, (fs + 3) as u8, TEXT, 1 | 8, t);
        label(o, x + 20, y + fs * 2 + 18, w - 40, (fs - 1) as u8, TEXT2, 8, say);
        let mut yy = y + fs * 4 + 16;
        if files.is_empty() {
            label(o, x + 20, yy, 0, fs as u8, TEXT3, 0, "Nessun file da allegare");
        }
        for (k, f) in files.iter().take(n).enumerate() {
            rect(o, [x + 12, yy, w - 24, rh - 4], 8, SIDEBAR);
            let ty = yy + (rh - 4 - fs * 5 / 4) / 2;
            if self.models {
                let say = crate::MODELLI_DI.get(k).copied().unwrap_or("Dalla cartella Modelli");
                let nw = (w / 3).min(fs * 9);
                user(o, x + 24, ty, nw, fs, TEXT, true, f.strip_prefix("Modelli/").unwrap_or(f));
                label(o, x + 24 + nw, ty + 1, w - nw - 48, (fs - 1) as u8, TEXT3, 8, say);
            } else {
                user(o, x + 24, ty, w - 48, fs, TEXT, false, f);
            }
            self.hits.push(([x + 12, yy, w - 24, rh - 4], Hit::Pick(f.clone())));
            yy += rh;
        }
    }

    /// Valore di un campo in una cella: pillole per le liste, testo per il resto.
    /// Campo della password al centro della nota: per aprirla o per cifrarla.
    fn pw_card(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32, mode: u8, n: usize) {
        let w = (r[2] - 32).min(fs * 26);
        let (x, mut y) = (r[0] + (r[2] - w) / 2, r[3] / 2 - fs * 6);
        let name = self.cur.map_or("", |i| self.notes[i].0.as_str()).rsplit('/').next().unwrap_or("");
        user(o, x, y, w, fs - 1, TEXT3, false, name);
        y += fs * 2;
        label(o, x, y, w, (fs + 6) as u8, TEXT, 1, if mode == 0 { "Nota cifrata" } else { "Cifra questa nota" });
        y += fs * 2 + 10;
        let say = if mode == 0 { "Scrivi la password per aprirla." } else { "Senza password non si apre più: tienila a mente." };
        label(o, x, y, w, fs as u8, TEXT2, 0, say);
        y += fs * 2 + 8;
        let h = fs * 2 + 10;
        rect(o, [x, y, w, h], 10, if self.pw_err { SEAL } else { ACCENT });
        rect(o, [x + 2, y + 2, w - 4, h - 4], 8, FIELD);
        let dots: String = core::iter::repeat_n('•', n).collect();
        label(o, x + 14, y + (h - fs * 5 / 4) / 2, w - 28, (fs + 2) as u8, TEXT, 0, &dots);
        y += h + 10;
        let hint = match (self.pw_err, mode) {
            (true, _) => "Password sbagliata. Riprova.",
            (_, 0) => "Invio apre · Esc cancella",
            _ => "Invio cifra · Esc annulla",
        };
        label(o, x, y, w, (fs - 1) as u8, if self.pw_err { SEAL } else { TEXT3 }, 0, hint);
    }

    fn cell(&self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32, v: Option<Val>, title: bool) {
        match v {
            Some(Val::List(l)) => {
                let mut px = x;
                for t in l {
                    let tw = self.tw(0, fs - 2, true, &t) + 12;
                    if px + tw > x + w {
                        break;
                    }
                    rect(o, [px, y - 1, tw, fs + 4], (fs / 2 + 2) as u8, PICK);
                    user(o, px + 6, y + 1, tw, fs - 2, ACCENT, true, &t);
                    px += tw + 4;
                }
            }
            Some(Val::Bool(b)) => {
                circle(o, x + fs / 2, y + fs / 2 + 1, fs / 2, if b { ACCENT } else { TEXT3 });
                circle(o, x + fs / 2, y + fs / 2 + 1, if b { 2 } else { fs / 2 - 2 }, WINDOW);
            }
            Some(v) => user(o, x, y, w, fs, if title { TEXT } else { TEXT2 }, title, &numero(&v)),
            None => {}
        }
    }

    /// Blocco ```view: le note che rispondono, a tabella, lavagna, elenco o galleria.
    fn view(&mut self, o: &mut Vec<u8>, src: &str, x: i32, mut y: i32, w: i32, fs: i32) -> i32 {
        let v = View::parse(src);
        let groups = v.run(&self.vault);
        let all: Vec<usize> = groups.iter().flat_map(|g| g.1.iter().copied()).collect();
        let at_note = |s: &Self, i: usize| s.notes.iter().position(|n| n.0 == s.vault.notes[i].path).unwrap_or(i);
        // Campi: quelli chiesti, o il nome e le prime proprietà che si trovano.
        let mut cols = v.show.clone();
        if cols.is_empty() {
            for &i in &all {
                for (k, _) in &self.vault.notes[i].note.props {
                    if cols.len() < 3 && k != "tags" && *k != v.group && !cols.contains(k) {
                        cols.push(k.clone());
                    }
                }
            }
        }
        cols.retain(|c| c != "name" && c != "nome" && *c != v.group);
        let what = if v.from.is_empty() { String::from("tutte le note") } else { String::from(v.from.trim_end_matches('/')) };
        let kind = match v.layout {
            Layout::Table => "Tabella",
            Layout::Board => "Lavagna",
            Layout::Gallery => "Galleria",
            Layout::Chart => "Grafico",
            _ => "Elenco",
        };
        y += 6;
        user(o, x, y, w, fs - 2, ACCENT, true, &format!("{} · {} · {} note", kind.to_uppercase(), what, all.len()).to_uppercase());
        y += fs + 10;
        if all.is_empty() {
            rect(o, [x, y, w, fs * 3], 10, SIDEBAR);
            label(o, x, y + fs - 2, w, fs as u8, TEXT3, 0, "Nessuna nota in questa vista");
            return y + fs * 3 + fs;
        }
        let title = |s: &Self, i: usize| {
            let e = &s.vault.notes[i];
            let t = e.note.title();
            if t.is_empty() { String::from(e.name()) } else { t }
        };
        let vh = self.t.m.h;
        match v.layout {
            Layout::Table => {
                let rh = fs * 2 + 8;
                cols.truncate((w / (fs * 6) - 2).max(0) as usize);
                let n = cols.len() as i32 + 2;
                let cw = w / n;
                let name_w = w - cw * cols.len() as i32;
                rect(o, [x, y, w, rh], 6, SIDEBAR);
                label(o, x + 10, y + (rh - fs * 5 / 4) / 2, name_w - 20, fs as u8, TEXT2, 1 | 8, "Nome");
                for (k, c) in cols.iter().enumerate() {
                    let cx = x + name_w + k as i32 * cw;
                    let mut h = String::from(c.as_str());
                    if let Some(f) = h.get_mut(0..1) {
                        f.make_ascii_uppercase();
                    }
                    user(o, cx + 10, y + (rh - fs * 5 / 4) / 2, cw - 20, fs, TEXT2, true, &h);
                }
                y += rh;
                for (gi, g) in groups.iter().enumerate() {
                    let gy = y;
                    if !v.group.is_empty() {
                        user(o, x + 10, y + 8, w, fs - 1, ACCENT, true, if g.0.is_empty() { "—" } else { &g.0 });
                        y += fs + 14;
                    }
                    for &i in &g.1 {
                        if y > -rh && y < vh {
                            let ty = y + (rh - fs * 5 / 4) / 2;
                            circle(o, x + 14, y + rh / 2, 3, [ACCENT, 17, GOOD, YELLOW][gi % 4]);
                            user(o, x + 26, ty, name_w - 36, fs, TEXT, true, &title(self, i));
                            for (k, c) in cols.iter().enumerate() {
                                let f = v.value(&self.vault.notes[i], c);
                                self.cell(o, x + name_w + k as i32 * cw + 10, ty, cw - 20, fs, f, false);
                            }
                        }
                        rect(o, [x, y + rh - 1, w, 1], 0, SEP);
                        let j = at_note(self, i);
                        // Raggruppata: la riga si trascina in un altro gruppo, come le carte della lavagna.
                        self.hits.push(([x, y, w, rh], if v.group.is_empty() { Hit::Note(j) } else { Hit::Card(j) }));
                        y += rh;
                    }
                    if !v.group.is_empty() {
                        self.hits.push(([x, gy, w, y - gy], Hit::Column(v.group.clone(), g.0.clone())));
                    }
                }
                // Totali in fondo (`calc`): sotto la loro colonna, gli altri sotto il nome.
                let tot = v.totals(&self.vault.notes, &all);
                if !tot.is_empty() {
                    rect(o, [x, y + 2, w, rh], 6, SIDEBAR);
                    let ty = y + 2 + (rh - fs * 5 / 4) / 2;
                    let mut left = Vec::new();
                    for (f, k, val) in &tot {
                        let name = match f.as_str() {
                            "sum" => "Somma",
                            "avg" => "Media",
                            "min" => "Minimo",
                            "max" => "Massimo",
                            "count" => "Note",
                            _ => f.as_str(),
                        };
                        // La somma è il totale: solo il numero; le altre col loro nome.
                        let t = if f == "sum" { numero(val) } else { format!("{name} {}", numero(val)) };
                        match cols.iter().position(|c| c == k) {
                            Some(c) => user(o, x + name_w + c as i32 * cw + 10, ty, cw - 20, fs, TEXT, true, &t),
                            None if f == "count" => left.insert(0, format!("{} note", numero(val))),
                            None => left.push(format!("{t} ({k})")),
                        }
                    }
                    left.insert(0, String::from("Totali"));
                    user(o, x + 26, ty, name_w - 36, fs, TEXT2, true, &left.join(" · "));
                    y += rh + 2;
                }
                y + fs
            }
            Layout::Board => {
                let gap = 10;
                let ng = groups.len() as i32;
                // Colonne affiancate; se non entrano (telefono) una sotto l'altra.
                let stack = (w - gap * (ng - 1)) / ng < fs * 10;
                let cw = if stack { w } else { (w - gap * (ng - 1)) / ng };
                                let mut bottom = y;
                let mut float = None;
                for (gi, g) in groups.iter().enumerate() {
                    let cx = if stack { x } else { x + gi as i32 * (cw + gap) };
                    let y = if stack && gi > 0 { bottom + gap } else { y };
                    let mut cy = y + 8;
                    let colr = [ACCENT, 17, GOOD, YELLOW][gi % 4];
                    // Prima le carte (per sapere l'altezza), poi il fondo della colonna sotto.
                    let mark = o.len();
                    circle(o, cx + 16, cy + fs / 2 + 2, fs / 3 + 1, colr);
                    user(o, cx + 28, cy, cw - 70, fs, TEXT, true, if g.0.is_empty() { "Senza valore" } else { &g.0 });
                    label(o, cx + cw - 40, cy + 1, 30, (fs - 1) as u8, TEXT3, 2 | 4, &format!("{}", g.1.len()));
                    cy += fs + 14;
                    for &i in &g.1 {
                        let e = &self.vault.notes[i];
                        let tasks = e.note.tasks();
                        let extra: Vec<Option<Val>> = cols.iter().map(|c| v.value(e, c)).filter(Option::is_some).collect();
                        let ch = fs * 2 + 10 + extra.len() as i32 * (fs + 8) + if tasks.is_empty() { 0 } else { fs + 6 };
                        let card = [cx + 8, cy, cw - 16, ch];
                        let j = at_note(self, i);
                        if self.grab.is_some_and(|g| g.moved && g.note == j) {
                            // Il posto vuoto: la carta segue il puntatore.
                            rect(o, card, 10, SEP);
                            rect(o, [card[0] + 2, cy + 2, card[2] - 4, ch - 4], 9, SIDEBAR);
                            float = Some((card[2], title(self, i)));
                            cy += ch + 8;
                            continue;
                        }
                        rect(o, card, 10, SEP);
                        rect(o, [card[0] + 1, cy + 1, card[2] - 2, ch - 2], 9, WINDOW);
                        let t = title(self, i);
                        user(o, cx + 20, cy + 10, cw - 40, fs, TEXT, true, &t);
                        let mut ly = cy + fs * 2 + 6;
                        for f in extra {
                            self.cell(o, cx + 20, ly, cw - 40, fs - 1, f, false);
                            ly += fs + 8;
                        }
                        if !tasks.is_empty() {
                            let done = tasks.iter().filter(|t| t.1).count() as i32;
                            let bw = cw - 40 - fs * 3;
                            rect(o, [cx + 20, ly + fs / 2, bw, 4], 2, SEP);
                            rect(o, [cx + 20, ly + fs / 2, (bw * done / tasks.len() as i32).max(4), 4], 2, if done == tasks.len() as i32 { GOOD } else { ACCENT });
                            label(o, cx + cw - 20 - fs * 3, ly, fs * 3, (fs - 2) as u8, TEXT3, 2 | 4, &format!("{}/{}", done, tasks.len()));
                        }
                        self.hits.push((card, Hit::Card(j)));
                        cy += ch + 8;
                    }
                    let colr_r = [cx, y, cw, cy - y + 4];
                    // Colonna sotto la carta trascinata: si accende.
                    let over = self.grab.is_some_and(|g| g.moved && g.at.0 >= cx && g.at.0 < cx + cw && g.at.1 >= y && g.at.1 < cy + 4);
                    let mut bg = Vec::new();
                    rect(&mut bg, colr_r, 12, if over { PICK } else { SIDEBAR });
                    o.splice(mark..mark, bg);
                    self.hits.push((colr_r, Hit::Column(v.group.clone(), g.0.clone())));
                    bottom = bottom.max(cy + 4);
                }
                if let (Some((cw, t)), Some(g)) = (float, self.grab) {
                    let r = [g.at.0 - cw / 2, g.at.1 - fs, cw, fs * 2 + 8];
                    rect(o, [r[0] + 2, r[1] + 4, cw, r[3]], 10, SEP);
                    rect(o, r, 10, ACCENT);
                    rect(o, [r[0] + 2, r[1] + 2, cw - 4, r[3] - 4], 8, WINDOW);
                    user(o, r[0] + 12, r[1] + 9, cw - 24, fs, TEXT, true, &t);
                }
                bottom + fs
            }
            Layout::Gallery => {
                let per = if w < fs * 30 { 2 } else { 3 };
                let gap = 10;
                let cw = (w - gap * (per - 1)) / per;
                let ch = fs * 6;
                for (k, &i) in all.iter().enumerate() {
                    let (cx, cy) = (x + (k as i32 % per) * (cw + gap), y + (k as i32 / per) * (ch + gap));
                    let card = [cx, cy, cw, ch];
                    rect(o, card, 12, SIDEBAR);
                    rect(o, [cx, cy, cw, 5], 2, [ACCENT, 17, GOOD, YELLOW][k % 4]);
                    user(o, cx + 12, cy + 14, cw - 24, fs, TEXT, true, &title(self, i));
                    let e = &self.vault.notes[i];
                    let snip = e.note.blocks.iter().find(|b| matches!(b.kind, BK::P | BK::Item(..))).map(Block::text).unwrap_or_default();
                    user(o, cx + 12, cy + fs * 2 + 12, cw - 24, fs - 1, TEXT2, false, &snip);
                    if let Some(c) = cols.first() {
                        let f = v.value(e, c);
                        self.cell(o, cx + 12, cy + fs * 4 + 4, cw - 24, fs - 1, f, false);
                    }
                    let j = at_note(self, i);
                    self.hits.push((card, Hit::Note(j)));
                }
                y + ((all.len() as i32 + per - 1) / per) * (ch + gap) + fs
            }
            Layout::Chart => {
                // Una barra per gruppo: il primo `calc` o quante note.
                let bars = v.chart(&self.vault.notes, &groups);
                let max = bars.iter().map(|b| b.1).fold(0.0f64, f64::max).max(1.0);
                let (lw, vw) = ((w / 4).min(fs * 10), fs * 6);
                let bw = w - lw - vw - 16;
                let rh = fs * 2 + 6;
                for (n, val) in bars.iter() {
                    user(o, x, y + (rh - fs * 5 / 4) / 2, lw - 8, fs, TEXT, false, if n.is_empty() { "Senza valore" } else { n });
                    rect(o, [x + lw, y + 4, bw, rh - 8], 6, SIDEBAR);
                    rect(o, [x + lw, y + 4, (((val / max) * bw as f64) as i32).max(4), rh - 8], 6, ACCENT);
                    label(o, x + lw + bw + 8, y + (rh - fs * 5 / 4) / 2, vw, fs as u8, TEXT, 1 | 2 | 4, &numero(&Val::Num(*val)));
                    y += rh + 2;
                }
                y + fs
            }
            _ => {
                let rh = fs * 2 + 4;
                for &i in &all {
                    let ty = y + (rh - fs * 5 / 4) / 2;
                    circle(o, x + 6, y + rh / 2, 3, ACCENT);
                    user(o, x + 18, ty, w / 2, fs + 1, TEXT, false, &title(self, i));
                    let f = cols.first().and_then(|c| v.value(&self.vault.notes[i], c));
                    if let Some(f) = f {
                        label(o, x + w / 2, ty, w / 2, fs as u8, TEXT3, 2 | 4 | 8, &f.show());
                    }
                    let j = at_note(self, i);
                    self.hits.push(([x, y, w, rh], Hit::Note(j)));
                    y += rh;
                }
                y + fs
            }
        }
    }

    /// Dichiarazione: misure, ☰, verbi, riga in fondo.
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        let note = self.cur.is_none() as u8;
        let open = !self.cur.is_some_and(|i| self.unlocked.contains(&i)) as u8;
        let task = !self.t.lines.get(self.t.cur.row).is_some_and(|l| l.contains("[ ]") || l.contains("[x]"));
        menu(o, "Nota");
        item(o, 1, 0, "Ctrl N", "Nuova nota");
        item(o, 28, 0, "", "Nuova nota da modello…");
        item(o, 8, 0, "", "Nuova lavagna");
        item(o, 2, 0, "Ctrl D", "Diario di oggi");
        item(o, 3, 0, "Ctrl K", "Cerca tra le note");
        item(o, 23, 0, "", "Importa da Scaricati");
        item(o, 27, note | self.is_board() as u8, "", "Allega un file…");
        item(o, 13, note, "", "Rinomina o sposta…");
        item(o, 14, note, "", "Sposta nel Cestino");
        item(o, 15, !self.can_pin() as u8 | (self.cur.is_some_and(|i| self.pinned(i)) as u8) << 1, "", "Fissa in cima");
        o.push(3);
        item(o, 5, note | task as u8, "Ctrl Invio", "Spunta il task");
        menu(o, "Vista");
        self.posti().declare(o, &self.t.m);
        item(o, 9, (self.show_graph as u8) << 1, "Ctrl G", "Grafo delle note");
        item(o, 17, (self.by_name as u8) << 1, "", "Ordina per nome");
        item(o, 4, note | (self.raw as u8) << 1, "Ctrl /", "Mostra i segni");
        item(o, 7, note | (self.focus as u8) << 1, "Ctrl .", "Modalità Focus");
        menu(o, "Cifratura");
        item(o, 24, !self.can_lock() as u8, "", "Cifra con una password");
        item(o, 25, open, "", "Chiudi a chiave");
        item(o, 26, open, "", "Togli la cifratura");
        menu(o, "Esporta");
        let ex = note | self.is_board() as u8 | self.pw.is_some() as u8;
        item(o, 20, ex, "", "Come PDF");
        item(o, 21, ex, "", "Come documento Word");
        item(o, 22, ex, "", "Come presentazione");
        menu(o, "Modifica");
        item(o, 16, note | self.is_board() as u8, "Ctrl F", "Trova nella nota");
        item(o, 10, note | !self.t.can_undo() as u8, "Ctrl Z", "Annulla");
        item(o, 11, note | !self.t.can_redo() as u8, "Ctrl Maiusc Z", "Ripeti");
        item(o, 12, note, "Ctrl A", "Seleziona tutto");
        menu(o, "Formato");
        let sel = self.t.sel().is_none() as u8;
        for (i, s, key, nome) in [(30, "**", "Ctrl B", "Grassetto"), (31, "*", "Ctrl I", "Corsivo"), (32, "==", "", "Evidenzia"), (33, "[[", "", "Collegamento")] {
            item(o, i, sel | (self.segnato(s) as u8) << 1, key, nome);
        }
        if self.is_board() {
            item(o, 29, self.scheda().is_none() as u8, "", "Colore della scheda…");
        }
        if self.narrow() && self.page_note {
            verb(o, 6, 0, 4, "Esc", "Note");
        }
        verb(o, 1, 0, 3, "Ctrl N", "Nuova nota");
        verb(o, 2, 0, 9, "Ctrl D", "Oggi");
        // La Cerca sta nel titolo (record 10, sempre dichiarato: è lui che fa annunciare `SYS_CERCA`).
        let (q, n) = match &self.filter {
            Filter::Search(q) => (q.clone(), if q.is_empty() { 0 } else { self.list().len() }),
            _ => (String::new(), 0),
        };
        cerca(o, self.searching, &q, 0, n);
        let voci = self.slash_items();
        if !voci.is_empty() {
            suggeriti(o, self.slash_r, true);
            voci.iter().for_each(|v| suggerito(o, if v.0 == "[[" && v.2.ends_with('\u{1}') { S_TESTO } else { P_LETTERE }, v.0, v.1, ""));
        }
        o.push(4);
        put_str(o, &self.status());
    }
}
