//! Schermate degli strumenti del telefono: posizione (GPS con traccia), radio (FM/AM, scansione,
//! nome RDS) e bussola. `no_std`, senza heap: disegna solo con `fill` e `text` del trait `Canvas`
//! e i token di colore. Tipi semplici, così le usano sia il kernel del Pi sia i test sull'host.
#![no_std]

pub use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;

mod vista;
pub use vista::{Al, Col, Misure, Pen, Size};

const TRACCIA: usize = 64;
const STAZIONI: usize = 16;
/// Altezza di una riga di testo e della barra in basso (pixel logici).
const RIGA: i32 = 24;
const BARRA: i32 = 56;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pagina {
    Posizione,
    Radio,
    Bussola,
    Rete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Punto {
    pub lat_e7: i32,
    pub lon_e7: i32,
    pub quota_cm: Option<i32>,
    pub velocita_cms: Option<u32>,
    pub sats: Option<u8>,
}

/// Una stazione in lista: frequenza nell'unità della banda (FM: decine di kHz; AM: kHz).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Canale {
    pub freq: u16,
    pub rssi: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Banda {
    Fm,
    Om,
    Ol,
    Oc,
}

impl Banda {
    fn nome(self) -> &'static str {
        match self {
            Banda::Fm => "FM",
            Banda::Om => "Onde medie",
            Banda::Ol => "Onde lunghe",
            Banda::Oc => "Onde corte",
        }
    }
    pub fn seguente(self) -> Banda {
        match self {
            Banda::Fm => Banda::Om,
            Banda::Om => Banda::Ol,
            Banda::Ol => Banda::Oc,
            Banda::Oc => Banda::Fm,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fase {
    #[default]
    Spenta,
    Connessione,
    Attiva,
}

/// Dati mobili: APN scelto e stato del collegamento (il kernel lo ricava da `net::ppp`:
/// `Phase::Open` = Attiva, indirizzi da `local_ip` e `dns`).
#[derive(Clone, Copy, Debug)]
pub struct Rete {
    pub fase: Fase,
    apn: [u8; 63],
    n_apn: usize,
    pub ip: Option<[u8; 4]>,
    pub dns: Option<[u8; 4]>,
}

impl Rete {
    pub const fn new() -> Self {
        Rete { fase: Fase::Spenta, apn: [0; 63], n_apn: 0, ip: None, dns: None }
    }
    /// Stesso controllo di `Sim7600::dati`: 1-63 caratteri tra lettere, cifre, `.`, `-`, `_`.
    pub fn imposta_apn(&mut self, apn: &[u8]) -> bool {
        let ok = !apn.is_empty() && apn.len() <= 63 && apn.iter().all(|c| c.is_ascii_alphanumeric() || b".-_".contains(c));
        if ok {
            self.apn[..apn.len()].copy_from_slice(apn);
            self.n_apn = apn.len();
        }
        ok
    }
    /// Riporta lo stato di `net::ppp::Ppp`: `Open` = Attiva, `Dead`/`Terminated` = Spenta, il
    /// resto = Connessione; indirizzi da `local_ip()` e `dns()`. Chiamata dal kernel a ogni giro.
    pub fn aggiorna(&mut self, fase: Fase, ip: Option<[u8; 4]>, dns: Option<[u8; 4]>) {
        (self.fase, self.ip, self.dns) = (fase, ip, dns);
    }
    pub fn apn(&self) -> &str {
        core::str::from_utf8(&self.apn[..self.n_apn]).unwrap_or("")
    }
}

impl Default for Rete {
    fn default() -> Self {
        Self::new()
    }
}

/// Cosa chiede l'utente toccando lo schermo; il kernel lo passa ai driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Azione {
    Pagina(Pagina),
    Cerca { su: bool },
    Scansione,
    Banda(Banda),
    Sintonizza(u16),
}

pub struct Strumenti {
    pub pagina: Pagina,
    /// C'è un ricevitore GPS (anche senza fix): serve alla vista della scrivania, che mostra solo
    /// gli strumenti che ci sono. Il telefono a schermo grezzo (`disegna`) non lo guarda.
    pub gps_presente: bool,
    /// Dati di prova (`esempio`), mostrati finché non li si toglie con `fine_esempio`.
    pub esempio: bool,
    traccia: [(i32, i32); TRACCIA],
    n_traccia: usize,
    pub ultimo: Option<Punto>,
    pub rete: Rete,
    // Radio
    pub radio_presente: bool,
    pub banda: Banda,
    pub freq: u16,
    pub rssi: u8,
    pub nome: [u8; 8],
    pub nome_ok: bool,
    stazioni: [Canale; STAZIONI],
    n_stazioni: usize,
    // Sensori
    pub mag: Option<[i32; 3]>,
    pub acc: [i32; 3],
    /// Rotazione in milligradi/s (giroscopio).
    pub giro: [i32; 3],
}

impl Default for Strumenti {
    fn default() -> Self {
        Self::new()
    }
}

impl Strumenti {
    pub const fn new() -> Self {
        Strumenti {
            pagina: Pagina::Posizione,
            gps_presente: false,
            esempio: false,
            traccia: [(0, 0); TRACCIA],
            n_traccia: 0,
            ultimo: None,
            rete: Rete::new(),
            radio_presente: false,
            banda: Banda::Fm,
            freq: 0,
            rssi: 0,
            nome: [b' '; 8],
            nome_ok: false,
            stazioni: [Canale { freq: 0, rssi: 0 }; STAZIONI],
            n_stazioni: 0,
            mag: None,
            acc: [0, 0, 1000],
            giro: [0; 3],
        }
    }

    /// Nuovo fix: entra nella traccia (la più vecchia esce).
    pub fn posizione(&mut self, p: Punto) {
        if self.n_traccia == TRACCIA {
            self.traccia.copy_within(1.., 0);
            self.n_traccia -= 1;
        }
        self.traccia[self.n_traccia] = (p.lat_e7, p.lon_e7);
        self.n_traccia += 1;
        self.ultimo = Some(p);
    }

    pub fn stazioni(&mut self, l: &[Canale]) {
        self.n_stazioni = l.len().min(STAZIONI);
        self.stazioni[..self.n_stazioni].copy_from_slice(&l[..self.n_stazioni]);
    }

    /// Punti della traccia GPS, dal più vecchio.
    pub fn traccia(&self) -> &[(i32, i32)] {
        &self.traccia[..self.n_traccia]
    }

    /// Stazioni trovate dall'ultima scansione.
    pub fn lista(&self) -> &[Canale] {
        &self.stazioni[..self.n_stazioni]
    }

    /// Tocco in (x, y) su schermo `w`×`h`.
    pub fn tocco(&mut self, x: i32, y: i32, w: i32, h: i32) -> Option<Azione> {
        if y >= h - BARRA {
            let p = [Pagina::Posizione, Pagina::Radio, Pagina::Bussola, Pagina::Rete][(x * 4 / w.max(1)).clamp(0, 3) as usize];
            self.pagina = p;
            return Some(Azione::Pagina(p));
        }
        if self.pagina != Pagina::Radio || !self.radio_presente {
            return None;
        }
        // Radio: riga dei comandi, poi la lista delle stazioni.
        let (cy, ch) = comandi(h);
        if (cy..cy + ch).contains(&y) {
            return Some(match x * 4 / w.max(1) {
                0 => Azione::Cerca { su: false },
                1 => Azione::Cerca { su: true },
                2 => Azione::Scansione,
                _ => {
                    self.banda = self.banda.seguente();
                    self.n_stazioni = 0;
                    Azione::Banda(self.banda)
                }
            });
        }
        let i = (y - (cy + ch + 8)) / RIGA;
        (y > cy + ch && (i as usize) < self.n_stazioni).then(|| Azione::Sintonizza(self.stazioni[i as usize].freq))
    }

    pub fn disegna<C: Canvas>(&self, c: &mut C, w: i32, h: i32) {
        c.fill(Rect { x: 0, y: 0, w, h }, Tok::T0);
        match self.pagina {
            Pagina::Posizione => self.pag_posizione(c, w, h),
            Pagina::Radio => self.pag_radio(c, w, h),
            Pagina::Bussola => self.pag_bussola(c, w, h),
            Pagina::Rete => self.pag_rete(c),
        }
        for (i, nome) in ["Posizione", "Radio", "Bussola", "Rete"].iter().enumerate() {
            let (x0, x1) = (w * i as i32 / 4, w * (i as i32 + 1) / 4);
            let attiva = i == self.pagina as usize;
            c.fill(Rect { x: x0 + 2, y: h - BARRA + 2, w: x1 - x0 - 4, h: BARRA - 4 }, if attiva { Tok::T3 } else { Tok::T1 });
            c.text(x0 + 12, h - BARRA + 20, nome, Tok::T0);
        }
    }

    fn pag_posizione<C: Canvas>(&self, c: &mut C, w: i32, h: i32) {
        c.text(16, 16, "Posizione", Tok::T3);
        let Some(p) = self.ultimo else {
            c.text(16, 16 + RIGA * 2, "In attesa dei satelliti...", Tok::T1);
            return;
        };
        let mut b = Buf::new();
        b.gradi(p.lat_e7, 'N', 'S', "");
        b.s("  ");
        b.gradi(p.lon_e7, 'E', 'W', "");
        c.text(16, 16 + RIGA * 2, b.str(), Tok::T1);
        let mut b = Buf::new();
        if let Some(q) = p.quota_cm {
            b.s("Quota ");
            b.n(q as i64 / 100);
            b.s(" m  ");
        }
        if let Some(v) = p.velocita_cms {
            b.s("Velocita ");
            b.n((v as i64 * 36 + 500) / 1000);
            b.s(" km/h  ");
        }
        if let Some(s) = p.sats {
            b.s("Satelliti ");
            b.n(s as i64);
        }
        c.text(16, 16 + RIGA * 3, b.str(), Tok::T1);
        // Traccia: i punti scalati nel riquadro, nord in alto, l'ultimo evidenziato.
        let area = Rect { x: 16, y: 16 + RIGA * 5, w: w - 32, h: h - BARRA - (16 + RIGA * 5) - 16 };
        c.fill(area, Tok::T1);
        let t = &self.traccia[..self.n_traccia];
        let (mut la0, mut la1, mut lo0, mut lo1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        for &(la, lo) in t {
            (la0, la1, lo0, lo1) = (la0.min(la), la1.max(la), lo0.min(lo), lo1.max(lo));
        }
        // Centrata nel riquadro, stessa scala sui due assi.
        let span = ((la1 - la0) as i64).max((lo1 - lo0) as i64).max(1);
        let lato = (area.w - 16).min(area.h - 16) as i64;
        let (mla, mlo) = ((la0 as i64 + la1 as i64) / 2, (lo0 as i64 + lo1 as i64) / 2);
        for (k, &(la, lo)) in t.iter().enumerate() {
            let x = area.x + area.w / 2 + ((lo as i64 - mlo) * lato / span) as i32;
            let y = area.y + area.h / 2 - ((la as i64 - mla) * lato / span) as i32;
            let (r, tok) = if k + 1 == t.len() { (6, Tok::T2) } else { (2, Tok::T0) };
            c.fill(Rect { x: x - r, y: y - r, w: 2 * r, h: 2 * r }, tok);
        }
    }

    fn pag_radio<C: Canvas>(&self, c: &mut C, w: i32, h: i32) {
        c.text(16, 16, "Radio", Tok::T3);
        if !self.radio_presente {
            c.text(16, 16 + RIGA * 2, "Ricevitore radio non collegato", Tok::T1);
            return;
        }
        let mut b = Buf::new();
        b.s(self.banda.nome());
        b.s("  ");
        b.freq(self.banda, self.freq);
        c.text(16, 16 + RIGA * 2, b.str(), Tok::T1);
        if self.nome_ok {
            c.text(16, 16 + RIGA * 3, core::str::from_utf8(&self.nome).unwrap_or(""), Tok::T3);
        }
        // Barra del segnale: 0-60 dBuV.
        let sw = (w - 32) * (self.rssi.min(60) as i32) / 60;
        c.fill(Rect { x: 16, y: 16 + RIGA * 4, w: w - 32, h: 8 }, Tok::T1);
        c.fill(Rect { x: 16, y: 16 + RIGA * 4, w: sw, h: 8 }, Tok::T2);
        let (cy, ch) = comandi(h);
        for (i, l) in ["<< Giu", "Su >>", "Scansione", "Banda"].iter().enumerate() {
            let x0 = w * i as i32 / 4;
            c.fill(Rect { x: x0 + 4, y: cy, w: w / 4 - 8, h: ch }, Tok::T1);
            c.text(x0 + 12, cy + ch / 2 - 4, l, Tok::T0);
        }
        for (i, s) in self.stazioni[..self.n_stazioni].iter().enumerate() {
            let y = cy + ch + 8 + i as i32 * RIGA;
            if y + RIGA > h - BARRA {
                break;
            }
            let mut b = Buf::new();
            b.freq(self.banda, s.freq);
            b.s("   segnale ");
            b.n(s.rssi as i64);
            c.text(16, y + 4, b.str(), if s.freq == self.freq { Tok::T3 } else { Tok::T1 });
        }
    }

    fn pag_rete<C: Canvas>(&self, c: &mut C) {
        c.text(16, 16, "Rete dati", Tok::T3);
        let r = &self.rete;
        c.text(16, 16 + RIGA * 2, ["Spenta", "Connessione...", "Attiva"][r.fase as usize], Tok::T1);
        let mut b = Buf::new();
        b.s("APN ");
        b.s(r.apn());
        c.text(16, 16 + RIGA * 3, b.str(), Tok::T1);
        for (k, (n, a)) in [("IP ", r.ip), ("DNS ", r.dns)].into_iter().enumerate() {
            if let Some(a) = a {
                let mut b = Buf::new();
                b.s(n);
                b.ip(a);
                c.text(16, 16 + RIGA * (4 + k as i32), b.str(), Tok::T1);
            }
        }
    }

    fn pag_bussola<C: Canvas>(&self, c: &mut C, w: i32, h: i32) {
        c.text(16, 16, "Bussola", Tok::T3);
        let Some(m) = self.mag else {
            c.text(16, 16 + RIGA * 2, "Sensore non collegato", Tok::T1);
            return;
        };
        let rotta = rotta(m);
        let mut b = Buf::new();
        b.n(rotta as i64);
        b.s(" gradi ");
        b.s(["N", "NE", "E", "SE", "S", "SO", "O", "NO"][((rotta as usize + 22) / 45) % 8]);
        c.text(16, 16 + RIGA * 2, b.str(), Tok::T1);
        // Quadrante: l'ago punta al nord, cioè a -rotta rispetto all'alto.
        let (cx, cy) = (w / 2, (16 + RIGA * 4 + h - BARRA) / 2);
        let r = (w.min(h - BARRA - 16 - RIGA * 4) / 2 - 16).max(16);
        c.fill(Rect { x: cx - r, y: cy - r, w: 2 * r, h: 2 * r }, Tok::T1);
        let a = (360 - rotta as i32) % 360;
        for k in 0..r / 4 {
            let d = k * 4;
            let (s, co) = sen_cos(a);
            let (x, y) = (cx + d * s / 1000, cy - d * co / 1000);
            c.fill(Rect { x: x - 3, y: y - 3, w: 6, h: 6 }, Tok::T2);
        }
        c.text(cx - 4, cy - r + 4, "N", Tok::T0);
        let mut b = Buf::new();
        b.s("Inclinazione ");
        b.n(self.acc[0] as i64);
        b.s(" ");
        b.n(self.acc[1] as i64);
        b.s(" mg");
        c.text(16, 16 + RIGA * 3, b.str(), Tok::T1);
        let mut b = Buf::new();
        b.s("Giroscopio ");
        for v in self.giro {
            b.n(v as i64 / 1000);
            b.s(" ");
        }
        b.s("gradi/s");
        c.text(16, h - BARRA - RIGA - 8, b.str(), Tok::T1);
    }
}

fn comandi(h: i32) -> (i32, i32) {
    let _ = h;
    (16 + RIGA * 5, 48)
}

/// Rotta magnetica in gradi (0 = nord, 90 = est) dal campo sul piano: telefono piatto.
/// Assi del sensore da tarare sulla scheda.
pub fn rotta(mag: [i32; 3]) -> u16 {
    ((atan2_d(-mag[1], mag[0]) + 360) % 360) as u16
}

/// atan2 in gradi interi, errore < 0,3°: atan(z) ≈ 45z + 15,64 z(1-z) per 0 ≤ z ≤ 1.
pub fn atan2_d(y: i32, x: i32) -> i32 {
    if x == 0 && y == 0 {
        return 0;
    }
    let (ax, ay) = (x.unsigned_abs() as i64, y.unsigned_abs() as i64);
    let z = ax.min(ay) * 1000 / ax.max(ay); // 0..1000
    let mut a = (45 * z * 10 + 1564 * z * (1000 - z) / 10_000) / 10_000; // gradi
    if ((45 * z * 10 + 1564 * z * (1000 - z) / 10_000) % 10_000) >= 5_000 {
        a += 1;
    }
    let mut a = a as i32;
    if ay > ax {
        a = 90 - a;
    }
    if x < 0 {
        a = 180 - a;
    }
    if y < 0 {
        a = -a;
    }
    a
}

/// Seno e coseno × 1000 di un angolo in gradi (tabella ogni 15°, interpolata).
pub fn sen_cos(gradi: i32) -> (i32, i32) {
    const T: [i32; 7] = [0, 259, 500, 707, 866, 966, 1000];
    let sen = |g: i32| -> i32 {
        let g = g.rem_euclid(360);
        let (s, g) = if g >= 180 { (-1, g - 180) } else { (1, g) };
        let g = if g > 90 { 180 - g } else { g };
        let (i, f) = ((g / 15) as usize, g % 15);
        let v = if i >= 6 { T[6] } else { T[i] + (T[i + 1] - T[i]) * f / 15 };
        s * v
    };
    (sen(gradi), sen(gradi + 90))
}

/// Testo a lunghezza fissa per numeri e coordinate, senza heap.
struct Buf {
    b: [u8; 64],
    n: usize,
}

impl Buf {
    fn new() -> Self {
        Buf { b: [0; 64], n: 0 }
    }
    fn s(&mut self, s: &str) {
        for &c in s.as_bytes() {
            if self.n < self.b.len() {
                self.b[self.n] = c;
                self.n += 1;
            }
        }
    }
    fn n(&mut self, v: i64) {
        if v < 0 {
            self.s("-");
        }
        let mut d = [0u8; 20];
        let mut k = 0;
        let mut u = v.unsigned_abs();
        loop {
            d[k] = b'0' + (u % 10) as u8;
            k += 1;
            u /= 10;
            if u == 0 {
                break;
            }
        }
        while k > 0 {
            k -= 1;
            self.s(core::str::from_utf8(&d[k..k + 1]).unwrap_or(""));
        }
    }
    /// Gradi decimali con 5 cifre: 45.45980 N.
    pub fn ip(&mut self, a: [u8; 4]) {
        for (i, v) in a.iter().enumerate() {
            if i > 0 {
                self.s(".");
            }
            self.n(*v as i64);
        }
    }
    fn gradi(&mut self, e7: i32, pos: char, neg: char, grado: &str) {
        let a = e7.unsigned_abs() as i64;
        self.n(a / 10_000_000);
        self.s(".");
        let f = (a % 10_000_000) / 100;
        for p in [10_000, 1_000, 100, 10, 1] {
            self.n(f / p % 10);
        }
        self.s(grado);
        self.s(" ");
        let mut t = [0u8; 4];
        self.s((if e7 < 0 { neg } else { pos }).encode_utf8(&mut t));
    }
    fn freq(&mut self, banda: Banda, f: u16) {
        match banda {
            Banda::Fm => {
                self.n(f as i64 / 100);
                self.s(".");
                self.n(f as i64 / 10 % 10);
                self.s(" MHz");
            }
            _ => {
                self.n(f as i64);
                self.s(" kHz");
            }
        }
    }
    fn str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}
