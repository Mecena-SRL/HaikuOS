//! Disegno a comandi e dichiarazione (come `haiku_contatti::draw`): cassetti con la Salute, lista,
//! la voce come un biglietto a righe, codice con la barra del tempo (docs/password.md §5).
use super::*;
use haiku_testo::draw::{vuoto, S_CERCA, S_SPUNTA, button, campo, campo_con, cerca, item, label, line, menu, nums, pagina, put_str, rect, scelta, segno, verb, ACCENT, FIELD, tasto, S_CHIAVE, S_GLOBO, S_NIENTE, S_OROLOGIO, S_TESSERA, S_TESTO, S_TUTTO, S_WIFI, GRAVE, MAX_PAINT, SEP, SOFT, TEXT, TEXT2, TEXT3, VELO, WINDOW};

const GREEN: u8 = 7;
const INK: u8 = 15;
const TERRA: u8 = 16;
const SAND: u8 = 17;
const PAPER: u8 = 18;
/// Scritta sul colore di luce, a ogni ora.
const SU_LUCE: u8 = 34;
/// Tessere: fondo e lettera, scelti dal nome (ognuno ha sempre il suo colore).
const TINT: [(u8, u8); 5] = [(ACCENT, SU_LUCE), (TERRA, PAPER), (SAND, INK), (GREEN, PAPER), (INK, PAPER)];

fn cut(s: &str, n: usize) -> &str {
    let mut n = n.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

/// Testo dell'utente in `w` coi puntini, non tradotto.
fn fit(o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: u8, c: u8, bold: bool, s: &str) {
    label(o, x, y, w.max(1), fs, c, 4 | 8 | bold as u8, cut(s, 255));
}

fn dot(o: &mut Vec<u8>, x: i32, y: i32, r: i32, c: u8) {
    if o.len() + 7 <= MAX_PAINT {
        o.push(4);
        nums(o, &[x, y]);
        o.extend_from_slice(&[r.clamp(1, 255) as u8, c]);
    }
}

/// Tessera quadrata con l'iniziale.
fn tile(o: &mut Vec<u8>, x: i32, y: i32, s: i32, name: &str) {
    let h = name.bytes().fold(0x811c_9dc5u32, |a, b| (a ^ b.to_ascii_lowercase() as u32).wrapping_mul(0x0100_0193));
    let (bg, fg) = TINT[(h >> 16) as usize % TINT.len()];
    rect(o, [x, y, s, s], (s / 4) as u8, bg);
    let l: String = name.chars().find(|c| c.is_alphanumeric()).into_iter().flat_map(char::to_uppercase).collect();
    let fs = (s / 2).clamp(6, 200);
    label(o, x, y + (s - fs * 5 / 4) / 2, s, fs as u8, fg, 1 | 4, &l);
}

/// Codice a gruppi di tre (o quattro se 8 cifre): «482 913», «0471 8362».
pub fn spaced(c: &str) -> String {
    let g = if c.len() % 4 == 0 && c.len() > 6 { 4 } else { 3 };
    let mut o = String::new();
    for (i, ch) in c.chars().enumerate() {
        if i > 0 && i % g == 0 && c.len() > 5 {
            o.push(' ');
        }
        o.push(ch);
    }
    o
}

impl Portachiavi {
    fn small(&self) -> u8 {
        (self.m.fs * 85 / 100) as u8
    }

    fn ty(&self, y: i32, h: i32) -> i32 {
        y + (h - self.m.fs * 5 / 4) / 2
    }

    fn hit(&mut self, r: [i32; 4], h: Hit) {
        self.hits.push((r, h));
    }

    /// Cassetti: in cima la Salute (cerchio col numero), poi ognuno col suo conto.
    fn drawers(&mut self, o: &mut Vec<u8>, col: [i32; 4]) {
        let n = self.hits.len();
        let mut l = self.posti.barra(o, col, &self.m);
        let (lh, sm) = (self.m.lh, self.small());
        let (score, bad) = self.health();
        let hr = [l.r[0] + 6, l.y, l.r[2] - 12, lh * 3];
        let on = self.drawer == Drawer::Health;
        rect(o, hr, 8, if on { ACCENT } else { SEP });
        rect(o, [hr[0] + 1, hr[1] + 1, hr[2] - 2, hr[3] - 2], 7, WINDOW);
        let (cx, cy, r) = (hr[0] + lh * 3 / 2, hr[1] + hr[3] / 2, lh * 11 / 10);
        dot(o, cx, cy, r, if bad == 0 { GREEN } else if score >= 70 { SAND } else { TERRA });
        dot(o, cx, cy, r - 4, WINDOW);
        label(o, cx - r, cy - self.m.fs * 5 / 8, 2 * r, 0, TEXT, 1 | 4, &format!("{score}"));
        label(o, hr[0] + lh * 3, hr[1] + lh / 2, 0, 0, TEXT, 1, "Salute");
        let sub = match bad {
            0 => "Tutto a posto".into(),
            1 => "1 da sistemare".into(),
            n => format!("{n} da sistemare"),
        };
        label(o, hr[0] + lh * 3, hr[1] + lh * 3 / 2, 0, sm, TEXT2, 4, &sub);
        self.hit(hr, Hit::Drawer(0));
        l.y = hr[1] + hr[3] + 8;
        for (i, ((d, n), s)) in DRAWERS.iter().zip([S_NIENTE, S_TUTTO, S_GLOBO, S_CHIAVE, S_OROLOGIO, S_WIFI, S_TESSERA, S_TESTO]).enumerate().skip(1) {
            let r = l.voce(o, (s, 0), n, &format!("{}", self.count(*d)), (*d == self.drawer) as u8);
            self.hit(r, Hit::Drawer(i));
        }
        self.posti.fine(o, l, &mut self.hits[n..]);
    }

    /// Lista: Cerca (se non la disegna il sistema nel titolo), poi le voci con tessera, nome,
    /// utente e a destra il codice o il bollino.
    fn list(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        let (lh, sm) = (self.m.lh, self.small());
        // In riga con la tessera della Salute.
        let y0 = if self.cerca {
            y + 12
        } else {
            let fr = [x + 10, y + 10, w - 20, lh + 10];
            let hint = format!("Cerca tra {} voci", self.count(Drawer::All));
            campo(o, fr, self.finding, false, &self.find, &hint);
            self.hit(fr, Hit::Find);
            fr[1] + fr[3] + 8
        };
        let rh = lh * 2 + 8;
        let vis = ((y + h - y0) / rh).max(1) as usize;
        if let Some(p) = self.pos() {
            if p < self.top {
                self.top = p;
            } else if p >= self.top + vis {
                self.top = p + 1 - vis;
            }
        }
        if self.view.is_empty() {
            let t = match (self.find.is_empty(), self.drawer) {
                (false, _) => (S_CERCA, "Nessun risultato", "Prova con un'altra parola."),
                (_, Drawer::Health) => (S_SPUNTA, "Tutto a posto", "Nessuna password debole, ripetuta o finita in rete."),
                _ => (S_CHIAVE, "Nessuna voce", "Le password che salvi stanno qui, cifrate."),
            };
            vuoto(o, &self.m, [x, y0, w, y + h - y0], t.0, t.1, t.2, "");
        }
        let tr = self.troubles();
        let mut hs = Vec::new();
        for (k, &n) in self.view.iter().enumerate().skip(self.top).take(vis) {
            let it = &self.items[n];
            let r = [x + 6, y0 + (k - self.top) as i32 * rh, w - 12, rh - 2];
            let on = Some(it.id) == self.sel;
            scelta(o, r, on);
            let ts = lh + 12;
            tile(o, r[0] + 8, r[1] + (r[3] - ts) / 2, ts, name(it));
            let tx = r[0] + 16 + ts;
            let code = otp(it).map(|t| spaced(&t.code(self.now).0));
            let right = match (&code, tr[n]) {
                (Some(c), _) => {
                    let cw = c.chars().count() as i32 * self.m.adv64 / 64 + 12;
                    line(o, r[0] + r[2] - cw, self.ty(r[1], r[3]), 0, ACCENT, 1 | 4, u16::MAX, c);
                    cw + 8
                }
                (None, Trouble::None) => 0,
                (None, t) => {
                    let s = match t { Trouble::Weak => "DEBOLE", Trouble::Leaked => "TRAPELATA", _ => "RIUSATA" };
                    let alarm = t != Trouble::Reused;
                    let bw = s.len() as i32 * sm as i32 * 7 / 10 + 12;
                    let br = [r[0] + r[2] - bw - 8, r[1] + (r[3] - lh) / 2, bw, lh];
                    rect(o, br, 5, if alarm { TERRA } else { SOFT });
                    label(o, br[0], br[1] + (lh - sm as i32 * 5 / 4) / 2, bw, sm, if alarm { PAPER } else { TEXT2 }, 1 | 4, s);
                    bw + 12
                }
            };
            let tw = r[2] - (tx - r[0]) - right - 8;
            let ty = r[1] + (r[3] - lh - sm as i32 * 5 / 4) / 2;
            fit(o, tx, ty, tw, 0, TEXT, true, name(it));
            let sub = [text(it, Field::User), text(it, Field::Site)].into_iter().find(|s| !s.is_empty()).unwrap_or("");
            fit(o, tx, ty + lh, tw, sm, TEXT2, false, sub);
            hs.push((r, Hit::Row(k)));
        }
        self.hits.extend(hs);
    }

    /// Riga del biglietto: etichetta, valore, azioni a destra (ognuna con il suo clic).
    fn row(&mut self, o: &mut Vec<u8>, r: [i32; 4], l: &str, acts: &[(&str, Hit)]) -> i32 {
        label(o, r[0] + 14, self.ty(r[1], r[3]), 0, self.small(), TEXT3, 0, l);
        let mut ax = r[0] + r[2] - 14;
        for (s, h) in acts.iter().rev() {
            let aw = s.chars().count() as i32 * self.m.adv64 * 9 / 640 + 4;
            ax -= aw;
            label(o, ax, self.ty(r[1], r[3]), aw, self.small(), ACCENT, 1, s);
            self.hit([ax - 6, r[1], aw + 12, r[3]], *h);
            ax -= 14;
        }
        ax
    }

    /// La voce: tessera grande, nome, sito, tre segni di stato; poi il biglietto a righe.
    fn sheet(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        let Some(it) = self.cur().cloned() else {
            if !self.view.is_empty() {
                vuoto(o, &self.m, [x, y, w, h], S_CHIAVE, "Scegli una voce", "", "");
            }
            return;
        };
        let (lh, sm) = (self.m.lh, self.small());
        let (px, pw) = (x + 24, w - 48);
        let ts = lh * 3;
        tile(o, px, y + 20, ts, name(&it));
        let big = (self.m.fs * 3 / 2) as u8;
        fit(o, px + ts + 14, y + 20, pw - ts - 14, big, TEXT, true, name(&it));
        let mut site = String::from(text(&it, Field::Site));
        if let Some(g) = it.get(Field::Group).and_then(|g| self.items.iter().find(|i| i.kind == Kind::Group && i.id[..] == *g)) {
            site += &format!("{}cassetto condiviso «{}»", if site.is_empty() { "" } else { " · " }, text(g, Field::Title));
        }
        fit(o, px + ts + 14, y + 22 + big as i32 * 5 / 4, pw - ts - 14, sm, TEXT2, false, &site);
        // Stato: ottima/unica/due fattori, solo per i siti con password.
        let tr = self.troubles();
        let n = self.items.iter().position(|i| i.id == it.id).unwrap_or(0);
        if it.kind == Kind::Login && it.get(Field::Secret).is_some() {
            let mut cx = px + ts + 14;
            let chips = [
                (!matches!(tr[n], Trouble::Weak | Trouble::Leaked), "Ottima", if tr[n] == Trouble::Leaked { "Trapelata" } else { "Debole" }, true),
                (tr[n] != Trouble::Reused, "Unica", "Riusata", true),
                (it.get(Field::Totp).is_some(), "Due fattori", "Senza due fattori", false),
            ];
            for (ok, a, b, alarm) in chips {
                let s = if ok { a } else { b };
                let cw = (s.chars().count() as i32 + 3) * sm as i32 * 62 / 100;
                let cr = [cx, y + 22 + big as i32 * 5 / 4 + lh, cw, lh];
                let red = !ok && alarm;
                rect(o, cr, (lh / 2) as u8, if red { TERRA } else { SEP });
                rect(o, [cr[0] + 1, cr[1] + 1, cw - 2, lh - 2], (lh / 2 - 1) as u8, if red { TERRA } else { WINDOW });
                let (c, m) = match (ok, red) {
                    (true, _) => (GREEN, "✓"),
                    (_, true) => (PAPER, "!"),
                    _ => (TEXT2, "·"),
                };
                label(o, cr[0], cr[1] + (lh - sm as i32 * 5 / 4) / 2, cw, sm, c, 1 | 4, &format!("{m} {s}"));
                cx += cw + 6;
            }
        }
        // Biglietto a righe.
        let rh = lh + 18;
        let mut yy = y + 20 + ts + 22;
        let mut rows: Vec<Field> = Vec::new();
        for (f, _) in form(it.kind) {
            if it.get(*f).is_some() && *f != Field::Title && *f != Field::Notes {
                rows.push(*f);
            }
        }
        let card = |o: &mut Vec<u8>, yy: i32, n: i32| {
            rect(o, [px, yy, pw, rh * n], 12, SEP);
            rect(o, [px + 1, yy + 1, pw - 2, rh * n - 2], 11, FIELD);
        };
        if !rows.is_empty() {
            card(o, yy, rows.len() as i32);
            for (k, f) in rows.iter().enumerate() {
                let r = [px, yy + k as i32 * rh, pw, rh];
                if k > 0 {
                    rect(o, [px + 12, r[1], pw - 24, 1], 0, SEP);
                }
                let vx = px + 14 + (lh * 11 / 2).min(pw / 4);
                let vy = self.ty(r[1], r[3]);
                match f {
                    Field::Secret => {
                        let ax = self.row(o, r, form(it.kind).iter().find(|x| x.0 == *f).map_or("", |x| x.1), &[(if self.shown { "Nascondi" } else { "Mostra" }, Hit::Show), ("Copia", Hit::CopyPw)]);
                        let s = text(&it, Field::Secret);
                        if self.shown {
                            line(o, vx, vy, 0, TEXT, 1 | 4, u16::MAX, cut(s, 120));
                        } else {
                            label(o, vx, vy, ax - vx, 0, TEXT2, 4 | 8, &"•".repeat(s.chars().count().clamp(8, 20)));
                        }
                    }
                    Field::Totp => {
                        let ax = self.row(o, r, "Codice", &[("Copia", Hit::CopyCode)]);
                        match otp(&it) {
                            Some(t) => {
                                let (c, left) = t.code(self.now);
                                let c = spaced(&c);
                                line(o, vx, vy - 1, 0, ACCENT, 1 | 4, u16::MAX, &c);
                                let bx = vx + c.chars().count() as i32 * self.m.adv64 / 64 + 14;
                                let per = match t.kind {
                                    haiku_password::totp::Kind::Totp { period } => period,
                                    haiku_password::totp::Kind::Steam => 30,
                                    _ => 0,
                                };
                                if per > 0 && ax - bx > 40 {
                                    let bw = (ax - bx - 8).min(lh * 4);
                                    rect(o, [bx, r[1] + r[3] / 2 - 2, bw, 4], 2, SEP);
                                    rect(o, [bx, r[1] + r[3] / 2 - 2, bw * left as i32 / per as i32, 4], 2, if left <= 5 { TERRA } else { ACCENT });
                                    label(o, bx, r[1] + r[3] / 2 + 4, bw, (sm as i32 * 85 / 100) as u8, TEXT3, 4, &format!("{left} s"));
                                }
                            }
                            None => label(o, vx, vy, ax - vx, 0, TERRA, 8, "Codice non valido"),
                        }
                    }
                    _ => {
                        let acts: &[(&str, Hit)] = if *f == Field::User { &[("Copia", Hit::CopyUser)] } else { &[] };
                        let ax = self.row(o, r, form(it.kind).iter().find(|x| x.0 == *f).map_or("", |x| x.1), acts);
                        fit(o, vx, vy, ax - vx, 0, TEXT, false, text(&it, *f));
                    }
                }
            }
            yy += rh * rows.len() as i32 + 14;
        }
        let notes = text(&it, Field::Notes);
        let old = it.fields.iter().filter(|(f, _)| *f == Field::Old).count();
        let extra = (!notes.is_empty()) as i32 + (old > 0) as i32;
        if extra > 0 && yy + rh * extra < y + h - lh * 3 {
            card(o, yy, extra);
            let vx = px + 14 + (lh * 11 / 2).min(pw / 4);
            let mut k = 0;
            if !notes.is_empty() {
                let r = [px, yy, pw, rh];
                let ax = self.row(o, r, "Note", &[]);
                fit(o, vx, self.ty(r[1], rh), ax - vx, 0, TEXT2, false, notes.lines().next().unwrap_or(""));
                k += 1;
            }
            if old > 0 {
                let r = [px, yy + k * rh, pw, rh];
                if k > 0 {
                    rect(o, [px + 12, r[1], pw - 24, 1], 0, SEP);
                }
                self.row(o, r, "Cronologia", &[]);
                let s = if old == 1 { "1 password di prima".into() } else { format!("{old} password di prima") };
                label(o, vx, self.ty(r[1], rh), 0, 0, TEXT2, 4, &s);
            }
        }
        let by = (yy + if extra > 0 { rh * extra + 14 } else { 0 }).min(y + h - lh * 2 - 16);
        let bw = (self.m.adv64 * 12 / 64).max(90);
        button(o, [px, by, bw, lh + 12], true, "Modifica");
        self.hit([px, by, bw, lh + 12], Hit::Edit);
    }

    fn editor(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        let Some(ed) = &self.ed else { return };
        let (lh, sm) = (self.m.lh, self.small());
        let (px, pw) = (x + 24, (w - 48).min(560));
        let title = match (ed.id, ed.kind) {
            (Some(_), _) => "Modifica",
            (None, Kind::Wifi) => "Nuova rete Wi-Fi",
            (None, Kind::Card) => "Nuova carta",
            (None, Kind::Note) => "Nuova nota sicura",
            _ => "Nuova password",
        };
        label(o, px, y + 18, 0, (self.m.fs * 3 / 2) as u8, TEXT, 1, title);
        let mut yy = y + 26 + self.m.fs * 2;
        let f: Vec<(Field, String)> = ed.f.clone();
        let (at, kind) = (ed.at, ed.kind);
        for (k, (fld, v)) in f.iter().enumerate() {
            let lab = form(kind).iter().find(|x| x.0 == *fld).map_or("", |x| x.1);
            label(o, px, yy, 0, sm, TEXT3, 0, lab);
            let fr = [px, yy + sm as i32 * 5 / 4 + 2, pw, lh + 10];
            let hint = match fld {
                Field::Site => "esempio.it",
                Field::Totp => "otpauth://… o la chiave",
                Field::Secret if kind == Kind::Card => "0000 0000 0000 0000",
                _ => "",
            };
            let secret = *fld == Field::Secret;
            let mut bump = 0;
            let gw = if secret && kind != Kind::Card { lh * 5 } else { 0 };
            campo_con(o, [fr[0], fr[1], fr[2] - gw, fr[3]], (k == at) as u8 | (secret as u8) << 2, v, hint);
            self.hit(fr, Hit::Field(k));
            if gw > 0 {
                let gr = [fr[0] + fr[2] - gw + 8, fr[1], gw - 8, fr[3]];
                button(o, gr, false, "Genera");
                self.hit(gr, Hit::Gen);
                let s = check::strength(v);
                let (c, t) = match s {
                    0 | 1 => (TERRA, "Debole"),
                    2 => (SAND, "Così così"),
                    3 => (GREEN, "Buona"),
                    _ => (GREEN, "Ottima"),
                };
                if !v.is_empty() {
                    for i in 0..4 {
                        rect(o, [px + i * (lh + 4), fr[1] + fr[3] + 5, lh, 4], 2, if i < s.max(1) as i32 { c } else { SEP });
                    }
                    label(o, px + 4 * (lh + 4) + 6, fr[1] + fr[3] + 5 - sm as i32 / 2, 0, sm, c, 1, t);
                    bump = 10;
                }
            }
            yy = fr[1] + fr[3] + 10 + bump;
            if yy > y + h - lh * 3 {
                break;
            }
        }
        let by = yy + 6;
        let bw = (self.m.adv64 * 10 / 64).max(80);
        let bx = px + pw - bw;
        button(o, [bx - bw - 8, by, bw, lh + 12], false, "Annulla");
        self.hit([bx - bw - 8, by, bw, lh + 12], Hit::Cancel);
        button(o, [bx, by, bw, lh + 12], true, "Salva");
        self.hit([bx, by, bw, lh + 12], Hit::Done);
    }

    /// Conferma al centro: «Mostrare…», «Copiare…», «Eliminare…».
    fn asking(&mut self, o: &mut Vec<u8>, a: Ask) {
        let (w, h, lh) = (self.m.w, self.m.h, self.m.lh);
        let n = self.cur().map(|i| name(i).to_string()).unwrap_or_default();
        let (t, b) = match a {
            Ask::Show => (format!("Mostrare la password di {n}?"), "Mostra"),
            Ask::Copy => (format!("Copiare la password di {n}?"), "Copia"),
            Ask::Delete => (format!("Eliminare {n}?"), "Elimina"),
            Ask::Share => (format!("Mandare {n} con Messaggi?"), "Manda"),
            Ask::Group => (format!("Condividere {n} e tenerla aggiornata per tutti?"), "Condividi"),
            Ask::Export => ("Esportare tutte le password in chiaro?".into(), "Esporta"),
        };
        let (cw, ch) = ((w - 40).min(lh * 20), lh * 6);
        let r = [(w - cw) / 2, (h - ch) / 2, cw, ch];
        rect(o, [r[0] - 1, r[1] - 1, cw + 2, ch + 2], 15, SEP);
        rect(o, r, 14, WINDOW);
        segno(o, r[0] + 18, r[1] + 18, lh + 4, 25, ACCENT);
        fit(o, r[0] + 30 + lh, r[1] + 20, cw - 50 - lh, 0, TEXT, true, &t);
        label(o, r[0] + 30 + lh, r[1] + 22 + lh, cw - 50 - lh, self.small(), TEXT2, 8, "Invio conferma · Esc annulla");
        let bw = (cw - 54) / 2;
        let by = r[1] + ch - lh - 24;
        button(o, [r[0] + 18, by, bw, lh + 12], false, "Annulla");
        self.hit([r[0] + 18, by, bw, lh + 12], Hit::No);
        tasto(o, [r[0] + 36 + bw, by, bw, lh + 12], if matches!(a, Ask::Delete) { GRAVE } else { 1 }, b);
        self.hit([r[0] + 36 + bw, by, bw, lh + 12], Hit::Yes);
    }

    /// La password di un file KeePass, da aprire o da creare.
    fn file_pw(&mut self, o: &mut Vec<u8>) {
        let Some((file, pw)) = &self.kx else { return };
        let (w, h, lh) = (self.m.w, self.m.h, self.m.lh);
        let (t, b, hint) = match file {
            Some(_) => ("Password del file KeePass", "Importa", "la password del file"),
            None => ("Password per il nuovo file", "Esporta", "almeno 8 caratteri"),
        };
        let (cw, ch) = ((w - 40).min(lh * 20), lh * 7);
        let r = [(w - cw) / 2, (h - ch) / 2, cw, ch];
        rect(o, [r[0] - 1, r[1] - 1, cw + 2, ch + 2], 15, SEP);
        rect(o, r, 14, WINDOW);
        fit(o, r[0] + 18, r[1] + 18, cw - 36, 0, TEXT, true, t);
        campo_con(o, [r[0] + 18, r[1] + 26 + lh, cw - 36, lh + 10], 1 | 4, pw, hint);
        let bw = (cw - 54) / 2;
        let by = r[1] + ch - lh - 24;
        button(o, [r[0] + 18, by, bw, lh + 12], false, "Annulla");
        button(o, [r[0] + 36 + bw, by, bw, lh + 12], true, b);
        self.hit([r[0] + 18, by, bw, lh + 12], Hit::No);
        self.hit([r[0] + 36 + bw, by, bw, lh + 12], Hit::Yes);
    }

    fn locked_view(&mut self, o: &mut Vec<u8>) {
        let (w, h, lh) = (self.m.w, self.m.h, self.m.lh);
        segno(o, w / 2 - lh * 3 / 2, h / 2 - lh * 4, lh * 3, 25, ACCENT);
        label(o, 0, h / 2 - lh / 2, w, (self.m.fs * 3 / 2) as u8, TEXT, 1, "Password è chiusa");
        label(o, 0, h / 2 + lh, w, self.small(), TEXT2, 0, "Si chiude da sola dopo 5 minuti senza tasti");
        let bw = lh * 6;
        let r = [(w - bw) / 2, h / 2 + lh * 5 / 2 + 6, bw, lh + 12];
        button(o, r, true, "Apri");
        self.hit(r, Hit::Unlock);
    }

    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        let (w, h) = (self.m.w, self.m.h);
        rect(o, [0, 0, w, h], 0, WINDOW);
        if self.locked {
            return self.locked_view(o);
        }
        if self.narrow() {
            if self.ed.is_some() {
                self.editor(o, [0, 0, w, h]);
            } else if self.page && self.cur().is_some() {
                self.sheet(o, [0, 0, w, h]);
            } else {
                // Una pagina alla volta; Tab cambia cassetto.
                self.page = false;
                self.list(o, [0, 0, w, h]);
            }
        } else {
            let sw = self.posti().larghi(&self.m)[0];
            let lw = (w * 30 / 100).clamp(230, 320);
            if sw > 0 {
                self.drawers(o, [0, 0, sw, h]);
            }
            rect(o, [sw + lw, 0, 1, h], 0, SEP);
            self.list(o, [sw, 0, lw, h]);
            let r = [sw + lw + 1, 0, w - sw - lw - 1, h];
            if self.ed.is_some() {
                self.editor(o, r);
            } else {
                self.sheet(o, r);
            }
        }
        if let Some((_, col)) = self.posti().sopra(&self.m) {
            self.posti.velo(o, &self.m);
            self.hits.clear();
            self.drawers(o, col);
        }
        if self.kx.is_some() {
            rect(o, [0, 0, w, h], 0, VELO);
            self.hits.clear();
            self.file_pw(o);
        }
        if let Some(a) = self.ask {
            rect(o, [0, 0, w, h], 0, VELO);
            self.asking(o, a);
        }
    }

    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        menu(o, "Password");
        if self.locked {
            // Chiusa: nessun verbo nel titolo e nessuna voce.
        } else if self.ed.is_some() {
            item(o, 30, 0, "Invio", "Salva");
            item(o, 31, 0, "Esc", "Annulla");
            item(o, 32, 0, "Ctrl G", "Genera una password");
            verb(o, 30, 0, 10, "Invio", "Salva");
            if self.narrow() {
                verb(o, 31, 0, 4, "Esc", "Indietro");
            }
        } else {
            let none = self.cur().is_none() as u8;
            let nopw = self.cur().is_none_or(|i| i.get(Field::Secret).is_none()) as u8;
            let nocode = self.cur().is_none_or(|i| i.get(Field::Totp).is_none()) as u8;
            item(o, 1, 0, "Ctrl N", "Nuova voce");
            item(o, 2, none, "Ctrl E", "Modifica");
            item(o, 5, nopw, "Invio", "Copia la password");
            item(o, 6, none, "Ctrl B", "Copia l'utente");
            item(o, 7, nocode, "Ctrl Maiusc C", "Copia il codice");
            item(o, 8, nopw, "Ctrl M", "Mostra la password");
            item(o, 12, none, "", "Manda con Messaggi…");
            item(o, 13, none, "", "Condividi sempre con Messaggi…");
            item(o, 3, none, "Canc", "Elimina");
            item(o, 4, self.undo.is_none() as u8, "Ctrl Z", "Annulla");
            o.push(3);
            item(o, 14, self.items.is_empty() as u8, "", "Esporta per KeePass (cifrato)");
            item(o, 9, self.items.is_empty() as u8, "", "Esporta in chiaro (CSV)");
            item(o, 10, 0, "Ctrl L", "Chiudi Password");
            menu(o, "Cassetti");
            for (i, (d, n)) in DRAWERS.iter().enumerate() {
                let k = format!("Alt {}", i + 1);
                item(o, 20 + i as u16, (*d == self.drawer) as u8 * 2, &k, n);
            }
            o.push(3);
            item(o, 11, 0, "Ctrl F", "Cerca");
            if self.narrow() && self.page {
                pagina(o, 33, "");
                verb(o, 2, none, 11, "Ctrl E", "Modifica");
            } else {
                verb(o, 1, 0, 3, "Ctrl N", "Nuova");
                if !self.narrow() {
                    verb(o, 2, none, 11, "Ctrl E", "Modifica");
                }
            }
            // Cerca del titolo: non a cassaforte chiusa né con una domanda aperta.
            if !self.locked && self.ask.is_none() && self.kx.is_none() && !(self.narrow() && self.page) {
                cerca(o, self.finding, &self.find, 0, if self.find.trim().is_empty() { 0 } else { self.view.len() });
            }
        }
        self.posti().vista(o, &self.m);
        o.push(4);
        put_str(o, &self.status());
    }
}
