//! Disegno a comandi e dichiarazione, come `haiku_testo::draw`: l'app dice cosa, la scrivania
//! disegna con i suoi caratteri e colori.
use super::*;
use haiku_testo::draw::{button, item, label, menu, nums, put_str, rect, riga, verb, ACCENT, FIELD, MAX_PAINT, SEP, SOFT, TEXT, TEXT2, TEXT3, WINDOW};

/// Colori fissi di Carta e luce (`paint_cmds` 15-18): inchiostro, sigillo, sabbia, carta.
const INK: u8 = 15;
const TERRA: u8 = 16;
const SAND: u8 = 17;
const PAPER: u8 = 18;
/// Ore grandi: con le grazie (stile 16), non tradotte (4).
const SERIF: u8 = 4 | 16;

fn dot(o: &mut Vec<u8>, x: i32, y: i32, r: i32, c: u8) {
    if o.len() + 7 <= MAX_PAINT {
        o.push(4);
        nums(o, &[x, y]);
        o.extend_from_slice(&[r.clamp(1, 255) as u8, c]);
    }
}

/// Casella di un segno delle ore grandi: le cifre di Source Serif 4 sono larghe mezzo em, «:» e
/// «,» 0,3 (con un po' di margine, se no la scrivania le taglia coi puntini).
fn cell(size: i32, c: char) -> i32 {
    size * if c.is_ascii_digit() { 58 } else { 34 } / 100
}

/// Larghezza delle ore grandi a cifre ferme.
fn cells(size: i32, s: &str) -> i32 {
    s.chars().map(|c| cell(size, c)).sum()
}

/// Ore grandi da `x`: ogni cifra al centro della sua casella, così il tempo che corre non balla.
fn big(o: &mut Vec<u8>, mut x: i32, y: i32, size: i32, c: u8, s: &str) {
    let mut b = [0u8; 4];
    for ch in s.chars() {
        let w = cell(size, ch);
        label(o, x, y, w, size.clamp(2, 255) as u8, c, SERIF, ch.encode_utf8(&mut b));
        x += w;
    }
}

/// Interruttore: pillola col pomello, acceso a destra.
fn switch(o: &mut Vec<u8>, x: i32, y: i32, on: bool) {
    rect(o, [x, y, 40, 22], 11, if on { ACCENT } else { SEP });
    dot(o, x + if on { 29 } else { 11 }, y + 11, 8, PAPER);
}

impl Orologio {
    fn short(&self) -> bool {
        self.m.h < 320
    }

    /// Margine e altezza delle viste in alto; salite nell'intestazione, alte come i verbi accanto
    /// (la riga resta alta uguale).
    fn tab_hw(&self) -> (i32, i32) {
        let (pad, bh) = if self.short() { (4, self.m.lh + 6) } else { (8, self.m.lh + 12) };
        if self.su { (pad + (bh - self.m.lh - 4) / 2, self.m.lh + 4) } else { (pad, bh) }
    }

    fn small(&self) -> u8 {
        (self.m.fs * 85 / 100).max(2) as u8
    }

    /// Alto del testo per centrarlo in una riga alta `h` che parte da `y`.
    fn ty(&self, y: i32, h: i32) -> i32 {
        y + (h - self.m.fs * 5 / 4) / 2
    }

    /// Colonna al centro, larga al più 560 punti (come le pagine di GNOME).
    fn col(&self) -> (i32, i32) {
        let w = (self.m.w - if self.short() { 16 } else { 40 }).clamp(120, 560);
        ((self.m.w - w) / 2, w)
    }

    fn field(&self, o: &mut Vec<u8>, r: [i32; 4], t: &str, hint: &str, on: bool) {
        rect(o, r, 6, if on { ACCENT } else { SEP });
        rect(o, [r[0] + 1, r[1] + 1, r[2] - 2, r[3] - 2], 5, FIELD);
        let y = self.ty(r[1], r[3]);
        match (t.is_empty() && !on, on) {
            (true, _) => label(o, r[0] + 10, y, r[2] - 20, 0, TEXT3, 8, hint),
            (_, true) => label(o, r[0] + 10, y, r[2] - 20, 0, TEXT, 4 | 8, &format!("{t}|")),
            _ => label(o, r[0] + 10, y, r[2] - 20, 0, TEXT, 4 | 8, t),
        }
    }

    /// Riquadro della lista `v` da `y` al fondo, righe alte `rh`: la prima riga e quante si vedono.
    fn frame(&mut self, o: &mut Vec<u8>, v: usize, y: i32, rh: i32) -> (usize, usize) {
        let n = self.count(v);
        self.vis[v] = ((self.m.h - 8 - y) / rh).max(1) as usize;
        self.top[v] = self.top[v].min(n.saturating_sub(self.vis[v]));
        let shown = self.vis[v].min(n - self.top[v]);
        let (x, w, h) = (self.col().0, self.col().1, shown as i32 * rh);
        rect(o, [x, y, w, h], 8, SEP);
        rect(o, [x + 1, y + 1, w - 2, h - 2], 7, WINDOW);
        (self.top[v], shown)
    }

    /// Fondo della riga `k` di `shown` (scelta o no) e la riga sotto: dà il colore del fondo.
    fn row_bg(&self, o: &mut Vec<u8>, ry: i32, rh: i32, k: usize, shown: usize, on: bool) -> u8 {
        let (x, w) = self.col();
        if k + 1 < shown {
            rect(o, [x + 12, ry + rh - 1, w - 24, 1], 0, SEP);
        }
        if on {
            rect(o, [x + 4, ry + 3, w - 8, rh - 6], 6, SOFT);
        }
        if on { SOFT } else { WINDOW }
    }

    /// Comandi di disegno dell'area: le viste in alto, poi la vista, il modulo, la scelta della
    /// città o quello che suona.
    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        rect(o, [0, 0, self.m.w, self.m.h], 0, WINDOW);
        if let Some(r) = self.ring {
            return self.ringing(o, r);
        }
        let y = self.tabs(o);
        if self.ed.is_some() {
            self.editor(o, y)
        } else if self.pick.is_some() {
            self.picker(o, y)
        } else {
            match self.view {
                0 => self.world(o, y),
                1 => self.alarm_list(o, y),
                2 => self.watch_view(o, y),
                _ if self.adding || self.timers.is_empty() => self.presets(o, y),
                _ => self.timer_list(o, y),
            }
        }
    }

    /// Le quattro viste in alto, come in GNOME Orologi: la scelta su fondo tenue.
    fn tabs(&mut self, o: &mut Vec<u8>) -> i32 {
        let (pad, bh) = self.tab_hw();
        let vw = (self.m.fs * 7).min((self.m.w - 16) / 4);
        let x0 = (self.m.w - 4 * vw) / 2;
        for (v, l) in VIEWS.iter().enumerate() {
            let (r, on) = ([x0 + v as i32 * vw, pad, vw, bh], v == self.view);
            if on {
                rect(o, r, 6, SOFT);
            }
            label(o, r[0], self.ty(r[1], r[3]), r[2], 0, if on { TEXT } else { TEXT2 }, on as u8, l);
            self.hits.push((r, Hit::View(v)));
        }
        rect(o, [0, 2 * pad + bh, self.m.w, 1], 0, SEP);
        2 * pad + bh + 1
    }

    /// Mondo: l'ora di qui in grande con la data, sotto le città.
    fn world(&mut self, o: &mut Vec<u8>, mut y: i32) {
        let (x, w) = self.col();
        let (fs, lh) = (self.m.fs, self.m.lh);
        let here = hm(self.now as i64);
        if self.short() {
            let size = (lh * 2).min(34);
            big(o, x + 4, y + 6, size, TEXT, &here);
            let dx = x + 4 + cells(size, &here) + 14;
            label(o, dx, y + 8, x + w - dx, 0, TEXT, 8, &self.today());
            label(o, dx, y + 8 + lh, x + w - dx, self.small(), TEXT2, 4 | 8, CITIES[0].name);
            y += size * 5 / 4 + 12;
        } else {
            let size = (self.m.h / 6).clamp(40, 80);
            big(o, self.m.w / 2 - cells(size, &here) / 2, y + 18, size, TEXT, &here);
            y += 18 + size * 5 / 4;
            label(o, x, y, w, 0, TEXT2, 0, &format!("{} · {}", self.today(), CITIES[0].name));
            y += lh + 18;
        }
        if self.cities.is_empty() {
            label(o, x, y + 6, w, 0, TEXT3, 0, "Le città che aggiungi compaiono qui");
            let bw = fs * 10;
            let r = [self.m.w / 2 - bw / 2, y + lh + 16, bw, lh + 12];
            button(o, r, true, "Aggiungi città");
            self.hits.push((r, Hit::Add));
            return;
        }
        let rh = if self.short() { fs * 2 + 12 } else { lh * 2 + 18 };
        let (top, shown) = self.frame(o, 0, y, rh);
        for k in 0..shown {
            let (i, ry) = (top + k, y + k as i32 * rh);
            let c = self.cities[i];
            let (t, sub, day) = self.city_time(c);
            let bg = self.row_bg(o, ry, rh, k, shown, i == self.sel[0]);
            // Giorno o notte: sole di sabbia, luna d'inchiostro.
            let (dx, dy) = (x + 20, ry + rh / 2);
            if day {
                dot(o, dx, dy, 6, SAND);
            } else {
                dot(o, dx, dy, 6, INK);
                dot(o, dx + 3, dy - 2, 5, bg);
            }
            let ny = ry + (rh - fs * 5 / 4 - lh) / 2;
            label(o, x + 36, ny, w / 2, 0, TEXT, 1 | 4 | 8, CITIES[c].name);
            label(o, x + 36, ny + lh, w * 6 / 10, self.small(), TEXT2, 8, &sub);
            let size = if self.short() { fs * 3 / 2 } else { fs * 2 + 2 };
            label(o, x + w * 6 / 10, ry + (rh - size * 5 / 4) / 2, w * 4 / 10 - 16, size as u8, TEXT, 2 | SERIF, &t);
            self.hits.push(([x, ry, w, rh], Hit::Row(i)));
        }
    }

    /// Vista vuota: un cerchio tenue col più, la frase e il pulsante per cominciare.
    fn empty(&mut self, o: &mut Vec<u8>, mut y: i32, what: &str, act: &str) {
        let (x, w) = self.col();
        let c = self.m.w / 2;
        if !self.short() {
            dot(o, c, y + 44, 34, SOFT);
            label(o, c - 34, y + 44 - 18, 68, 28, TEXT2, 0, "+");
            y += 96;
        }
        label(o, x, y, w, 0, TEXT2, 0, what);
        let bw = self.m.fs * 10;
        let r = [c - bw / 2, y + self.m.lh + 10, bw, self.m.lh + 12];
        button(o, r, true, act);
        self.hits.push((r, Hit::Add));
    }

    /// Sveglie: l'ora grande, nome e giorni, l'interruttore.
    fn alarm_list(&mut self, o: &mut Vec<u8>, y: i32) {
        let (x, w) = self.col();
        let (fs, lh) = (self.m.fs, self.m.lh);
        let y = y + if self.short() { 6 } else { 16 };
        if self.alarms.is_empty() {
            return self.empty(o, y, "Nessuna sveglia", "Nuova sveglia");
        }
        let rh = if self.short() { fs * 2 + 16 } else { lh * 2 + 28 };
        let size = if self.short() { fs * 3 / 2 } else { fs * 2 + 6 };
        let (top, shown) = self.frame(o, 1, y, rh);
        for k in 0..shown {
            let (i, ry) = (top + k, y + k as i32 * rh);
            let a = self.alarms[i].clone();
            self.row_bg(o, ry, rh, k, shown, i == self.sel[1]);
            let ny = ry + (rh - size * 5 / 4 - lh) / 2;
            label(o, x + 16, ny, 0, size as u8, if a.on { TEXT } else { TEXT3 }, SERIF, &hm(a.at as i64 * 60));
            let sub = if a.name.is_empty() { repeat(a.days) } else { format!("{} · {}", a.name, repeat(a.days)) };
            label(o, x + 16, ny + size * 5 / 4, w - 96, self.small(), TEXT2, 4 | 8, &sub);
            switch(o, x + w - 60, ry + (rh - 22) / 2, a.on);
            self.hits.push(([x, ry, w - 72, rh], Hit::Row(i)));
            self.hits.push(([x + w - 72, ry, 72, rh], Hit::Switch(i)));
        }
    }

    /// Cronometro: il tempo grande, Giro o Azzera e Avvia, Pausa o Riprendi, poi i giri.
    fn watch_view(&mut self, o: &mut Vec<u8>, mut y: i32) {
        let (x, w) = self.col();
        let (fs, lh, short) = (self.m.fs, self.m.lh, self.short());
        let (t, run, any) = (watch(self.sw()), self.sw_at.is_some(), self.sw() > 0);
        let main = if run { "Pausa" } else if any { "Riprendi" } else { "Avvia" };
        let side = if run || !any { "Giro" } else { "Azzera" };
        let (bw, bh) = (fs * 8, lh + if short { 8 } else { 14 });
        let (r1, r2);
        if short {
            let size = 36;
            big(o, x + 4, y + 8, size, TEXT, &t);
            let by = y + 8 + (size * 5 / 4 - bh) / 2;
            (r1, r2) = ([x + w - 2 * bw - 8, by, bw, bh], [x + w - bw, by, bw, bh]);
            y += size * 5 / 4 + 16;
        } else {
            let size = (self.m.h / 5).clamp(40, 88).min(w / 5);
            big(o, self.m.w / 2 - cells(size, &t) / 2, y + 24, size, TEXT, &t);
            y += 24 + size * 5 / 4 + 14;
            (r1, r2) = ([self.m.w / 2 - bw - 6, y, bw, bh], [self.m.w / 2 + 6, y, bw, bh]);
            y += bh + 22;
        }
        button(o, r1, false, side);
        button(o, r2, true, main);
        if run || any {
            self.hits.push((r1, Hit::Side));
        }
        self.hits.push((r2, Hit::Main));
        // Giri: l'ultimo in cima, col tempo del giro e il totale.
        let n = self.laps.len();
        let rh = lh + 10;
        let shown = (((self.m.h - 8 - y) / rh).max(0) as usize).min(n);
        if shown == 0 {
            return;
        }
        rect(o, [x, y, w, shown as i32 * rh], 8, SEP);
        rect(o, [x + 1, y + 1, w - 2, shown as i32 * rh - 2], 7, WINDOW);
        for k in 0..shown {
            let (i, ry) = (n - 1 - k, y + k as i32 * rh);
            self.row_bg(o, ry, rh, k, shown, false);
            let lap = self.laps[i] - if i > 0 { self.laps[i - 1] } else { 0 };
            let ty = self.ty(ry, rh);
            label(o, x + 16, ty, 0, 0, TEXT2, 0, &format!("Giro {}", i + 1));
            label(o, x + w / 3, ty, w / 3, 0, TEXT, 4, &format!("+{}", watch(lap)));
            label(o, x + w * 2 / 3 - 16, ty, w / 3, 0, TEXT2, 2 | 4, &watch(self.laps[i]));
        }
    }

    /// Nuovo timer: le durate pronte in una griglia e quella da scrivere.
    fn presets(&mut self, o: &mut Vec<u8>, mut y: i32) {
        let (x, w) = self.col();
        let (fs, lh, short) = (self.m.fs, self.m.lh, self.short());
        y += if short { 6 } else { 20 };
        if !short {
            label(o, x, y, w, (fs * 3 / 2) as u8, TEXT, 1 | 16, "Nuovo timer");
            y += fs * 3 / 2 * 5 / 4 + 16;
        }
        let (gap, gh) = if short { (4, lh + 6) } else { (8, lh + 24) };
        let gw = (w.min(fs * 30) - 2 * gap) / 3;
        let gx = self.m.w / 2 - (3 * gw + 2 * gap) / 2;
        for (i, &m) in PRESETS.iter().enumerate() {
            let r = [gx + (i % 3) as i32 * (gw + gap), y + (i / 3) as i32 * (gh + gap), gw, gh];
            button(o, r, i == self.pre, &if m == 60 { "1 ora".into() } else { format!("{m} min") });
            self.hits.push((r, Hit::Preset(i)));
        }
        y += 3 * (gh + gap) + if short { 2 } else { 12 };
        let r = [gx, y, 3 * gw + 2 * gap, lh + if short { 6 } else { 12 }];
        self.field(o, r, &self.custom, "Altra durata, come 7 o 1:30", self.pre == 9);
        self.hits.push((r, Hit::Custom));
    }

    /// Timer: il tempo che manca, il nome, Avvia o Pausa e Azzera, la barra che avanza.
    fn timer_list(&mut self, o: &mut Vec<u8>, y: i32) {
        let (x, w) = self.col();
        let (fs, lh) = (self.m.fs, self.m.lh);
        let y = y + if self.short() { 6 } else { 16 };
        let rh = if self.short() { fs * 2 + 18 } else { lh * 2 + 34 };
        let size = if self.short() { fs * 3 / 2 } else { fs * 2 + 6 };
        let (bw, bh) = (fs * 6, lh + 6);
        let (top, shown) = self.frame(o, 3, y, rh);
        for k in 0..shown {
            let (i, ry) = (top + k, y + k as i32 * rh);
            let t = self.timers[i].clone();
            let (left, run) = (self.left(&t), t.end != 0);
            self.row_bg(o, ry, rh, k, shown, i == self.sel[3]);
            let ny = ry + (rh - 6 - size * 5 / 4 - lh) / 2;
            big(o, x + 16, ny, size, if run { TEXT } else { TEXT2 }, &clock(left));
            label(o, x + 16, ny + size * 5 / 4, w - 2 * bw - 48, self.small(), TEXT2, 4 | 8, &t.title());
            let pw = w - 32;
            rect(o, [x + 16, ry + rh - 9, pw, 3], 1, SEP);
            rect(o, [x + 16, ry + rh - 9, (pw as i64 * (t.dur - left.min(t.dur)) as i64 / t.dur.max(1) as i64) as i32, 3], 1, ACCENT);
            let by = ry + (rh - 6 - bh) / 2;
            let (r1, r2) = ([x + w - 2 * bw - 22, by, bw, bh], [x + w - bw - 14, by, bw, bh]);
            button(o, r1, !run, if run { "Pausa" } else if left < t.dur { "Riprendi" } else { "Avvia" });
            button(o, r2, false, "Azzera");
            self.hits.push(([x, ry, w - 2 * bw - 26, rh], Hit::Row(i)));
            self.hits.push((r1, Hit::Play(i)));
            self.hits.push((r2, Hit::Reset(i)));
        }
    }

    /// Aggiungi città: il campo di ricerca e le città, con l'ora di là.
    fn picker(&mut self, o: &mut Vec<u8>, mut y: i32) {
        let (x, w) = self.col();
        let (fs, lh, short) = (self.m.fs, self.m.lh, self.short());
        y += if short { 6 } else { 14 };
        let r = [x, y, w, lh + if short { 6 } else { 12 }];
        let q = self.pick.clone().unwrap_or_default();
        self.field(o, r, &q, "Cerca una città", true);
        y += r[3] + if short { 6 } else { 12 };
        let list = self.picks();
        if list.is_empty() {
            label(o, x, y + 8, w, 0, TEXT3, 0, "Nessuna città con questo nome");
            return;
        }
        let rh = if short { fs * 2 + 10 } else { lh * 2 + 14 };
        let (top, shown) = self.frame(o, 4, y, rh);
        for k in 0..shown {
            let (i, ry) = (top + k, y + k as i32 * rh);
            let c = list[i];
            let (t, sub, _) = self.city_time(c);
            self.row_bg(o, ry, rh, k, shown, i == self.pick_sel);
            let ny = ry + (rh - fs * 5 / 4 - lh) / 2;
            label(o, x + 16, ny, w * 6 / 10, 0, TEXT, 1 | 4 | 8, CITIES[c].name);
            label(o, x + 16, ny + lh, w * 7 / 10, self.small(), TEXT2, 8, &format!("{} · {sub}", CITIES[c].land));
            label(o, x + w * 7 / 10, self.ty(ry, rh), w * 3 / 10 - 16, 0, TEXT, 2 | 4, &t);
            self.hits.push(([x, ry, w, rh], Hit::Row(i)));
        }
    }

    /// Modulo della sveglia: Ora, Ripeti coi sette giorni, Nome, Rimanda; Annulla e Fatto.
    fn editor(&mut self, o: &mut Vec<u8>, mut y: i32) {
        let Some(e) = self.ed.clone() else { return };
        let (x, w) = self.col();
        let (fs, lh, short) = (self.m.fs, self.m.lh, self.short());
        y += if short { 6 } else { 16 };
        if !short {
            label(o, x, y, 0, (fs * 3 / 2) as u8, TEXT, 1 | 16, if e.i.is_some() { "Modifica sveglia" } else { "Nuova sveglia" });
            y += fs * 3 / 2 * 5 / 4 + 14;
        }
        let (lw, fh, gap) = (fs * 6, lh + if short { 6 } else { 12 }, if short { 4 } else { 10 });
        let (fx, fw) = (x + lw, w - lw);
        for (f, name) in FIELDS.iter().enumerate() {
            label(o, x, self.ty(y, fh), lw - 8, 0, if e.at == f { TEXT } else { TEXT2 }, 0, name);
            match f {
                0 => self.field(o, [fx, y, fw.min(fs * 8), fh], &e.time, "07:30", e.at == 0),
                1 => {
                    let pw = ((fw - 24) / 7).min(fs * 4);
                    for (d, l) in DAYS.iter().enumerate() {
                        let (r, on) = ([fx + d as i32 * (pw + 4), y, pw, fh], e.days >> d & 1 != 0);
                        if e.at == 1 && e.day == d {
                            rect(o, [r[0] - 2, r[1] - 2, r[2] + 4, r[3] + 4], 8, ACCENT);
                            rect(o, [r[0], r[1], r[2], r[3]], 6, WINDOW);
                        }
                        rect(o, r, 6, if on { ACCENT } else { SEP });
                        if !on {
                            rect(o, [r[0] + 1, r[1] + 1, r[2] - 2, r[3] - 2], 5, FIELD);
                        }
                        label(o, r[0], self.ty(r[1], r[3]), r[2], 0, if on { PAPER } else { TEXT2 }, on as u8, l);
                        self.hits.push((r, Hit::Day(d)));
                    }
                }
                2 => self.field(o, [fx, y, fw, fh], &e.name, "Per esempio Lavoro", e.at == 2),
                _ => {
                    let r = [fx, y, fs * 8, fh];
                    button(o, r, e.at == 3, &format!("{} minuti", e.snooze));
                    self.hits.push((r, Hit::Snooze));
                }
            }
            if f != 1 {
                self.hits.push(([fx, y, fw, fh], Hit::Field(f)));
            }
            y += fh + gap;
        }
        if !short {
            let (bw, bh) = (fs * 7, lh + 12);
            y += 10;
            for (r, l, main, h) in [([x + w - bw, y, bw, bh], "Fatto", true, Hit::Done), ([x + w - 2 * bw - 8, y, bw, bh], "Annulla", false, Hit::Cancel)] {
                button(o, r, main, l);
                self.hits.push((r, h));
            }
            if e.i.is_some() {
                button(o, [x, y, bw, bh], false, "Elimina");
                self.hits.push(([x, y, bw, bh], Hit::Delete));
            }
        }
    }

    /// Quello che suona prende tutta l'area: l'ora che lampeggia, il nome, Rimanda e Ferma.
    fn ringing(&mut self, o: &mut Vec<u8>, r: Ring) {
        let (fs, lh) = (self.m.fs, self.m.lh);
        let (c, h) = (self.m.w / 2, self.m.h);
        let (kind, t, name, again) = match r {
            Ring::Alarm(i) => ("Sveglia", self.alarms.get(i).map_or(0, |a| a.at as i64 * 60), self.alarms.get(i).map(|a| a.name.clone()), "Rimanda"),
            Ring::Timer(i) => ("Timer finito", 0, self.timers.get(i).map(|t| t.title()), "Ricomincia"),
        };
        let t = if matches!(r, Ring::Alarm(_)) { hm(t) } else { clock(0) };
        let size = if self.short() { 40 } else { (h / 4).clamp(48, 96) };
        let mut y = (h - (lh + 4 + size * 5 / 4 + 6 + lh + 18 + lh + 12)) / 2;
        label(o, 0, y, self.m.w, 0, TEXT2, 0, kind);
        y += lh + 4;
        big(o, c - cells(size, &t) / 2, y, size, if (self.ms / 500).is_multiple_of(2) { TERRA } else { TEXT }, &t);
        y += size * 5 / 4 + 6;
        label(o, 0, y, self.m.w, 0, TEXT, 1 | 4, &name.unwrap_or_default());
        y += lh + 18;
        let (bw, bh) = (fs * 8, lh + 12);
        for (r, l, main, hit) in [([c - bw - 6, y, bw, bh], again, false, Hit::Later), ([c + 6, y, bw, bh], "Ferma", true, Hit::Stop)] {
            button(o, r, main, l);
            self.hits.push((r, hit));
        }
    }

    /// ☰ Vista e quello della vista, verbi, riga in fondo e (record 7) le prossime volte che
    /// suonano sveglie e timer, che il sistema tiene anche a Orologio chiuso.
    pub fn declare(&self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        menu(o, "Vista");
        for (v, l) in VIEWS.iter().enumerate() {
            item(o, 1 + v as u16, ((v == self.view) as u8) << 1, ["Alt 1", "Alt 2", "Alt 3", "Alt 4"][v], l);
        }
        let undo = self.undo.is_none() as u8;
        if let Some(r) = self.ring {
            let again = if matches!(r, Ring::Alarm(_)) { "Rimanda" } else { "Ricomincia" };
            menu(o, VIEWS[self.view]);
            item(o, 40, 0, "Invio", "Ferma");
            item(o, 41, 0, "Spazio", again);
            verb(o, 40, 0, 10, "Invio", "Ferma");
            verb(o, 41, 0, 9, "Spazio", again);
        } else if let Some(e) = &self.ed {
            let new = e.i.is_none() as u8;
            menu(o, "Sveglia");
            item(o, 30, 0, "Invio", "Fatto");
            item(o, 31, 0, "Esc", "Annulla");
            o.push(3);
            item(o, 12, new, "Ctrl Canc", "Elimina");
            verb(o, 30, 0, 10, "Invio", "Fatto");
            verb(o, 12, new, 5, "Ctrl Canc", "Elimina");
        } else if self.pick.is_some() {
            verb(o, 32, 0, 4, "Esc", "Indietro");
        } else {
            match self.view {
                0 => {
                    let none = self.cities.is_empty() as u8;
                    menu(o, "Città");
                    item(o, 10, 0, "Ctrl N", "Aggiungi città…");
                    item(o, 12, none, "Canc", "Togli dall'elenco");
                    item(o, 13, undo, "Ctrl Z", "Annulla");
                    verb(o, 10, 0, 3, "Ctrl N", "Aggiungi città");
                }
                1 => {
                    let none = self.alarms.is_empty() as u8;
                    menu(o, "Sveglia");
                    item(o, 10, 0, "Ctrl N", "Nuova sveglia");
                    item(o, 11, none, "Invio", "Modifica");
                    item(o, 14, none, "Spazio", "Accendi o spegni");
                    item(o, 12, none, "Canc", "Elimina");
                    item(o, 13, undo, "Ctrl Z", "Annulla");
                    verb(o, 10, 0, 3, "Ctrl N", "Nuova");
                    verb(o, 11, none, 11, "Invio", "Modifica");
                }
                2 => {
                    let (run, any) = (self.sw_at.is_some() as u8, (self.sw() > 0) as u8);
                    menu(o, "Cronometro");
                    item(o, 20, 0, "Spazio", if run == 1 { "Pausa" } else { "Avvia" });
                    item(o, 21, 1 - run, "Invio", "Giro");
                    item(o, 12, run | (1 - any), "Canc", "Azzera");
                }
                _ => {
                    let none = self.timers.is_empty() as u8;
                    menu(o, "Timer");
                    item(o, 10, 0, "Ctrl N", "Nuovo timer");
                    item(o, 22, none, "Spazio", "Avvia o ferma");
                    item(o, 23, none, "←", "Azzera");
                    item(o, 12, none, "Canc", "Elimina");
                    item(o, 13, undo, "Ctrl Z", "Annulla");
                    if self.adding && none == 0 {
                        verb(o, 33, 0, 4, "Esc", "Indietro");
                    } else {
                        verb(o, 10, 0, 3, "Ctrl N", "Nuovo timer");
                    }
                }
            }
        }
        if self.ring.is_none() {
            // Le quattro viste (`tabs`): nell'intestazione se ci stanno, come in GNOME Orologi.
            let ((pad, bh), w) = (self.tab_hw(), self.m.fs * 28);
            riga(o, (self.m.w - w) / 2, pad, w, bh, 2 * pad + bh + 1);
        }
        o.push(4);
        put_str(o, &self.status());
        for (t, s) in self.upcoming() {
            o.push(7);
            o.extend_from_slice(&t.to_le_bytes());
            put_str(o, &s);
        }
    }
}
