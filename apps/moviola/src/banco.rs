//! Il banco: dove stanno le tessere, i colori, e i comandi che hanno in comune. Le misure sono quelle della prova approvata
//! (`design/banco/moviola-prova.html`).
use crate::{aspetto::Che, comandi::tasto_di};
use alloc::{vec, vec::Vec};
use desk::{
    geom::{rgb, Color, Rect},
    icons::{draw_sym, Icons, Sym},
    paint::Painter,
    text::{Face, Weight},
};
use haiku_moviola::{film::Id, taglio::Lato};

pub const GIUNTO: Color = rgb(0x0A0A0A);
pub const FONDO: Color = rgb(0x141414);
pub const CARTA: Color = rgb(0x1D1D1D);
pub const VIVA: Color = rgb(0x2B2B2B);
pub const ALZATA: Color = rgb(0x3A3A3A);
pub const SCELTA: Color = rgb(0x4A4A4A);
pub const LINEA: Color = rgb(0x313131);
pub const FORTE: Color = rgb(0x6C6C6C);
pub const INK: Color = rgb(0xEBEBEB);
pub const INK2: Color = rgb(0xABABAB);
pub const INK3: Color = rgb(0x909090);
pub const SPENTO: Color = rgb(0x5A5A5A);
pub const ACCENTO: Color = rgb(0x33C8F5);
pub const SU_ACCENTO: Color = rgb(0x06222C);

/// I colori di pezzi, tracce e segni, nell'ordine di `haiku_moviola::film::COLORI`.
pub fn colore(nome: &str) -> Color {
    rgb(match nome {
        "salvia" => 0x72B093,
        "sabbia" => 0xCBA35C,
        "glicine" => 0xA592D2,
        "ardesia" => 0x929BA6,
        _ => 0x6F9FC8,
    })
}

/// Le tessere.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Quale {
    Titolo,
    Materiale,
    Visore,
    Aspetto,
    Verbi,
    Tempo,
    Misure,
    Stato,
    /// Menu e avvisi, sopra tutto.
    Sopra,
}
pub const TUTTE: u32 = u32::MAX;

/// Che cosa c'è in un punto della finestra.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cosa {
    Niente,
    /// Un comando della tabella, col suo numero.
    Cmd(&'static str, i64),
    Pezzo(Id),
    /// Il bordo di un pezzo; vero = il taglio intero, con chi sta dall'altra parte.
    Bordo(Id, Lato, bool),
    Passa(Id),
    Righello,
    /// Una riga della linea del tempo dove non c'è niente.
    Riga(Id),
    Zoom,
    Giunto(usize),
    Ripresa(Id),
    Visore,
    /// La corsa e il numero di un valore, e la casella dove lo si sta scrivendo.
    Corsa(Che),
    Numero(Che),
    Campo,
}

/// Quanto prende una tessera: una parte di ciò che resta, o tanti punti.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lungo {
    Parte(f32),
    Punti(i32),
}
use Lungo::*;

#[derive(Clone, PartialEq, Debug)]
pub enum Nodo {
    Foglio(Quale),
    /// Affiancate, o una sull'altra.
    Riga(Vec<(Lungo, Nodo)>),
    Pila(Vec<(Lungo, Nodo)>),
}
use Nodo::*;

/// Un bordo che si trascina: dove sta, il ramo dell'albero, il posto prima di lui, se divide due affiancate, quanto è ogni parte.
#[derive(Clone, Debug)]
pub struct Giunto {
    pub r: Rect,
    ramo: Vec<usize>,
    i: usize,
    pub affiancate: bool,
    misure: [i32; 2],
}

/// Il banco di partenza di una modalità.
pub fn di_serie(modo: usize) -> Nodo {
    let f = |l, q| (l, Foglio(q));
    match modo {
        0 => Pila(vec![(Parte(1.0), Riga(vec![f(Parte(0.5), Quale::Materiale), f(Parte(1.0), Quale::Visore)])), f(Punti(58), Quale::Verbi), f(Punti(316), Quale::Tempo)]),
        1 => Pila(vec![(Parte(1.0), Riga(vec![f(Punti(236), Quale::Materiale), f(Parte(1.0), Quale::Visore), f(Punti(280), Quale::Aspetto)])), f(Punti(340), Quale::Tempo)]),
        _ => Pila(vec![
            (Parte(1.1), Riga(vec![f(Parte(0.62), Quale::Aspetto), f(Parte(1.0), Quale::Visore)])),
            (Parte(1.0), Riga(vec![f(Parte(0.42), Quale::Materiale), f(Parte(1.3), Quale::Tempo), f(Punti(84), Quale::Misure)])),
        ]),
    }
}

/// Stende l'albero in `r`: le tessere e i giunti fra loro, larghi `g`.
pub fn stendi(n: &Nodo, r: Rect, g: i32, ramo: &mut Vec<usize>, posti: &mut Vec<(Quale, Rect)>, giunti: &mut Vec<Giunto>) {
    let (v, affiancate) = match n {
        Foglio(q) => return posti.push((*q, r)),
        Riga(v) => (v, true),
        Pila(v) => (v, false),
    };
    let tutto = if affiancate { r.w } else { r.h } - g * (v.len() as i32 - 1);
    let fissi: i32 = v.iter().map(|x| if let Punti(n) = x.0 { n } else { 0 }).sum();
    let parti: f32 = v.iter().map(|x| if let Parte(n) = x.0 { n } else { 0.0 }).sum();
    // Se non ci stanno, i posti a punti cedono in proporzione.
    let cede = if fissi > tutto * 3 / 4 { tutto as f32 * 0.75 / fissi as f32 } else { 1.0 };
    let resto = tutto - (fissi as f32 * cede) as i32;
    let quanto = |l: Lungo| match l { Punti(n) => (n as f32 * cede) as i32, Parte(k) => (resto as f32 * k / parti) as i32 };
    let mut x = if affiancate { r.x } else { r.y };
    let fine = if affiancate { r.r() } else { r.b() };
    for (i, (l, q)) in v.iter().enumerate() {
        let l = if i + 1 == v.len() { fine - x } else { quanto(*l) };
        let s = if affiancate { Rect::new(x, r.y, l, r.h) } else { Rect::new(r.x, x, r.w, l) };
        ramo.push(i);
        stendi(q, s, g, ramo, posti, giunti);
        ramo.pop();
        x += l + g;
        if i + 1 < v.len() {
            let (a, largo) = (x - g / 2 - 4, 8);
            let r = if affiancate { Rect::new(a, r.y, largo, r.h) } else { Rect::new(r.x, a, r.w, largo) };
            giunti.push(Giunto { r, ramo: ramo.clone(), i, affiancate, misure: [l, quanto(v[i + 1].0)] });
        }
    }
}

impl Giunto {
    /// Sposta il giunto di `d` punti da dov'era quando lo si è preso.
    pub fn sposta(&self, n: &mut Nodo, d: i32) {
        let mut n = n;
        for &i in &self.ramo {
            let (Riga(v) | Pila(v)) = n else { return };
            n = &mut v[i].1;
        }
        let (Riga(v) | Pila(v)) = n else { return };
        let [a, b] = self.misure;
        let d = d.clamp(90 - a, (b - 90).max(90 - a));
        // Fra due che si dividono lo spazio la somma delle parti resta quella.
        if let (Parte(p), Parte(q)) = (v[self.i].0, v[self.i + 1].0) {
            let k = (p + q) / (a + b) as f32;
            (v[self.i].0, v[self.i + 1].0) = (Parte(k * (a + d) as f32), Parte(k * (b - d) as f32));
            return;
        }
        for (i, l) in [(self.i, a + d), (self.i + 1, b - d)] {
            if let Punti(n) = &mut v[i].0 {
                *n = l;
            }
        }
    }
}

/// Con che si disegna una tessera, e che cosa ci si può toccare.
pub struct Penna<'a> {
    pub p: Painter<'a>,
    pub ic: &'a mut Icons,
    pub quale: Quale,
    /// In pixel, le ultime stanno sopra.
    pub zone: Vec<(Quale, Rect, Cosa)>,
    /// Su una tastiera del Mac i tasti si scrivono coi suoi segni.
    pub mac: bool,
}

impl Penna<'_> {
    pub fn zona(&mut self, r: Rect, c: Cosa) {
        let d = self.p.dev(r).intersect(&self.p.clip_dev());
        if !d.is_empty() {
            self.zone.push((self.quale, d, c));
        }
    }
    /// Una riga di testo in mezzo all'altezza di `r`, accorciata se non ci sta. Torna dove finisce.
    pub fn testo(&mut self, r: Rect, fs: i32, s: &str, c: Color, forte: bool) -> i32 {
        r.x + self.p.fit_raw(r.x, r.y + (r.h - fs * 5 / 4) / 2, fs, s, c, r.w, Face::Ui, if forte { Weight::Bold } else { Weight::Regular })
    }
    pub fn destra(&mut self, r: Rect, fs: i32, s: &str, c: Color) -> i32 {
        let w = self.p.width_raw(fs, s, Face::Ui, Weight::Regular).min(r.w);
        self.testo(Rect::new(r.r() - w, r.y, w + 1, r.h), fs, s, c, false);
        r.r() - w
    }
    pub fn centro(&mut self, r: Rect, fs: i32, s: &str, c: Color, forte: bool) {
        let w = self.p.width_raw(fs, s, Face::Ui, if forte { Weight::Bold } else { Weight::Regular }).min(r.w);
        self.testo(Rect::new(r.x + (r.w - w) / 2, r.y, w + 1, r.h), fs, s, c, forte);
    }
    pub fn cifre(&mut self, r: Rect, fs: i32, s: &str, c: Color) -> i32 {
        r.x + self.p.text_raw(r.x, r.y + (r.h - fs * 5 / 4) / 2, fs, s, c, Face::Mono, Weight::Regular)
    }
    pub fn segno(&mut self, r: Rect, lato: i32, s: Sym, c: Color) {
        draw_sym(&mut self.p, self.ic, s, r.centered(lato, lato), c);
    }
    /// Un tasto col solo segno. Spento non si tocca.
    pub fn tasto(&mut self, r: Rect, s: Sym, c: Cosa, acceso: bool, vivo: bool) {
        let sopra = if vivo { self.p.tocco(r) } else { 0 };
        if acceso || sopra > 0 {
            self.p.rrect(r, 7, if acceso { ALZATA } else { VIVA });
        }
        self.segno(r, 16, s, if !vivo { SPENTO } else if acceso || sopra > 0 { INK } else { INK2 });
        if vivo {
            self.zona(r, c);
        }
    }
    /// Un tasto con una parola.
    pub fn bottone(&mut self, r: Rect, s: &str, c: Cosa, pieno: bool) {
        let sopra = self.p.tocco(r) > 0;
        self.p.rrect(r, r.h / 2, if pieno { ACCENTO } else if sopra { ALZATA } else { VIVA });
        self.centro(r, 12, s, if pieno { SU_ACCENTO } else { INK }, pieno);
        self.zona(r, c);
    }
    /// Un gruppo di scelte, una accesa. Torna dove finisce.
    pub fn segmenti(&mut self, r: Rect, voci: &[(Option<Sym>, &str, Cosa)], su: usize, (fondo, scelto): (Color, Color)) -> i32 {
        let w: Vec<i32> = voci.iter().map(|v| match v.0 {
            // `r.w` = 0: ognuna quanto serve.
            _ if r.w > 0 => r.w / voci.len() as i32,
            Some(_) => 30,
            None => self.p.width_raw(12, v.1, Face::Ui, Weight::Bold) + 24,
        }).collect();
        let tutto = Rect::new(r.x, r.y, w.iter().sum(), r.h);
        self.p.rrect(tutto, 7, fondo);
        let mut x = r.x;
        for (i, (v, w)) in voci.iter().zip(w).enumerate() {
            let q = Rect::new(x, r.y, w, r.h);
            x += w;
            if i == su {
                self.p.rrect(q.inset(if fondo == VIVA { 0 } else { 2 }), 6, scelto);
            }
            let c = if i == su || self.p.tocco(q) > 0 { INK } else { INK2 };
            match v.0 {
                Some(s) if v.1.is_empty() || r.w == 0 => self.segno(q, 15, s, c),
                Some(s) => {
                    let l = 22 + self.p.width_raw(12, v.1, Face::Ui, Weight::Regular);
                    let a = q.x + (q.w - l) / 2;
                    self.segno(Rect::new(a, q.y, 15, q.h), 14, s, c);
                    self.testo(Rect::new(a + 22, q.y, q.r() - a - 22, q.h), 12, v.1, c, i == su);
                }
                None => self.centro(q, 12, v.1, c, i == su),
            }
            self.zona(q, v.2);
        }
        tutto.r()
    }
    /// Una parola con la freccina di chi apre un menu, larga quanto serve; con `destra` finisce a `r.r()`.
    pub fn tendina(&mut self, r: Rect, prima: &str, s: &str, c: Cosa) -> Rect {
        let l1 = if prima.is_empty() { 0 } else { self.p.width_raw(12, prima, Face::Ui, Weight::Regular) + 4 };
        let l = l1 + self.p.width_raw(12, s, Face::Ui, Weight::Bold) + 34;
        let q = Rect::new(r.r() - l, r.y, l, r.h);
        let sopra = self.p.tocco(q) > 0;
        self.p.rrect(q, 7, if sopra { ALZATA } else { VIVA });
        self.testo(Rect::new(q.x + 10, q.y, l1, q.h), 12, prima, INK2, false);
        self.testo(Rect::new(q.x + 10 + l1, q.y, q.w, q.h), 12, s, INK, true);
        self.segno(Rect::new(q.r() - 20, q.y, 12, q.h), 10, Sym::ChevronDown, INK2);
        self.zona(q, c);
        q
    }
    /// Una corsa da 0 a 1; `da` è dove comincia il pieno.
    pub fn corsa(&mut self, r: Rect, v: f32, da: f32) {
        let (y, x) = (r.cy() - 1, |v: f32| r.x + (r.w as f32 * v.clamp(0.0, 1.0)) as i32);
        self.p.rrect(Rect::new(r.x, y, r.w, 3), 1, GIUNTO);
        self.p.stroke(Rect::new(r.x, y, r.w, 3), 1, 1, LINEA);
        let (a, b) = (x(da.min(v)), x(da.max(v)));
        self.p.fill(Rect::new(a, y, b - a, 3), rgb(0x8A8A8A));
        self.p.circle(x(v), r.cy(), 6, rgb(0xDADADA));
    }
    /// Come si scrive il tasto di un comando.
    pub fn scritto(&self, cmd: &str) -> alloc::string::String {
        let t = tasto_di(cmd);
        if self.mac { t.replace("Maiusc+", "⇧").replace("Ctrl+", "⌘").replace("Alt+", "⌥").replace("Canc", "⌫") } else { t.into() }
    }
}
