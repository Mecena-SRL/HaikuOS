//! Disegno a comandi e dichiarazione, come `haiku_testo::draw`: l'app dice cosa, la scrivania
//! disegna con i suoi caratteri e colori.
use super::*;
use haiku_testo::draw::{button, campo, cerca, item, label, menu, nums, put_str, rect, verb, ACCENT, FIELD, MAX_PAINT, SEP, SIDEBAR, SOFT, TEXT, TEXT2, TEXT3, WINDOW};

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

/// Testo dell'app a capo dentro `r` (comando 5); le righe citate (`>`) le smorza la scrivania.
fn para(o: &mut Vec<u8>, r: [i32; 4], c: u8, s: &str) {
    let s = cut(s, MAX_PAINT.saturating_sub(o.len() + 13).min(0xFFFF));
    if !s.is_empty() && r[2] > 0 && r[3] > 0 {
        o.push(5);
        nums(o, &r);
        o.extend_from_slice(&[0, c]);
        o.extend_from_slice(&(s.len() as u16).to_le_bytes());
        o.extend_from_slice(s.as_bytes());
    }
}

fn dot(o: &mut Vec<u8>, x: i32, y: i32, r: u8, c: u8) {
    if o.len() + 7 <= MAX_PAINT {
        o.push(4);
        nums(o, &[x, y]);
        o.extend_from_slice(&[r, c]);
    }
}

impl Posta {
    fn small(&self) -> u8 {
        (self.m.fs * 85 / 100) as u8
    }

    /// Alto del testo per centrarlo in una riga alta `h` che parte da `y`.
    fn ty(&self, y: i32, h: i32) -> i32 {
        y + (h - self.m.fs * 5 / 4) / 2
    }

    fn field(&self, o: &mut Vec<u8>, r: [i32; 4], t: &str, hint: &str, on: bool) {
        if r[3] < self.m.lh * 3 {
            return campo(o, r, on, false, t, hint);
        }
        // A più righe: lo stesso campo, con gli angoli del riquadro.
        let k = 1 + on as i32;
        rect(o, r, 14, if on { ACCENT } else { SEP });
        rect(o, [r[0] + k, r[1] + k, r[2] - 2 * k, r[3] - 2 * k], 14 - k as u8, FIELD);
        let lh = self.m.fs * 3 / 2;
        if t.is_empty() && !on {
            label(o, r[0] + 14, self.ty(r[1], self.m.lh + 8), 0, 0, TEXT3, 0, hint);
        } else {
            // Il cursore in fondo resta in vista: del testo lungo si mostrano le ultime righe.
            let fits = ((r[3] - 8) / lh).max(1) as usize;
            let all: Vec<&str> = t.split('\n').collect();
            let mut s = all[all.len().saturating_sub(fits)..].join("\n");
            if on {
                s.push('|');
            }
            para(o, [r[0] + 14, self.ty(r[1], self.m.lh + 8), r[2] - 28, r[3] - 8], TEXT, &s);
        }
    }

    /// Indietro sugli schermi stretti: «← dove si torna» e il titolo del foglio.
    fn bar(&mut self, o: &mut Vec<u8>, back: &str, title: &str) -> i32 {
        let (w, h) = (self.m.w, self.m.lh + 16);
        rect(o, [0, h - 1, w, 1], 0, SEP);
        label(o, 12, self.ty(0, h), 0, 0, ACCENT, 0, &format!("← {back}"));
        fit(o, [w / 3, self.ty(0, h), w / 3], 0, TEXT, true, title);
        self.hits.push(([0, 0, w / 3, h], Hit::Back));
        h
    }

    fn folders(&mut self, o: &mut Vec<u8>, r: [i32; 4], rh: i32) {
        rect(o, r, 0, SIDEBAR);
        let y0 = r[1] + 10 + self.small() as i32 * 2;
        label(o, r[0] + 14, r[1] + 12, 0, self.small(), TEXT3, 0, "Cartelle locali");
        for (k, n) in FOLDERS.iter().enumerate() {
            let row = [r[0] + 6, y0 + k as i32 * rh, r[2] - 12, rh - 2];
            if k as u8 == self.folder {
                rect(o, row, 6, SOFT);
            }
            let u = self.unread(k as u8);
            label(o, row[0] + 10, self.ty(row[1], row[3]), 0, 0, TEXT, (u > 0) as u8, n);
            if u > 0 {
                label(o, row[0], self.ty(row[1], row[3]), row[2] - 10, 0, ACCENT, 1 | 2 | 4, &format!("{u}"));
            }
            self.hits.push((row, Hit::Folder(k as u8)));
        }
    }

    /// Cerca veloce, colonne ed elenco a discussioni in `r`.
    fn list(&mut self, o: &mut Vec<u8>, r: [i32; 4], rh: i32) {
        let (x, w, sm) = (r[0], r[2], self.small() as i32);
        let fr = [x + 8, r[1] + 8, w - 16, self.m.lh + 8];
        let find = self.find.clone().unwrap_or_default();
        // Le colonne in riga con «Cartelle locali».
        let mut y = if self.cerca {
            r[1] + 12
        } else {
            self.field(o, fr, &find, "Cerca nei messaggi", self.finding);
            self.hits.push((fr, Hit::Find));
            fr[1] + fr[3] + 8
        };
        // Colonne come KMail: Oggetto, chi, Data.
        let (cw, dw) = ((w / 4).clamp(80, 180), self.m.fs * 5);
        let (xs, xf, xd) = (x + 24, x + w - dw - cw - 16, x + w - dw - 12);
        let out = matches!(self.folder, USCITA | BOZZE);
        label(o, xs, y, 0, sm as u8, TEXT3, 0, "Oggetto");
        label(o, xf, y, 0, sm as u8, TEXT3, 0, if out { "Destinatario" } else { "Mittente" });
        label(o, xd, y, dw, sm as u8, TEXT3, 2, "Data");
        y += sm * 3 / 2 + 4;
        rect(o, [x, y - 3, w, 1], 0, SEP);
        let rows = self.rows();
        self.vis = ((r[1] + r[3] - y) / rh).max(1) as usize;
        self.top = self.top.min(rows.len().saturating_sub(self.vis));
        if rows.is_empty() {
            label(o, x, y + 16, w, 0, TEXT3, 0, if find.is_empty() { "Nessun messaggio" } else { "Nessun risultato" });
        }
        for (k, &(i, re)) in rows.iter().enumerate().skip(self.top).take(self.vis) {
            let m = &self.msgs[i];
            let row = [x + 4, y + (k - self.top) as i32 * rh, w - 8, rh - 2];
            let (ty, unread) = (self.ty(row[1], row[3]), m.flags & READ == 0);
            if Some(i) == self.open {
                rect(o, row, 6, SOFT);
            }
            // Importante: nastro a sinistra; da leggere: punto e grassetto.
            if m.flags & STAR != 0 {
                rect(o, [row[0], row[1] + 3, 3, row[3] - 6], 1, ACCENT);
            }
            if unread {
                dot(o, x + 14, row[1] + row[3] / 2, 3, ACCENT);
            }
            let ind = if re { 16 } else { 0 };
            fit(o, [xs + ind, ty, xf - xs - ind - 10], 0, TEXT, unread, &m.subj);
            fit(o, [xf, ty, cw], 0, TEXT2, unread, name(if out { &m.to } else { &m.from }));
            label(o, xd, ty, dw, sm as u8, TEXT2, 2 | 4, &when(m.t, self.now, false));
            self.hits.push((row, Hit::Row(i)));
        }
    }

    /// Il messaggio scelto: fascia con oggetto, Da, A e data, poi il testo.
    fn reader(&mut self, o: &mut Vec<u8>, r: [i32; 4]) {
        let (fs, sm) = (self.m.fs, self.small());
        let Some(m) = self.open.and_then(|i| self.msgs.get(i)) else {
            label(o, r[0], r[1] + r[3] / 2 - fs, r[2], 0, TEXT3, 0, "Scegli un messaggio");
            return;
        };
        let (x, w, dw) = (r[0] + 16, r[2] - 32, fs * 8);
        let band = [r[0], r[1], r[2], fs * 6 / 5 * 5 / 4 + 2 * (fs * 3 / 2) + 22];
        rect(o, band, 0, SIDEBAR);
        let mut y = band[1] + 8;
        fit(o, [x, y, w - dw], 1, TEXT, true, &m.subj);
        label(o, x + w - dw, y + 2, dw, sm, TEXT2, 2 | 4, &when(m.t, self.now, true));
        y += fs * 6 / 5 * 5 / 4 + 4;
        for (k, (l, v)) in [("Da:", &m.from), ("A:", &m.to)].into_iter().enumerate() {
            let yy = y + k as i32 * (fs * 3 / 2);
            label(o, x, yy, fs * 3, 0, TEXT3, 2, l);
            fit(o, [x + fs * 3 + 8, yy, w - fs * 3 - 8], 0, TEXT2, false, v);
        }
        let body: Vec<&str> = m.body.split('\n').collect();
        let skip = self.skip.min(body.len().saturating_sub(1));
        let y = band[1] + band[3] + 14;
        para(o, [x, y, w, r[1] + r[3] - y - 8], TEXT, &body[skip..].join("\n"));
    }

    fn composer(&mut self, o: &mut Vec<u8>, r: [i32; 4]) {
        let Some(c) = &self.compose else { return };
        let (fs, fh) = (self.m.fs, self.m.lh + 8);
        let (x, w, lw) = (r[0] + 16, r[2] - 32, fs * 5);
        let f = c.f.clone();
        let at = c.at;
        for (k, n) in ["A:", "Oggetto:"].into_iter().enumerate() {
            let y = r[1] + 12 + k as i32 * (fh + 8);
            label(o, x, self.ty(y, fh), 0, 0, TEXT2, 0, n);
            let fr = [x + lw, y, w - lw, fh];
            self.field(o, fr, &f[k], if k == 0 { "nome@esempio.it" } else { "" }, at == k);
            self.hits.push((fr, Hit::Field(k)));
        }
        let y = r[1] + 12 + 2 * (fh + 8);
        let br = [x, y, w, r[1] + r[3] - y - fh - 24];
        self.field(o, br, &f[2], "Scrivi il messaggio", at == 2);
        self.hits.push((br, Hit::Field(2)));
        let sr = [x + w - fs * 11, r[1] + r[3] - fh - 12, fs * 11, fh];
        button(o, sr, true, "Metti in uscita");
        self.hits.push((sr, Hit::Send));
    }

    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        let (w, h) = (self.m.w, self.m.h);
        rect(o, [0, 0, w, h], 0, WINDOW);
        if self.narrow() {
            // Un foglio alla volta, con Indietro in alto.
            let rh = (self.m.lh + 14).max(self.m.fs * 3);
            match (self.compose.is_some(), self.level) {
                (true, _) => {
                    let how = self.compose.as_ref().map_or(0, |c| c.how as usize);
                    let y = self.bar(o, "Bozze", ["Nuovo messaggio", "Rispondi", "Rispondi a tutti", "Inoltra"][how]);
                    self.composer(o, [0, y, w, h - y]);
                }
                (_, 0) => self.folders(o, [0, 0, w, h], rh),
                (_, 1) => {
                    let y = self.bar(o, "Cartelle", FOLDERS[self.folder as usize]);
                    self.list(o, [0, y, w, h - y], rh);
                }
                _ => {
                    let y = self.bar(o, FOLDERS[self.folder as usize], "");
                    self.reader(o, [0, y, w, h - y]);
                }
            }
            return;
        }
        let fw = (w / 5).clamp(130, 190);
        self.folders(o, [0, 0, fw, h], self.m.lh + 12);
        rect(o, [fw, 0, 1, h], 0, SEP);
        let r = [fw + 1, 0, w - fw - 1, h];
        if self.compose.is_some() {
            return self.composer(o, r);
        }
        let lh = (h * 2 / 5).max(self.m.lh * 6);
        self.list(o, [r[0], 0, r[2], lh], self.m.lh + 8);
        rect(o, [r[0], lh, r[2], 1], 0, SEP);
        self.reader(o, [r[0], lh + 1, r[2], h - lh - 1]);
    }

    /// Dichiarazione: misure (record 6), il ☰ (Messaggio, Cartella), i verbi, Cerca del titolo
    /// (record 10, con l'elenco a schermo) e la riga in fondo.
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        let none = self.open.is_none() as u8;
        let flags = self.open.map_or(0, |i| self.msgs[i].flags);
        if self.compose.is_some() {
            menu(o, "Messaggio");
            item(o, 30, 0, "Ctrl Invio", "Metti in uscita");
            item(o, 31, 0, "Esc", "Tieni nelle Bozze");
            verb(o, 30, 0, 7, "Ctrl Invio", "Metti in uscita");
            verb(o, 31, 0, 8, "Esc", "Bozze");
        } else {
            menu(o, "Messaggio");
            item(o, 1, 0, "Ctrl N", "Nuovo messaggio");
            item(o, 2, none, "R", "Rispondi");
            item(o, 3, none, "A", "Rispondi a tutti");
            item(o, 4, none, "F", "Inoltra");
            o.push(3);
            item(o, 5, none | ((flags & READ == 0) as u8 * 2), "M", "Da leggere");
            item(o, 6, none | ((flags & STAR != 0) as u8 * 2), "S", "Importante");
            o.push(3);
            item(o, 7, none, "Canc", "Sposta nel Cestino");
            item(o, 8, self.undo.is_none() as u8, "Ctrl Z", "Annulla");
            menu(o, "Cartella");
            for (k, n) in FOLDERS.iter().enumerate() {
                item(o, 10 + k as u16, (k as u8 == self.folder) as u8 * 2, ["Alt 1", "Alt 2", "Alt 3", "Alt 4"][k], n);
            }
            o.push(3);
            item(o, 20, 0, "Ctrl F", "Cerca nei messaggi");
            item(o, 14, (!self.msgs.iter().any(|m| m.folder == CESTINO)) as u8, "", "Svuota il cestino");
            verb(o, 1, 0, 3, "Ctrl N", "Scrivi");
            verb(o, 2, none, 4, "R", "Rispondi");
            verb(o, 7, none, 5, "Canc", "Cestino");
            if !self.narrow() || self.level == 1 {
                let q = self.find.as_deref().unwrap_or("");
                cerca(o, self.finding, q, 0, if q.is_empty() { 0 } else { self.rows().len() });
            }
        }
        o.push(4);
        put_str(o, &self.status());
    }
}
