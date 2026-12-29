//! Disegno a comandi e dichiarazione: l'app dice cosa, la scrivania disegna con i suoi caratteri.
use super::*;
use haiku_testo::draw::*;

const INK: u8 = 15;
const TERRA: u8 = 16;
const SAND: u8 = 17;
const PAPER: u8 = 18;
const GREEN: u8 = 7;
/// Scritta su un fondo pieno, e il fondo incavato dei campi.
const SU_ACCENTO: u8 = 34;
const INCAVO: u8 = 37;
/// Colore di ogni persona: sempre lo stesso per lo stesso nome.
const TINT: [(u8, u8); 4] = [(ACCENT, SU_ACCENTO), (TERRA, INK), (SAND, INK), (GREEN, SU_ACCENTO)];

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

fn avatar(o: &mut Vec<u8>, x: i32, y: i32, r: i32, name: &str) {
    ritratto(o, x - r, y - r, 2 * r, name, S_NIENTE);
}

impl Messaggi {
    fn small(&self) -> u8 {
        (self.m.fs * 85 / 100) as u8
    }
    fn ty(&self, y: i32, h: i32) -> i32 {
        y + (h - self.m.fs * 5 / 4) / 2
    }

    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        self.slots.clear();
        let (w, h) = (self.m.w, self.m.h);
        rect(o, [0, 0, w, h], 0, WINDOW);
        if self.narrow() {
            if self.page && self.cur().is_some() {
                return self.chat_view(o, [0, 0, w, h]);
            }
            self.page = false;
            return self.list(o, [0, 0, w, h]);
        }
        let lw = Metrics::elenco(w);
        self.list(o, [0, 0, lw, h]);
        rect(o, [lw, 0, 1, h], 0, SEP);
        self.chat_view(o, [lw + 1, 0, w - lw - 1, h]);
    }

    fn list(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        let (lh, sm) = (self.m.lh, self.small());
        let mut y0 = y + 10;
        if let Some(n) = self.picking.as_ref().map(Vec::len) {
            let b = [x + 10, y0, w - 20, lh + 12];
            button(o, b, n >= 2, &format!("Crea il gruppo ({n} scelti) · Esc annulla"));
            self.hits.push((b, Hit::Gruppo));
            y0 += lh + 20;
        }
        if !self.folders.is_empty() {
            let mut px = x + 10;
            for i in 0..=self.folders.len() {
                let name = if i == 0 { "Tutti" } else { &self.folders[i - 1] };
                let pw = (name.chars().count() as i32 * self.m.adv64 / 64).max(1) + 20;
                if px + pw > x + w - 6 {
                    break;
                }
                let on = self.folder == i;
                rect(o, [px, y0, pw, lh + 6], (lh / 2 + 3) as u8, if on { ACCENT } else { SEP });
                rect(o, [px + 1, y0 + 1, pw - 2, lh + 4], (lh / 2 + 2) as u8, if on { ACCENT } else { WINDOW });
                label(o, px, self.ty(y0, lh + 6), pw, sm, if on { PAPER } else { TEXT2 }, 1 | 4, name);
                self.hits.push(([px, y0, pw, lh + 6], Hit::Folder(i)));
                px += pw + 6;
            }
            y0 += lh + 12;
        }
        if !self.requests.is_empty() {
            let r = [x + 10, y0, w - 20, lh + 10];
            rect(o, r, 6, ACCENT);
            label(o, r[0], self.ty(r[1], r[3]), r[2], sm, PAPER, 1 | 4, &format!("{} {} di Trama ›", self.requests.len(), if self.requests.len() == 1 { "richiesta" } else { "richieste" }));
            self.hits.push((r, Hit::Requests));
            y0 += lh + 18;
        }
        let rh = self.m.anteprima(false);
        if self.rows.is_empty() {
            if self.find.trim().is_empty() {
                vuoto(o, &self.m, [x, y0, w, y + h - y0], 9, "Nessuna conversazione", "Cerca un nome o un numero per cominciarne una.", "");
            } else {
                let b = [x + 10, y0 + 4, w - 20, lh + 10];
                button(o, b, true, &format!("Scrivi a {}", cut(self.find.trim(), 40)));
                self.hits.push((b, Hit::New));
            }
        }
        self.top = self.top.min(self.rows.len().saturating_sub(1));
        azioni(o, (S_STELLA, "Fissa"), (S_CESTINO, "Elimina"));
        for (i, &ci) in self.rows.iter().enumerate().skip(self.top) {
            let c = &self.chats[ci];
            let r = [x + 6, y0 + (i - self.top) as i32 * rh, w - 12, rh - 2];
            if r[1] + rh > y + h {
                break;
            }
            let st = |c: bool, b: u8| if c { b } else { 0 };
            let ultimo = c.msgs.last();
            let quando = ultimo.map_or(String::new(), |m| format!("{}{}", if c.chan == Chan::Sms { "SMS · " } else { "" }, when(self.now, m.t)));
            let testo = ultimo.map_or(String::new(), |m| format!("{}{}", if m.mine { "Tu: " } else { "" }, crate::plain(&m.text).replace('\n', " ")));
            anteprima(o, r, &Anteprima {
                chi: &c.name,
                quando: &quando,
                assaggio: &testo,
                conto: c.unread as usize,
                st: R_LATO | st(self.picking.as_ref().map_or(self.sel == Some(c.id) && (self.page || !self.narrow()), |p| p.contains(&c.id)), R_SCELTA) | st(c.unread > 0, R_NUOVA) | st(c.pinned, R_STELLA),
                ..Anteprima::default()
            });
            self.hits.push((r, Hit::Row(i)));
        }
    }

    fn chat_view(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        let mut hits = vec![([x, y, w, h], Hit::Nothing)];
        if self.req_open && !self.requests.is_empty() {
            let (lh, sm) = (self.m.lh, self.small());
            let (addr, _) = &self.requests[0];
            let name = self.name_of(addr);
            avatar(o, x + w / 2, y + lh * 3, lh * 3 / 2 + 4, &name);
            label(o, x + 12, y + lh * 5 + 4, w - 24, self.m.fs as u8, TEXT, 1 | 4, "Vuole scriverti con Trama");
            fit(o, x + 12, y + lh * 6 + 8, w - 24, sm, TEXT2, false, &format!("{name} · indirizzo {}…", cut(addr, 12)));
            label(o, x + 12, y + lh * 7 + 12, w - 24, sm, TEXT3, 4 | 8, "Il messaggio si legge dopo «Accetta». Se rifiuti, resta tutto com'è.");
            let (bw, by) = ((w - 36) / 2, y + lh * 9 + 8);
            let (ba, br) = ([x + 12, by, bw, lh + 12], [x + 24 + bw, by, bw, lh + 12]);
            button(o, ba, true, "Accetta");
            button(o, br, false, "Rifiuta");
            self.hits.push((ba, Hit::Accept));
            self.hits.push((br, Hit::Refuse));
            return;
        }
        let Some(c) = self.cur() else {
            if !self.rows.is_empty() {
                vuoto(o, &self.m, [x, y, w, h], 9, "Scegli una conversazione", "", "");
            }
            return;
        };
        let (lh, sm, fs) = (self.m.lh, self.small(), self.m.fs);
        let st = self.style_of(c);
        if self.sfondo {
            // Forme grandi e quasi invisibili, sempre le stesse per la stessa persona.
            let hsh = c.name.bytes().fold(0x811c_9dc5u32, |a, b| (a ^ b as u32).wrapping_mul(0x0100_0193));
            for k in 0..4u32 {
                let v = hsh.rotate_left(k * 8);
                let (cx, cy) = (x + (v >> 8 & 0xFF) as i32 * w / 255, y + (v >> 16 & 0xFF) as i32 * h / 255);
                let r = (w.min(h) / 3 + (v & 63) as i32).min(cx - x).min(x + w - cx).min(cy - y).min(y + h - cy).clamp(1, 170);
                dot(o, cx, cy, r, SIDEBAR);
            }
        }
        let trama = c.chan == Chan::Trama;
        // In testa una riga; con un tocco si allarga nella testata della persona.
        let sub = match c.quiet {
            2 => "Bloccata",
            1 => "Senza avvisi",
            _ if trama => if c.verified { "Trama · verificata" } else { "Trama · cifrata" },
            _ => "SMS · non cifrata",
        };
        let mut top = y;
        if self.head_open {
            let mut verbi = vec![(3, (S_STELLA, if c.pinned { "Fissata" } else { "Fissa" }, c.pinned)), (8, (S_OROLOGIO, "A tempo", c.timer > 0)), (4, (S_CESTINO, "Elimina", false))];
            if trama {
                verbi.insert(1, (6, (S_SCUDO, if c.verified { "Verificata" } else { "Verifica" }, c.verified)));
            }
            if self.can_call() {
                verbi.insert(0, (20, (S_CHIAMA, "Chiama", false)));
            }
            let mut lines = Vec::new();
            if c.timer > 0 {
                lines.push(format!("Spariscono dopo {}", timer_text(c.timer)));
            }
            if trama {
                lines.push(format!("Finestra ogni {} min{}", self.window_of(c), if c.endpoint.is_empty() { "" } else { " · indirizzo noto" }));
            }
            if let Some(f) = (c.folder as usize).checked_sub(1).and_then(|i| self.folders.get(i)) {
                lines.push(format!("Cartella: {f}"));
            }
            lines.push(format!("Bolle: {}", KINDS.iter().find(|k| k.0 == st.kind).map_or("", |k| k.1)));
            if !trama {
                lines.push("Gli SMS passano dall'operatore, in chiaro".into());
            } else if !c.safety.is_empty() {
                lines.push(format!("Numero di sicurezza: {}", c.safety));
            }
            let tutto = lines.join(" · ");
            let lines = self.m.a_capo(&tutto, w - 28, sm as i32);
            // Prima il fondo: quanto è alta lo dicono le misure comuni.
            let ph = posa(fs, self.m.dito, self.m.h < 320, [x + 12, y + 12, w - 24], 64, true, verbi.len()).alta + 12;
            let tutta = [x, y, w, ph + 10 + lines.len() as i32 * lh + 8];
            rect(o, tutta, 0, SIDEBAR);
            hits.push((tutta, Hit::Head));
            let (_, zone) = testata(o, &self.m, [x + 12, y + 12, w - 24], S_NIENTE, &c.name, sub, &verbi.iter().map(|v| v.1).collect::<Vec<_>>());
            hits.extend(zone.into_iter().zip(verbi.iter().map(|v| Hit::Voce(v.0))));
            for (i, l) in lines.iter().enumerate() {
                label(o, x + 14, y + ph + 10 + i as i32 * lh, w - 28, sm, TEXT2, 4, l);
            }
            top += tutta[3];
        } else {
            let (hh, ar) = (lh * 9 / 10 * 2 + 10, lh / 2 + 5);
            rect(o, [x, y, w, hh], 0, SIDEBAR);
            avatar(o, x + 12 + ar, y + hh / 2, ar, &c.name);
            let tx = x + 24 + 2 * ar;
            fit(o, tx, y + 5, w - (tx - x) - 12, 0, TEXT, true, &c.name);
            fit(o, tx, y + 6 + lh * 9 / 10, w - (tx - x) - 12, sm.saturating_sub(1), if trama { ACCENT } else { TEXT2 }, false, sub);
            hits.push(([x, y, w, hh], Hit::Head));
            top += hh;
        }
        let mut bottom = self.composi(o, &mut hits, [x, y, w, h], trama) - 8;
        // Risposta o modifica in corso: una riga sopra il campo, con un tocco si lascia.
        if self.replying.is_some() || self.editing.is_some() {
            let testo = c.msgs.iter().find(|m| Some(m.id) == self.replying.or(self.editing)).map_or(String::new(), |m| crate::plain(&m.text).replace('\n', " "));
            let riga = format!("{}: {}  ✕", if self.editing.is_some() { "Modifichi" } else { "Rispondi a" }, cut(&testo, 40));
            bottom -= lh + 8;
            fit(o, x + 16, bottom + 4, w - 32, sm, ACCENT, false, &riga);
            hits.push(([x, bottom, w, lh + 8], Hit::Lascia));
        }
        // Il messaggio scelto: cosa si può fare, a righe di bottoni.
        if let Some(m) = self.picked.and_then(|i| c.msgs.get(i)) {
            let vivo = trama && m.id != 0;
            let mut voci: Vec<(u16, &str)> = Vec::new();
            if vivo {
                voci.extend(crate::atti::REACTIONS.iter().enumerate().map(|(k, r)| (110 + k as u16, *r)));
                voci.push((100, "Rispondi"));
            }
            voci.extend([(101, "Copia"), (102, "Inoltra")]);
            if vivo && m.mine {
                if m.att == 0 {
                    voci.push((103, "Modifica"));
                }
                voci.push((104, "Elimina per tutti"));
            }
            voci.push((105, "Elimina per me"));
            let largo = |s: &str| self.m.largo(s, sm as i32) + 24;
            let mut righe: Vec<Vec<(u16, &str)>> = vec![Vec::new()];
            let mut usato = 0;
            for v in voci {
                if usato + largo(v.1) > w - 24 && usato > 0 {
                    righe.push(Vec::new());
                    usato = 0;
                }
                usato += largo(v.1) + 6;
                righe.last_mut().unwrap().push(v);
            }
            let alta = lh + 10;
            bottom -= righe.len() as i32 * (alta + 6);
            for (n, riga) in righe.iter().enumerate() {
                let mut bx = x + 12;
                for (id, s) in riga {
                    let b = [bx, bottom + 4 + n as i32 * (alta + 6), largo(s), alta];
                    button(o, b, false, s);
                    hits.push((b, Hit::Voce(*id)));
                    bx += b[2] + 6;
                }
            }
        }
        // Bolle, dall'ultima in su, larghe quanto il testo.
        let maxw = (w * 78 / 100).clamp(60, 520);
        let (px, py, tf) = (fs + 1, fs / 2, sm.saturating_sub(1).max(6));
        let n = c.msgs.len();
        let mut yy = bottom;
        let mut slots = Vec::new();
        let mut i = n.saturating_sub(self.back_n);
        while i > 0 {
            i -= 1;
            let m = &c.msgs[i];
            // Un invito arrivato si legge come carta: un tocco apre la conversazione cifrata.
            let invito = crate::invite_in(&m.text).is_some();
            let cd = crate::card(&m.text).or(invito.then_some(("invito", if m.mine { "Invito mandato" } else { "Scrivimi cifrato con Trama" }, if m.mine { "" } else { "Tocca per cominciare" })));
            let stk = cd.and_then(|(k, t, _)| if k == "adesivo" { crate::STICKERS.iter().position(|s| *s == t) } else { None });
            let dentro = maxw - 2 * px;
            let alte = cd.map(|(k, t, _)| if stk.is_some() { t.to_uppercase() } else { k.to_uppercase() });
            let lines = match cd {
                Some(_) if stk.is_some() => vec!["", alte.as_deref().unwrap_or(""), ""],
                Some((_, t, d)) => {
                    let mut v = vec![alte.as_deref().unwrap_or("")];
                    v.extend(self.m.a_capo(t, dentro, fs));
                    if !d.is_empty() {
                        v.extend(self.m.a_capo(d, dentro, fs));
                    }
                    v
                }
                None => self.m.a_capo(&m.text, dentro, fs),
            };
            // Sopra, a cosa si risponde; sotto, le reazioni.
            let quota = c.msgs.iter().find(|q| m.reply != 0 && q.id == m.reply).map(|q| format!("↩ {}", cut(&crate::plain(&q.text).replace('\n', " "), 40)));
            let voti = m.reacts.iter().map(|r| r.1.as_str()).collect::<Vec<_>>().join(" · ");
            let primo = quota.is_some() as usize;
            let mut lines = lines;
            if let Some(q) = &quota {
                lines.insert(0, q);
            }
            if !voti.is_empty() {
                lines.push(&voti);
            }
            let thumb = m.att != 0 && self.have.contains(&m.att);
            let (iw, ih) = if thumb { (dentro.min(170).max(40), (dentro.min(170) * 3 / 4).max(30)) } else { (0, 0) };
            let mut tw = lines.iter().map(|l| self.m.largo(l, fs)).max().unwrap_or(0).max(iw) + if cd.is_some() { 6 } else { 0 };
            // L'ora sta in coda all'ultima riga; se non ci entra, in una riga sua.
            let stato = match (m.mine, m.seen, m.id != 0, m.wait.is_empty()) {
                (true, true, ..) => " ✓✓",
                (true, false, true, true) => " ✓",
                (true, false, true, false) => " …",
                _ => "",
            };
            let ora = format!("{}{}{stato}", if m.edited { "modificato " } else { "" }, when(self.now, m.t));
            let inside = st.time == TimePos::Inside;
            let coda = self.m.largo(lines.last().unwrap_or(&""), fs) + 10 + self.m.largo(&ora, tf as i32);
            let sotto = inside && (stk.is_some() || cd.is_some() || coda > dentro);
            tw = tw.max(if inside && !sotto { coda } else if sotto { self.m.largo(&ora, tf as i32) } else { 0 });
            let (bw, bh) = (tw + 2 * px, lines.len() as i32 * lh + 2 * py + if thumb { ih + 6 } else { 0 } + if sotto { lh * 4 / 5 } else { 0 });
            let extra = if st.time == TimePos::Below { lh * 4 / 5 } else { 0 };
            let end = n.saturating_sub(self.back_n) == i + 1 || c.msgs.get(i + 1).is_none_or(|nx| nx.mine != m.mine);
            let by = yy - extra - bh;
            if by < top {
                break;
            }
            let bx = if m.mine { x + w - 12 - bw } else { x + 12 };
            if self.picked == Some(i) {
                rect(o, [bx - 3, by - 3, bw + 6, bh + 6], st.radius.saturating_add(3).min(24), ACCENT);
            }
            hits.push(([bx, by, bw, bh], Hit::Bolla(i)));
            if invito && !m.mine {
                hits.push(([bx, by, bw, bh], Hit::Invito(i)));
            }
            let (fill, border, ink) = match (st.kind, m.mine) {
                (Kind::Intreccio, true) => (Some(SOFT), Some(SEP), TEXT),
                (Kind::Intreccio, false) | (Kind::Carta, false) => (Some(FIELD), Some(SEP), TEXT),
                (Kind::Carta, true) => (Some(SOFT), Some(SEP), TEXT),
                (Kind::Classica | Kind::Gradiente, true) => (Some(ACCENT), None, SU_ACCENTO),
                (Kind::Classica | Kind::Gradiente, false) => (Some(INCAVO), None, TEXT),
                (Kind::Linee, _) => (None, None, TEXT),
                (Kind::Contorno, true) => (None, Some(ACCENT), TEXT),
                (Kind::Contorno, false) => (None, Some(SEP), TEXT),
            };
            let (fill, border, ink) = match stk {
                Some(i) => (Some(TINT[i % 4].0), None, TINT[i % 4].1),
                None => (fill, border, ink),
            };
            let rad = match st.kind {
                Kind::Carta => 3,
                _ => st.radius,
            }
            .min(bh as u8 / 2);
            if let Some(b) = border {
                rect(o, [bx, by, bw, bh], rad, b);
            }
            let inner = if border.is_some() { 1 } else { 0 };
            if let Some(f) = fill.or(border.map(|_| WINDOW)) {
                rect(o, [bx + inner, by + inner, bw - 2 * inner, bh - 2 * inner], rad.saturating_sub(inner as u8), f);
                if st.tail && end && border.is_none() && st.kind != Kind::Linee {
                    // L'ultima del blocco ha l'angolo verso chi parla più stretto.
                    let r = (rad as i32 + 6).min(bh);
                    rect(o, [if m.mine { bx + bw - r } else { bx }, by + bh - r, r, r], 6.min(rad), f);
                }
            }
            if st.kind == Kind::Linee {
                rect(o, [if m.mine { bx + bw - 3 } else { bx }, by, 3, bh], 1, if m.mine { ACCENT } else { TERRA });
            }
            if thumb {
                slots.push((m.att, [bx + px, by + py + 2, iw, ih]));
            }
            if let Some((k, _, _)) = cd.filter(|_| stk.is_none()) {
                // Carta: una striscia colorata per tipo e il tipo in testa.
                let c = match k {
                    "luogo" => GREEN,
                    "evento" => ACCENT,
                    "auguri" => TERRA,
                    _ => SAND,
                };
                rect(o, [bx + 10, by + 10, 3, bh - 20], 1, c);
            }
            for (k, l) in lines.iter().enumerate() {
                let (ink, x0) = if stk.is_some() { (ink, bx) } else if cd.is_some() { (if k == 0 { TEXT3 } else { ink }, bx + px + 6) } else { (ink, bx + px) };
                // La citazione e le reazioni in tono minore.
                let ink = if k < primo || (!voti.is_empty() && k + 1 == lines.len()) { if fill == Some(ACCENT) { SU_ACCENTO } else { TEXT2 } } else { ink };
                // Il testo sta a sinistra (larghezza 0); gli adesivi si centrano nella tessera.
                label(o, x0, by + py + if thumb { ih + 6 } else { 0 } + k as i32 * lh + (lh - fs * 5 / 4) / 2, if stk.is_some() { bw } else { 0 }, 0, ink, 4, l);
            }
            let tc = if fill == Some(ACCENT) { SU_ACCENTO } else if stk.is_some() { ink } else { TEXT3 };
            match st.time {
                TimePos::Inside => label(o, bx, by + bh - py - (lh - fs * 5 / 4) / 2 - tf as i32 * 5 / 4 + 1, bw - px, tf, tc, 2 | 4, &ora),
                TimePos::Below => label(o, bx, by + bh + 1, bw - px, tf, TEXT3, if m.mine { 2 | 4 } else { 4 }, &ora),
                TimePos::Never => {}
            }
            yy = by - if end { 8 } else { 3 };
        }
        if c.timer > 0 {
            label(o, x, top + 2, w, sm.saturating_sub(2).max(6), TEXT3, 1 | 4, &format!("Spariscono dopo {}", timer_text(c.timer)));
        }
        if !trama && n == 0 {
            label(o, x + 12, top + lh + 6, w - 24, sm, TEXT3, 8, "Questo SMS non è cifrato");
        }
        self.hits.extend(hits);
        self.slots.extend(slots);
    }

    /// Dove si scrive, in fondo a `[x, y, w, h]`: su una riga il testo ha i comandi accanto, poi cresce fino a
    /// sei righe e i comandi vanno sotto. Torna dove comincia.
    pub(crate) fn composi(&self, o: &mut Vec<u8>, hits: &mut Vec<([i32; 4], Hit)>, [x, y, w, h]: [i32; 4], trama: bool) -> i32 {
        let d = if self.m.dito { 44 } else if self.m.h < 320 { 28 } else { 32 };
        let (riga, bx, bw) = (self.m.fs * 3 / 2, x + 10, w - 20);
        if let Some(s) = self.voice {
            let by = y + h - d - 16;
            rect(o, [bx, by, bw, d + 8], 14, INCAVO);
            hits.push((tondo(o, [bx + 4, by + 4, d], S_CESTINO, TONDO_NUDO, "Butta il vocale"), Hit::Annulla));
            label(o, bx + d + 12, by + (d + 8 - riga) / 2, bw - 2 * d - 24, self.m.fs as u8, TEXT, 0, &format!("Sto registrando {}:{:02}", s / 60, s % 60));
            hits.push((tondo(o, [bx + bw - 4 - d, by + 4, d], S_INVIA, TONDO_PIENO, "Invia il vocale"), Hit::Send));
            return by;
        }
        let righe = |w: i32| self.m.a_capo(&self.compose, w - 2 * NUDO[0] - 2, self.m.fs).len() as i32;
        let da = if trama { d + 6 } else { 6 };
        let sola = bw - da - d - 8;
        let una = righe(sola) == 1;
        let n = if una { 1 } else { righe(bw - 8).min(6).min((h / 2 - d) / riga).max(1) };
        let testo = n * riga + 2 * NUDO[1];
        let alto = if una { d.max(testo) + 8 } else { testo + d + 12 };
        let by = y + h - alto - 8;
        rect(o, [bx, by, bw, alto], 14, INCAVO);
        let r = if una { [bx + da, by + (alto - testo) / 2, sola, testo] } else { [bx + 4, by + 4, bw - 8, testo] };
        riquadro_con(o, r, !self.finding as u8 | T_NUDO | T_MANDA, &self.compose, "Scrivi un messaggio");
        let cy = by + alto - 4 - d;
        if trama {
            hits.push((tondo(o, [bx + 4, cy, d], S_ALLEGA, TONDO_NUDO, "Allega una foto"), Hit::Allega));
        }
        let vuoto = self.compose.trim().is_empty();
        // A campo vuoto, in una chat cifrata, al posto di «Invia» c'è il microfono.
        let (segno, stile, nome, hit) = match (vuoto, trama) {
            (true, true) => (S_MICRO, TONDO_NUDO, "Registra un vocale", Hit::Micro),
            (true, false) => (S_INVIA, TONDO_SPENTO, "Invia", Hit::Send),
            _ => (S_INVIA, TONDO_PIENO, "Invia", Hit::Send),
        };
        hits.push((tondo(o, [bx + bw - 4 - d, cy, d], segno, stile, nome), hit));
        by
    }

    /// Menu e verbi del sistema (☰ e riga del titolo).
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        menu(o, "Conversazione");
        let none = self.sel.is_none() as u8;
        let (pin, ver, tr) = self.cur().map_or((false, false, false), |c| (c.pinned, c.verified, c.chan == Chan::Trama));
        item(o, 1, 0, "Ctrl N", "Nuovo messaggio");
        item(o, 2, 0, "Ctrl F", "Cerca");
        let (sms, group) = self.cur().map_or((false, false), |c| (c.chan == Chan::Sms, !c.members.is_empty()));
        item(o, 13, 0, "", "Nuovo gruppo");
        item(o, 10, self.vault.is_none() as u8, "", "Copia il mio invito Trama");
        item(o, 11, (self.vault.is_none() || !sms) as u8, "", "Invita con un SMS");
        item(o, 12, none, "", "Rinomina");
        item(o, 20, !self.can_call() as u8, "", "Chiama");
        item(o, 18, none, "", "Copia di sicurezza");
        item(o, 19, none, "", "Ripristina la copia");
        item(o, 14, !group as u8, "", "Esci dal gruppo");
        item(o, 15, 0, "", if self.receipts { "Conferme di lettura: spegni" } else { "Conferme di lettura: accendi" });
        let quiet = self.cur().map_or(0, |c| c.quiet);
        item(o, 16, none | (quiet == 2) as u8, "", if quiet == 1 { "Riattiva gli avvisi" } else { "Silenzia" });
        item(o, 17, none | group as u8, "", if quiet == 2 { "Sblocca" } else { "Blocca" });
        item(o, 3, none, "", if pin { "Non fissare" } else { "Fissa in cima" });
        item(o, 5, none, "Ctrl I", "Dettagli");
        item(o, 60, self.requests.is_empty() as u8, "", "Accetta la richiesta");
        item(o, 61, self.requests.is_empty() as u8, "", "Rifiuta la richiesta");
        item(o, 6, none | !tr as u8, "", if ver { "Segna come non verificata" } else { "Segna come verificata" });
        item(o, 7, none, "", "Cambia cartella");
        item(o, 8, none, "", "Messaggi che spariscono");
        o.push(3);
        item(o, 4, none, "Canc", "Elimina");
        item(o, 9, self.tolta.is_none() as u8, "Ctrl Z", "Annulla");
        if self.tolta.is_some() {
            fatto(o, 9, self.fatti, "Conversazione eliminata");
        }
        menu(o, "Carte e adesivi");
        for (i, k) in CARDS[..3].iter().enumerate() {
            item(o, 80 + i as u16, none, "", &format!("Carta: {k}"));
        }
        for (i, s) in crate::STICKERS.iter().enumerate() {
            item(o, 84 + i as u16, none, "", &format!("Adesivo: {s}"));
        }
        menu(o, "Bolle");
        for (i, (_, name)) in KINDS.iter().enumerate() {
            item(o, 40 + i as u16, none, "", name);
        }
        o.push(3);
        item(o, 46, 0, "", "Angoli più tondi");
        item(o, 47, 0, "", "Angoli più netti");
        item(o, 48, 0, "", "Coda sì/no");
        item(o, 49, 0, "", "Dove sta l'ora");
        item(o, 50, none, "", "Torna allo stile di tutti");
        item(o, 70, 0, "", &format!("Trama si sincronizza ogni {} min", self.sync_min));
        item(o, 74, self.link_req.is_none() as u8, "", "Accetta il collegamento del dispositivo");
        item(o, 75, self.link_req.is_none() as u8, "", "Rifiuta il collegamento");
        item(o, 72, 0, "", if self.ghost { "Modo Fantasma: spegni" } else { "Modo Fantasma: accendi (3 nodi)" });
        item(o, 71, none, "", "Finestra di questa chat: cambia");
        item(o, 51, 0, "", if self.sfondo { "Sfondo: spegni" } else { "Sfondo: accendi" });
        if self.narrow() && self.page && self.cur().is_some() {
            verb(o, 33, 0, 4, "Esc", "Indietro");
            verb(o, 5, 0, 8, "Ctrl I", "Dettagli");
            o.push(8);
            put_str(o, "");
        } else {
            verb(o, 1, 0, 3, "Ctrl N", "Nuovo");
            cerca(o, self.finding, &self.find, 0, if self.find.trim().is_empty() { 0 } else { self.rows.len() });
        }
        o.push(4);
        put_str(o, &self.status());
    }
}
