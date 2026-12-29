//! Disegno a comandi e dichiarazione, come `haiku_contatti::draw`: qui dove e cosa, la scrivania
//! disegna con i suoi caratteri e colori. Misure delle tavole (docs/telefono.md §7): tessere da 56
//! punti sul telefono, 44 sul tablet, 40 sulla scrivania; pillole da 56; Chiama verde (`bene`, colore
//! 19), Termina corallo (`distintivo`, 20).
use super::*;
use haiku_contatti::draw::{avatar, dot, fit, para};
use haiku_testo::draw::{campo_con, anteprima, azioni, fatto, vuoto, Anteprima, R_ALLARME, R_LATO, R_SCELTA, scelta, S_CESTINO, S_NIENTE, S_OROLOGIO, cerca, item, label, menu, put_str, rect, scorre, scorsa, segno, testata, verb, ACCENT, FIELD, SEP, SIDEBAR, SOFT, TEXT, TEXT2, TEXT3, WINDOW};

const BENE: u8 = 19;
const DIST: u8 = 20;
/// Corallo e verde velati (fondo dei chip e del conto di Protezione).
const DIST_V: u8 = 21;
const BENE_V: u8 = 22;
const BIANCO: u8 = 255;
/// Segni del comando 7 (`iso::SEGNI`).
const S_CALL: u8 = 0;
const S_HANG: u8 = 1;
const S_PAD: u8 = 3;
const S_SHIELD: u8 = 4;
const S_REC: u8 = 5;
const S_VM: u8 = 6;
const S_ERASE: u8 = 7;
const S_BLOCK: u8 = 8;
const S_IN: u8 = 10;
const S_OUT: u8 = 11;
const S_PAUSE: u8 = 13;
const S_BELL: u8 = 14;
const S_USER: u8 = 15;
const S_CLOCK: u8 = 20;
const S_CHEV: u8 = 23;
const S_LOCK: u8 = 25;
const S_PLAY: u8 = 26;
/// Segni dei comandi in chiamata, nell'ordine di `COMANDI`.
const S_CMD: [u8; 6] = [2, S_PAD, 12, S_REC, S_PAUSE, S_BELL];
const KEYS: [char; 12] = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '*', '0', '#'];

/// Larghezza stimata di un testo (la scrivania misura, il cuore no): per centrare e andare a capo.
fn est(t: &str, fs: i32) -> i32 {
    t.chars().count() as i32 * fs * 48 / 100
}

/// Righe che servono a `t` in `w`, con un po' di margine per gli a capo fra le parole.
fn righe_di(t: &str, w: i32, fs: i32) -> i32 {
    ((est(t, fs) * 108 / 100 + w - 1) / w.max(1)).max(1)
}

/// Alto del testo di corpo `s` centrato in una riga alta `h` da `y`.
fn ty(y: i32, h: i32, s: i32) -> i32 {
    y + (h - s * 5 / 4) / 2
}

/// Pillola (o tessera) piena col segno e la parola centrati.
fn pillola(o: &mut Vec<u8>, r: [i32; 4], rad: i32, bg: u8, fg: u8, s: u8, t: &str, fs: i32) {
    rect(o, r, rad.clamp(0, 255) as u8, bg);
    let x = r[0] + (r[2] - 30 - est(t, fs) * 105 / 100) / 2;
    segno(o, x, r[1] + (r[3] - 22) / 2, 22, s, fg);
    label(o, x + 30, ty(r[1], r[3], fs), 0, fs as u8, fg, 1, t);
}

/// Pulsante quieto: bordo sottile e parola (e segno) nel colore dato.
fn quieto(o: &mut Vec<u8>, r: [i32; 4], fondo: u8, c: u8, s: Option<u8>, t: &str, fs: i32) {
    rect(o, r, 10, SEP);
    rect(o, [r[0] + 1, r[1] + 1, r[2] - 2, r[3] - 2], 9, fondo);
    let g = if s.is_some() { 26 } else { 0 };
    let x = r[0] + (r[2] - g - est(t, fs)) / 2;
    if let Some(s) = s {
        segno(o, x, r[1] + (r[3] - 18) / 2, 18, s, c);
    }
    label(o, x + g, ty(r[1], r[3], fs), 0, fs as u8, c, 0, t);
}

/// Occhiello: parola maiuscola piccola color luce sopra un gruppo.
fn occhiello(o: &mut Vec<u8>, x: i32, y: i32, t: &str, fs: i32) {
    label(o, x, y, 0, (fs * 78 / 100) as u8, ACCENT, 1, t);
}

fn chip(o: &mut Vec<u8>, cx: i32, y: i32, t: &str, fs: i32) {
    let w = est(t, fs) + 40;
    rect(o, [cx - w / 2, y, w, 28], 14, DIST_V);
    dot(o, cx - w / 2 + 15, y + 14, 4, DIST);
    label(o, cx - w / 2 + 26, ty(y, 28, fs), 0, fs as u8, DIST, 1 | 4, t);
}

impl Telefono {
    fn sm(&self) -> i32 {
        self.m.fs * 85 / 100
    }

    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        let (w, h) = (self.m.w, self.m.h);
        rect(o, [0, 0, w, h], 0, WINDOW);
        let f = self.forma();
        if f == 0 {
            return self.tasti(o, w, h);
        }
        if f == 1 {
            let a = [0, 0, w, h];
            return match (self.cur.is_some(), self.pagina) {
                (true, _) => self.chiamata(o, a),
                (_, Pagina::Tastiera) => self.tastiera(o, a),
                (_, Pagina::Scheda) if self.sel.is_some() => self.scheda(o, a),
                (_, Pagina::Protezione) => self.protezione(o, a),
                (_, Pagina::Bloccati) => self.bloccati_(o, a),
                (_, Pagina::Linea) => self.linea(o, a),
                _ => self.elenco(o, a),
            };
        }
        // Tablet: la colonna del telefono e a destra la scelta; scrivania: anche le viste a sinistra.
        let lat = self.posti().larghi(&self.m)[0];
        if lat > 0 {
            self.laterale(o, [0, 0, lat, h]);
        }
        let lw = if f == 3 { 360 } else { (w * 44 / 100).min(400) };
        self.elenco(o, [lat, 0, lw, h]);
        rect(o, [lat + lw, 0, 1, h], 0, SEP);
        let (px, pw) = (lat + lw + 1, w - lat - lw - 1);
        let cut = |m: i32| [px + (pw - pw.min(m)) / 2, 0, pw.min(m), h];
        match (self.cur.is_some(), self.pagina) {
            (true, _) => self.chiamata(o, cut(560)),
            (_, Pagina::Protezione) => self.protezione(o, cut(620)),
            (_, Pagina::Bloccati) => self.bloccati_(o, cut(620)),
            (_, Pagina::Linea) => self.linea(o, cut(520)),
            (_, Pagina::Scheda) if self.sel.is_some() => self.scheda(o, cut(640)),
            _ => self.tastiera(o, cut(420)),
        }
    }

    /// Chiamate: i preferiti, i filtri e le righe per giorno; sul telefono il
    /// pulsante «Tastiera» sotto il pollice (lo scudo di Protezione sta nella riga del titolo).
    fn elenco(&mut self, o: &mut Vec<u8>, [x, y0, w, h]: [i32; 4]) {
        let (fs, sm, f) = (self.m.fs, self.sm(), self.forma());
        let mut y = y0 + 10;
        // Senza linea: detto in cima, e un tocco porta a collegarne una.
        if !self.ph.modem.online && self.find.is_empty() {
            let r = [x + 12, y, w - 24, 48];
            quieto(o, r, WINDOW, ACCENT, None, "Collega un account telefonico", sm);
            self.hits.push((r, Hit::Linea));
            y += 58;
        }
        if self.posti().larghi(&self.m)[0] == 0 {
            // In un foglio basso i preferiti lasciano il posto alle chiamate.
            let pref: Vec<String> = self.preferiti().iter().filter(|_| h >= 320).map(|c| c.name.clone()).collect();
            let cw = (w - 24) / 5;
            for (i, n) in pref.iter().enumerate() {
                let cx = x + 12 + cw * i as i32 + cw / 2;
                avatar(o, cx, y + 28, 24, n);
                label(o, cx - cw / 2, y + 58, cw, sm as u8, TEXT2, 4, n.split_whitespace().next().unwrap_or(""));
                self.hits.push(([cx - cw / 2, y, cw, 78], Hit::Pref(i)));
            }
            y += if pref.is_empty() { 0 } else { 82 };
            // Filtri: quelli che non ci stanno scorrono, quello scelto resta in vista.
            let perse = self.perse();
            let ws: Vec<i32> = FILTRI.iter().enumerate().map(|(i, t)| est(t, sm) + 26 + if i == 1 && perse > 0 { 22 } else { 0 }).collect();
            let fine: i32 = ws[..=self.filtro as usize].iter().map(|w| w + 6).sum();
            let mut cx = x + 12 - (fine - 6 - (w - 24)).max(0);
            for (i, t) in FILTRI.iter().enumerate() {
                let (cw, on) = (ws[i], self.filtro == i as u8);
                let r = [cx, y, cw, 32];
                if cx >= x + 12 && cx + cw <= x + w - 12 {
                    match on {
                        true => rect(o, r, 16, ACCENT),
                        false => {
                            rect(o, r, 16, SEP);
                            rect(o, [cx + 1, y + 1, cw - 2, 30], 15, WINDOW);
                        }
                    }
                    label(o, cx + 13, ty(y, 32, sm), 0, sm as u8, if on { BIANCO } else { TEXT2 }, on as u8, t);
                    if i == 1 && perse > 0 {
                        dot(o, cx + cw - 20, y + 16, 9, DIST);
                        label(o, cx + cw - 29, ty(y, 32, sm * 4 / 5), 18, (sm * 4 / 5) as u8, BIANCO, 1 | 4, &format!("{perse}"));
                    }
                    self.hits.push((r, Hit::Filtro(i as u8)));
                }
                cx += cw + 6;
            }
            y += 42;
        }
        // Righe per giorno; la scelta resta in vista.
        let rh = self.m.anteprima(false);
        azioni(o, (S_CALL, "Chiama"), (S_CESTINO, "Elimina"));
        if core::mem::take(&mut self.reveal) {
            if let Some(p) = self.sel.and_then(|s| self.rows.iter().position(|r| r.0 == s)) {
                if p < self.top {
                    self.top = p;
                } else if p >= self.top + self.vis.max(1) {
                    self.top = p + 1 - self.vis.max(1);
                }
            }
        }
        if self.rows.is_empty() && self.in_rubrica().is_empty() {
            let (t, f) = if self.log.is_empty() { ("Nessuna chiamata", "Quelle fatte e ricevute stanno qui.") } else { ("Nessuna chiamata qui", "") };
            vuoto(o, &self.m, [x, y, w, y0 + h - y], S_OROLOGIO, t, f, "");
        }
        let (oggi, bottom) = (self.now / 1440, y0 + h);
        let (mut giorno, mut i) = (None, self.top);
        while i < self.rows.len() {
            let (j, n) = self.rows[i];
            let d = self.log[j].at / 1440;
            if giorno != Some(d) {
                if y + 28 + rh > bottom {
                    break;
                }
                occhiello(o, x + 16, y + 8, &giorno_txt(d, oggi).to_uppercase(), fs);
                (y, giorno) = (y + 28, Some(d));
            }
            if y + rh > bottom {
                break;
            }
            let r = [x + 6, y, w - 12, rh - 2];
            self.riga(o, r, j, n);
            self.hits.push((r, Hit::Riga(i)));
            (y, i) = (y + rh, i + 1);
        }
        self.vis = i - self.top;
        let trovati: Vec<(String, String)> = self.in_rubrica().iter().map(|c| (c.0.into(), c.1.into())).collect();
        if !trovati.is_empty() && y + 28 + 58 <= bottom {
            occhiello(o, x + 16, y + 8, "RUBRICA", fs);
            y += 28;
            for (k, (n, p)) in trovati.iter().enumerate() {
                if y + 58 > bottom {
                    break;
                }
                let r = [x + 6, y, w - 12, 56];
                avatar(o, x + 36, y + 28, 20, n);
                fit(o, [x + 68, y + 8, w - 90], fs as u8, TEXT, false, n);
                fit(o, [x + 68, y + 30, w - 90], sm as u8, TEXT2, false, &tel(p));
                self.hits.push((r, Hit::Contatto(k)));
                y += 58;
            }
        }
        if f == 1 {
            let r = [x + w - 156, y0 + h - 72, 140, 56];
            pillola(o, r, 18, ACCENT, BIANCO, S_PAD, "Tastiera", fs + 1);
            self.hits.push((r, Hit::Fab));
        }
    }

    /// Una riga: chi, cosa è successo (il segno dice il verso) e l'ora.
    fn riga(&self, o: &mut Vec<u8>, r: [i32; 4], j: usize, n: u32) {
        let c = &self.log[j];
        let noto = self.chi(&c.num);
        let nome = match n {
            1 => self.nome(&c.num),
            n => format!("{} ({n})", self.nome(&c.num)),
        };
        let segno = match c.esito {
            Esito::Fatta => S_OUT,
            Esito::Ricevuta | Esito::Persa => S_IN,
            Esito::Filtrata => S_SHIELD,
            Esito::Segreteria => S_VM,
            Esito::Fermata => S_BLOCK,
        };
        let scelta = self.sel == Some(j) && self.forma() >= 2;
        anteprima(o, r, &Anteprima {
            chi: &nome,
            quando: &format!("{:02}:{:02}", c.at % 1440 / 60, c.at % 60),
            assaggio: &self.dice(c),
            st: R_LATO | if scelta { R_SCELTA } else { 0 } | if c.esito == Esito::Persa { R_ALLARME } else { 0 },
            volto: if noto.is_some() { S_NIENTE } else if self.spam_di(&c.num).is_some() { S_SHIELD } else { S_USER },
            segno,
            ..Anteprima::default()
        });
    }

    /// Cosa è successo, in poche parole: «14 min · registrata», «filtrata · «offerta…»».
    pub fn dice(&self, c: &Chiamata) -> String {
        let mut v: Vec<String> = Vec::new();
        match c.esito {
            Esito::Fatta | Esito::Ricevuta if c.dur > 0 => v.push(durata(c.dur)),
            Esito::Fatta => v.push("non ha risposto".into()),
            Esito::Ricevuta => {}
            Esito::Persa => v.push("persa".into()),
            Esito::Filtrata => v.push("filtrata".into()),
            Esito::Segreteria => v.push("segreteria".into()),
            Esito::Fermata => v.push("fermata".into()),
        }
        if c.reg {
            v.push("registrata".into());
        }
        if !c.nota.is_empty() {
            v.push(c.nota.clone());
        }
        v.join(" · ")
    }

    /// Scrivania: le viste a sinistra (filtri, Protezione, numeri bloccati) coi conti.
    fn laterale(&mut self, o: &mut Vec<u8>, col: [i32; 4]) {
        let n = self.hits.len();
        let mut l = self.posti.barra(o, col, &self.m);
        let (fe, fi) = self.fermate();
        let altre = matches!(self.pagina, Pagina::Protezione | Pagina::Bloccati);
        let voci = [("Chiamate", S_CLOCK, 0), ("Perse", S_IN, self.perse()), ("Segreteria", S_VM, 0), ("Registrazioni", S_REC, 0), ("Spam", S_BLOCK, 0), ("Protezione", S_SHIELD, fe + fi), ("Numeri bloccati", S_LOCK, self.bloccati.len())];
        for (i, (t, s, n)) in voci.into_iter().enumerate() {
            if i == 5 {
                l.filo(o);
            }
            let (on, h) = match i {
                0..=4 => (!altre && self.filtro == i as u8, Hit::Filtro(i as u8)),
                5 => (self.pagina == Pagina::Protezione, Hit::Prot),
                _ => (self.pagina == Pagina::Bloccati, Hit::Bloccati),
            };
            let n = if n > 0 { format!("{n}") } else { String::new() };
            let r = l.voce(o, (s, 0), t, &n, on as u8 | ((i == 1) as u8) << 2);
            self.hits.push((r, h));
        }
        self.posti.fine(o, l, &mut self.hits[n..]);
    }

    /// Una tessera della tastiera: cifra grande, lettere piccole; quella appena premuta si accende.
    fn tessera(&mut self, o: &mut Vec<u8>, r: [i32; 4], c: char) {
        let lit = self.lit.is_some_and(|l| l.0 == c);
        rect(o, r, 10, if lit { ACCENT } else { FIELD });
        let ds = r[3] * 45 / 100;
        let lettere = match c {
            '2' => "ABC",
            '3' => "DEF",
            '4' => "GHI",
            '5' => "JKL",
            '6' => "MNO",
            '7' => "PQRS",
            '8' => "TUV",
            '9' => "WXYZ",
            '0' => "+",
            _ => "",
        };
        let dy = if lettere.is_empty() || r[3] < 44 { (r[3] - ds * 5 / 4) / 2 } else { r[3] * 6 / 100 };
        label(o, r[0], r[1] + dy, r[2], ds as u8, if lit { BIANCO } else { TEXT }, 4, c.encode_utf8(&mut [0; 4]));
        if !lettere.is_empty() && r[3] >= 44 {
            let ls = (r[3] * 17 / 100).max(8);
            label(o, r[0], r[1] + r[3] - ls * 5 / 4 - r[3] / 12, r[2], ls as u8, if lit { BIANCO } else { TEXT2 }, 1 | 4, lettere);
        }
        self.hits.push((r, Hit::Cifra(c)));
    }

    /// La tastiera: chi corrisponde in alto, poi il vassoio col numero, le tessere, Chiama verde al
    /// centro e Cancella a destra.
    fn tastiera(&mut self, o: &mut Vec<u8>, [x, y0, w, h]: [i32; 4]) {
        let (fs, sm) = (self.m.fs, self.sm());
        let mut y = y0 + 8;
        let (gap, pad, big) = (8, 16, (fs * 5 / 2).min(36));
        let nh = big * 5 / 4 + 8;
        // Tessere da 56 sul telefono (44 col mouse), più basse se no non resta posto per chi corrisponde.
        let k = ((y0 + h - y - 90 - (18 + nh + 8 + 56 + 12)) / 4 - gap).clamp(36, if self.forma() == 1 { 56 } else { 44 });
        let tray = 18 + nh + 4 * (k + gap) + 8 + 56 + 12;
        let t0 = (y0 + h - tray).max(y + 8);
        let d = self.ph.dial_buf.clone();
        let ms: Vec<(String, String)> = self.corrisponde(&d).iter().map(|c| (c.name.clone(), c.phones.first().cloned().unwrap_or_default())).collect();
        if !ms.is_empty() && y + 90 <= t0 {
            occhiello(o, x + 16, y + 8, "CORRISPONDE", fs);
            y += 30;
            for (i, (n, p)) in ms.iter().enumerate() {
                if y + 60 > t0 {
                    break;
                }
                scelta(o, [x + 8, y, w - 16, 58], i == 0);
                avatar(o, x + 36, y + 29, 20, n);
                fit(o, [x + 68, y + 9, w - 90], fs as u8, if i == 0 { ACCENT } else { TEXT }, false, n);
                fit(o, [x + 68, y + 31, w - 90], sm as u8, TEXT2, false, &tel(p));
                self.hits.push(([x + 8, y, w - 16, 58], Hit::Trovato(i)));
                y += 62;
            }
        } else if d.is_empty() && y + 60 <= t0 {
            label(o, x, y + 24, w, sm as u8, TEXT3, 0, "Scrivi un numero, o le lettere di un nome");
        }
        rect(o, [x, t0, w, tray], 18, SIDEBAR);
        rect(o, [x, t0 + 18, w, tray - 18], 0, SIDEBAR);
        rect(o, [x + w / 2 - 18, t0 + 8, 36, 4], 2, SEP);
        label(o, x + pad, t0 + 18 + (nh - big * 5 / 4) / 2, w - 2 * pad, big as u8, TEXT, 4, &tel(&d));
        let tw = (w - 2 * pad - 2 * gap) / 3;
        let yy = t0 + 18 + nh;
        for (i, c) in KEYS.iter().enumerate() {
            let i = i as i32;
            self.tessera(o, [x + pad + i % 3 * (tw + gap), yy + i / 3 * (k + gap), tw, k], *c);
        }
        let py = yy + 4 * (k + gap) + 8;
        let pw = 168.min(w - 2 * pad - 120);
        let pr = [x + (w - pw) / 2, py, pw, 56];
        pillola(o, pr, 28, BENE, WINDOW, S_CALL, "Chiama", fs + 2);
        self.hits.push((pr, Hit::Chiama));
        if !d.is_empty() {
            let er = [x + w - pad - 56, py, 56, 56];
            segno(o, er[0] + 14, py + 14, 28, S_ERASE, TEXT2);
            self.hits.push((er, Hit::Cancella));
        }
    }

    /// In chiamata: chi, il tempo, in alto la registrazione; in mezzo la trascrizione dal vivo o il
    /// menu vocale a pulsanti, poi i sei comandi; in fondo Termina, dove arriva il pollice. Mentre
    /// squilla: Rifiuta e Rispondi, e l'assistente che risponde per te.
    fn chiamata(&mut self, o: &mut Vec<u8>, [x, y0, w, h]: [i32; 4]) {
        let Some(c) = self.cur.clone() else { return };
        if c.filtro {
            return self.filtro_(o, [x, y0, w, h], &c);
        }
        let (fs, sm, cx) = (self.m.fs, self.sm(), x + w / 2);
        let ring = matches!(self.ph.call, CallState::Ringing(_));
        let spam = self.spam_di(&c.num).map(|s| s.n);
        let mut y = y0 + 14;
        match (c.reg, spam) {
            (true, _) => chip(o, cx, y, &format!("Registrazione · {}", orologio(self.parla(&c))), sm),
            (_, Some(n)) => chip(o, cx, y, &format!("Sospetto spam · {n} segnalazioni"), sm),
            _ => {}
        }
        y += 40;
        let noto = self.chi(&c.num).map(|p| p.name.clone());
        // Sotto: Termina e i comandi, su una riga se è largo e basso; col menu vocale stretto solo i tre che servono
        // (Tastiera, Vivavoce, Aspetta per me). In mezzo la trascrizione o il menu: il volto solo se
        // dopo tutto questo resta posto.
        let fila = if w >= 460 && h < 560 { 6 } else { 3 };
        let cmd: &[usize] = match () {
            _ if !self.motore => &[0, 1, 4],
            _ if c.ivr.is_empty() || fila == 6 || h >= 600 => &[0, 1, 2, 3, 4, 5],
            _ => &[1, 2, 5],
        };
        let file = (cmd.len() as i32 + fila - 1) / fila;
        let mezzo = if c.tasti { 4 * 48 + 30 + fs * 2 - file * 84 } else if !c.ivr.is_empty() { 150 } else if c.righe.is_empty() { 0 } else { 100 };
        if ring || h - 86 - file * 84 - mezzo - (y - y0) - 84 - fs * 6 - 22 >= 0 {
            match &noto {
                Some(n) => avatar(o, cx, y + 36, 36, n),
                None => {
                    dot(o, cx, y + 36, 36, SIDEBAR);
                    segno(o, cx - 18, y + 18, 36, S_USER, TEXT2);
                }
            }
            y += 84;
        }
        let ts = fs * 7 / 4;
        label(o, x + 12, y, w - 24, ts as u8, TEXT, 1 | 4, &self.nome(&c.num));
        y += ts * 5 / 4 + 4;
        let sotto = if noto.is_some() || spam.is_some() { tel(&c.num) } else if c.cifrata { "chiamata cifrata".into() } else { "numero sconosciuto".into() };
        label(o, x + 12, y, w - 24, sm as u8, TEXT2, 4, &sotto);
        y += sm * 5 / 4 + 6;
        let (stato, bs) = match (ring, c.su) {
            (true, _) => ("Chiamata in arrivo".into(), fs * 5 / 4),
            (_, Some(_)) => (orologio(self.parla(&c)), fs * 5 / 2),
            _ => ("Chiamata in corso…".into(), fs * 5 / 4),
        };
        label(o, x + 12, y, w - 24, bs as u8, if c.su.is_some() { TEXT } else { TEXT2 }, 4, &stato);
        y += bs * 5 / 4 + 12;
        let bottom = y0 + h - 16;
        if ring {
            let pw = ((w - 48) / 2).min(170);
            let (a, b) = ([cx - pw - 8, bottom - 56, pw, 56], [cx + 8, bottom - 56, pw, 56]);
            pillola(o, a, 28, DIST, WINDOW, S_HANG, "Rifiuta", fs + 1);
            pillola(o, b, 28, BENE, WINDOW, S_CALL, "Rispondi", fs + 1);
            let ar = [cx - 140, a[1] - 60, 280, 42];
            if self.motore {
                quieto(o, ar, WINDOW, ACCENT, Some(S_SHIELD), "Fai rispondere l'assistente", sm);
            }
            self.hits.extend([(a, Hit::Rifiuta(false)), (b, Hit::Rispondi)]);
            if self.motore {
                self.hits.push((ar, Hit::Assistente));
            }
            return;
        }
        let tr = [cx - 104, bottom - 56, 208, 56];
        pillola(o, tr, 28, DIST, WINDOW, S_HANG, "Termina", fs + 1);
        self.hits.push((tr, Hit::Termina));
        let fondo = tr[1] - 14;
        if c.tasti {
            // La tastiera al posto dei comandi, per i menu vocali che vogliono i toni.
            let g = 8;
            let k = ((fondo - 30 - fs * 2 - y) / 4 - g).clamp(32, 44);
            let kw = (w.min(360) - 32 - 2 * g) / 3;
            let top = fondo - 4 * (k + g) - 30;
            let kx = cx - (3 * kw + 2 * g) / 2;
            for (i, ch) in KEYS.iter().enumerate() {
                let i = i as i32;
                self.tessera(o, [kx + i % 3 * (kw + g), top + i / 3 * (k + g), kw, k], *ch);
            }
            label(o, x + 12, top - fs * 2, w - 24, (fs * 3 / 2) as u8, TEXT, 4, &c.toni);
            let nr = [cx - 90, fondo - 26, 180, 26];
            label(o, nr[0], nr[1], nr[2], sm as u8, ACCENT, 1, "Nascondi la tastiera");
            self.hits.push((nr, Hit::Cmd(1)));
            return;
        }
        let cw = (w - 32).min(fila * 120) / fila;
        let gy = fondo - file * 84;
        for (n, &i) in cmd.iter().enumerate() {
            let n = n as i32;
            let (ccx, cy) = (cx - cw * (fila - 1) / 2 + n % fila * cw, gy + n / fila * 84 + 28);
            let on = c.flag(i);
            let (bg, fg) = match (on, i) {
                (true, 3) => (DIST, BIANCO),
                (true, _) => (ACCENT, BIANCO),
                _ => (SIDEBAR, TEXT),
            };
            dot(o, ccx, cy, 28, bg);
            segno(o, ccx - 12, cy - 12, 24, S_CMD[i], fg);
            let lc = if !on { TEXT2 } else if i == 3 { DIST } else { ACCENT };
            label(o, ccx - cw / 2, cy + 33, cw, sm as u8, lc, on as u8, COMANDI[i]);
            self.hits.push(([ccx - cw / 2, cy - 30, cw, 80], Hit::Cmd(i as u8)));
        }
        let spazio = [x + 16, y, w - 32, gy - 10 - y];
        if !c.ivr.is_empty() {
            self.ivr(o, spazio, &c);
        } else if !c.righe.is_empty() && spazio[3] > 70 {
            self.dal_vivo(o, spazio, &c, noto.as_deref().unwrap_or("Chiamante"));
        }
    }

    /// Le ultime frasi che ci stanno, dal basso: chi parla in colore, poi il testo.
    fn dal_vivo(&self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4], c: &Corrente, chi: &str) {
        let (fs, lh) = (self.m.fs, self.m.lh);
        let h = h.min(220);
        rect(o, [x, y, w, h], 14, SEP);
        rect(o, [x + 1, y + 1, w - 2, h - 2], 13, WINDOW);
        occhiello(o, x + 14, y + 12, "TRASCRIZIONE DAL VIVO", fs);
        let (top, mut yy) = (y + 32, y + h - 10);
        for r in c.righe.iter().rev() {
            let n = righe_di(&r.t, w - 28, fs);
            if yy - n * lh - lh < top {
                break;
            }
            yy -= n * lh;
            para(o, [x + 14, yy, w - 28, n * lh], fs as u8, TEXT, &r.t);
            yy -= lh;
            let nome = if r.io { "Tu" } else { chi.split_whitespace().next().unwrap_or(chi) };
            label(o, x + 14, yy + 2, 0, self.sm() as u8, ACCENT, 1 | 4, nome);
            yy -= 6;
        }
    }

    fn ivr(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4], c: &Corrente) {
        let (fs, sm) = (self.m.fs, self.sm());
        occhiello(o, x, y + 4, "MENU VOCALE", fs);
        label(o, x, y + 24, 0, sm as u8, TEXT2, 0, "Ho capito le scelte: tocca, o premi il tasto.");
        let n = if w >= 520 { 3 } else { 2 };
        let bw = (w - 8 * (n - 1)) / n;
        for (i, (k, t)) in c.ivr.iter().enumerate() {
            let i = i as i32;
            let r = [x + i % n * (bw + 8), y + 50 + i / n * 48, bw, 40];
            if r[1] + 40 > y + h {
                break;
            }
            quieto(o, r, WINDOW, TEXT, None, "", sm);
            dot(o, r[0] + 20, r[1] + 20, 12, SIDEBAR);
            label(o, r[0] + 8, ty(r[1], 40, sm), 24, sm as u8, TEXT, 1 | 4, k.encode_utf8(&mut [0; 4]));
            fit(o, [r[0] + 40, ty(r[1], 40, sm), bw - 48], sm as u8, TEXT, false, t);
            self.hits.push((r, Hit::Ivr(*k)));
        }
    }

    /// Filtro: l'assistente ha risposto; chi chiama e perché, scritto mentre parla; risposte pronte,
    /// Rifiuta e blocca, Rispondi.
    fn filtro_(&mut self, o: &mut Vec<u8>, [x, y0, w, h]: [i32; 4], c: &Corrente) {
        let (fs, sm, lh, cx) = (self.m.fs, self.sm(), self.m.lh, x + w / 2);
        let spam = self.spam_di(&c.num).cloned();
        let mut y = y0 + 14;
        chip(o, cx, y, &spam.as_ref().map_or("Numero sconosciuto".into(), |s| format!("Sospetto spam · {} segnalazioni", s.n)), sm);
        y += 40;
        label(o, x + 12, y, w - 24, (fs * 2) as u8, TEXT, 1 | 4, &tel(&c.num));
        y += fs * 5 / 2 + 2;
        if let Some(s) = &spam {
            label(o, x + 12, y, w - 24, sm as u8, TEXT2, 4, &s.cosa);
            y += sm * 5 / 4 + 6;
        }
        let (t, ts) = ("L'ASSISTENTE RISPONDE PER TE", sm * 85 / 100);
        let tw = est(t, ts) + 14;
        dot(o, cx - tw / 2 + 3, y + ts * 5 / 8 + 1, 4, BENE);
        label(o, cx - tw / 2 + 12, y, 0, ts as u8, BENE, 1, t);
        y += 26;
        let ny = y0 + h - 10 - sm * 5 / 4;
        label(o, x + 8, ny, w - 16, (sm * 9 / 10) as u8, TEXT3, 0, "Ascolta e scrive sul telefono: nulla esce dal dispositivo.");
        let pw = ((w - 48) / 2).min(180);
        let (a, b) = ([cx - pw - 8, ny - 66, pw, 56], [cx + 8, ny - 66, pw, 56]);
        pillola(o, a, 28, DIST, WINDOW, S_BLOCK, "Rifiuta e blocca", fs);
        pillola(o, b, 28, BENE, WINDOW, S_CALL, "Rispondi", fs + 1);
        self.hits.extend([(a, Hit::Rifiuta(true)), (b, Hit::Rispondi)]);
        let qy = a[1] - 50;
        let qw: Vec<i32> = PRONTE.iter().map(|p| est(p.0, sm) + 36).collect();
        let mut qx = cx - (qw[0] + qw[1] + 10) / 2;
        for (i, p) in PRONTE.iter().enumerate() {
            let r = [qx, qy, qw[i], 36];
            rect(o, r, 18, ACCENT);
            rect(o, [qx + 1, qy + 1, qw[i] - 2, 34], 17, WINDOW);
            label(o, qx, ty(qy, 36, sm), qw[i], sm as u8, ACCENT, 0, p.0);
            self.hits.push((r, Hit::Pronta(i as u8)));
            qx += qw[i] + 10;
        }
        // I fumetti, dal più recente in basso: l'assistente a destra, chi chiama a sinistra.
        let (bmax, mut yy) = (w * 3 / 4, qy - 14);
        for r in c.righe.iter().rev() {
            let tw = est(&r.t, fs).min(bmax - 24);
            let n = righe_di(&r.t, tw, fs);
            let (bw, bh) = (tw + 28, n * lh + 18);
            if yy - bh - 22 < y {
                break;
            }
            yy -= bh;
            let bx = if r.io { x + w - 16 - bw } else { x + 16 };
            rect(o, [bx, yy, bw, bh], 14, if r.io { ACCENT } else { SIDEBAR });
            para(o, [bx + 14, yy + 9, bw - 28, n * lh], fs as u8, if r.io { BIANCO } else { TEXT }, &r.t);
            yy -= 20;
            let (tl, st) = if r.io { ("ASSISTENTE", 1 | 2) } else { ("CHIAMANTE", 1) };
            label(o, x + 16, yy + 2, w - 32, (sm * 80 / 100) as u8, TEXT2, st, tl);
            yy -= 8;
        }
    }

    /// Una chiamata della cronologia: chi (la testata, con Chiama, Blocca e Segnala), quando; se
    /// registrata, l'ascolto, «In breve» e la trascrizione.
    fn scheda(&mut self, o: &mut Vec<u8>, area: [i32; 4]) {
        let Some(c) = self.sel.and_then(|i| self.log.get(i)).cloned() else { return };
        let (fs, sm, lh) = (self.m.fs, self.sm(), self.m.lh);
        let nome = self.nome(&c.num);
        let [x, y0, w, h] = area;
        let (p, iw, n) = (x + 16, w - 32, self.hits.len());
        scorre(o, area, self.stop);
        let hm = c.at % 1440;
        let dura = if c.dur > 0 { format!(" · {}", durata(c.dur)) } else { String::new() };
        let verso = match c.esito {
            Esito::Fatta => "in uscita",
            Esito::Ricevuta => "in arrivo",
            Esito::Persa => "persa",
            Esito::Filtrata => "filtrata dall'assistente",
            Esito::Segreteria => "messaggio in segreteria",
            Esito::Fermata => "fermata, non ha squillato",
        };
        let (noto, spam, fermo) = (self.chi(&c.num).is_some(), self.spam_di(&c.num).is_some(), self.bloccato(&c.num));
        let mut verbi = alloc::vec![(Hit::Chiama, (S_CALL, "Chiama", false)), (Hit::Blocca, (S_BLOCK, if fermo { "Sblocca" } else { "Blocca" }, fermo))];
        if !noto && !spam {
            verbi.push((Hit::Segnala, (S_SHIELD, "Segnala", false)));
        }
        let volto = if noto { S_NIENTE } else if spam { S_SHIELD } else { S_USER };
        let numero = tel(&c.num);
        let (alta, zone) = testata(o, &self.m, [p, y0 + 16, iw], volto, &nome, if nome == numero { "" } else { &numero }, &verbi.iter().map(|v| v.1).collect::<Vec<_>>());
        self.hits.extend(zone.into_iter().zip(verbi.iter().map(|v| v.0)));
        let mut y = y0 + 16 + alta + 20;
        label(o, p, y, 0, (fs + 1) as u8, TEXT, 1 | 4, &format!("{} alle {:02}:{:02}{dura}", maiuscola(&giorno_txt(c.at / 1440, self.now / 1440)), hm / 60, hm % 60));
        y += (fs + 1) * 5 / 4 + 3;
        label(o, p, y, iw, sm as u8, TEXT2, 8, &maiuscola(verso));
        y += sm * 5 / 4 + 18;
        if c.reg {
            y = self.lettore(o, [p, y, iw], &c) + 12;
        }
        let breve = in_breve(&c);
        if !breve.is_empty() {
            y = self.breve(o, [p, y, iw], &breve) + 14;
        }
        if !c.righe.is_empty() {
            occhiello(o, p, y, if c.reg { "TRASCRIZIONE" } else { "COSA HA DETTO" }, fs);
            y += 24;
            let pos = self.ora_pos();
            for (k, r) in c.righe.iter().enumerate() {
                let n = righe_di(&r.t, iw - 60, fs);
                let hh = 18 + n * lh + 10;
                // Fuori dalla zona che si vede non si disegna.
                if y + hh < y0 + self.stop || y > y0 + h + self.stop {
                    y += hh;
                    continue;
                }
                if self.play.is_some() && r.s <= pos && c.righe.get(k + 1).map_or(true, |s| s.s > pos) {
                    rect(o, [p - 6, y - 4, iw + 12, hh], 8, SOFT);
                }
                label(o, p, y, 0, (sm * 9 / 10) as u8, TEXT3, 4, &orologio(r.s));
                let chi = if r.io { "Tu".into() } else { nome.clone() };
                label(o, p + 60, y, iw - 60, (sm * 9 / 10) as u8, ACCENT, 1 | 4 | 8, &chi);
                para(o, [p + 60, y + 18, iw - 60, n * lh], fs as u8, TEXT, &r.t);
                y += hh;
            }
        }
        if c.reg {
            segno(o, p, y + 2, sm, S_LOCK, TEXT3);
            let avviso = if c.righe.iter().any(|r| r.t == AVVISO) { "Registrata con avviso" } else { "Registrata senza avviso" };
            label(o, p + sm + 6, y, iw, (sm * 9 / 10) as u8, TEXT3, 8, &format!("{avviso} · cifrata, resta su questo telefono"));
            y += 28;
        }
        self.tall = y - y0;
        scorsa(o, area, self.stop, self.tall, &mut self.hits[n..]);
    }

    /// Ascolto: la barra che si tocca per saltare, il tempo, Riproduci e Pausa.
    fn lettore(&mut self, o: &mut Vec<u8>, [x, y, w]: [i32; 3], c: &Chiamata) -> i32 {
        let (fs, sm) = (self.m.fs, self.sm());
        rect(o, [x, y, w, 100], 14, SEP);
        rect(o, [x + 1, y + 1, w - 2, 98], 13, WINDOW);
        let br = [x + 18, y + 24, w - 36, 6];
        let pos = self.ora_pos().min(c.dur);
        let fw = if c.dur > 0 { br[2] * pos as i32 / c.dur as i32 } else { 0 };
        rect(o, br, 3, SEP);
        rect(o, [br[0], br[1], fw.max(6), 6], 3, ACCENT);
        dot(o, br[0] + fw, br[1] + 3, 7, ACCENT);
        self.hits.push(([br[0], br[1] - 14, br[2], 34], Hit::Barra));
        dot(o, x + 42, y + 66, 22, ACCENT);
        segno(o, x + 32, y + 56, 20, if self.play.is_some() { S_PAUSE } else { S_PLAY }, BIANCO);
        self.hits.push(([x + 18, y + 42, 48, 48], Hit::Play));
        let bs = fs * 3 / 2;
        label(o, x + 76, ty(y + 44, 44, bs), 0, bs as u8, TEXT, 4, &orologio(pos));
        label(o, x + 76 + est("00:00", bs) + 10, ty(y + 46, 44, sm), 0, sm as u8, TEXT3, 4, &format!("/ {}", orologio(c.dur)));
        y + 100
    }

    fn breve(&mut self, o: &mut Vec<u8>, [x, y, w]: [i32; 3], b: &[String]) -> i32 {
        let (fs, sm, lh) = (self.m.fs, self.sm(), self.m.lh);
        let n: Vec<i32> = b.iter().map(|t| righe_di(t, w - 50, fs)).collect();
        let ricorda = self.da_ricordare().is_some();
        let h = 44 + n.iter().map(|n| n * lh + 8).sum::<i32>() + if ricorda { 54 } else { 4 };
        rect(o, [x, y, w, h], 14, SEP);
        rect(o, [x + 1, y + 1, w - 2, h - 2], 13, WINDOW);
        occhiello(o, x + 16, y + 14, "IN BREVE", fs);
        let mut yy = y + 40;
        for (t, n) in b.iter().zip(&n) {
            dot(o, x + 22, yy + lh / 2, 3, ACCENT);
            para(o, [x + 32, yy, w - 50, n * lh], fs as u8, TEXT, t);
            yy += n * lh + 8;
        }
        if ricorda {
            let r = [x + 16, yy + 2, 170, 42];
            quieto(o, r, WINDOW, TEXT, Some(S_BELL), "Promemoria", sm);
            self.hits.push((r, Hit::Promemoria));
        }
        y + h
    }

    /// Una voce con l'interruttore a destra.
    fn voce_si(&mut self, o: &mut Vec<u8>, [x, y, w]: [i32; 3], t: &str, s: &str, k: u8, on: bool) -> i32 {
        let (fs, sm) = (self.m.fs, self.sm());
        label(o, x, y + 8, w - 70, 0, TEXT, 8, t);
        label(o, x, y + 10 + fs * 5 / 4, w - 70, sm as u8, TEXT2, 8, s);
        let tr = [x + w - 48, y + 15, 48, 26];
        rect(o, tr, 13, if on { ACCENT } else { SEP });
        dot(o, tr[0] + if on { 35 } else { 13 }, tr[1] + 13, 10, if on { BIANCO } else { TEXT2 });
        self.hits.push(([x, y, w, 56], Hit::Interr(k)));
        y + 58
    }

    /// Protezione: il conto del mese, il filtro, lo spam, i numeri bloccati, l'avviso quando registri
    /// e il Registro delle opposizioni.
    fn protezione(&mut self, o: &mut Vec<u8>, [x, y0, w, _h]: [i32; 4]) {
        let (fs, sm) = (self.m.fs, self.sm());
        let mut y = y0 - self.stop;
        y += 14;
        let (p, iw) = (x + 16, w - 32);
        let (fe, fi) = self.fermate();
        rect(o, [p, y, iw, 90], 16, BENE_V);
        dot(o, p + 42, y + 45, 24, BENE);
        segno(o, p + 30, y + 33, 24, S_SHIELD, WINDOW);
        let tt = match fe + fi {
            1 => "Una chiamata fermata".into(),
            n => format!("{n} chiamate fermate"),
        };
        let bs = fs * 3 / 2;
        label(o, p + 80, y + 16, iw - 96, bs as u8, TEXT, 1 | 4 | 8, &tt);
        label(o, p + 80, y + 20 + bs * 5 / 4, iw - 96, sm as u8, TEXT2, 4 | 8, &format!("questo mese: {fe} spam o bloccati, {fi} sconosciuti filtrati"));
        y += 108;
        occhiello(o, p, y, "CHIAMATE INDESIDERATE", fs);
        y += 20;
        if self.motore {
            y = self.voce_si(o, [p, y, iw], "Filtra gli sconosciuti", "risponde l'assistente e ti scrive chi è", 0, self.filtra);
        }
        y = self.voce_si(o, [p, y, iw], "Blocca il sospetto spam", "oltre 50 segnalazioni non squilla", 1, self.blocca_spam);
        label(o, p, ty(y, 48, fs), 0, 0, TEXT, 0, "Numeri bloccati");
        label(o, p + iw - 70, ty(y, 48, fs), 44, 0, TEXT2, 2 | 4, &format!("{}", self.bloccati.len()));
        segno(o, p + iw - 18, y + 15, 18, S_CHEV, TEXT2);
        self.hits.push(([p, y, iw, 48], Hit::Bloccati));
        y += 50;
        label(o, p, ty(y, 48, fs), 0, 0, TEXT, 0, "Linea telefonica");
        segno(o, p + iw - 18, y + 15, 18, S_CHEV, TEXT2);
        self.hits.push(([p, y, iw, 48], Hit::Linea));
        y += 62;
        if self.motore {
            occhiello(o, p, y, "REGISTRAZIONE", fs);
            y += 20;
            y = self.voce_si(o, [p, y, iw], "Avvisa sempre l'altra persona", "«La chiamata viene registrata»", 2, self.avvisa);
            y = self.voce_si(o, [p, y, iw], "Trascrizione e riassunto", "sul telefono, senza rete", 3, self.trascrivi);
            y += 4;
        }
        occhiello(o, p, y, "IN ITALIA", fs);
        y += 22;
        label(o, p, y, 0, 0, TEXT, 0, "Registro delle opposizioni");
        label(o, p, y + fs * 5 / 4 + 2, iw, sm as u8, TEXT2, 8, "contro il telemarketing: registrodelleopposizioni.it");
        y += 56;
        self.tall = y + self.stop - y0;
    }

    fn bloccati_(&mut self, o: &mut Vec<u8>, [x, y0, w, _h]: [i32; 4]) {
        let (fs, sm) = (self.m.fs, self.sm());
        let mut y = y0 - self.stop;
        y += 14;
        if self.bloccati.is_empty() {
            label(o, x, y + 30, w, 0, TEXT3, 0, "Nessun numero bloccato");
        }
        for (i, n) in self.bloccati.clone().iter().enumerate() {
            segno(o, x + 20, y + 18, 20, S_BLOCK, TEXT2);
            fit(o, [x + 54, ty(y, 56, fs), w - 200], fs as u8, TEXT, false, &self.nome(n));
            let r = [x + w - 126, y + 8, 110, 40];
            quieto(o, r, WINDOW, ACCENT, None, "Sblocca", sm);
            self.hits.push((r, Hit::Sblocca(i)));
            rect(o, [x + 16, y + 56, w - 32, 1], 0, SEP);
            y += 57;
        }
        self.tall = y + self.stop - y0;
    }

    /// Telefono a tasti (240×320): niente tessere, i tasti sono veri. In chiamata chi e il tempo; con
    /// le cifre scritte «Componi» e chi corrisponde; se no le chiamate, ‹ › cambiano filtro.
    /// Linea: l'account telefonico su internet (SIP) da cui si chiama e si riceve.
    fn linea(&mut self, o: &mut Vec<u8>, [x, y0, w, h]: [i32; 4]) {
        let (fs, sm, lh) = (self.m.fs, self.sm(), self.m.lh);
        let (cw, fh) = ((w - 32).min(440), lh + 10);
        let cx = x + (w - cw) / 2;
        let mut y = y0 + 16;
        if h >= 420 {
            para(o, [cx, y, cw, lh * 3], 0, TEXT2, "Le chiamate passano da un account VoIP (SIP) di un operatore. La voce viaggia senza cifratura, come su un telefono fisso.");
            y += lh * 3 + 10;
        }
        for (k, (nome, cosa)) in CAMPI.into_iter().enumerate() {
            label(o, cx, y, 0, sm as u8, TEXT2, 0, nome);
            let r = [cx, y + lh, cw, fh];
            let visto = if k == 2 { "•".repeat(self.conto[k].chars().count()) } else { self.conto[k].clone() };
            campo_con(o, r, (self.campo as usize == k) as u8, &visto, cosa);
            self.hits.push((r, Hit::Campo(k as u8)));
            y += lh + fh + 8;
        }
        let r = [cx, y + 6, cw, 48];
        pillola(o, r, 16, ACCENT, BIANCO, S_CALL, "Collega", fs + 1);
        self.hits.push((r, Hit::Collega));
        y += 62;
        fit(o, [cx, y, cw], sm as u8, TEXT2, false, &self.stato_linea);
        if self.ph.modem.online {
            let r = [cx, y + lh + 8, cw, 40];
            quieto(o, r, WINDOW, DIST, None, "Scollega", sm);
            self.hits.push((r, Hit::Scollega));
        }
    }

    fn tasti(&mut self, o: &mut Vec<u8>, w: i32, h: i32) {
        let (fs, lh) = (self.m.fs, self.m.lh);
        if let Some(c) = self.cur.clone() {
            let mut y = 6;
            label(o, 6, y, w - 12, (fs + 2) as u8, TEXT, 1 | 4 | 8, &self.nome(&c.num));
            y += lh + 4;
            if self.chi(&c.num).is_some() || self.spam_di(&c.num).is_some() {
                label(o, 6, y, w - 12, fs as u8, TEXT2, 4 | 8, &tel(&c.num));
                y += lh;
            }
            y += 6;
            let st = match (self.squilla(), c.filtro, c.su) {
                (_, true, _) => "Risponde l'assistente".into(),
                (true, ..) => "Chiamata in arrivo".into(),
                (_, _, Some(_)) => format!("In chiamata · {}", orologio(self.parla(&c))),
                _ => "Chiamata in corso…".into(),
            };
            label(o, 6, y, w - 12, fs as u8, ACCENT, 1 | 4 | 8, &st);
            y += lh + 4;
            if c.reg {
                dot(o, 10, y + fs * 5 / 8, 4, DIST);
                label(o, 20, y, 0, fs as u8, DIST, 1, "Registrazione");
                y += lh + 4;
            }
            let on: Vec<&str> = (0..6).filter(|&i| c.flag(i) && i != 3).map(|i| COMANDI[i]).collect();
            if !on.is_empty() {
                label(o, 6, y, w - 12, fs as u8, TEXT2, 8, &on.join(" · "));
                y += lh + 4;
            }
            // Il menu vocale coi tasti da premere; se no l'ultima frase sentita.
            for (k, t) in &c.ivr {
                if y + lh > h {
                    break;
                }
                fit(o, [6, y, w - 12], fs as u8, TEXT, false, &format!("{k}  {t}"));
                y += lh + 2;
            }
            if let Some(r) = c.righe.last().filter(|_| c.ivr.is_empty()) {
                para(o, [6, y, w - 12, h - y - 4], fs as u8, TEXT2, &r.t);
            }
            return;
        }
        if !self.ph.dial_buf.is_empty() {
            label(o, 6, 6, 0, fs as u8, TEXT2, 0, "Componi");
            label(o, 6, 6 + lh, w - 12, (fs * 2) as u8, TEXT, 2 | 4, &tel(&self.ph.dial_buf));
            let mut y = 6 + lh + fs * 5 / 2 + 10;
            let ms: Vec<(String, String)> = self.corrisponde(&self.ph.dial_buf).iter().map(|c| (c.name.clone(), c.phones[0].clone())).collect();
            for (n, p) in ms.iter().take(2) {
                fit(o, [6, y, w - 12], fs as u8, TEXT, true, n);
                fit(o, [6, y + lh, w - 12], fs as u8, TEXT2, false, &tel(p));
                y += lh * 2 + 6;
            }
            return;
        }
        if self.sel.is_none() {
            self.sel = self.rows.first().map(|r| r.0);
        }
        label(o, 0, 4, w, fs as u8, ACCENT, 1, &format!("‹ {} ›", FILTRI[self.filtro as usize]));
        let rh = lh * 2 + 6;
        let mut y = 4 + lh + 6;
        if core::mem::take(&mut self.reveal) {
            if let Some(p) = self.sel.and_then(|s| self.rows.iter().position(|r| r.0 == s)) {
                self.top = self.top.min(p).max((p + 1).saturating_sub(self.vis.max(1)));
            }
        }
        let mut i = self.top;
        while i < self.rows.len() && y + rh <= h {
            let (j, n) = self.rows[i];
            let c = &self.log[j];
            let on = self.sel == Some(j);
            if on {
                rect(o, [2, y, w - 4, rh - 2], 4, SOFT);
            }
            let nome = if n > 1 { format!("{} ({n})", self.nome(&c.num)) } else { self.nome(&c.num) };
            fit(o, [6, y + 2, w - 12], fs as u8, if c.esito == Esito::Persa { DIST } else { TEXT }, on, &nome);
            let hm = c.at % 1440;
            let quando = if c.at / 1440 == self.now / 1440 { format!("{:02}:{:02}", hm / 60, hm % 60) } else { giorno_txt(c.at / 1440, self.now / 1440) };
            fit(o, [6, y + 2 + lh, w - 12], (fs * 9 / 10) as u8, TEXT2, false, &format!("{} · {}", quando, self.dice(c)));
            (y, i) = (y + rh, i + 1);
        }
        self.vis = i - self.top;
        if self.rows.is_empty() {
            label(o, 0, y + 10, w, fs as u8, TEXT3, 0, "Nessuna chiamata");
        }
    }

    /// Cerca del titolo: quante chiamate restano.
    fn casella(&self, o: &mut Vec<u8>) {
        cerca(o, self.finding, &self.find, 0, if self.find.trim().is_empty() { 0 } else { self.rows.len() });
    }

    /// Dichiarazione: le misure (record 6), il ☰ (Telefono, Visualizza, Chiamata, Protezione), i
    /// verbi (sul telefono quelli della riga del titolo, con la pagina nel record 8; il pulsante
    /// «Tastiera» lo disegna l'app), i promemoria (record 7) e la riga in fondo.
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        let (sel, call) = (self.sel.is_none() as u8, self.cur.is_some());
        let b = self.scelto().is_some_and(|n| self.bloccato(&n));
        menu(o, "Telefono");
        item(o, 1, 0, "Ctrl T", "Tastiera");
        item(o, 2, call as u8, "Ctrl Invio", "Chiama");
        item(o, 3, call as u8, "Ctrl F", "Cerca");
        o.push(3);
        item(o, 6, sel, "Ctrl B", if b { "Sblocca il numero" } else { "Blocca il numero" });
        item(o, 7, sel, "", "Segnala come spam");
        item(o, 8, sel, "Canc", "Elimina dalla cronologia");
        item(o, 42, self.log.is_empty() as u8, "", "Svuota la cronologia");
        item(o, 9, self.tolte.is_empty() as u8, "Ctrl Z", "Annulla");
        if !self.tolte.is_empty() {
            fatto(o, 9, self.fatti, "Tolta dalla cronologia");
        }
        menu(o, "Vista");
        for (i, f) in FILTRI.iter().enumerate() {
            item(o, 10 + i as u16, ((self.filtro == i as u8) as u8) << 1, "", f);
        }
        self.posti().declare(o, &self.m);
        if let Some(c) = &self.cur {
            menu(o, "Chiamata");
            if self.squilla() {
                item(o, 20, 0, "Ctrl Invio", "Rispondi");
                item(o, 21, 0, "", "Rifiuta");
                if self.motore {
                    item(o, 29, c.filtro as u8, "", "Fai rispondere l'assistente");
                }
            } else {
                for (i, k) in ["Ctrl M", "Ctrl T", "Ctrl L", "Ctrl R", "Ctrl H", ""].iter().enumerate() {
                    if self.motore || !matches!(i, 2 | 3 | 5) {
                        item(o, 22 + i as u16, (c.flag(i) as u8) << 1, k, COMANDI[i]);
                    }
                }
                o.push(3);
                item(o, 28, 0, "Ctrl Invio", "Termina");
            }
        }
        menu(o, "Protezione");
        item(o, 4, 0, "", "Protezione");
        item(o, 5, 0, "", "Numeri bloccati");
        item(o, 43, call as u8, "Ctrl K", "Linea telefonica");
        o.push(3);
        let si = [("Filtra gli sconosciuti", self.filtra), ("Blocca il sospetto spam", self.blocca_spam), ("Avvisa sempre l'altra persona", self.avvisa), ("Trascrizione e riassunto", self.trascrivi)];
        for (i, (l, v)) in si.iter().enumerate() {
            if self.motore || i == 1 {
                item(o, 30 + i as u16, (*v as u8) << 1, "", l);
            }
        }
        if self.da_ricordare().is_some() {
            o.push(3);
            item(o, 40, 0, "", "Promemoria");
        }
        if self.forma() >= 2 {
            self.casella(o);
        }
        if self.forma() >= 2 && !call {
            // Segni 12 + k: i segni del comando 7 (tastierino, scudo).
            verb(o, 1, 0, 12 + S_PAD, "Ctrl T", "Tastiera");
            verb(o, 4, 0, 12 + S_SHIELD, "", "Protezione");
        }
        if self.forma() == 1 {
            // Telefono: la riga del titolo è del sistema (docs/telefono.md §5.1). Sulla prima pagina
            // lo scudo; nelle altre ‹ (verbo Indietro, segno 4) e il titolo (record 8), vuoto in chiamata.
            let pag = match (&self.cur, self.pagina) {
                (Some(c), _) => Some((c.tasti, String::new())),
                (_, Pagina::Tastiera) => Some((true, "Tastiera".into())),
                (_, Pagina::Scheda) => Some((true, String::new())),
                (_, Pagina::Protezione) => Some((true, "Protezione".into())),
                (_, Pagina::Bloccati) => Some((true, "Numeri bloccati".into())),
                (_, Pagina::Linea) => Some((true, "Linea telefonica".into())),
                _ => None,
            };
            match pag {
                Some((back, t)) => {
                    if back {
                        verb(o, 41, 0, 4, "Esc", "Indietro");
                    }
                    o.push(8);
                    put_str(o, &t);
                }
                None => {
                    verb(o, 4, 0, 12 + S_SHIELD, "", "Protezione");
                    self.casella(o);
                }
            }
        }
        for (t, s) in &self.avvisi {
            o.push(7);
            o.extend_from_slice(&t.to_le_bytes());
            put_str(o, s);
        }
        o.push(4);
        put_str(o, &self.status());
    }
}
