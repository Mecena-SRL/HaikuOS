//! Disegno a comandi e dichiarazione, come `haiku_testo::draw`. Pro è sempre scuro: colori fissi
//! della fotocamera (`paint_cmds` 23-33), numeri a larghezza fissa (`line` con il monospazio).
use super::*;
use haiku_testo::draw::{item, label, line, menu, nums, rect, verb, MAX_PAINT};

const NERO: u8 = 23;
const SCURO: u8 = 24;
const CASELLA: u8 = 25;
const GRIGIO: u8 = 26;
const CIANO: u8 = 27;
const SU_CIANO: u8 = 28;
const REC: u8 = 29;
const CIELO: u8 = 30;
const SABBIA: u8 = 31;
const MARE: u8 = 32;
const SOLE: u8 = 33;
const BIANCO: u8 = 34;
const MONO: u8 = 1;

fn dot(o: &mut Vec<u8>, x: i32, y: i32, r: i32, c: u8) {
    if o.len() + 7 <= MAX_PAINT {
        o.push(4);
        nums(o, &[x, y]);
        o.extend_from_slice(&[r.clamp(1, 255) as u8, c]);
    }
}

impl Fotocamera {
    fn hit(&mut self, r: [i32; 4], k: u32) {
        self.hits.push((r, k));
    }

    /// Il ☰ e i verbi: Scatta, Foto/Video, Pro e le tre pagine.
    pub fn declare(&self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        menu(o, "Fotocamera");
        let rec = self.rec.is_some();
        item(o, 1, 0, "Spazio", match (self.modo, rec) {
            (Modo::Foto, _) => "Scatta",
            (_, false) => "Registra",
            _ => "Ferma",
        });
        item(o, 2, rec as u8, "Tab", if self.modo == Modo::Foto { "Passa a Video" } else { "Passa a Foto" });
        o.push(3);
        item(o, 3, (self.pro as u8) << 1, "P", "Pro");
        item(o, 4, ((self.pag == Pagina::Big6) as u8) << 1, "B", "Big 6");
        item(o, 5, ((self.pag == Pagina::Fn) as u8) << 1, "F", "Menu rapido Fn");
        item(o, 6, ((self.pag == Pagina::Menu) as u8) << 1, "M", "Impostazioni avanzate");
        verb(o, 3, (self.pro as u8) << 1, 10, "P", "Pro");
        o.push(4);
        put(o, &self.stato());
    }

    fn stato(&self) -> String {
        if !self.nota.is_empty() {
            return self.nota.clone();
        }
        match self.modo {
            Modo::Foto => format!("Foto · {}{}", self.valore(Formato), if self.posizione { " · posizione accesa" } else { "" }),
            Modo::Video => self.imp.breve(),
        }
    }

    fn scena(&mut self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, h: i32) {
        self.vista = [x, y, w, h];
        if !self.vivo {
            rect(o, [x, y, w, h * 46 / 100], 0, CIELO);
            rect(o, [x, y + h * 46 / 100, w, h * 60 / 100 - h * 46 / 100], 0, SABBIA);
            rect(o, [x, y + h * 60 / 100, w, h - h * 60 / 100], 0, MARE);
            dot(o, x + w * 64 / 100, y + h * 28 / 100, (h / 10).max(4), SOLE);
        }
        self.taglio = o.len();
        // Sopra l'immagine: cornice, griglia dei terzi, livella, istogramma (in Pro).
        let k: [i32; 2] = match self.valore(Cornice).as_str() {
            "2.39" => [239, 100],
            "1.85" => [185, 100],
            "9:16" => [9, 16],
            _ => [w, h],
        };
        let (cw, ch) = if w * k[1] > h * k[0] { (h * k[0] / k[1], h) } else { (w, w * k[1] / k[0]) };
        let (cx, cy) = (x + (w - cw) / 2, y + (h - ch) / 2);
        if cw < w || ch < h {
            rect(o, [x, y, w, cy - y], 0, NERO);
            rect(o, [x, cy + ch, w, y + h - cy - ch], 0, NERO);
            rect(o, [x, y, cx - x, h], 0, NERO);
            rect(o, [cx + cw, y, x + w - cx - cw, h], 0, NERO);
        }
        if self.valore(Griglia) == "Acceso" {
            for i in 1..3 {
                rect(o, [cx + cw * i / 3, cy, 1, ch], 0, BIANCO);
                rect(o, [cx, cy + ch * i / 3, cw, 1], 0, BIANCO);
            }
        }
        if self.valore(Livella) == "Acceso" {
            // Dritta = ciano; storta = grigia con i gradi accanto.
            let a = self.inclinazione.unwrap_or(0);
            let c = if a.abs() <= 5 { CIANO } else { GRIGIO };
            let (lx, ly, lw) = (cx + cw / 2, cy + ch / 2, cw / 6);
            rect(o, [lx - lw - 10, ly - 1, lw, 2], 0, c);
            rect(o, [lx + 10, ly - 1, lw, 2], 0, c);
            dot(o, lx, ly, 3, c);
            if a.abs() > 5 {
                let fs = self.m.fs.max(8);
                line(o, lx + lw + 16, ly - fs / 2, fs as u8, BIANCO, MONO, u16::MAX, &format!("{},{}°", a / 10, (a % 10).abs()));
            }
        }
        if self.pro && self.istogramma.iter().any(|&v| v > 0) {
            let (bw, bh) = (32 * 3 + 8, 44);
            let (hx, hy) = (cx + cw - bw - 8, cy + 8);
            rect(o, [hx, hy, bw, bh], 6, SCURO);
            for (i, &v) in self.istogramma.iter().enumerate() {
                let t = v as i32 * (bh - 8) / 255;
                rect(o, [hx + 4 + i as i32 * 3, hy + bh - 4 - t, 3, t], 0, BIANCO);
            }
        }
    }

    /// Una misura in poche lettere, come sotto il mirino delle Sony: «ISO 400», «1/60», «AWB».
    fn breve(&self, m: Misura) -> String {
        let v = self.valore(m);
        let auto = v == "Auto";
        match m {
            Fps => v + "p",
            Ei => format!("{} {v}", if self.modo == Modo::Video { "EI" } else { "ISO" }),
            Bianco if auto => "AWB".into(),
            Bianco => format!("WB {v}"),
            Tempo | Otturatore if auto => "S auto".into(),
            Ev => format!("EV {v}"),
            Fuoco => ["AF", "AF-C", "MF"][self.indice(Fuoco).min(2)].into(),
            Nd if v == "Spento" => "ND –".into(),
            Nd => format!("ND {v}"),
            _ => v,
        }
    }

    fn otturatore(&mut self, o: &mut Vec<u8>, cx: i32, cy: i32, r: i32) {
        dot(o, cx, cy, r, BIANCO);
        dot(o, cx, cy, r - 4, NERO);
        if self.rec.is_some() {
            rect(o, [cx - r / 3, cy - r / 3, r * 2 / 3, r * 2 / 3], 4, REC);
        } else {
            dot(o, cx, cy, r - 7, if self.modo == Modo::Video { REC } else { BIANCO });
        }
        self.hit([cx - r, cy - r, 2 * r, 2 * r], 32);
    }

    fn tempo(&self) -> String {
        let s = self.durata() / 1000;
        format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }

    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        let (w, h, fs) = (self.m.w, self.m.h, self.m.fs.max(8));
        rect(o, [0, 0, w, h], 0, NERO);
        if !self.pro {
            return self.semplice(o, w, h, fs);
        }
        // Ripresa: barra in alto, immagine, quattro misure in basso, colonna a destra.
        let (bar, col) = (fs * 2 + 4, (fs * 5).max(56));
        let vw = w - col;
        self.scena(o, 0, bar, vw, h - 2 * bar);
        let rec = self.rec.is_some();
        rect(o, [0, 0, vw, bar], 0, NERO);
        let tw = fs * 5;
        rect(o, [0, 0, tw, bar], 0, if rec { REC } else { CASELLA });
        label(o, 0, (bar - fs) / 2 - 1, tw, fs as u8, BIANCO, 1, if rec { "● REC" } else { "STBY" });
        line(o, tw + fs, (bar - fs) / 2, fs as u8, BIANCO, MONO, u16::MAX, &self.tempo());
        let resto = match self.modo {
            Modo::Video => format!("{} · {} min", self.imp.ris.1, self.imp.minuti(64 << 30)),
            Modo::Foto => self.valore(Formato),
        };
        label(o, vw - fs * 12, (bar - fs) / 2, fs * 11, (fs - 2) as u8, GRIGIO, 2 | 4, &resto);
        self.hit([0, 0, vw, bar], 0x62);
        // Le quattro misure: tocco = Big 6.
        let y = h - bar;
        rect(o, [0, y, vw, bar], 0, NERO);
        let quattro = self.big6();
        let mut x = fs;
        for m in [quattro[0], quattro[1], quattro[2], quattro[4]] {
            let s = self.breve(m);
            line(o, x, y + (bar - fs) / 2, fs as u8, BIANCO, MONO, u16::MAX, &s);
            x += (s.chars().count() as i32 + 2) * self.m.adv64.max(fs * 40) / 64;
        }
        self.hit([0, y, vw, bar], 0x62);
        // Colonna: Fn, otturatore, MENU.
        rect(o, [vw, 0, col, h], 0, NERO);
        let bw = col - 16;
        for (i, (t, k)) in [("Fn", 0x66u32), ("MENU", 0x6D)].into_iter().enumerate() {
            let by = if i == 0 { fs } else { h - fs * 3 };
            rect(o, [vw + 8, by, bw, fs * 2], 8, CASELLA);
            label(o, vw + 8, by + fs / 2 - 1, bw, (fs - 2) as u8, BIANCO, 1 | 4, t);
            self.hit([vw + 8, by, bw, fs * 2], k);
        }
        self.otturatore(o, vw + col / 2, h / 2, (col / 2 - 6).min(30));
        match self.pag {
            Pagina::Big6 => self.tessere(o, 0, bar, vw, h - bar, 3, &self.big6(), fs * 2),
            // Su uno schermo stretto il Fn va su tre colonne, così nomi e valori si leggono interi.
            Pagina::Fn if vw < fs * 36 => {
                let fh = (fs * 13).min(h - bar);
                self.tessere(o, 0, h - fh, vw, fh, 3, &self.fn12(), fs);
            }
            Pagina::Fn => {
                let fh = fs * 7;
                self.tessere(o, 0, h - fh, vw, fh, 6, &self.fn12(), fs);
            }
            Pagina::Menu => self.menu_av(o, w, h, fs),
            Pagina::Ripresa => {}
        }
        if let Some((l, r)) = self.lista {
            let (vw, bar) = if self.pag == Pagina::Menu { (w, 0) } else { (vw, bar) };
            self.elenco(o, l, r, vw, bar, h, fs);
        }
        if !self.nota.is_empty() {
            label(o, 0, bar + fs, vw, fs as u8, BIANCO, 1 | 4, &self.nota);
        }
    }

    fn semplice(&mut self, o: &mut Vec<u8>, w: i32, h: i32, fs: i32) {
        let base = fs * 9;
        self.scena(o, 0, 0, w, h - base);
        let y = h - base;
        rect(o, [0, y, w, base], 0, NERO);
        // Foto · Video: due parole sopra l'otturatore.
        let pw = fs * 5;
        let px = w / 2 - pw;
        rect(o, [px - 4, y + fs / 2, pw * 2 + 8, fs * 2 + 4], 12, CASELLA);
        for (i, (t, m)) in [("Foto", Modo::Foto), ("Video", Modo::Video)].into_iter().enumerate() {
            let x = px + i as i32 * pw;
            if self.modo == m {
                rect(o, [x, y + fs / 2 + 2, pw, fs * 2], 10, CIANO);
            }
            label(o, x, y + fs / 2 + fs / 2, pw, fs as u8, if self.modo == m { SU_CIANO } else { BIANCO }, 1, t);
            if self.modo != m {
                self.hit([x, y + fs / 2, pw, fs * 2], 9);
            }
        }
        self.otturatore(o, w / 2, y + fs * 6 - 2, fs * 2 + 4);
        rect(o, [w / 2 - fs * 9, y + fs * 5 - 2, fs * 3, fs * 3], 6, CIELO);
        rect(o, [w / 2 - fs * 9, y + fs * 6 + 2, fs * 3, fs * 2 - 4], 0, SABBIA);
        if self.rec.is_some() {
            rect(o, [w / 2 - fs * 4, fs, fs * 8, fs * 2], 10, REC);
            line(o, w / 2 - fs * 3, fs + fs / 2, fs as u8, BIANCO, MONO, u16::MAX, &self.tempo());
        }
        if !self.nota.is_empty() {
            label(o, 0, fs, w, fs as u8, BIANCO, 1 | 4, &self.nota);
        }
    }

    /// Tessere del Big 6 (grandi) o del Fn (piccole): nome, valore, e sotto i secondi dell'otturatore.
    #[allow(clippy::too_many_arguments)]
    fn tessere(&mut self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, h: i32, cols: i32, ms: &[Misura], big: i32) {
        rect(o, [x, y, w, h], 0, NERO);
        let rows = ms.len() as i32 / cols;
        let (tw, th) = ((w - (cols - 1) * 2) / cols, (h - (rows - 1) * 2) / rows);
        let fs = self.m.fs.max(8);
        for (i, &m) in ms.iter().enumerate() {
            let (cx, cy) = (x + (i as i32 % cols) * (tw + 2), y + (i as i32 / cols) * (th + 2));
            let on = i == self.cur;
            rect(o, [cx, cy, tw, th], 0, if on { CIANO } else { CASELLA });
            if on {
                rect(o, [cx + 2, cy + 2, tw - 4, th - 4], 0, SCURO);
            }
            let (t1, t2) = if on { (CIANO, BIANCO) } else { (GRIGIO, BIANCO) };
            label(o, cx + 8, cy + 6, 0, (fs - 3).max(7) as u8, t1, 1 | 4, m.nome());
            let big = big.min(th - fs * 2).max(fs);
            line(o, cx + 8, cy + (th - big) / 2 + fs / 3, big.min(255) as u8, t2, MONO, u16::MAX, &self.valore(m));
            if m == Otturatore && th > fs * 4 {
                line(o, cx + 8, cy + th - fs - 6, (fs - 2) as u8, t1, MONO, u16::MAX, &self.secondi());
            }
            // Un tocco: fuoco su quella tessera e apri i valori.
            self.hit([cx, cy, tw, th], 0x1000 | i as u32);
        }
    }

    /// Elenco dei valori sopra l'immagine, a destra.
    #[allow(clippy::too_many_arguments)]
    fn elenco(&mut self, o: &mut Vec<u8>, l: Lista, r: usize, vw: i32, top: i32, h: i32, fs: i32) {
        let (nome, vals) = match l {
            Lista::Misura(m) => (String::from(m.nome()), self.valori(m)),
            Lista::Voce(v) => (v.nome().into(), self.opzioni(v)),
        };
        // Stretto: l'elenco prende tutta la larghezza (niente voci tagliate sotto).
        let lw = if vw < fs * 30 { vw } else { (vw * 2 / 5).max(fs * 14) };
        let x = vw - lw;
        rect(o, [x, top, lw, h - top], 0, SCURO);
        label(o, x + 10, top + 6, 0, (fs - 3).max(7) as u8, GRIGIO, 1, &nome);
        let rh = fs * 2;
        let vis = ((h - top - fs * 2) / rh).max(1) as usize;
        let da = r.saturating_sub(vis - 1);
        for (i, v) in vals.iter().enumerate().skip(da).take(vis) {
            let y = top + fs * 2 + (i - da) as i32 * rh;
            if i == r {
                rect(o, [x, y, lw, rh], 0, CIANO);
            }
            line(o, x + 10, y + fs / 2, fs as u8, if i == r { SU_CIANO } else { BIANCO }, MONO, u16::MAX, v);
            self.hit([x, y, lw, rh], 0x2000 | i as u32);
        }
    }

    /// MENU: schede a sinistra, voci col valore a destra.
    fn menu_av(&mut self, o: &mut Vec<u8>, w: i32, h: i32, fs: i32) {
        rect(o, [0, 0, w, h], 0, SCURO);
        // Stretto: schede più strette e valore sotto il nome della voce.
        let stretto = w < fs * 34;
        let sw = if stretto { fs * 7 } else { fs * 11 };
        rect(o, [0, 0, sw, h], 0, NERO);
        label(o, 12, fs / 2, 0, (fs - 3) as u8, BIANCO, 1, "‹ MENU");
        self.hit([0, 0, sw, fs * 2], 0x6D);
        let rh = fs * 2 + 4;
        let vh = if stretto { fs * 3 + 6 } else { rh };
        for (i, t) in SCHEDE.iter().enumerate() {
            let y = fs * 2 + i as i32 * rh;
            if i == self.scheda {
                rect(o, [0, y, sw, rh], 0, if self.nelle_voci { CASELLA } else { CIANO });
            }
            label(o, 12, y + (rh - fs) / 2, 0, fs as u8, if i == self.scheda && !self.nelle_voci { SU_CIANO } else { BIANCO }, 1, t);
            self.hit([0, y, sw, rh], 0x3000 | i as u32);
        }
        let x = sw;
        label(o, x + 14, fs / 2, 0, (fs - 3) as u8, GRIGIO, 1, SCHEDE[self.scheda]);
        for (i, &v) in voci(self.scheda).iter().enumerate() {
            let y = fs * 2 + i as i32 * vh;
            let on = self.nelle_voci && i == self.voce;
            rect(o, [x, y, w - x, vh], 0, if on { CASELLA } else { SCURO });
            if on {
                rect(o, [x, y, 3, vh], 0, CIANO);
            }
            if stretto {
                label(o, x + 10, y + 4, 0, (fs - 3).max(7) as u8, GRIGIO, 0, v.nome());
                line(o, x + 10, y + fs + 6, fs as u8, BIANCO, MONO, u16::MAX, &self.valore_voce(v));
            } else {
                label(o, x + 14, y + (rh - fs) / 2, 0, fs as u8, BIANCO, 0, v.nome());
                line(o, w - fs * 14, y + (rh - fs) / 2, fs as u8, BIANCO, MONO, u16::MAX, &self.valore_voce(v));
            }
            rect(o, [x, y + vh - 1, w - x, 1], 0, CASELLA);
            self.hit([x, y, w - x, vh], 0x4000 | i as u32);
        }
        let y = fs * 3 + voci(self.scheda).len() as i32 * vh;
        if self.scheda == 0 {
            let s = format!("≈ {} Mbit/s · {} min in 64 GB", self.imp.bitrate() / 1_000_000, self.imp.minuti(64 << 30));
            label(o, x + 14, y, 0, (fs - 2) as u8, GRIGIO, 4, &s);
        }
    }

    /// Tocchi: le zone dicono dove (0x1000 tessera, 0x2000 riga dell'elenco, 0x3000 scheda, 0x4000 voce).
    pub(crate) fn tocco(&mut self, c: u32) -> bool {
        let i = (c & 0xFFF) as usize;
        match c & 0xF000 {
            0x1000 => {
                self.cur = i;
                self.press(13)
            }
            0x2000 => {
                if let Some((l, _)) = self.lista {
                    self.lista = Some((l, i));
                }
                self.press(13)
            }
            0x3000 => {
                (self.scheda, self.nelle_voci, self.voce) = (i, false, 0);
                true
            }
            0x4000 => {
                (self.nelle_voci, self.voce) = (true, i);
                self.press(13)
            }
            _ => self.press(c),
        }
    }
}

fn put(o: &mut Vec<u8>, s: &str) {
    haiku_testo::draw::put_str(o, s)
}
