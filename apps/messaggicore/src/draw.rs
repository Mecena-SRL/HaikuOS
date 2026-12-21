//! Disegno a comandi e dichiarazione: l'app dice cosa, la scrivania disegna con i suoi caratteri.
use super::*;
use haiku_testo::draw::{button, item, label, menu, nums, put_str, rect, verb, ACCENT, FIELD, MAX_PAINT, SEP, SIDEBAR, SOFT, TEXT, TEXT2, TEXT3, WINDOW};

const INK: u8 = 15;
const TERRA: u8 = 16;
const SAND: u8 = 17;
const PAPER: u8 = 18;
const GREEN: u8 = 7;
const PICK: u8 = 14;
/// Colore di ogni persona: sempre lo stesso per lo stesso nome.
const TINT: [(u8, u8); 4] = [(ACCENT, PAPER), (TERRA, INK), (SAND, INK), (GREEN, PAPER)];

fn cut(s: &str, n: usize) -> &str {
    let mut n = n.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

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
    let h = name.bytes().fold(0x811c_9dc5u32, |a, b| (a ^ b as u32).wrapping_mul(0x0100_0193));
    let (bg, fg) = TINT[(h >> 16) as usize % 4];
    dot(o, x, y, r, bg);
    let ini: String = name.split_whitespace().take(2).filter_map(|w| w.chars().next()).flat_map(char::to_uppercase).collect();
    let s = (r * 4 / 5).clamp(6, 200);
    label(o, x - r, y - s * 5 / 8, 2 * r, s as u8, fg, 1 | 4, &ini);
}

/// Righe di `s` larghe al massimo `n` lettere, a capo fra le parole (e dentro le parole lunghe).
fn wrap(s: &str, n: usize) -> Vec<String> {
    let n = n.max(4);
    let mut v: Vec<String> = Vec::new();
    for para in s.split('\n') {
        let mut line = String::new();
        for w in para.split(' ') {
            let (lw, ll) = (w.chars().count(), line.chars().count());
            if ll > 0 && ll + 1 + lw > n {
                v.push(core::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            for ch in w.chars() {
                if line.chars().count() >= n {
                    v.push(core::mem::take(&mut line));
                }
                line.push(ch);
            }
        }
        v.push(line);
    }
    v
}

impl Messaggi {
    fn small(&self) -> u8 {
        (self.m.fs * 85 / 100) as u8
    }
    fn ty(&self, y: i32, h: i32) -> i32 {
        y + (h - self.m.fs * 5 / 4) / 2
    }

    fn field(&self, o: &mut Vec<u8>, r: [i32; 4], t: &str, hint: &str, on: bool) {
        rect(o, r, 6, if on { ACCENT } else { SEP });
        rect(o, [r[0] + 1, r[1] + 1, r[2] - 2, r[3] - 2], 5, FIELD);
        let y = self.ty(r[1], r[3]);
        if t.is_empty() && !on {
            label(o, r[0] + 10, y, r[2] - 20, 0, TEXT3, 8, hint);
        } else {
            fit(o, r[0] + 10, y, r[2] - 20, 0, TEXT, false, &if on { format!("{t}|") } else { t.into() });
        }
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
        let lw = (w * 34 / 100).clamp(220, 320);
        rect(o, [0, 0, lw, h], 0, SIDEBAR);
        rect(o, [lw, 0, 1, h], 0, SEP);
        self.list(o, [0, 0, lw, h]);
        self.chat_view(o, [lw + 1, 0, w - lw - 1, h]);
    }

    fn list(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        let (lh, sm) = (self.m.lh, self.small());
        let fr = [x + 10, y + 10, w - 20, lh + 8];
        self.field(o, fr, &self.find, "Cerca o scrivi a…", self.finding);
        self.hits.push((fr, Hit::Find));
        let mut y0 = fr[1] + fr[3] + 8;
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
            label(o, r[0], self.ty(r[1], r[3]), r[2], sm, PAPER, 1 | 4, &format!("{} richieste di Trama ›", self.requests.len()));
            self.hits.push((r, Hit::Requests));
            y0 += lh + 18;
        }
        let rh = lh * 2 + 16;
        if self.rows.is_empty() {
            if self.find.trim().is_empty() {
                label(o, x + 16, y0 + 8, w - 32, 0, TEXT3, 8, "Nessuna conversazione");
            } else {
                let b = [x + 10, y0 + 4, w - 20, lh + 10];
                button(o, b, true, &format!("Scrivi a {}", cut(self.find.trim(), 40)));
                self.hits.push((b, Hit::New));
            }
        }
        self.top = self.top.min(self.rows.len().saturating_sub(1));
        let mut yy = y0;
        let mut vis = 0;
        for (i, &ci) in self.rows.iter().enumerate().skip(self.top) {
            if yy + rh > y + h {
                break;
            }
            let c = &self.chats[ci];
            if self.sel == Some(c.id) && (self.page || !self.narrow()) {
                rect(o, [x + 6, yy + 1, w - 12, rh - 2], 6, PICK);
            }
            let ar = lh;
            avatar(o, x + 14 + ar, yy + rh / 2, ar, &c.name);
            let (tx, tw) = (x + 24 + 2 * ar, w - 34 - 2 * ar);
            let last = c.msgs.last();
            let sms = c.chan == Chan::Sms;
            let when_w = (if sms { 12 } else { 6 }) * self.m.adv64 / 64;
            fit(o, tx, yy + 6, tw - when_w, 0, TEXT, c.unread > 0, &c.name);
            if let Some(m) = last {
                label(o, x + w - when_w - 12, yy + 6 + 2, when_w, sm, TEXT3, 2 | 4, &if sms { format!("SMS · {}", when(self.now, m.t)) } else { when(self.now, m.t) });
            }
            let prev = last.map_or(String::new(), |m| format!("{}{}", if m.mine { "Tu: " } else { "" }, crate::plain(&m.text).replace('\n', " ")));
            let badge = if c.unread > 0 { 2 * lh } else { 0 };
            fit(o, tx, yy + 6 + lh, tw - badge, sm, TEXT2, false, &prev);
            if c.unread > 0 {
                dot(o, x + w - 24, yy + 6 + lh * 3 / 2 + 2, lh / 2 + 2, ACCENT);
                label(o, x + w - 24 - lh, yy + 6 + lh + 3, 2 * lh, sm, PAPER, 1 | 4, &format!("{}", c.unread.min(99)));
            }
            self.hits.push(([x, yy, w, rh], Hit::Row(i)));
            vis += 1;
            yy += rh;
        }
        let _ = vis;
    }

    fn chat_view(&mut self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        let mut hits = vec![([x, y, w, h], Hit::Nothing)];
        if self.req_open && !self.requests.is_empty() {
            let (lh, sm) = (self.m.lh, self.small());
            let (addr, _) = &self.requests[0];
            avatar(o, x + w / 2, y + lh * 3, lh * 3 / 2 + 4, addr);
            label(o, x + 12, y + lh * 5 + 4, w - 24, self.m.fs as u8, TEXT, 1 | 4, "Vuole scriverti con Trama");
            fit(o, x + 12, y + lh * 6 + 8, w - 24, sm, TEXT2, false, &format!("Indirizzo {}…", cut(addr, 12)));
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
            return label(o, x, y + h / 2, w, self.m.fs as u8, TEXT3, 4, "Scegli una conversazione");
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
        // Intestazione: una riga; con un tocco si allarga.
        let hh = lh + 16;
        rect(o, [x, y, w, hh], 0, SIDEBAR);
        avatar(o, x + 12 + lh / 2 + 2, y + hh / 2, lh / 2 + 2, &c.name);
        let tx = x + 24 + lh + 4;
        fit(o, tx, y + 4, w - (tx - x) - 12, 0, TEXT, true, &c.name);
        let sub = if trama { if c.verified { "Trama · verificata" } else { "Trama · cifrata" } } else { "SMS · non cifrata" };
        fit(o, tx, y + 4 + lh * 9 / 10, w - (tx - x) - 12, sm.saturating_sub(1), if trama { ACCENT } else { SAND }, false, sub);
        hits.push(([x, y, w, hh], Hit::Head));
        let mut top = y + hh;
        if self.head_open {
            let lines = [
                format!("Spariscono dopo: {}", timer_text(c.timer)),
                if trama { format!("Finestra ogni {} min{}", self.window_of(c), if c.endpoint.is_empty() { "" } else { " · indirizzo noto" }) } else { String::new() },
                format!("Bolle: {}", KINDS.iter().find(|k| k.0 == st.kind).map_or("", |k| k.1)),
                format!("Cartella: {}", if c.folder == 0 { "nessuna" } else { self.folders.get(c.folder as usize - 1).map_or("", String::as_str) }),
                if trama { format!("Numero di sicurezza: {}", if c.safety.is_empty() { "—" } else { &c.safety }) } else { "Gli SMS passano dall'operatore, in chiaro".into() },
            ];
            let ph = lines.len() as i32 * lh + 12;
            rect(o, [x, top, w, ph], 0, SOFT);
            for (i, l) in lines.iter().enumerate() {
                fit(o, x + 14, top + 6 + i as i32 * lh, w - 28, sm, TEXT2, false, l);
            }
            top += ph;
        }
        // Scrittura in fondo.
        let ch = lh + 16;
        let by = y + h - ch;
        let bw = 6 * self.m.adv64 / 64 + 24;
        rect(o, [x, by, w, ch], 0, WINDOW);
        self.field(o, [x + 10, by + 4, w - bw - 28, ch - 8], &self.compose, "Scrivi un messaggio", !self.finding);
        let sb = [x + w - bw - 10, by + 4, bw, ch - 8];
        button(o, sb, true, "Invia");
        hits.push((sb, Hit::Send));
        let bottom = by - 6;
        // Bolle, dall'ultima in su.
        let cw = (self.m.adv64 / 64).max(1);
        let maxw = (w * 78 / 100).max(60);
        let pad = fs / 2 + 2;
        let n = c.msgs.len();
        let mut yy = bottom;
        let mut slots = Vec::new();
        let mut i = n.saturating_sub(self.back_n);
        while i > 0 {
            i -= 1;
            let m = &c.msgs[i];
            let cd = crate::card(&m.text);
            let stk = cd.and_then(|(k, t, _)| if k == "adesivo" { crate::STICKERS.iter().position(|s| *s == t) } else { None });
            let lines = match cd {
                Some((_, t, _)) if stk.is_some() => vec![String::new(), t.to_uppercase(), String::new()],
                Some((k, t, d)) => {
                    let w = ((maxw - 2 * pad) / cw) as usize;
                    let mut v = vec![k.to_uppercase()];
                    v.extend(wrap(t, w));
                    if !d.is_empty() {
                        v.extend(wrap(d, w));
                    }
                    v
                }
                None => wrap(&m.text, ((maxw - 2 * pad) / cw) as usize),
            };
            let thumb = m.att != 0 && self.have.contains(&m.att);
            let (iw, ih) = if thumb { (((maxw - 2 * pad).min(170)).max(40), ((maxw - 2 * pad).min(170) * 3 / 4).max(30)) } else { (0, 0) };
            let tw = (lines.iter().map(|l| l.chars().count()).max().unwrap_or(1) as i32 * cw * if stk.is_some() { 13 } else { 10 } / 10).max(iw) + if cd.is_some() { 4 } else { 0 };
            let inside = st.time == TimePos::Inside;
            let (bw, bh) = (tw + 2 * pad, lines.len() as i32 * lh + 2 * (pad - 2) + if thumb { ih + 4 } else { 0 } + if inside { lh * 4 / 5 } else { 0 });
            let extra = if st.time == TimePos::Below { lh * 4 / 5 } else { 0 };
            let end = n.saturating_sub(self.back_n) == i + 1 || c.msgs.get(i + 1).is_none_or(|nx| nx.mine != m.mine);
            let by = yy - extra - bh;
            if by < top {
                break;
            }
            let bx = if m.mine { x + w - 12 - bw } else { x + 12 };
            let (fill, border, ink) = match (st.kind, m.mine) {
                (Kind::Intreccio, true) => (Some(SOFT), Some(SEP), TEXT),
                (Kind::Intreccio, false) | (Kind::Carta, false) => (Some(FIELD), Some(SEP), TEXT),
                (Kind::Carta, true) => (Some(SOFT), Some(SEP), TEXT),
                (Kind::Classica | Kind::Gradiente, true) => (Some(ACCENT), None, PAPER),
                (Kind::Classica | Kind::Gradiente, false) => (Some(SOFT), None, TEXT),
                (Kind::Linee, _) => (None, None, TEXT),
                (Kind::Contorno, true) => (None, Some(ACCENT), TEXT),
                (Kind::Contorno, false) => (None, Some(SEP), TEXT),
            };
            let (fill, border, ink) = match stk {
                Some(i) => (Some(TINT[i % 4].0), None, TINT[i % 4].1),
                None => (fill, border, ink),
            };
            let rad = match st.kind {
                Kind::Classica => 9,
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
                    let r = rad as i32;
                    let cx = if m.mine { bx + bw - r } else { bx };
                    rect(o, [cx + if m.mine { 0 } else { inner }, by + bh - r, r - inner, r - inner], 0, f);
                }
            }
            if st.kind == Kind::Linee {
                rect(o, [if m.mine { bx + bw - 3 } else { bx }, by, 3, bh], 1, if m.mine { ACCENT } else { TERRA });
            }
            if thumb {
                slots.push((m.att, [bx + pad, by + pad - 2, iw, ih]));
            }
            if let Some((k, _, _)) = cd.filter(|_| stk.is_none()) {
                // Carta: una striscia colorata per tipo e il tipo in testa.
                let c = match k {
                    "luogo" => GREEN,
                    "evento" => ACCENT,
                    "auguri" => TERRA,
                    _ => SAND,
                };
                rect(o, [bx + inner, by + inner, 5, bh - 2 * inner], 1, c);
            }
            for (k, l) in lines.iter().enumerate() {
                let (ink, x0) = if stk.is_some() { (ink, bx) } else if cd.is_some() { (if k == 0 { TEXT3 } else { ink }, bx + pad + 4) } else { (ink, bx + pad) };
                // Il testo sta a sinistra (larghezza 0); gli adesivi si centrano nella tessera.
                label(o, x0, by + pad - 2 + if thumb { ih + 4 } else { 0 } + k as i32 * lh, if stk.is_some() { bw } else { 0 }, 0, ink, 4, l);
            }
            let ts = when(self.now, m.t);
            let tick = if m.mine && m.seen { " ✓✓" } else { "" };
            let tc = if fill == Some(ACCENT) { PAPER } else { TEXT3 };
            match st.time {
                TimePos::Inside => label(o, bx, by + bh - lh * 4 / 5 - 2, bw - pad, sm.saturating_sub(2).max(6), tc, 2 | 4, &format!("{ts}{tick}")),
                TimePos::Below => label(o, bx, by + bh + 1, bw - pad, sm.saturating_sub(2).max(6), TEXT3, if m.mine { 2 | 4 } else { 4 }, &format!("{ts}{tick}")),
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

    /// Menu e verbi del sistema (☰ e riga del titolo).
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        menu(o, "Conversazione");
        let none = self.sel.is_none() as u8;
        let (pin, ver, tr) = self.cur().map_or((false, false, false), |c| (c.pinned, c.verified, c.chan == Chan::Trama));
        item(o, 1, 0, "Ctrl N", "Nuovo messaggio");
        item(o, 2, 0, "Ctrl F", "Cerca");
        item(o, 3, none, "", if pin { "Non fissare" } else { "Fissa in cima" });
        item(o, 5, none, "Ctrl I", "Dettagli");
        item(o, 60, self.requests.is_empty() as u8, "", "Accetta la richiesta");
        item(o, 61, self.requests.is_empty() as u8, "", "Rifiuta la richiesta");
        item(o, 6, none | !tr as u8, "", if ver { "Segna come non verificata" } else { "Segna come verificata" });
        item(o, 7, none, "", "Cambia cartella");
        item(o, 8, none, "", "Messaggi che spariscono");
        o.push(3);
        item(o, 4, none, "Canc", "Elimina");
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
        }
        o.push(4);
        put_str(o, &self.status());
    }
}

#[cfg(test)]
pub fn wrap_for_test(s: &str, n: usize) -> Vec<String> {
    wrap(s, n)
}
