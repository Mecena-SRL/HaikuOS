//! La vista di Strumenti per la scrivania e per ogni forma (PSP, telefono, tablet): una sola,
//! disegnata con una `Pen` che ogni guscio (la scrivania, l'app isolata) traduce nei suoi
//! comandi. Mostra solo gli strumenti che la macchina ha; senza nessuno lo dice e offre dei dati
//! di prova, chiamati così. Il telefono a schermo grezzo usa `disegna`.
use super::{rotta, sen_cos, Buf, Canale, Fase, Pagina, Punto, Strumenti};
use haiku_gui::layout::Rect;

/// Colori del disegno: ogni guscio li traduce nel tema della scrivania.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Col {
    Text,
    Text2,
    Text3,
    Group,
    Accent,
    Red,
    Green,
    Window,
    Sep,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Small,
    Normal,
    Title,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Al {
    Left,
    Center,
    Right,
}

/// L'area che la vista riempie, in punti, e i tre corpi del testo (quelli del tema).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Misure {
    pub w: i32,
    pub h: i32,
    pub fs: i32,
    pub small: i32,
    pub title: i32,
}

impl Misure {
    /// Con i corpi di Carta e luce: piccolo 85%, titolo 120% del normale.
    pub fn new(w: i32, h: i32, fs: i32) -> Misure {
        Misure { w, h, fs, small: fs * 85 / 100, title: fs * 120 / 100 }
    }

    /// Il corpo del testo `s`, in punti.
    pub fn corpo(&self, s: Size) -> i32 {
        match s {
            Size::Small => self.small,
            Size::Normal => self.fs,
            Size::Title => self.title,
        }
    }

    /// L'altezza di una riga di testo `s`.
    fn alto(&self, s: Size) -> i32 {
        self.corpo(s) * 5 / 4
    }
}

/// Quello che serve a disegnare la vista. Le coordinate sono dell'area, dall'angolo in alto a sinistra.
pub trait Pen {
    /// Rettangolo pieno con gli angoli tondi di raggio `rad` (0 = vivi).
    fn rect(&mut self, r: Rect, rad: i32, c: Col);
    /// Una riga di testo, dall'alto di `r`, allineata dentro la sua larghezza; se non entra si accorcia.
    /// `Size::Title` è in grassetto.
    fn text(&mut self, r: Rect, al: Al, size: Size, c: Col, s: &str);
    /// Cerchio pieno di centro (`x`, `y`).
    fn circle(&mut self, x: i32, y: i32, rad: i32, c: Col);
    /// Pulsante della scrivania; `main` = quello in uso.
    fn button(&mut self, r: Rect, label: &str, main: bool);
}

const R0: Rect = Rect { x: 0, y: 0, w: 0, h: 0 };
const NOMI: [&str; 4] = ["Posizione", "Radio", "Bussola", "Dati mobili"];
/// Gli strumenti che la vista sa mostrare, per lo stato vuoto.
const ELENCO: [&str; 4] = ["Posizione (GPS)", "Radio FM e AM", "Bussola e movimento", "Dati mobili (modem)"];
const PUNTI: [&str; 8] = ["N", "NE", "E", "SE", "S", "SO", "O", "NO"];

impl Pagina {
    /// Il nome dello strumento, come lo dice la vista della scrivania.
    pub fn nome(self) -> &'static str {
        NOMI[self as usize]
    }
}

/// Dove stanno le cose: lo usano il disegno e il tocco, così non possono differire.
struct Disp {
    pag: [Pagina; 4],
    n: usize,
    cur: usize,
    stretta: bool,
    tabs: [Rect; 4],
    prev: Rect,
    next: Rect,
    corpo: Rect,
    piede: Rect,
}

impl Strumenti {
    /// Gli strumenti che la macchina ha (tutti, con i dati di prova), nell'ordine delle pagine.
    pub fn pagine(&self) -> ([Pagina; 4], usize) {
        let e = self.esempio;
        let ok = [e || self.gps_presente || self.ultimo.is_some(), e || self.radio_presente, e || self.mag.is_some(), e || self.rete.fase != Fase::Spenta || self.rete.n_apn > 0];
        let mut pag = [Pagina::Posizione; 4];
        let mut n = 0;
        for (p, ok) in [Pagina::Posizione, Pagina::Radio, Pagina::Bussola, Pagina::Rete].into_iter().zip(ok) {
            if ok {
                pag[n] = p;
                n += 1;
            }
        }
        (pag, n)
    }

    /// Passa allo strumento `passo` posti più in là (con giro); falso se ce n'è meno di due.
    pub fn vicina(&mut self, passo: i32) -> bool {
        let (pag, n) = self.pagine();
        if n < 2 {
            return false;
        }
        let cur = pag[..n].iter().position(|&p| p == self.pagina).unwrap_or(0) as i32;
        self.pagina = pag[(cur + passo).rem_euclid(n as i32) as usize];
        true
    }

    /// Passa allo strumento numero `i` fra quelli che ci sono.
    pub fn vai(&mut self, i: usize) -> bool {
        let (pag, n) = self.pagine();
        if i < n {
            self.pagina = pag[i];
        }
        i < n
    }

    /// Dati di prova: una passeggiata, una radio, una bussola e la rete dati accesa. Servono a
    /// vedere come sono fatte le pagine; la vista lo dice sempre («Dati di prova»).
    pub fn esempio(&mut self) {
        *self = Strumenti::new();
        self.esempio = true;
        for k in 0..24 {
            let (s, c) = sen_cos(k * 15);
            self.posizione(Punto { lat_e7: 454_642_000 + c * 4, lon_e7: 91_900_000 + s * 6, quota_cm: Some(12_200), velocita_cms: Some(139), sats: Some(9) });
        }
        self.radio_presente = true;
        (self.freq, self.rssi) = (10_170, 42);
        self.nome = *b"PROVA FM";
        self.nome_ok = true;
        self.stazioni(&[Canale { freq: 8_770, rssi: 31 }, Canale { freq: 9_560, rssi: 24 }, Canale { freq: 10_170, rssi: 42 }, Canale { freq: 10_490, rssi: 18 }]);
        (self.mag, self.acc, self.giro) = (Some([306, -257, -300]), [12, -8, 998], [0, 0, 1500]);
        self.rete.imposta_apn(b"internet");
        self.rete.aggiorna(Fase::Attiva, Some([10, 64, 12, 7]), Some([10, 64, 0, 1]));
    }

    /// Toglie i dati di prova.
    pub fn fine_esempio(&mut self) {
        *self = Strumenti::new();
    }

    fn disposizione(&self, m: Misure) -> Disp {
        let (pag, n) = self.pagine();
        let cur = pag[..n].iter().position(|&p| p == self.pagina).unwrap_or(0);
        // Area bassa (la PSP): margini e righe più sottili.
        let bassa = m.h < 260;
        let mg = if m.w < 300 || bassa { 10 } else { 16 };
        let bh = if bassa { m.fs * 2 } else { (m.fs * 2 + 6).max(28) };
        let stretta = m.w < 380;
        let (mut tabs, mut prev, mut next) = ([R0; 4], R0, R0);
        let mut y = mg;
        if n >= 2 {
            if stretta {
                prev = Rect::new(mg, y, bh + 8, bh);
                next = Rect::new(m.w - mg - bh - 8, y, bh + 8, bh);
            } else {
                let w = (m.w - 2 * mg - 6 * (n as i32 - 1)) / n as i32;
                for (i, t) in tabs[..n].iter_mut().enumerate() {
                    *t = Rect::new(mg + i as i32 * (w + 6), y, w, bh);
                }
            }
            y += bh + if bassa { 8 } else { 12 };
        } else if n == 1 {
            y += m.alto(Size::Title) + 10;
        }
        let ph = if bassa { m.fs * 3 / 2 + 2 } else { bh };
        let piede = if self.esempio { Rect::new(mg, m.h - mg - ph, m.w - 2 * mg, ph) } else { R0 };
        let fondo = if self.esempio { piede.y - 8 } else { m.h - mg };
        Disp { pag, n, cur, stretta, tabs, prev, next, corpo: Rect::new(mg, y, m.w - 2 * mg, (fondo - y).max(0)), piede }
    }

    /// Un tocco in (`x`, `y`) dell'area: cambia strumento, mostra o toglie i dati di prova.
    /// Vero se qualcosa è cambiato.
    pub fn tocco_vista(&mut self, m: Misure, x: i32, y: i32) -> bool {
        let d = self.disposizione(m);
        if d.n == 0 {
            if vuoto(m, d.corpo).4.contains(x, y) {
                self.esempio();
                return true;
            }
            return false;
        }
        if self.esempio && fine(d.piede).contains(x, y) {
            self.fine_esempio();
            return true;
        }
        let to = if d.stretta {
            if d.prev.contains(x, y) {
                Some((d.cur + d.n - 1) % d.n)
            } else if d.next.contains(x, y) {
                Some((d.cur + 1) % d.n)
            } else {
                None
            }
        } else {
            d.tabs[..d.n].iter().position(|t| t.contains(x, y))
        };
        if let Some(i) = to {
            self.pagina = d.pag[i];
        }
        to.is_some()
    }

    /// Disegna la vista nell'area `m`.
    pub fn vista<P: Pen>(&self, pen: &mut P, m: Misure) {
        let d = self.disposizione(m);
        if d.n == 0 {
            return self.vuota(pen, m, d.corpo);
        }
        let p = d.pag[d.cur];
        let mg = d.corpo.x;
        if d.n >= 2 && d.stretta {
            pen.button(d.prev, "‹", false);
            pen.button(d.next, "›", false);
            let x = d.prev.x + d.prev.w + 6;
            let r = Rect::new(x, d.prev.y + (d.prev.h - m.alto(Size::Normal)) / 2, d.next.x - 6 - x, m.alto(Size::Normal));
            pen.text(r, Al::Center, Size::Normal, Col::Text, p.nome());
        } else if d.n >= 2 {
            for (i, t) in d.tabs[..d.n].iter().enumerate() {
                pen.button(*t, d.pag[i].nome(), i == d.cur);
            }
        } else {
            pen.text(Rect::new(mg, mg, d.corpo.w, m.alto(Size::Title)), Al::Left, Size::Title, Col::Text, p.nome());
        }
        match p {
            Pagina::Posizione => self.v_posizione(pen, m, d.corpo),
            Pagina::Radio => self.v_radio(pen, m, d.corpo),
            Pagina::Bussola => self.v_bussola(pen, m, d.corpo),
            Pagina::Rete => self.v_rete(pen, m, d.corpo),
        }
        if self.esempio {
            let (b, h) = (fine(d.piede), m.alto(Size::Small));
            pen.text(Rect::new(d.piede.x, d.piede.y + (d.piede.h - h) / 2, b.x - d.piede.x - 6, h), Al::Left, Size::Small, Col::Text3, "Dati di prova");
            pen.button(b, "Fine esempio", false);
        }
    }

    /// Nessuno strumento: l'elenco di quelli che la vista sa mostrare, tutti «Non presente».
    fn vuota<P: Pen>(&self, pen: &mut P, m: Misure, c: Rect) {
        let (ht, rh, cap, y0, bt) = vuoto(m, c);
        pen.text(Rect::new(c.x, c.y, c.w, ht), Al::Left, Size::Title, Col::Text, "Nessuno strumento");
        let g = Rect::new(c.x, y0, c.w, 4 * rh);
        pen.rect(g, 6, Col::Group);
        for (k, n) in ELENCO.iter().enumerate() {
            let y = g.y + k as i32 * rh;
            if k > 0 {
                pen.rect(Rect::new(g.x + 12, y, g.w - 24, 1), 0, Col::Sep);
            }
            fila(pen, m, g, y, rh, n, "Non presente", Col::Text3);
        }
        if cap {
            pen.text(Rect::new(c.x + 2, g.y + g.h + 8, c.w - 4, m.alto(Size::Small)), Al::Left, Size::Small, Col::Text3, "Compaiono quando la macchina li ha.");
        }
        pen.button(bt, "Mostra un esempio", false);
    }

    fn v_posizione<P: Pen>(&self, pen: &mut P, m: Misure, c: Rect) {
        let Some(p) = self.ultimo else {
            pen.text(Rect::new(c.x, c.y, c.w, m.alto(Size::Normal)), Al::Left, Size::Normal, Col::Text2, "In attesa dei satelliti…");
            return;
        };
        // Area larga e bassa (la PSP): le letture a sinistra, la mappa a destra.
        let due = c.w >= 400 && c.h < 190;
        let (l, mappa) = if due { (Rect::new(c.x, c.y, c.w / 2 - 8, c.h), Some(Rect::new(c.x + c.w / 2 + 8, c.y, c.w - c.w / 2 - 8, c.h))) } else { (c, None) };
        let fondo = l.y + l.h;
        let (mut la, mut lo) = (Buf::new(), Buf::new());
        la.gradi(p.lat_e7, 'N', 'S', "°");
        lo.gradi(p.lon_e7, 'E', 'W', "°");
        let mut y = l.y;
        if l.h >= 150 || due {
            let ht = m.alto(Size::Title);
            for b in [&la, &lo] {
                pen.text(Rect::new(l.x, y, l.w, ht), Al::Left, Size::Title, Col::Text, b.str());
                y += ht + 2;
            }
        } else {
            let mut b = Buf::new();
            b.s(la.str());
            b.s("   ");
            b.s(lo.str());
            pen.text(Rect::new(l.x, y, l.w, m.alto(Size::Normal)), Al::Left, Size::Normal, Col::Text, b.str());
            y += m.alto(Size::Normal) + 4;
        }
        // Quota, velocità e satelliti, in colonne con la didascalia sotto.
        let mut col: [(Buf, &str); 3] = [(Buf::new(), ""), (Buf::new(), ""), (Buf::new(), "")];
        let mut k = 0;
        if let Some(a) = p.quota_cm {
            col[k].0.n(a as i64 / 100);
            col[k].0.s(" m");
            col[k].1 = "Altitudine";
            k += 1;
        }
        if let Some(a) = p.velocita_cms {
            col[k].0.n((a as i64 * 36 + 500) / 1000);
            col[k].0.s(" km/h");
            col[k].1 = "Velocità";
            k += 1;
        }
        if let Some(a) = p.sats {
            col[k].0.n(a as i64);
            col[k].1 = "Satelliti";
            k += 1;
        }
        y += 8;
        let (hn, hs) = (m.alto(Size::Normal), m.alto(Size::Small));
        if k > 0 && y + hn + hs <= fondo {
            for (i, (b, d)) in col[..k].iter().enumerate() {
                let (x, w) = (l.x + l.w * i as i32 / k as i32, l.w / k as i32);
                pen.text(Rect::new(x, y, w, hn), Al::Left, Size::Normal, Col::Text, b.str());
                pen.text(Rect::new(x, y + hn, w, hs), Al::Left, Size::Small, Col::Text3, d);
            }
            y += hn + hs + 10;
        }
        // La traccia: i punti scalati nel riquadro, nord in alto, l'ultimo in rosso.
        let a = mappa.unwrap_or(Rect::new(l.x, y, l.w, fondo - y));
        if a.h < 48 || a.w < 48 {
            return;
        }
        pen.rect(a, 8, Col::Group);
        pen.text(Rect::new(a.x, a.y + 4, a.w, hs), Al::Center, Size::Small, Col::Text3, "N");
        let t = self.traccia();
        let (mut la0, mut la1, mut lo0, mut lo1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        for &(la, lo) in t {
            (la0, la1, lo0, lo1) = (la0.min(la), la1.max(la), lo0.min(lo), lo1.max(lo));
        }
        // Un grado di longitudine è lungo cos(latitudine) di uno di latitudine: la mappa ne tiene conto.
        let kx = sen_cos(p.lat_e7 / 10_000_000).1.max(1) as i64;
        let span = ((la1 as i64 - la0 as i64).max((lo1 as i64 - lo0 as i64) * kx / 1000)).max(1);
        let lato = (a.w.min(a.h) as i64 - 32).max(8);
        let (mla, mlo) = ((la0 as i64 + la1 as i64) / 2, (lo0 as i64 + lo1 as i64) / 2);
        for (k, &(la, lo)) in t.iter().enumerate() {
            let x = a.x + a.w / 2 + ((lo as i64 - mlo) * kx / 1000 * lato / span) as i32;
            let y = a.y + a.h / 2 - ((la as i64 - mla) * lato / span) as i32;
            let last = k + 1 == t.len();
            pen.circle(x, y, if last { 5 } else { 2 }, if last { Col::Red } else { Col::Text3 });
        }
    }

    fn v_radio<P: Pen>(&self, pen: &mut P, m: Misure, c: Rect) {
        // Area larga e bassa: la sintonia a sinistra, le stazioni a destra.
        let due = c.w >= 400 && c.h < 190 && !self.lista().is_empty();
        let (l, r) = if due { (Rect::new(c.x, c.y, c.w / 2 - 8, c.h), Rect::new(c.x + c.w / 2 + 8, c.y, c.w - c.w / 2 - 8, c.h)) } else { (c, c) };
        let (ht, hs, hn) = (m.alto(Size::Title), m.alto(Size::Small), m.alto(Size::Normal));
        let mut b = Buf::new();
        b.freq(self.banda, self.freq);
        pen.text(Rect::new(l.x, l.y, l.w, ht), Al::Left, Size::Title, Col::Text, b.str());
        let mut y = l.y + ht + 2;
        // La banda a sinistra, il nome della stazione (RDS) a destra.
        let r1 = Rect::new(l.x, y, l.w, hs);
        pen.text(r1, Al::Left, Size::Small, Col::Text2, self.banda.nome());
        if let (true, Ok(n)) = (self.nome_ok, core::str::from_utf8(&self.nome)) {
            pen.text(r1, Al::Right, Size::Small, Col::Text2, n.trim());
        }
        y += hs + 10;
        // Il segnale: barra da 0 a 60 dBµV.
        pen.rect(Rect::new(l.x, y, l.w, 8), 4, Col::Group);
        let sw = l.w * self.rssi.min(60) as i32 / 60;
        if sw > 0 {
            pen.rect(Rect::new(l.x, y, sw.max(8), 8), 4, Col::Accent);
        }
        y += 8 + 6;
        pen.text(Rect::new(l.x, y, l.w, hs), Al::Left, Size::Small, Col::Text3, "Segnale");
        let mut b = Buf::new();
        b.n(self.rssi as i64);
        pen.text(Rect::new(l.x, y, l.w, hs), Al::Right, Size::Small, Col::Text3, b.str());
        if !due {
            y += hs + 12;
        }
        let (mut y, fondo) = if due { (r.y, r.y + r.h) } else { (y, c.y + c.h) };
        let rh = m.fs * 2;
        if self.lista().is_empty() || y + hs + 4 + rh > fondo {
            return;
        }
        pen.text(Rect::new(r.x, y, r.w, hs), Al::Left, Size::Small, Col::Text3, "Stazioni");
        y += hs + 4;
        for s in self.lista() {
            if y + rh > fondo {
                break;
            }
            let (mut f, mut q) = (Buf::new(), Buf::new());
            f.freq(self.banda, s.freq);
            q.n(s.rssi as i64);
            let col = if s.freq == self.freq { Col::Accent } else { Col::Text };
            let t = Rect::new(r.x, y + (rh - hn) / 2, r.w, hn);
            pen.text(t, Al::Left, Size::Normal, col, f.str());
            pen.text(t, Al::Right, Size::Normal, Col::Text2, q.str());
            y += rh;
        }
    }

    fn v_bussola<P: Pen>(&self, pen: &mut P, m: Misure, c: Rect) {
        let Some(mag) = self.mag else { return };
        let (fs, g) = (m.fs, rotta(mag) as i32);
        // Largo: il quadrante a sinistra e le letture a destra; stretto: il quadrante sopra e le
        // letture sotto, che cedono altezza al quadrante finché ci sta (almeno 72 punti).
        let (dial, info) = if c.w >= 360 {
            let d = c.h.min(c.w * 2 / 5);
            (Rect::new(c.x, c.y, d, d), Rect::new(c.x + d + 20, c.y, c.w - d - 20, c.h))
        } else {
            let mut ih = (3 * (fs * 2 + 4)).min(c.h);
            if c.h - ih - 10 < 72 {
                ih = (c.h - 72 - 10).max(3 * (fs * 3 / 2)).min(c.h);
            }
            (Rect::new(c.x, c.y, c.w, (c.h - ih - 10).max(0)), Rect::new(c.x, c.y + c.h - ih, c.w, ih))
        };
        let r = (dial.w.min(dial.h) / 2 - 4).max(0);
        if r >= 16 {
            let (cx, cy) = (dial.x + dial.w / 2, dial.y + dial.h / 2);
            pen.circle(cx, cy, r, Col::Text3);
            pen.circle(cx, cy, r - 2, Col::Window);
            pen.text(Rect::new(cx - 12, cy - r + 6, 24, m.alto(Size::Small)), Al::Center, Size::Small, Col::Text3, "N");
            // L'ago punta al nord, cioè a -rotta rispetto all'alto del telefono.
            let (s, co) = sen_cos((360 - g) % 360);
            for k in 1..=(r - 8) / 4 {
                pen.circle(cx + k * 4 * s / 1000, cy - k * 4 * co / 1000, 2, Col::Red);
            }
            pen.circle(cx, cy, 3, Col::Text);
        }
        let (mut a, mut i, mut o) = (Buf::new(), Buf::new(), Buf::new());
        a.n(g as i64);
        a.s("° ");
        a.s(PUNTI[((g as usize + 22) / 45) % 8]);
        i.n(self.acc[0] as i64);
        i.s(" / ");
        i.n(self.acc[1] as i64);
        i.s(" mg");
        for (k, v) in self.giro.into_iter().enumerate() {
            if k > 0 {
                o.s(" / ");
            }
            o.n(v as i64 / 1000);
        }
        o.s(" °/s");
        gruppo(pen, m, info, &[("Rotta", a.str(), Col::Text), ("Inclinazione", i.str(), Col::Text), ("Giroscopio", o.str(), Col::Text)], fs * 2 + 4);
    }

    fn v_rete<P: Pen>(&self, pen: &mut P, m: Misure, c: Rect) {
        let r = &self.rete;
        let (mut ip, mut dns) = (Buf::new(), Buf::new());
        match r.ip {
            Some(a) => ip.ip(a),
            None => ip.s("—"),
        }
        match r.dns {
            Some(a) => dns.ip(a),
            None => dns.s("—"),
        }
        let stato = ["Spenta", "Connessione…", "Attiva"][r.fase as usize];
        let (apn, scol) = (if r.n_apn == 0 { "—" } else { r.apn() }, if r.fase == Fase::Attiva { Col::Green } else { Col::Text });
        gruppo(pen, m, c, &[("Stato", stato, scol), ("APN", apn, Col::Text), ("Indirizzo IP", ip.str(), Col::Text), ("DNS", dns.str(), Col::Text)], m.fs * 2 + 6);
    }
}

/// Dove sta lo stato vuoto: altezza del titolo, altezza delle righe, se c'è la didascalia, dove
/// cominciano le righe e il pulsante «Mostra un esempio». Si stringe se l'area è bassa.
fn vuoto(m: Misure, c: Rect) -> (i32, i32, bool, i32, Rect) {
    let fs = m.fs;
    let (ht, bh) = (m.alto(Size::Title), if m.h < 260 { fs * 2 } else { (fs * 2 + 6).max(28) });
    let need = |rh: i32, cap: bool| ht + 10 + 4 * rh + 10 + if cap { m.alto(Size::Small) + 10 } else { 0 } + bh;
    let opts = [(fs * 2 + 6, true), (fs * 2, true), (fs * 2, false), (fs * 3 / 2 + 4, false)];
    let (rh, cap) = opts.into_iter().find(|&(rh, cap)| need(rh, cap) <= c.h).unwrap_or(opts[3]);
    let y0 = c.y + ht + 10;
    let by = y0 + 4 * rh + 10 + if cap { m.alto(Size::Small) + 10 } else { 0 };
    (ht, rh, cap, y0, Rect::new(c.x, by, (fs * 15).min(c.w), bh))
}

/// Il pulsante «Fine esempio» nel piede.
fn fine(piede: Rect) -> Rect {
    let w = 120.min(piede.w * 5 / 12);
    Rect::new(piede.x + piede.w - w, piede.y, w, piede.h)
}

/// Righe «etichetta … valore» in un gruppo: più basse se l'area è bassa, e quelle che non ci
/// stanno nemmeno così non si disegnano.
fn gruppo<P: Pen>(pen: &mut P, m: Misure, c: Rect, righe: &[(&str, &str, Col)], rh_max: i32) {
    let rh = (c.h / righe.len() as i32).clamp(m.fs * 3 / 2, rh_max);
    let n = ((c.h / rh).max(0) as usize).min(righe.len());
    if n == 0 {
        return;
    }
    let g = Rect::new(c.x, c.y, c.w, n as i32 * rh);
    pen.rect(g, 6, Col::Group);
    for (k, &(l, v, col)) in righe[..n].iter().enumerate() {
        let y = g.y + k as i32 * rh;
        if k > 0 {
            pen.rect(Rect::new(g.x + 12, y, g.w - 24, 1), 0, Col::Sep);
        }
        fila(pen, m, g, y, rh, l, v, col);
    }
}

/// Una riga con l'etichetta a sinistra e il valore a destra, dentro il gruppo `g`.
#[allow(clippy::too_many_arguments)]
fn fila<P: Pen>(pen: &mut P, m: Misure, g: Rect, y: i32, rh: i32, label: &str, value: &str, vcol: Col) {
    let h = m.alto(Size::Normal);
    let t = Rect::new(g.x + 12, y + (rh - h) / 2, g.w - 24, h);
    pen.text(t, Al::Left, Size::Normal, Col::Text2, label);
    pen.text(t, Al::Right, Size::Normal, vcol, value);
}
