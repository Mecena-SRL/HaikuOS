//! Disegno a comandi e dichiarazione, come `haiku_testo::draw`: l'app dice cosa, la scrivania
//! disegna con i suoi caratteri e colori.
use super::*;
use haiku_testo::draw::{campo_con, cut, ritratto, scorre, scorsa, testata, S_FUMETTO, S_NIENTE, vuoto, S_CERCA, button, campo, cerca, filtro, item, label, occhiello, menu, nums, put_str, rect, scelta, verb, ACCENT, FIELD, MAX_PAINT, SEP, TEXT, TEXT2, TEXT3, WINDOW};

/// Colore fisso di Carta e luce (`paint_cmds` 18): carta.
const PAPER: u8 = 18;

/// Testo dell'utente in `w` coi puntini (`label`: bit 0 grassetto, 2 non tradotto, 3 adattato).
pub fn fit(o: &mut Vec<u8>, [x, y, w]: [i32; 3], fs: u8, c: u8, bold: bool, s: &str) {
    label(o, x, y, w.max(1), fs, c, 4 | 8 | bold as u8, cut(s, 255));
}

pub fn dot(o: &mut Vec<u8>, x: i32, y: i32, r: i32, c: u8) {
    if o.len() + 7 <= MAX_PAINT {
        o.push(4);
        nums(o, &[x, y]);
        o.extend_from_slice(&[r.clamp(1, 255) as u8, c]);
    }
}

/// Testo dell'utente a capo dentro `r` (comando 5).
pub fn para(o: &mut Vec<u8>, r: [i32; 4], fs: u8, c: u8, s: &str) {
    if o.len() + 13 + s.len() <= MAX_PAINT {
        o.push(5);
        nums(o, &r);
        o.extend_from_slice(&[fs, c]);
        o.extend_from_slice(&(s.len() as u16).to_le_bytes());
        o.extend_from_slice(s.as_bytes());
    }
}

/// Il ritratto di una persona, dal centro e dal raggio: lo disegna il sistema.
pub fn avatar(o: &mut Vec<u8>, x: i32, y: i32, r: i32, name: &str) {
    ritratto(o, x - r, y - r, 2 * r, name, S_NIENTE);
}

impl Rubrica {
    fn small(&self) -> u8 {
        (self.m.fs * 85 / 100) as u8
    }

    /// Alto del testo per centrarlo in una riga alta `h` che parte da `y`.
    fn ty(&self, y: i32, h: i32) -> i32 {
        y + (h - self.m.fs * 5 / 4) / 2
    }

    /// Cerca in cima, poi i preferiti e le lettere, ogni persona con le sue iniziali; scorre
    /// per mostrare la scelta.
    fn list(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        let (lh, sm) = (self.m.lh, self.small());
        let mut y0 = if self.cerca {
            y + 10
        } else {
            let fr = [x + 10, y + 10, w - 20, lh + 8];
            campo(o, fr, self.finding, false, &self.find, "Cerca contatti");
            self.hits.push((fr, Hit::Find));
            fr[1] + fr[3] + 8
        };
        let two = self.m.h >= 380;
        // Gruppi come pillole sotto Cerca; «doppioni da unire» quando ce ne sono.
        let g = self.groups();
        if !g.is_empty() {
            let mut px = x + 10;
            for (i, name) in core::iter::once("Tutti").chain(g.iter().map(String::as_str)).enumerate() {
                let pw = (name.chars().count() as i32 * self.m.adv64 / 64).max(1) + 20;
                if px + pw > x + w - 6 {
                    break;
                }
                let on = i.checked_sub(1).map_or(self.group.is_none(), |k| self.group.as_ref() == g.get(k));
                rect(o, [px, y0, pw, lh + 6], (lh / 2 + 3) as u8, if on { ACCENT } else { SEP });
                rect(o, [px + 1, y0 + 1, pw - 2, lh + 4], (lh / 2 + 2) as u8, if on { ACCENT } else { WINDOW });
                label(o, px, self.ty(y0, lh + 6), pw, sm, if on { PAPER } else { TEXT2 }, 1 | 4, name);
                self.hits.push(([px, y0, pw, lh + 6], Hit::Group(i)));
                px += pw + 6;
            }
            y0 += lh + 12;
        }
        let n = self.pairs().len();
        if n > 0 && self.find.trim().is_empty() {
            label(o, x + 16, self.ty(y0, lh + 4), 0, sm, ACCENT, 1 | 4, &format!("{n} da unire ›"));
            self.hits.push(([x, y0, w, lh + 4], Hit::Dups));
            y0 += lh + 8;
        }
        let (rh, hh) = (if two { lh * 2 + 6 } else { lh + 12 }, lh + 4);
        let ht = |r: &Row| if matches!(r, Row::C(_)) { rh } else { hh };
        if core::mem::take(&mut self.reveal) {
            if let Some(i) = self.sel.and_then(|s| self.rows.iter().position(|r| *r == Row::C(s))) {
                // Dall'inizio se ci sta; salendo la riga va in cima, con la sua lettera se è la prima.
                let fit = |a: usize| self.rows[a..=i].iter().map(ht).sum::<i32>() <= y + h - y0;
                if fit(0) {
                    self.top = 0;
                } else if i <= self.top {
                    self.top = i - (i > 0 && !matches!(self.rows[i - 1], Row::C(_))) as usize;
                }
                while self.top < i && !fit(self.top) {
                    self.top += 1;
                }
            }
        }
        self.top = self.top.min(self.rows.len().saturating_sub(1));
        if self.rows.is_empty() {
            let z = [x, y0, w, y + h - y0];
            if !self.find.trim().is_empty() {
                vuoto(o, &self.m, z, S_CERCA, "Nessun risultato", "Prova con un'altra parola.", "");
            } else if self.narrow() {
                self.empty(o, z); // Dove c'è posto lo dice già la scheda accanto.
            }
        }
        let (mut yy, mut vis) = (y0, 0);
        for (i, row) in self.rows.iter().enumerate().skip(self.top) {
            // Un'intestazione in fondo senza la sua persona non si disegna.
            let rhh = ht(row);
            if yy + rhh + if matches!(row, Row::C(_)) { 0 } else { rh } > y + h {
                break;
            }
            match *row {
                Row::Fav => occhiello(o, [x + 14, yy + hh - lh, w - 28, lh], "Preferiti"),
                Row::Letter(c) => label(o, x + 16, yy + hh - lh, 0, sm, ACCENT, 1 | 4, c.encode_utf8(&mut [0; 4])),
                Row::C(id) => {
                    let Some(c) = self.book.get(id) else { continue };
                    scelta(o, [x + 6, yy + 1, w - 12, rh - 2], self.sel == Some(id));
                    let ar = if two { lh - 2 } else { lh / 2 + 2 };
                    avatar(o, x + 14 + ar, yy + rh / 2, ar, &c.name);
                    let (tx, tw) = (x + 24 + 2 * ar, x + w - 34 - 2 * ar);
                    let sub = c.phones.first().map_or_else(|| c.emails.first().unwrap_or(&c.org).clone(), |p| tel(p));
                    // Senza una seconda riga il nome sta in mezzo.
                    if two && !sub.is_empty() {
                        let ty = yy + (rh - lh - sm as i32 * 5 / 4) / 2;
                        fit(o, [tx, ty, tw], 0, TEXT, false, &c.name);
                        fit(o, [tx, ty + lh, tw], sm, TEXT2, false, &sub);
                    } else {
                        fit(o, [tx, self.ty(yy, rh), tw], 0, TEXT, false, &c.name);
                    }
                    self.hits.push(([x, yy, w, rh], Hit::Row(i)));
                    vis += 1;
                }
            }
            yy += rhh;
        }
        self.vis = vis;
    }

    /// Niente da mostrare: rubrica vuota (con «Nuovo contatto») o nessuna scelta.
    fn empty(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        if self.book.is_empty() {
            let b = vuoto(o, &self.m, [x, y, w, h], 15, "Nessun contatto", "Aggiungi una persona, o apri un file .vcf con Contatti", "Nuovo contatto");
            self.hits.push((b, Hit::New));
        } else {
            vuoto(o, &self.m, [x, y, w, h], 15, "Scegli un contatto", "", "");
        }
    }

    /// Scheda della persona: iniziali, nome con le grazie, azienda, «Preferito»; poi telefoni,
    /// email, indirizzo, compleanno con gli anni e sito in un riquadro, le note sotto. Sugli
    /// schermi stretti scorre (frecce e rotella).
    fn sheet(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        self.hits.push(([x, y, w, h], Hit::Nothing));
        let Some(c) = self.cur().cloned() else { return self.empty(o, [x, y, w, h]) };
        let (fs, lh, sm, narrow) = (self.m.fs, self.m.lh, self.small(), self.narrow());
        let pad = if narrow { 12 } else { 24 };
        let cw = (w - 2 * pad).min(fs * 40);
        let cx = x + (w - cw) / 2;
        // Il contenuto scorre tutto insieme: lo taglia il sistema.
        let (area, n) = ([x, y, w, h], self.hits.len());
        scorre(o, area, self.stop);
        let mut yy = y + pad;
        let sotto = if c.org.is_empty() { c.groups.join(", ") } else { c.org.clone() };
        // Chiama e scrive a chi ha un numero, la posta a chi ha un indirizzo.
        let verbi: Vec<(Hit, (u8, &str, bool))> = [
            (Hit::Go(0), (S_CHIAMA, "Chiama", false), !c.phones.is_empty()),
            (Hit::Go(1), (S_FUMETTO, "Messaggio", false), !c.phones.is_empty()),
            (Hit::Go(2), (S_POSTA, "Posta", false), !c.emails.is_empty()),
            (Hit::Fav, (S_STELLA, "Preferito", c.fav), true),
        ].into_iter().filter(|v| v.2).map(|v| (v.0, v.1)).collect();
        let (alta, zone) = testata(o, &self.m, [cx, yy, cw], S_NIENTE, &c.name, &sotto, &verbi.iter().map(|v| v.1).collect::<Vec<_>>());
        self.hits.extend(zone.into_iter().zip(verbi.iter().map(|v| v.0)));
        yy += alta + 16;
        let mut props: Vec<(&str, String)> = Vec::new();
        let nome = |v: &str, se: &'static str| if c.kind(v) == 0 { se } else { TIPI[c.kind(v) as usize] };
        props.extend(c.phones.iter().map(|p| (nome(p, "Telefono"), tel(p))));
        props.extend(c.emails.iter().map(|e| (nome(e, "Email"), e.clone())));
        if !c.addr.is_empty() {
            props.push(("Indirizzo", c.addr.clone()));
        }
        if c.bday != 0 {
            props.push(("Compleanno", self.age(c.bday).map_or(bday_text(c.bday), |a| format!("{} ({a} anni)", bday_text(c.bday)))));
        }
        if !c.web.is_empty() {
            props.push(("Sito web", c.web.clone()));
        }
        if !c.groups.is_empty() && !c.org.is_empty() {
            props.push(("Gruppi", c.groups.join(", ")));
        }
        // Le righe in un riquadro, come le liste di GNOME; l'etichetta a sinistra.
        let (rh, lw) = (lh + 14, (fs * 7).min(cw / 3));
        let bh = props.len() as i32 * rh;
        if !props.is_empty() {
            rect(o, [cx, yy, cw, bh], 8, SEP);
            rect(o, [cx + 1, yy + 1, cw - 2, bh - 2], 7, FIELD);
        }
        for (k, (l, v)) in props.iter().enumerate() {
            let ry = yy + k as i32 * rh;
            if k > 0 {
                rect(o, [cx + 12, ry, cw - 24, 1], 0, SEP);
            }
            label(o, cx + 14, self.ty(ry, rh) + 1, lw - 14, sm, TEXT2, 8, l);
            fit(o, [cx + lw + 6, self.ty(ry, rh), cw - lw - 20], 0, TEXT, false, v);
        }
        yy += bh + if bh > 0 { 14 } else { 0 };
        if !c.note.is_empty() {
            // Righe che servono, a occhio: lettere per riga dalla larghezza.
            let per = (cw / (fs * 11 / 20).max(1)).max(10) as usize;
            let nh = fs * 3 / 2 * (c.note.chars().count() / per + 1 + c.note.matches('\n').count()).min(8) as i32 + 4;
            label(o, cx + 2, yy, 0, sm, TEXT2, 0, "Note");
            para(o, [cx + 2, yy + lh + 2, cw - 4, nh], 0, TEXT, cut(&c.note, 1024));
            yy += lh + 2 + nh;
        }
        // Quanto si può scorrere.
        let alta = yy - y + pad;
        scorsa(o, area, self.stop, alta, &mut self.hits[n..]);
        self.tall = (alta - h).max(0);
        self.stop = self.stop.min(self.tall);
    }

    /// Il modulo: campi uno sotto l'altro (scorrono col fuoco), il nome di un tipo solo sul
    /// primo; Annulla e Fatto in fondo (sullo stretto «Fatto» sta nella barra).
    fn editor(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        self.hits.push(([x, y, w, h], Hit::Nothing));
        let Some(ed) = &self.ed else { return };
        let (f, at, new) = (ed.f.clone(), ed.at, ed.id == 0);
        let (fs, lh, narrow) = (self.m.fs, self.m.lh, self.narrow());
        let fh = lh + 8;
        let pad = if narrow { 10 } else { 24 };
        let cw = (w - 2 * pad).min(fs * 40);
        let cx = x + (w - cw) / 2;
        let mut yy = y + pad;
        if !narrow {
            let r = lh + 6;
            avatar(o, cx + r, yy + r, r, if f[0].1.trim().is_empty() { "?" } else { &f[0].1 });
            label(o, cx + 2 * r + 14, yy + r - fs * 3 / 4, 0, (fs * 6 / 5) as u8, TEXT, 1, if new { "Nuovo contatto" } else { "Modifica contatto" });
            yy += 2 * r + 16;
        }
        let lw = (fs * 8).min(cw / 3);
        let per = fh + 6;
        let foot = if narrow { 0 } else { fh + 24 };
        let room = ((y + h - yy - foot) / per).clamp(1, f.len() as i32) as usize;
        let first = at.saturating_sub(room - 1).min(f.len() - room);
        for (k, (kind, t, tipo)) in f.iter().enumerate().skip(first).take(room) {
            let ry = yy + (k - first) as i32 * per;
            // Numeri e indirizzi: il nome è l'etichetta, e si tocca per cambiarla (Ctrl+T).
            let tocca = matches!(kind, 2 | 3);
            if *tipo != 0 {
                label(o, cx, self.ty(ry, fh), lw - 8, 0, ACCENT, 8, TIPI[*tipo as usize]);
            } else if k == 0 || f[k - 1].0 != *kind {
                label(o, cx, self.ty(ry, fh), lw - 8, 0, TEXT2, 8, FIELDS[*kind as usize]);
            }
            if tocca {
                self.hits.push(([cx, ry, lw - 4, fh], Hit::Label(k)));
            }
            let fr = [cx + lw, ry, cw - lw, fh];
            self.hits.push((fr, Hit::Field(k)));
            campo(o, fr, at == k, false, t, HINTS[*kind as usize]);
        }
        if foot > 0 {
            let (by, bw) = (y + h - fh - 16, fs * 6);
            for (bx, l, main, hit) in [(cx + cw - bw, "Salva", true, Hit::Done), (cx + cw - 2 * bw - 8, "Annulla", false, Hit::Cancel)] {
                button(o, [bx, by, bw, fh], main, l);
                self.hits.push(([bx, by, bw, fh], hit));
            }
        }
    }

    /// «Collega un account» (CardDAV).
    fn account(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        self.hits.push(([x, y, w, h], Hit::Nothing));
        let Some((f, at)) = self.conto.clone() else { return };
        let (fs, lh, narrow) = (self.m.fs, self.m.lh, self.narrow());
        let pad = if narrow { 12 } else { 24 };
        let (cw, fh) = ((w - 2 * pad).min(fs * 40), lh + 8);
        let cx = x + (w - cw) / 2;
        let mut yy = y + pad;
        label(o, cx, yy, 0, (fs * 6 / 5) as u8, TEXT, 1, "Collega un account");
        para(o, [cx, yy + lh + 6, cw, lh * 2 + 4], 0, TEXT2, "I contatti si allineano col tuo server (CardDAV). Con iCloud e Yahoo serve la password per le app.");
        yy += lh * 3 + 14;
        for (k, (nome, cosa)) in [("Indirizzo", "nome@esempio.it"), ("Password", "Password per le app"), ("Server", "Vuoto: lo trovo da me")].into_iter().enumerate() {
            label(o, cx, yy, 0, 0, TEXT2, 0, nome);
            let fr = [cx, yy + lh, cw, fh];
            // La password non si legge a schermo.
            let visto = if k == 1 { "•".repeat(f[k].chars().count()) } else { f[k].clone() };
            campo_con(o, fr, (at == k) as u8, &visto, cosa);
            self.hits.push((fr, Hit::Field(k)));
            yy += lh + fh + 8;
        }
        let bw = (cw - 8) / 2;
        for (k, (l, main, hit)) in [("Annulla", false, Hit::Cancel), ("Collega", true, Hit::Done)].into_iter().enumerate() {
            let r = [cx + k as i32 * (bw + 8), yy + 6, bw, lh + 12];
            button(o, r, main, l);
            self.hits.push((r, hit));
        }
    }

    /// Doppioni: due schede a confronto, quella che si tiene e quella che si unisce.
    fn dups(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        self.hits.push(([x, y, w, h], Hit::Nothing));
        let Some((keep, gone)) = self.pick() else { return self.dup = false };
        let (Some(a), Some(b)) = (self.book.get(keep).cloned(), self.book.get(gone).cloned()) else { return };
        let (fs, lh, sm) = (self.m.fs, self.m.lh, self.small());
        let pad = if self.narrow() { 12 } else { 24 };
        let cw = (w - 2 * pad).min(fs * 44);
        let cx = x + (w - cw) / 2;
        let mut yy = y + pad;
        label(o, cx, yy, 0, (fs * 6 / 5) as u8, TEXT, 1 | 4, "Stessa persona?");
        para(o, [cx, yy + lh + 6, cw, lh * 2 + 4], 0, TEXT2, "Hanno un numero uguale. Unite, non si perde nulla: numeri, email e gruppi restano tutti.");
        yy += lh * 3 + 16;
        let col = (cw - 10) / 2;
        let rows = |c: &Contact| -> Vec<String> {
            let mut v = alloc::vec![c.name.clone()];
            if !c.org.is_empty() {
                v.push(c.org.clone());
            }
            v.extend(c.phones.iter().map(|p| tel(p)));
            v.extend(c.emails.iter().cloned());
            v
        };
        let (ra, rb) = (rows(&a), rows(&b));
        let bh = lh * (ra.len().max(rb.len()) as i32 + 1) + 20;
        for (k, (r, tag)) in [(ra.clone(), "Tengo questa"), (rb, "Si unisce")].into_iter().enumerate() {
            let bx = cx + k as i32 * (col + 10);
            rect(o, [bx, yy, col, bh], 8, if k == 0 { ACCENT } else { SEP });
            rect(o, [bx + 1, yy + 1, col - 2, bh - 2], 7, FIELD);
            label(o, bx + 10, yy + 6, 0, sm, if k == 0 { ACCENT } else { TEXT3 }, 1 | 4, tag);
            for (i, t) in r.iter().enumerate() {
                fit(o, [bx + 10, yy + 10 + lh * (i as i32 + 1), col - 20], if i == 0 { 0 } else { sm }, if i == 0 { TEXT } else { TEXT2 }, i == 0, t);
            }
        }
        yy += bh + 12;
        let m = [a.phones.len() + b.phones.iter().filter(|p| !a.phones.contains(p)).count(), a.emails.len() + b.emails.iter().filter(|e| !a.emails.contains(e)).count()];
        label(o, cx, yy, cw, sm, TEXT2, 4 | 8, &format!("Dopo: {} numeri, {} email", m[0].min(MAX_FIELDS), m[1].min(MAX_FIELDS)));
        let (by, bw) = (yy + lh + 14, (cw - 8) / 2);
        for (k, (l, main, hit)) in [("Non sono la stessa", false, Hit::Skip), ("Unisci", true, Hit::Merge)].into_iter().enumerate() {
            let r = [cx + k as i32 * (bw + 8), by, bw, lh + 12];
            button(o, r, main, l);
            self.hits.push((r, hit));
        }
    }

    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        let (w, h) = (self.m.w, self.m.h);
        rect(o, [0, 0, w, h], 0, WINDOW);
        if self.narrow() {
            // Un foglio alla volta: elenco, scheda o modulo.
            // La riga del titolo (‹, titolo, verbi) la disegna il sistema: `declare`.
            if self.ed.is_some() {
                return self.editor(o, [0, 0, w, h]);
            }
            if self.conto.is_some() {
                return self.account(o, [0, 0, w, h]);
            }
            if self.dup {
                return self.dups(o, [0, 0, w, h]);
            }
            if self.page && self.cur().is_some() {
                return self.sheet(o, [0, 0, w, h]);
            }
            self.page = false;
            return self.list(o, [0, 0, w, h]);
        }
        let lw = Metrics::elenco(w);
        self.list(o, [0, 0, lw, h]);
        rect(o, [lw, 0, 1, h], 0, SEP);
        let r = [lw + 1, 0, w - lw - 1, h];
        if self.ed.is_some() {
            self.editor(o, r)
        } else if self.conto.is_some() {
            self.account(o, r)
        } else if self.dup {
            self.dups(o, r)
        } else {
            self.sheet(o, r)
        }
    }

    /// Dichiarazione: misure (record 6), il ☰ (Contatto, Vista), i verbi, Cerca del titolo
    /// (record 10, con l'elenco a schermo) e la riga in fondo.
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        menu(o, "Contatto");
        if let Some(ed) = &self.ed {
            let (new, fav) = ((ed.id == 0) as u8, ed.fav);
            item(o, 30, 0, "Invio", "Salva");
            item(o, 31, 0, "Esc", "Annulla");
            item(o, 5, 0, "Ctrl D", if fav { "Togli dai preferiti" } else { "Aggiungi ai preferiti" });
            o.push(3);
            item(o, 3, new, "Ctrl Canc", "Elimina");
            if self.narrow() {
                // Riga del titolo del sistema (docs/telefono.md §5.1): ‹ Indietro, «Fatto» senza segno.
                verb(o, 31, 0, 4, "Esc", "Indietro");
                verb(o, 30, 0, 255, "Invio", "Salva");
                o.push(8);
                put_str(o, if new == 1 { "Nuovo contatto" } else { "Modifica" });
            } else {
                verb(o, 30, 0, 10, "Invio", "Salva");
                verb(o, 3, new, 5, "Ctrl Canc", "Elimina");
            }
        } else {
            let none = self.sel.is_none() as u8;
            let fav = self.cur().is_some_and(|c| c.fav);
            item(o, 1, 0, "Ctrl N", "Nuovo contatto");
            item(o, 2, none, "Invio", "Modifica");
            item(o, 5, none, "Ctrl D", if fav { "Togli dai preferiti" } else { "Aggiungi ai preferiti" });
            item(o, 3, none, "Canc", "Elimina");
            item(o, 18, none, "", "Togli la foto");
            let (nophone, nomail) = (self.cur().is_none_or(|c| c.phones.is_empty()) as u8, self.cur().is_none_or(|c| c.emails.is_empty()) as u8);
            item(o, 20, nophone, "Ctrl Invio", "Chiama");
            item(o, 21, nophone, "", "Scrivi un messaggio");
            item(o, 22, nomail, "", "Scrivi una mail");
            item(o, 4, self.undo.is_none() as u8, "Ctrl Z", "Annulla");
            o.push(3);
            item(o, 6, self.book.is_empty() as u8, "", "Esporta in Documenti (.vcf)");
            o.push(3);
            item(o, 15, 0, "Ctrl K", "Collega un account…");
            item(o, 16, !self.sync.attivo() as u8, "", "Sincronizza ora");
            item(o, 17, !self.sync.attivo() as u8, "", "Scollega");
            menu(o, "Vista");
            item(o, 10, !self.surname as u8 * 2, "", "Ordina per nome");
            item(o, 11, self.surname as u8 * 2, "", "Ordina per cognome");
            o.push(3);
            item(o, 12, 0, "Ctrl F", "Cerca");
            item(o, 13, self.pairs().is_empty() as u8, "", "Doppioni…");
            item(o, 14, self.groups().is_empty() as u8, "Ctrl G", "Gruppo dopo");
            let sheet = self.page && self.cur().is_some();
            if self.narrow() && self.conto.is_some() {
                verb(o, 33, 0, 4, "Esc", "Indietro");
                o.push(8);
                put_str(o, "Account");
            } else if self.narrow() && (self.dup || sheet) {
                verb(o, 33, 0, 4, "Esc", "Indietro");
                if sheet && !self.dup {
                    verb(o, 2, none, 11, "Invio", "Modifica");
                }
                o.push(8);
                put_str(o, if self.dup { "Doppioni" } else { "" });
            } else {
                verb(o, 1, 0, 3, "Ctrl N", "Nuovo");
                if !self.narrow() {
                    verb(o, 2, none, 11, "Invio", "Modifica");
                }
            }
            if self.conto.is_none() && !self.dup && !(self.narrow() && sheet) {
                let n = if self.find.trim().is_empty() { 0 } else { self.ids().count() };
                cerca(o, self.finding, &self.find, 0, n);
                for (s, n, f) in if self.finding || !self.find.is_empty() { self.filtri() } else { Vec::new() } {
                    filtro(o, s, n, &f);
                }
            }
        }
        o.push(4);
        put_str(o, &self.status());
    }
}
