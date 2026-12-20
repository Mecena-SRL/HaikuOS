//! Disegno a comandi (formato di `desk/src/apps/iso.rs`) e dichiarazione.
use super::*;
use haiku_md::{Block, Span, Val, BOLD, CELL, CODE, EMBED, ITALIC, LINK, MARK, MATH, STRIKE, TAG, WIKI};
use haiku_testo::draw::{item, label, line, menu, nums, put_str, rect, verb};

const WINDOW: u8 = 0;
const TEXT: u8 = 1;
const TEXT2: u8 = 2;
const SEP: u8 = 3;
const ACCENT: u8 = 5;
const FIELD: u8 = 8;
const SOFT: u8 = 10;
const SIDEBAR: u8 = 11;
const TEXT3: u8 = 12;
const YELLOW: u8 = 13;
const PICK: u8 = 14;
const GOOD: u8 = 19;
const GOOD_SOFT: u8 = 22;

fn circle(o: &mut Vec<u8>, x: i32, y: i32, r: i32, c: u8) {
    o.push(4);
    nums(o, &[x, y]);
    o.extend_from_slice(&[r.clamp(1, 255) as u8, c]);
}

/// Testo dell'utente: mai tradotto (bit 2), tagliato coi puntini in `w` (bit 3).
fn user(o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32, c: u8, bold: bool, s: &str) {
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
    fn flow(&mut self, o: &mut Vec<u8>, spans: &[Span], x: i32, mut y: i32, w: i32, size: i32, st0: u8, c0: u8, strike: bool) -> i32 {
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
                        rect(o, [cx - 2, ty - 1, tw + 4, p.size * 5 / 4 + 2], 4, p.bg);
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
    fn raw_rows(&mut self, o: &mut Vec<u8>, rows: core::ops::Range<usize>, x: i32, mut y: i32, w: i32, size: i32) -> i32 {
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
                        rect(o, [x + x0, y, (x1 - x0).max(3), lh], 0, SOFT);
                    }
                }
                let here = self.t.cur.row == r && (self.t.cur.col >= a && self.t.cur.col < b || self.t.cur.col == b && k + 1 == cuts.len());
                let caret = if here { (self.t.cur.col - a) as u16 } else { u16::MAX };
                if here {
                    self.caret_y = Some((y, lh));
                }
                if y + lh > 0 && y < self.t.m.h {
                    line(o, x, ty, size as u8, TEXT, 0, caret, &s);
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
                let d = if y < 8 { y - 8 } else if y + h > vh - 8 { y + h - vh + 8 } else { 0 };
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
        self.caret_y = None;
        let m = self.t.m;
        let (w, h, fs) = (m.w, m.h, m.fs.max(8));
        rect(o, [0, 0, w, h], 0, WINDOW);
        let narrow = self.narrow();
        let side = if w >= 860 { fs * 14 } else { 0 };
        let list = if narrow { if self.page_note && self.cur.is_some() { 0 } else { w } } else { fs * 19 };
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
            self.note_pane(o, [x + (list > 0) as i32, 0, w - x - (list > 0) as i32, h], fs);
        }
    }

    fn side(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        rect(o, r, 0, SIDEBAR);
        let (x, w) = (r[0] + 10, r[2] - 20);
        let mut y = 10;
        // Il Diario di oggi: la porta d'ingresso.
        let card = [x, y, w, fs * 4 + 6];
        rect(o, card, 10, ACCENT);
        let day = self.today.get(8..10).unwrap_or("").trim_start_matches('0');
        label(o, x + 12, y + 6, 0, (fs * 2 + 2) as u8, WINDOW, 4, day);
        label(o, x + 12, y + fs * 2 + 12, 0, fs as u8, WINDOW, 1, "Diario di oggi");
        self.hits.push((card, Hit::Today));
        y += card[3] + 8;
        let f = [x, y, w, fs * 2 + 4];
        rect(o, f, (fs + 2) as u8, WINDOW);
        label(o, x + 12, y + fs / 2 + 1, 0, fs as u8, TEXT3, 0, "Cerca");
        label(o, x + w - fs * 4 - 10, y + fs / 2 + 2, fs * 4, (fs - 2) as u8, TEXT3, 2 | 4, "Ctrl K");
        self.hits.push((f, Hit::Filter(Filter::Search(String::new()))));
        y += f[3] + 8;
        let rh = fs * 2 + 2;
        let tasks = self.vault.notes.iter().filter(|e| e.note.tasks().iter().any(|t| !t.1)).count();
        let row = |o: &mut Vec<u8>, hits: &mut Vec<([i32; 4], Hit)>, y: &mut i32, t: &str, n: usize, f: Filter, on: bool, dot: u8| {
            let rr = [x, *y, w, rh];
            if on {
                rect(o, rr, 8, WINDOW);
            }
            circle(o, x + 14, *y + rh / 2, fs / 3 + 1, dot);
            user(o, x + 26, *y + (rh - fs * 5 / 4) / 2, w - 60, fs, TEXT, on, t);
            label(o, x + w - 44, *y + (rh - fs * 5 / 4) / 2, 36, (fs - 1) as u8, TEXT3, 2 | 4, &format!("{n}"));
            hits.push((rr, Hit::Filter(f)));
            *y += rh;
        };
        let fl = self.filter.clone();
        row(o, &mut self.hits, &mut y, "Tutte le note", self.notes.len(), Filter::All, fl == Filter::All, TEXT3);
        row(o, &mut self.hits, &mut y, "Task", tasks, Filter::Tasks, fl == Filter::Tasks, ACCENT);
        let folders = self.folders();
        if !folders.is_empty() {
            label(o, x + 6, y + 10, 0, (fs - 2) as u8, ACCENT, 1, "CARTELLE");
            y += fs + 16;
            for (d, n) in folders {
                let on = fl == Filter::Folder(d.clone());
                row(o, &mut self.hits, &mut y, &d, n, Filter::Folder(d.clone()), on, 17);
            }
        }
        let tags = self.vault.tags();
        if !tags.is_empty() {
            label(o, x + 6, y + 10, 0, (fs - 2) as u8, ACCENT, 1, "ETICHETTE");
            y += fs + 16;
            for (t, n) in tags.iter().filter(|t| !t.0.contains('/')).take(((r[3] - y) / rh).max(0) as usize) {
                let on = fl == Filter::Tag(t.clone());
                row(o, &mut self.hits, &mut y, &format!("#{t}"), *n as usize, Filter::Tag(t.clone()), on, ACCENT);
            }
        }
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
        user(o, x + 16, y, w - 80, fs + 5, TEXT, true, &title);
        label(o, x + w - 40, y + 2, 28, (fs + 6) as u8, ACCENT, 2 | 4 | 1, "+");
        self.hits.push(([x + w - 44, y - 4, 40, fs * 2 + 4], Hit::NewNote));
        y += fs * 2 + 8;
        if let Filter::Search(q) = &self.filter {
            let f = [x + 12, y, w - 24, fs * 2 + 4];
            rect(o, f, (fs + 2) as u8, FIELD);
            let shown = if q.is_empty() && !self.searching { "Scrivi per cercare" } else { q };
            line(o, x + 24, y + fs / 2, fs as u8, if q.is_empty() { TEXT3 } else { TEXT }, 0, if self.searching { q.chars().count() as u16 } else { u16::MAX }, shown);
            y += f[3] + 8;
        }
        let ih = fs * 4 + 8;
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
            if sel == Some(i) {
                rect(o, card, 10, PICK);
                rect(o, [x + 8, yy + 8, 3, ih - 20], 1, ACCENT);
            }
            let t = e.note.title();
            let name = if t.is_empty() { e.name() } else { &t };
            user(o, x + 20, yy + 8, w - 40, fs + 1, TEXT, true, name);
            let snip = e.note.blocks.iter().find(|b| matches!(b.kind, BK::P | BK::Item(..))).map(Block::text).unwrap_or_default();
            user(o, x + 20, yy + fs * 2 + 2, w - 40, fs - 1, TEXT2, false, &snip);
            let mut bx = x + 20;
            let by = yy + fs * 3 + 4;
            if let Some(tag) = e.note.tags().first() {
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
            label(o, x, top + 30, w, fs as u8, TEXT3, 0, if matches!(self.filter, Filter::Search(_)) { "Nessuna nota trovata" } else { "Nessuna nota qui" });
        }
    }

    fn note_pane(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        let Some(ci) = self.cur else {
            label(o, r[0], r[3] / 2 - fs, r[2], (fs + 2) as u8, TEXT3, 0, "Nessuna nota aperta");
            return;
        };
        let narrow = self.narrow();
        let colw = (r[2] - if narrow { 32 } else { 64 }).min(fs * 52);
        let x = r[0] + (r[2] - colw) / 2;
        let mut y = 20 - self.scroll[1];
        if narrow {
            label(o, r[0] + 14, y, 0, (fs + 1) as u8, ACCENT, 1, "‹ Note");
            self.hits.push(([r[0], y - 8, fs * 7, fs * 2 + 8], Hit::Back));
            y += fs * 2 + 4;
        }
        let y0 = y;
        user(o, x, y, colw, fs - 1, TEXT3, false, &format!("{} · {}", self.notes[ci].0.replace('/', " › "), self.status()));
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
                let props = self.note.props.clone();
                let card = [x, y, colw, props.len() as i32 * rh + 2];
                rect(o, card, 10, SEP);
                rect(o, [x + 1, y + 1, colw - 2, card[3] - 2], 9, WINDOW);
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
                self.hits.push((card, Hit::Row(1, -1, 0)));
                y += card[3] + fs + 4;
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
                y = self.raw_rows(o, a..e + 1, x, y, colw, body - 2);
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
                BK::P => {
                    if in_call {
                        rect(o, [x, y, colw, body * 16 / 10 * (1 + b.text().len() as i32 / 80)], 0, GOOD_SOFT);
                    }
                    let c = if b.quote > 0 && !in_call { TEXT2 } else { TEXT };
                    y = self.flow(o, &b.spans, x + qx + in_call as i32 * 8, y, colw - qx - 16 * in_call as i32, body, 32, c, false) + fs / 2;
                    if b.quote > 0 {
                        rect(o, [x, top, 3, y - top - fs / 2], 1, if in_call { GOOD } else { SEP });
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
                BK::Code(lang) => {
                    let text = b.text();
                    let n = text.lines().count().max(1) as i32;
                    let lh = fs * 3 / 2;
                    rect(o, [x, y + 4, colw, n * lh + 20], 8, FIELD);
                    if !lang.is_empty() {
                        label(o, x + colw - 110, y + 10, 100, (fs - 3) as u8, TEXT3, 2 | 4 | 1, &lang.to_uppercase());
                    }
                    for (k, l) in text.lines().enumerate() {
                        let ly = y + 14 + k as i32 * lh;
                        if ly > -lh && ly < self.t.m.h {
                            line(o, x + 14, ly, (fs - 1) as u8, TEXT, 1, u16::MAX, l);
                        }
                    }
                    y += n * lh + 32;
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
                    let head = if t.is_empty() { k.to_uppercase() } else { format!("{} · {}", k.to_uppercase(), t) };
                    user(o, x + 16, y + (rh - fs * 5 / 4) / 2 + 2, colw - 24, fs - 1, GOOD, true, &head);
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
        self.doc_h = y + self.scroll[1] - y0 + fs * 4;
        let max = (self.doc_h - r[3] + y0).max(0);
        self.scroll[1] = self.scroll[1].min(max);
    }

    /// Dichiarazione: misure, ☰, verbi, riga in fondo.
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        let note = self.cur.is_none() as u8;
        let task = !self.t.lines.get(self.t.cur.row).is_some_and(|l| l.contains("[ ]") || l.contains("[x]"));
        menu(o, "Nota");
        item(o, 1, 0, "Ctrl N", "Nuova nota");
        item(o, 2, 0, "Ctrl D", "Diario di oggi");
        item(o, 3, 0, "Ctrl K", "Cerca tra le note");
        o.push(3);
        item(o, 5, note | task as u8, "Ctrl Invio", "Spunta il task");
        item(o, 4, note | (self.raw as u8) << 1, "Ctrl /", "Mostra i segni");
        menu(o, "Modifica");
        item(o, 10, note | !self.t.can_undo() as u8, "Ctrl Z", "Annulla");
        item(o, 11, note | !self.t.can_redo() as u8, "Ctrl Maiusc Z", "Ripeti");
        item(o, 12, note, "Ctrl A", "Seleziona tutto");
        if self.narrow() && self.page_note {
            verb(o, 6, 0, 4, "Esc", "Note");
        }
        verb(o, 1, 0, 3, "Ctrl N", "Nuova nota");
        verb(o, 2, 0, 9, "Ctrl D", "Oggi");
        verb(o, 3, 0, 2, "Ctrl K", "Cerca");
        o.push(4);
        put_str(o, &self.status());
    }
}
