//! Disegno a comandi e dichiarazione, come `haiku_testo::draw`: l'app dice cosa, la scrivania
//! disegna con i suoi caratteri e colori.
use super::*;
use haiku_testo::draw::{vuoto, S_CERCA, S_OROLOGIO, button, campo, cerca, item, label, menu, nums, pagina, put_str, rect, segmenti, verb, S_CASELLA, ACCENT, FIELD, tasto, GRAVE, MAX_PAINT, RED, SEP, SIDEBAR, SOFT, TEXT, TEXT2, TEXT3, WINDOW};

const GREEN: u8 = 7;
const WHITE: u8 = 9;
/// Colori dei calendari, a turno.
const COL: [u8; 4] = [ACCENT, RED, GREEN, 16];
fn hue(k: u8) -> u8 {
    COL[k as usize % COL.len()]
}

/// Primi `n` byte di `s` senza spezzare una lettera.
fn cut(s: &str, n: usize) -> &str {
    let mut n = n.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

/// Testo dell'utente in `w` coi puntini (`label`: bit 0 grassetto, 2 non tradotto, 3 adattato).
fn fit(o: &mut Vec<u8>, [x, y, w]: [i32; 3], fs: u8, c: u8, bold: bool, s: &str) {
    label(o, x, y, w.max(1), fs, c, 4 | 8 | bold as u8, cut(s, 255));
}

fn dot(o: &mut Vec<u8>, x: i32, y: i32, r: i32, c: u8) {
    if o.len() + 7 <= MAX_PAINT {
        o.push(4);
        nums(o, &[x, y]);
        o.extend_from_slice(&[r.clamp(1, 255) as u8, c]);
    }
}

impl Cal {
    fn small(&self) -> i32 {
        self.m.fs * 85 / 100
    }

    /// Alto del testo per centrarlo in una riga alta `h` che parte da `y`.
    fn ty(&self, y: i32, h: i32) -> i32 {
        y + (h - self.m.fs * 5 / 4) / 2
    }

    /// Valore a scelta con ‹ e › ai lati (clic o frecce); `c` = quadratino del calendario.
    fn stepper(&self, o: &mut Vec<u8>, r: [i32; 4], v: &str, on: bool, dim: bool, c: Option<u8>) {
        // Capsula come i campi: filo leggero, doppio e di luce col fuoco.
        let k = 1 + on as i32;
        rect(o, r, (r[3] / 2) as u8, if on { ACCENT } else { SEP });
        rect(o, [r[0] + k, r[1] + k, r[2] - 2 * k, r[3] - 2 * k], (r[3] / 2 - k) as u8, FIELD);
        let (y, s) = (self.ty(r[1], r[3]), r[3]);
        label(o, r[0], y, s, 0, TEXT2, 4, "‹");
        label(o, r[0] + r[2] - s, y, s, 0, TEXT2, 4, "›");
        let mut x = r[0] + s;
        if let Some(c) = c {
            rect(o, [x, r[1] + (s - 10) / 2, 10, 10], 3, c);
            x += 16;
        }
        label(o, x, y, r[0] + r[2] - s - x, 0, if dim { TEXT3 } else { TEXT }, 8, v);
    }

    /// Barra del periodo: ‹ Oggi ›, il titolo, le viste (sullo stretto il nome della vista, che
    /// al clic passa alla dopo).
    fn head(&mut self, o: &mut Vec<u8>, x: i32, w: i32) -> i32 {
        // Accanto all'evento aperto resta poco posto, come sullo stretto.
        let (fs, h, narrow) = (self.m.fs, self.m.lh + 16, self.narrow() || w < self.m.fs * 40);
        rect(o, [x, h - 1, w, 1], 0, SEP);
        let (bh, bw) = (h - 12, fs * 2 + 4);
        let mut bx = x + 10;
        for (l, k) in [("‹", -1), ("Oggi", 0), ("›", 1)] {
            if k == 0 && narrow {
                continue;
            }
            let r = [bx, 6, if k == 0 { fs * 4 } else { bw }, bh];
            button(o, r, false, l);
            self.hits.push((r, Hit::Go(k)));
            bx += r[2] + 4;
        }
        let mut right = x + w - 10;
        if narrow {
            let r = [right - fs * 6, 0, fs * 6, h];
            label(o, r[0], self.ty(0, h), r[2], self.small() as u8, TEXT2, 2 | 8, VIEWS[self.view as usize]);
            self.hits.push((r, Hit::View((self.view + 1) % 4)));
            right = r[0];
        } else {
            right -= 4 * (fs * 5 + 16);
            for (v, r) in segmenti(o, [right, 6, 4 * (fs * 5 + 16), bh], self.view as usize, &VIEWS).into_iter().enumerate() {
                self.hits.push((r, Hit::View(v as u8)));
            }
        }
        fit(o, [bx + 8, self.ty(0, h) - 1, right - bx - 16], (fs * 6 / 5) as u8, TEXT, true, &self.period());
        h
    }

    /// Mese a lato (giorni con eventi in grassetto) e calendari da accendere e spegnere.
    fn side(&mut self, o: &mut Vec<u8>, col: [i32; 4]) {
        let n = self.hits.len();
        let mut l = self.posti.barra(o, col, &self.m);
        let r = l.r;
        let sm = self.small();
        let (x, w) = (r[0] + 10, r[2] - 20);
        let (yy, mm, _) = ymd(self.sel);
        label(o, x, r[1] + 12, 0, 0, TEXT, 1 | 4, &format!("{} {yy}", cap(MONTHS[mm as usize - 1])));
        let (cw, ch) = (w / 7, sm + 10);
        let mut y = r[1] + 16 + self.m.lh;
        for (k, d) in DAYS.iter().enumerate() {
            label(o, x + k as i32 * cw, y, cw, sm as u8, TEXT3, 4, &cap(&d[..1]));
        }
        y += ch;
        let first = days(yy, mm, 1);
        let (start, rows) = (first - wd(first), (wd(first) + month_len(yy, mm) as i32 + 6) / 7);
        for k in 0..rows * 7 {
            let (n, c) = (start + k, [x + (k % 7) * cw, y + (k / 7) * ch, cw, ch]);
            let (_, m, d) = ymd(n);
            if n == self.sel {
                dot(o, c[0] + cw / 2, c[1] + ch / 2, ch / 2 - 1, SOFT);
            }
            let col = if n == self.today { RED } else if m == mm { TEXT } else { TEXT3 };
            label(o, c[0], c[1] + (ch - sm * 5 / 4) / 2, cw, sm as u8, col, 4 | (!self.of(n).is_empty()) as u8, &format!("{d}"));
            self.hits.push((c, Hit::Mini(n)));
        }
        l.y = y + rows * ch + 6;
        l.occhiello("Calendari");
        for (k, b) in self.books.iter().enumerate() {
            let on = !b.hidden;
            let r = l.voce(o, (S_CASELLA + on as u8, hue(k as u8)), &b.name, "", 0);
            self.hits.push((r, Hit::Cal(k as u8)));
        }
        if self.sync.servers.is_empty() {
            let r = l.voce(o, (21, ACCENT), "Collega un account", "", 0);
            self.hits.push((r, Hit::Connect));
        }
        self.posti.fine(o, l, &mut self.hits[n..]);
    }

    /// Mese: caselle con gli eventi (pieni quelli di tutto il giorno, col pallino quelli a
    /// un'ora); sullo stretto solo pallini e, se c'è posto, gli eventi del giorno sotto.
    fn month(&mut self, o: &mut Vec<u8>, r: [i32; 4]) {
        let sm = self.small();
        let (x, w) = (r[0] + 6, r[2] - 12);
        let (yy, mm, _) = ymd(self.sel);
        let first = days(yy, mm, 1);
        let (start, rows) = (first - wd(first), (wd(first) + month_len(yy, mm) as i32 + 6) / 7);
        let cw = w / 7;
        for (k, d) in DAYS.iter().enumerate() {
            label(o, x + k as i32 * cw, r[1] + 6, cw, sm as u8, TEXT3, 0, &cap(&d[..3]));
        }
        let gy = r[1] + sm * 2 + 6;
        let narrow = self.narrow();
        let mut ch = (r[1] + r[3] - gy - 4) / rows;
        if narrow {
            ch = ch.min(sm * 3);
        }
        let chip = sm + 7;
        for k in 0..rows * 7 {
            let n = start + k;
            let c = [x + (k % 7) * cw, gy + (k / 7) * ch, cw, ch];
            let (_, m, d) = ymd(n);
            self.hits.push((c, Hit::Day(n)));
            rect(o, [c[0], c[1], c[2], 1], 0, SEP);
            if k % 7 > 0 {
                rect(o, [c[0], c[1], 1, c[3]], 0, SEP);
            }
            if n == self.sel {
                rect(o, [c[0] + 2, c[1] + 2, c[2] - 3, c[3] - 3], 6, SOFT);
            }
            let nr = [c[0] + if narrow { 0 } else { 4 }, c[1] + 3, if narrow { cw } else { sm * 2 + 4 }, sm + 8];
            if n == self.today {
                dot(o, nr[0] + nr[2] / 2, nr[1] + nr[3] / 2, nr[3] / 2, RED);
            }
            let col = if n == self.today { WHITE } else if m == mm { TEXT } else { TEXT3 };
            label(o, nr[0], nr[1] + (nr[3] - sm * 5 / 4) / 2, nr[2], sm as u8, col, 4 | (n == self.today) as u8, &format!("{d}"));
            let v = self.of(n);
            if narrow {
                let k = v.len().min(3) as i32;
                for (j, &i) in v.iter().take(3).enumerate() {
                    dot(o, c[0] + cw / 2 - (k - 1) * 4 + j as i32 * 8, c[1] + c[3] - 5, 2, hue(self.evs[i].cal));
                }
                continue;
            }
            let mut cy = nr[1] + nr[3] + 2;
            let room = ((c[1] + c[3] - cy - 2) / chip).max(0) as usize;
            for (j, &i) in v.iter().enumerate() {
                if j >= room {
                    break;
                }
                if j + 1 == room && v.len() > room {
                    label(o, c[0] + 6, cy, 0, sm as u8, TEXT3, 4, &format!("+{}", v.len() - j));
                    break;
                }
                let e = &self.evs[i];
                let er = [c[0] + 3, cy, c[2] - 6, chip - 2];
                let on = self.pick == Some(i);
                let colr = hue(e.cal);
                if e.todo {
                    self.tick_box(o, er, i);
                    fit(o, [er[0] + 16, er[1] + 1, er[2] - 18], sm as u8, if e.done { TEXT3 } else { TEXT }, on, &e.title);
                } else if e.all || self.occ(i, n).is_some_and(|x| x.end > x.day) {
                    rect(o, er, 4, colr);
                    fit(o, [er[0] + 5, er[1] + 1, er[2] - 8], sm as u8, WHITE, on, &e.title);
                } else {
                    if on {
                        rect(o, er, 4, SIDEBAR);
                    }
                    dot(o, er[0] + 4, er[1] + er[3] / 2, 3, colr);
                    fit(o, [er[0] + 11, er[1] + 1, er[2] - 13], sm as u8, TEXT, on, &format!("{} {}", hm(self.times(i, n).0), e.title));
                }
                self.hits.push((er, Hit::Ev(i, n)));
                cy += chip;
            }
        }
        // Telefono alto: gli eventi del giorno scelto sotto il mese.
        let ly = gy + rows * ch + 8;
        if narrow && r[1] + r[3] - ly > (self.m.lh + 8) * 2 {
            rect(o, [r[0], ly - 4, r[2], 1], 0, SEP);
            let v = self.of(self.sel);
            if v.is_empty() {
                label(o, r[0], ly + 12, r[2], 0, TEXT3, 0, "Nessun evento");
            }
            let rh = self.m.lh + 8;
            for (j, &i) in v.iter().enumerate().take(((r[1] + r[3] - ly) / rh) as usize) {
                let row = [r[0] + 6, ly + j as i32 * rh, r[2] - 12, rh - 2];
                self.hits.push((row, Hit::Ev(i, self.sel)));
                self.ev_row(o, row, i, self.sel, self.pick == Some(i));
            }
        }
    }

    /// Riga di un evento: ore, colore del calendario, titolo e luogo.
    fn ev_row(&mut self, o: &mut Vec<u8>, row: [i32; 4], i: usize, n: i32, on: bool) {
        let (fs, sm) = (self.m.fs, self.small());
        if on {
            rect(o, row, 6, SOFT);
        }
        let (y, hw) = (self.ty(row[1], row[3]), fs * 7);
        let e = &self.evs[i];
        label(o, row[0] + 10, y + (fs - sm) / 2, hw, sm as u8, TEXT2, if e.all || e.todo { 8 } else { 4 | 8 }, &self.when_text(i, n));
        if e.todo {
            let b = [row[0] + 10 + hw, row[1], 16, row[3]];
            self.tick_box(o, b, i);
        } else {
            dot(o, row[0] + 14 + hw, row[1] + row[3] / 2, 4, hue(e.cal));
        }
        let t = if e.place.is_empty() { e.title.clone() } else { format!("{} · {}", e.title, e.place) };
        fit(o, [row[0] + 26 + hw, y, row[2] - hw - 36], 0, if e.done { TEXT3 } else { TEXT }, on, &t);
        if e.todo {
            self.hits.push(([row[0] + 6 + hw, row[1], 24, row[3]], Hit::Check(i)));
        }
    }

    /// Il quadratino di un'attività, pieno se è fatta.
    fn tick_box(&self, o: &mut Vec<u8>, r: [i32; 4], i: usize) {
        let e = &self.evs[i];
        let b = [r[0] + 2, r[1] + (r[3] - 10) / 2, 10, 10];
        rect(o, b, 3, hue(e.cal));
        if !e.done {
            rect(o, [b[0] + 2, b[1] + 2, 6, 6], 1, WINDOW);
        }
    }

    /// Settimana (7 colonne) o Giorno (1): riga di tutto il giorno, ore, eventi a blocchi
    /// affiancati se si sovrappongono, linea rossa di adesso.
    fn hours(&mut self, o: &mut Vec<u8>, r: [i32; 4], nd: i32) {
        let (fs, sm) = (self.m.fs, self.small());
        let start = if nd == 7 { self.sel - wd(self.sel) } else { self.sel };
        let gw = fs * 3 + 8;
        let (x0, cw) = (r[0] + gw, (r[2] - gw - 8) / nd);
        let mut y = r[1] + 6;
        for k in 0..nd {
            let n = start + k;
            let (_, _, d) = ymd(n);
            let t = if nd == 1 { day_name(n, ymd(self.today).0) } else { format!("{} {d}", &DAYS[wd(n) as usize][..3]) };
            let c = if n == self.today { RED } else { TEXT2 };
            label(o, x0 + k * cw, y, cw, sm as u8, c, 4 | (n == self.sel) as u8, &t);
            self.hits.push(([x0 + k * cw, y - 4, cw, sm * 2], Hit::Day(n)));
        }
        y += sm * 3 / 2 + 6;
        // Tutto il giorno, in cima.
        let top = |i: usize| self.evs[i].all || self.evs[i].todo;
        let alls: Vec<Vec<usize>> = (0..nd).map(|k| self.of(start + k).into_iter().filter(|&i| top(i)).collect()).collect();
        let na = alls.iter().map(Vec::len).max().unwrap_or(0) as i32;
        let ah = sm + 7;
        for (k, v) in alls.iter().enumerate() {
            for (j, &i) in v.iter().enumerate() {
                let er = [x0 + k as i32 * cw + 2, y + j as i32 * ah, cw - 4, ah - 2];
                rect(o, er, 4, hue(self.evs[i].cal));
                fit(o, [er[0] + 5, er[1] + 1, er[2] - 8], sm as u8, WHITE, self.pick == Some(i), &self.evs[i].title);
                self.hits.push((er, Hit::Ev(i, start + k as i32)));
            }
        }
        y += na * ah + (na > 0) as i32 * 4;
        rect(o, [r[0], y - 1, r[2], 1], 0, SEP);
        // Ore: circa 11 a schermo; l'ora scelta resta in vista.
        let hh = ((r[1] + r[3] - y) / 11).max(self.m.lh + 4);
        let vis = ((r[1] + r[3] - y) / hh).clamp(1, 24);
        let sh = self.min as i32 / 60;
        self.top = self.top.clamp((sh - vis + 1).max(0), sh.min(24 - vis));
        (self.vis, self.grid) = (vis, (y, hh));
        for k in 0..vis {
            let hy = y + k * hh;
            rect(o, [x0, hy, cw * nd, 1], 0, SEP);
            label(o, r[0], hy + 2, gw - 8, sm as u8, TEXT3, 2 | 4, &hm((self.top + k) as u16 * 60));
        }
        for k in 0..nd {
            let cr = [x0 + k * cw, y, cw, vis * hh];
            if k > 0 {
                rect(o, [cr[0], y, 1, cr[3]], 0, SEP);
            }
            self.hits.push((cr, Hit::Col(start + k)));
        }
        if self.pick.is_none() && (start..start + nd).contains(&self.sel) {
            let sy = y + (self.min as i32 - self.top * 60) * hh / 60;
            rect(o, [x0 + (self.sel - start) * cw + 2, sy + 1, cw - 4, hh / 2 - 1], 4, SOFT);
        }
        for k in 0..nd {
            let n = start + k;
            let v: Vec<usize> = self.of(n).into_iter().filter(|&i| !self.evs[i].all && !self.evs[i].todo).collect();
            let t: Vec<(u16, u16)> = v.iter().map(|&i| self.times(i, n)).collect();
            // Corsie: un evento va nella prima libera quando comincia.
            let mut ends: Vec<u16> = Vec::new();
            let lane: Vec<i32> = t
                .iter()
                .map(|&(from, to)| match ends.iter().position(|&x| x <= from) {
                    Some(l) => {
                        ends[l] = to;
                        l as i32
                    }
                    None => {
                        ends.push(to);
                        ends.len() as i32 - 1
                    }
                })
                .collect();
            let lw = cw / ends.len().max(1) as i32;
            for (j, &i) in v.iter().enumerate() {
                let (a, b) = ((t[j].0 as i32 - self.top * 60).max(0), (t[j].1 as i32 - self.top * 60).min(vis * 60));
                if b <= a {
                    continue;
                }
                let er = [x0 + k * cw + 2 + lane[j] * lw, y + a * hh / 60 + 1, lw - 4, ((b - a) * hh / 60 - 2).max(sm + 4)];
                self.block(o, er, i, n);
                self.hits.push((er, Hit::Ev(i, n)));
            }
        }
        if (start..start + nd).contains(&self.today) {
            let ny = y + (self.now as i32 - self.top * 60) * hh / 60;
            if ny >= y && ny < y + vis * hh {
                let nx = x0 + (self.today - start) * cw;
                rect(o, [nx, ny, cw, 2], 0, RED);
                dot(o, nx, ny + 1, 4, RED);
            }
        }
    }

    /// Evento a blocco pieno col colore del calendario: titolo, ore e luogo se c'è posto.
    fn block(&self, o: &mut Vec<u8>, r: [i32; 4], i: usize, n: i32) {
        let (e, sm, lh) = (&self.evs[i], self.small(), self.small() * 3 / 2);
        if self.pick == Some(i) {
            rect(o, [r[0] - 2, r[1] - 2, r[2] + 4, r[3] + 4], 6, TEXT);
        }
        rect(o, r, 4, hue(e.cal));
        let mut y = r[1] + 2;
        for (t, bold) in [(e.title.as_str(), true), (&*self.when_text(i, n), false), (e.place.as_str(), false)] {
            if t.is_empty() || y + lh > r[1] + r[3] + 2 {
                break;
            }
            fit(o, [r[0] + 5, y, r[2] - 8], sm as u8, WHITE, bold, t);
            y += lh;
        }
    }

    /// Agenda: i giorni con eventi uno sotto l'altro; con Cerca il campo in cima (se non sta nel titolo).
    fn agenda_view(&mut self, o: &mut Vec<u8>, r: [i32; 4]) {
        let mut y = r[1] + 8;
        if let Some(f) = self.find.clone().filter(|_| !self.cerca) {
            let fr = [r[0] + 10, y, r[2] - 20, self.m.lh + 8];
            campo(o, fr, self.finding, false, &f, "Cerca negli eventi");
            self.hits.push((fr, Hit::Find));
            y += fr[3] + 8;
        }
        let rows = self.agenda();
        if rows.is_empty() {
            let (k, t, f) = if self.find.as_deref().is_some_and(|f| !f.is_empty()) { (S_CERCA, "Nessun risultato", "Prova con un'altra parola.") } else { (S_OROLOGIO, "Nessun evento", "I prossimi impegni stanno qui, giorno per giorno.") };
            vuoto(o, &self.m, [r[0], y, r[2], r[1] + r[3] - y], k, t, f, "");
            return;
        }
        self.row = self.row.min(rows.len() - 1);
        // Righe a schermo: intestazione di ogni giorno, poi i suoi eventi.
        let mut lines: Vec<(i32, Option<usize>)> = Vec::new();
        for (k, &(n, _)) in rows.iter().enumerate() {
            if lines.last().is_none_or(|l| l.0 != n) {
                lines.push((n, None));
            }
            lines.push((n, Some(k)));
        }
        let rh = self.m.lh + 8;
        let vis = ((r[1] + r[3] - y) / rh).max(1);
        let at = lines.iter().position(|l| l.1 == Some(self.row)).unwrap_or(0) as i32;
        self.top = self.top.clamp((at - vis + 1).max(0), (at - 1).max(0));
        let year = ymd(self.today).0;
        for (j, &(n, k)) in lines.iter().enumerate().skip(self.top as usize).take(vis as usize) {
            let ly = y + (j as i32 - self.top) * rh;
            match k {
                None => {
                    let t = if n == SENZA { "Senza scadenza".into() } else if n == self.today { format!("Oggi, {}", day_name(n, year)) } else { day_name(n, year) };
                    fit(o, [r[0] + 16, self.ty(ly, rh) + 2, r[2] - 32], self.small() as u8, if n == self.today { RED } else { TEXT2 }, true, &t);
                }
                Some(k) => {
                    let row = [r[0] + 8, ly, r[2] - 16, rh - 2];
                    self.hits.push((row, Hit::Row(k)));
                    self.ev_row(o, row, rows[k].1, n, k == self.row);
                }
            }
        }
    }

    /// L'evento aperto: campi uno sotto l'altro (sullo stretto scorrono col fuoco), Elimina e Fatto.
    fn editor(&mut self, o: &mut Vec<u8>, r: [i32; 4]) {
        self.hits.push((r, Hit::Nothing));
        let Some(ed) = &self.ed else { return };
        let (e, at, new, fields, field) = (ed.e.clone(), ed.at, ed.i.is_none(), ed.fields(), ed.field());
        let (series, who) = (ed.series, ed.who.clone());
        let (fs, fh) = (self.m.fs, self.m.lh + 8);
        let (x, w) = (r[0] + 16, r[2] - 32);
        let mut y = r[1] + 12;
        if !self.narrow() {
            let t = match (e.todo, new) {
                (true, true) => "Nuova attività",
                (true, _) => "Attività",
                (_, true) => "Nuovo evento",
                _ => "Evento",
            };
            label(o, x, y, 0, (fs * 6 / 5) as u8, TEXT, 1, t);
            y += self.m.lh + 14;
        }
        let lw = (fs * 9).min(w * 2 / 5);
        let per = fh + 6;
        // Sullo stretto «Fatto» sta nella barra ed «Elimina» nei verbi: tutto lo spazio ai campi.
        let foot = if self.narrow() { 0 } else { fh + 24 };
        let n = fields.len();
        let room = ((r[1] + r[3] - y - foot) / per).clamp(1, n as i32) as usize;
        let first = at.min(n - 1).saturating_sub(room - 1).min(n - room);
        let year = ymd(self.today).0;
        for (k, &f) in fields.iter().enumerate().skip(first).take(room) {
            let ry = y + (k - first) as i32 * per;
            let on = f == field;
            label(o, x, self.ty(ry, fh), lw - 8, 0, TEXT2, 8, f.name(e.todo));
            let fr = [x + lw, ry, w - lw, fh];
            self.hits.push((fr, Hit::Field(k)));
            let text = match f {
                F::Title => Some((e.title.as_str(), "Che cosa")),
                F::Place => Some((e.place.as_str(), "Dove (facoltativo)")),
                F::People => Some((who.as_str(), "indirizzi email")),
                F::Note => Some((e.note.as_str(), "")),
                _ => None,
            };
            if let Some((t, hint)) = text {
                campo(o, fr, on, false, &t.replace('\n', " "), hint);
                continue;
            }
            let yes = |b: bool| String::from(if b { "Sì" } else { "No" });
            let v = match f {
                F::Scope => (if series { "Tutta la serie" } else { "Solo questo" }).into(),
                F::Day if e.day == SENZA => "Nessuna".into(),
                F::Day => day_name(e.day, year),
                F::AllDay => yes(e.all),
                F::From => hm(e.from),
                F::To if e.span > 0 => format!("{} (+{})", hm(e.to), e.span),
                F::To if e.to == 1440 => "24:00".into(),
                F::To => hm(e.to),
                F::Last => day_name(e.day + e.span as i32, year),
                F::Cal => self.books.get(e.cal as usize).map_or(String::new(), |b| b.name.clone()),
                F::Repeat => {
                    let base = rrule::split(&e.rule).0;
                    crate::rrule::presets(e.day).into_iter().find(|p| p.1 == base).map_or_else(|| "Personalizzata".into(), |p| p.0)
                }
                F::Times => match (rrule::split(&e.rule).1, rrule::part(&e.rule, "UNTIL").and_then(crate::ics::when)) {
                    (0, Some(u)) => format!("Fino al {}", day_name(u.0, year)),
                    (0, _) => "Per sempre".into(),
                    (c, _) => format!("{c} volte"),
                },
                F::Alarm => crate::modifica::alarm_name(e.alarm, e.all || e.todo),
                F::Reply => {
                    let mine = e.people.iter().find(|p| self.me.iter().any(|m| m.eq_ignore_ascii_case(&p.addr)));
                    match mine {
                        Some(p) => crate::ics::PARTSTAT[p.part as usize % 4].1.into(),
                        None => format!("{} invitati", e.people.len()),
                    }
                }
                _ => yes(e.done),
            };
            self.stepper(o, fr, &v, on, false, (f == F::Cal).then_some(hue(e.cal)));
            self.hits.push(([fr[0], fr[1], fr[3], fr[3]], Hit::Step(k, -1)));
            self.hits.push(([fr[0] + fr[2] - fr[3], fr[1], fr[3], fr[3]], Hit::Step(k, 1)));
        }
        if foot == 0 {
            return;
        }
        let (by, bw) = (r[1] + r[3] - fh - 12, fs * 6);
        let d = [x + w - bw, by, bw, fh];
        button(o, d, true, "Salva");
        self.hits.push((d, Hit::Done));
        if !new {
            let d = [x, by, bw, fh];
            tasto(o, d, GRAVE, "Elimina");
            self.hits.push((d, Hit::Delete));
        }
    }

    /// «Collega un account»: tre campi e Collega.
    fn account(&mut self, o: &mut Vec<u8>, r: [i32; 4]) {
        self.hits.push((r, Hit::Nothing));
        let Some(f) = &self.form else { return };
        let (v, at, nome) = (f.v.clone(), f.at, f.nome);
        let (fs, fh) = (self.m.fs, self.m.lh + 8);
        let (x, w) = (r[0] + 16, r[2] - 32);
        let mut y = r[1] + 12;
        label(o, x, y, w, (fs * 6 / 5) as u8, TEXT, 1 | 8, match nome {
            None => "Collega un account",
            Some(None) => "Nuovo calendario",
            Some(Some(_)) => "Rinomina calendario",
        });
        y += self.m.lh + 14;
        let hidden: String = v[1].chars().map(|_| '•').collect();
        let labels: &[&str] = if nome.is_some() { &["Nome"] } else { &crate::conto::LABELS };
        for (k, name) in labels.iter().enumerate() {
            label(o, x, y, w, self.small() as u8, TEXT2, 8, name);
            y += self.m.lh;
            let fr = [x, y, w, fh];
            let hint = if nome.is_some() { "Sport, Viaggi…" } else { ["nome@esempio.it", "password per le app", "https://…"][k] };
            campo(o, fr, at == k, false, if k == 1 { &hidden } else { &v[k] }, hint);
            self.hits.push((fr, Hit::Input(k)));
            y += fh + 10;
        }
        let d = [x + w - fs * 7, y + 6, fs * 7, fh];
        button(o, d, true, if nome.is_some() { "Salva" } else { "Collega" });
        self.hits.push((d, Hit::Done));
    }

    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        let (w, h) = (self.m.w, self.m.h);
        rect(o, [0, 0, w, h], 0, WINDOW);
        if self.narrow() && self.form.is_some() {
            return self.account(o, [0, 0, w, h]);
        }
        if self.narrow() && self.ed.is_some() {
            // Un foglio alla volta: l'evento prende tutto.
            return self.editor(o, [0, 0, w, h]);
        }
        let sw = self.posti().larghi(&self.m)[0];
        if sw > 0 {
            self.side(o, [0, 0, sw, h]);
        }
        let x = sw;
        // Largo: l'evento in un pannello a destra, la vista resta sotto gli occhi.
        let ew = if self.ed.is_some() || self.form.is_some() { (w / 3).clamp(300, 400) } else { 0 };
        let y = self.head(o, x, w - x - ew);
        let r = [x, y, w - x, h - y];
        match self.view {
            MESE => self.month(o, r),
            AGENDA => self.agenda_view(o, r),
            v => self.hours(o, r, if v == SETTIMANA { 7 } else { 1 }),
        }
        if ew > 0 {
            rect(o, [w - ew, 0, ew, h], 0, WINDOW);
            rect(o, [w - ew, 0, 1, h], 0, SEP);
            if self.form.is_some() {
                self.account(o, [w - ew, 0, ew, h]);
            } else {
                self.editor(o, [w - ew, 0, ew, h]);
            }
        }
        if let Some((_, col)) = self.posti().sopra(&self.m) {
            self.posti.velo(o, &self.m);
            self.hits.clear();
            self.side(o, col);
        }
    }

    /// Dichiarazione: misure (record 6), il ☰ (Evento, Vista, Calendari), i verbi, Cerca del titolo
    /// (record 10), la riga in fondo e gli eventi in arrivo (record 7).
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        menu(o, "Evento");
        if self.form.is_some() {
            let ok = if self.form.as_ref().is_some_and(|f| f.nome.is_some()) { "Salva" } else { "Collega" };
            item(o, 30, 0, "Invio", ok);
            item(o, 31, 0, "Esc", "Annulla");
            verb(o, 30, 0, 10, "Invio", ok);
        } else if let Some(ed) = &self.ed {
            let old = ed.i.is_none() as u8;
            item(o, 30, 0, "Invio", "Salva");
            item(o, 31, 0, "Esc", "Annulla");
            o.push(3);
            item(o, 3, old, "Ctrl Canc", "Elimina");
            let stretto = self.narrow();
            if stretto {
                pagina(o, 31, if old != 0 { "Nuovo evento" } else { "Evento" });
            }
            verb(o, 30, 0, if stretto { 255 } else { 10 }, "Invio", "Salva");
            verb(o, 3, old, 5, "Ctrl Canc", "Elimina");
        } else {
            let none = (self.pick.is_none() && self.view != AGENDA) as u8;
            item(o, 1, 0, "Ctrl N", "Nuovo evento");
            item(o, 6, 0, "Ctrl Maiusc N", "Nuova attività");
            if self.picked().is_some_and(|i| self.evs[i].todo) {
                item(o, 5, 0, "Spazio", "Fatta / da fare");
            }
            item(o, 2, self.pick.is_none() as u8, "Invio", "Modifica");
            item(o, 3, none, "Canc", "Elimina");
            item(o, 4, self.undo.is_none() as u8, "Ctrl Z", "Annulla");
            item(o, 7, self.pick.is_none() as u8, "", "Esporta in Documenti");
            menu(o, "Vista");
            for (k, v) in VIEWS.iter().enumerate() {
                item(o, 10 + k as u16, (k as u8 == self.view) as u8 * 2, ["Alt 1", "Alt 2", "Alt 3", "Alt 4"][k], v);
            }
            o.push(3);
            item(o, 14, 0, "Ctrl T", "Oggi");
            item(o, 15, 0, "PagSu", "Periodo precedente");
            item(o, 16, 0, "PagGiù", "Periodo successivo");
            o.push(3);
            item(o, 17, 0, "Ctrl F", "Cerca negli eventi");
            o.push(3);
            self.posti().declare(o, &self.m);
            menu(o, "Calendari");
            for (k, b) in self.books.iter().enumerate().take(10) {
                item(o, 20 + k as u16, (!b.hidden) as u8 * 2, "", &b.name);
            }
            o.push(3);
            item(o, 42, 0, "", "Nuovo calendario…");
            for (k, b) in self.books.iter().enumerate().take(10).filter(|(_, b)| b.url.is_empty() && !b.birthdays()) {
                item(o, 60 + k as u16, 0, "", &format!("Rinomina {}…", b.name));
            }
            o.push(3);
            item(o, 40, 0, "", "Collega un account…");
            item(o, 41, self.sync.servers.is_empty() as u8, "", "Sincronizza ora");
            for (k, (a, _)) in self.sync.servers.iter().enumerate().take(10) {
                item(o, 50 + k as u16, 0, "", &format!("Scollega {a}"));
            }
            verb(o, 1, 0, 3, "Ctrl N", "Nuovo");
            verb(o, 14, 0, 9, "Ctrl T", "Oggi");
            // Il record 10 c'è sempre: l'app isolata aspetta di vederlo per dire che la casella è sua.
            if !self.cerca {
                verb(o, 17, 0, 2, "Ctrl F", "Cerca");
            }
            let q = self.find.as_deref().unwrap_or("");
            cerca(o, self.finding, q, 0, if q.is_empty() { 0 } else { self.agenda().len() });
        }
        o.push(4);
        put_str(o, &self.status());
        for (t, s) in self.in_arrivo() {
            o.push(7);
            o.extend_from_slice(&t.to_le_bytes());
            put_str(o, &s);
        }
    }
}
