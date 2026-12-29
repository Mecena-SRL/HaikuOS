//! L'Aspetto: i valori di ciò che è scelto. Una tabella sola dice nome, corsa e partenza di ognuno; la usano l'Aspetto, la riga
//! dei verbi di Semplice e chi scrive un numero.
use crate::{banco::*, linea::ora, visore::dato, Moviola};
use alloc::{
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec::Vec,
};
use desk::{
    banco::{decibel, in_db, posto},
    geom::Rect,
    icons::Sym,
};
use haiku_moviola::{
    film::{Film, Id, Pezzo, Ripresa, Serie, Traccia, FUSIONI},
    taglio::{Lato, Modo},
    tempo::{Tempo, SECONDO},
    valori::{Mappa, Par},
};

/// Un valore che si può cambiare, o una casella dove si scrive.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Che {
    Par(Par),
    /// Larghezza e altezza insieme.
    Scala,
    /// Quanto ci mettono un'immagine ad apparire e a sparire, un suono a entrare e a uscire.
    Appare,
    Sparisce,
    Entra,
    Esce,
    Velocita,
    Durata,
    /// Di un titolo: quanto è grande, quanto sta giù.
    Corpo,
    Giu,
    Testo,
    Nome,
    /// Il nome del film, e l'istante dove andare.
    Film,
    Qui,
}

impl Che {
    /// Nome, da dove a dove va la corsa, da dove parte.
    fn voce(self) -> (&'static str, f64, f64, f64) {
        match self {
            Che::Par(Par::X) => ("X", -960.0, 960.0, 0.0),
            Che::Par(Par::Y) => ("Y", -540.0, 540.0, 0.0),
            Che::Par(Par::Giro) => ("Rotazione", -180.0, 180.0, 0.0),
            Che::Par(Par::Opacita) => ("Opacità", 0.0, 100.0, 100.0),
            Che::Par(Par::Volume) => ("Volume", -60.0, 6.0, 0.0),
            Che::Par(Par::Pan) => ("Equilibrio", -100.0, 100.0, 0.0),
            Che::Par(Par::Sinistra) => ("Sinistra", 0.0, 100.0, 0.0),
            Che::Par(Par::Destra) => ("Destra", 0.0, 100.0, 0.0),
            Che::Par(Par::Alto) => ("Alto", 0.0, 100.0, 0.0),
            Che::Par(Par::Basso) => ("Basso", 0.0, 100.0, 0.0),
            Che::Par(_) => ("", 0.0, 1.0, 0.0),
            Che::Scala => ("Scala", 0.0, 200.0, 100.0),
            Che::Appare => ("Appare piano", 0.0, 4.0, 0.0),
            Che::Sparisce => ("Sparisce piano", 0.0, 4.0, 0.0),
            Che::Entra => ("Entra piano", 0.0, 4.0, 0.0),
            Che::Esce => ("Esce piano", 0.0, 4.0, 0.0),
            Che::Velocita => ("Velocità", 10.0, 1000.0, 100.0),
            Che::Durata => ("Durata", 0.0, 60.0, 0.0),
            Che::Corpo => ("Grandezza", 2.0, 30.0, 10.0),
            Che::Giu => ("Posto", -50.0, 50.0, 0.0),
            Che::Testo => ("Testo", 0.0, 0.0, 0.0),
            Che::Nome => ("Nome", 0.0, 0.0, 0.0),
            Che::Film => ("Nome del film", 0.0, 0.0, 0.0),
            Che::Qui => ("Vai a", 0.0, 0.0, 0.0),
        }
    }
    fn a_parole(self) -> bool {
        matches!(self, Che::Testo | Che::Nome | Che::Film | Che::Qui)
    }
    fn a_tempo(self) -> bool {
        matches!(self, Che::Appare | Che::Sparisce | Che::Entra | Che::Esce | Che::Durata)
    }
    /// Oltre la corsa si può andare scrivendo il numero, ma non oltre questo.
    fn dentro(self, v: f64) -> f64 {
        let (a, b) = match self {
            Che::Scala => (1.0, 2000.0),
            Che::Par(Par::X | Par::Y) => (-20000.0, 20000.0),
            Che::Par(Par::Giro) => (-3600.0, 3600.0),
            Che::Par(Par::Volume) => (-96.0, 24.0),
            Che::Velocita => (5.0, 2000.0),
            Che::Corpo => (1.0, 100.0),
            _ if self.a_tempo() => (0.0, 1e6),
            _ => (self.voce().1, self.voce().2),
        };
        v.clamp(a, b)
    }
    /// Dove sta un valore sulla corsa, da 0 a 1, e il contrario.
    fn sulla_corsa(self, v: f64) -> f64 {
        let (_, a, b, _) = self.voce();
        match self {
            Che::Par(Par::Volume) => posto(v as f32) as f64,
            Che::Velocita => libm::log10(v / a) / libm::log10(b / a),
            _ if self.a_tempo() => libm::sqrt((v / b).max(0.0)),
            _ => (v - a) / (b - a),
        }
    }
    fn dalla_corsa(self, u: f64) -> f64 {
        let (_, a, b, zero) = self.voce();
        let v = match self {
            Che::Par(Par::Volume) => if u < 0.03 { -96.0 } else { decibel(u as f32) as f64 },
            Che::Velocita => a * libm::pow(b / a, u),
            _ if self.a_tempo() => u * u * b,
            _ => a + (b - a) * u,
        };
        // Vicino a dove parte ci si ferma: tornare a com'era è facile.
        if (u - self.sulla_corsa(zero)).abs() < 0.03 && zero != a { zero } else { v }
    }
    /// Di quanto cambia tirando il numero di un punto.
    fn per_punto(self) -> f64 {
        match self {
            Che::Par(Par::Volume) => 0.1,
            Che::Corpo => 0.1,
            _ if self.a_tempo() => 0.04,
            _ => 1.0,
        }
    }
}

pub(crate) fn tondo(v: f64, cifre: u32) -> String {
    let k = [1.0, 10.0, 100.0, 1000.0][cifre as usize];
    let n = libm::round(v * k) / k;
    let s = if n == libm::round(n) { (n as i64).to_string() } else { format!("{n:.*}", cifre as usize) };
    s.replace('.', ",").replace('-', "−")
}

/// Le righe di un gruppo.
type Gruppo = (&'static str, &'static [Che]);
const IMMAGINE: &[Gruppo] = &[
    ("Inquadratura", &[Che::Par(Par::X), Che::Scala, Che::Par(Par::Giro)]),
    ("Ritaglio", &[Che::Par(Par::Sinistra), Che::Par(Par::Destra), Che::Par(Par::Alto), Che::Par(Par::Basso)]),
    ("Trasparenza", &[Che::Par(Par::Opacita), Che::Appare, Che::Sparisce]),
    ("Tempo", &[Che::Velocita, Che::Durata]),
];
const SUONO: &[Gruppo] = &[("Volume", &[Che::Par(Par::Volume), Che::Par(Par::Pan)]), ("Entrata e uscita", &[Che::Entra, Che::Esce])];
const TESTO: &[Gruppo] = &[("Testo", &[Che::Testo, Che::Corpo, Che::Giu])];

/// Tiene la stessa parte di ripresa e cambia quanto ci mette a passare: il pezzo si allunga o si accorcia. Con `gira` la
/// rovescia, e basta.
pub fn velocita(film: &mut Film, ids: &[Id], per: i64, su: i64, gira: bool, modo: Option<Modo>) {
    let mut fatti = BTreeSet::new();
    let mut v: Vec<(Tempo, Id)> = ids.iter().filter_map(|i| film.get::<Pezzo>(*i).map(|p| (p.a, *i))).collect();
    // Dall'ultimo: ciò che si sposta dopo non tocca chi manca ancora.
    v.sort_by_key(|x| core::cmp::Reverse(x.0));
    for &(_, id) in &v {
        if fatti.contains(&id) {
            continue;
        }
        let lega = film.get::<Pezzo>(id).map_or(0, |p| p.lega);
        let suoi: Vec<Id> = v.iter().map(|x| x.1).filter(|i| *i == id || (lega != 0 && film.get::<Pezzo>(*i).is_some_and(|p| p.lega == lega))).collect();
        fatti.extend(suoi.iter().copied());
        let mut di = 0;
        for &i in &suoi {
            let Some(p) = film.get::<Pezzo>(i) else { continue };
            let fps = film.get::<Traccia>(p.traccia).and_then(|t| film.get::<Serie>(t.serie)).map(|s| s.fps).unwrap_or_default();
            // Un'immagine ferma e ciò che Moviola disegna da sé non hanno una velocità.
            if p.fonte == 0 || film.get::<Ripresa>(p.fonte).is_some_and(|r| r.lunga == 0) {
                continue;
            }
            let mut p = p.clone();
            if gira {
                let c = 2 * p.da + p.lungo;
                let v = if p.velocita.0.len() > 1 { p.velocita.0.clone() } else { Mappa::costante(1, 1).0 };
                p.velocita = Mappa(v.iter().rev().map(|(x, y)| (c - x, *y)).collect());
            } else {
                let (m0, m1) = (p.quando(p.a), p.quando(p.fine()));
                if m0 == m1 {
                    continue;
                }
                let (avanti, k) = (m1 > m0, |m: Tempo, a: i64, b: i64| (m as i128 * a as i128 / b.max(1) as i128) as Tempo);
                let lungo = fps.posa(k((m1 - m0).abs(), su, per)).max(fps.fot());
                let da = if avanti { k(m0, su, per) } else { -k(m0, su, per) };
                p.velocita = if avanti && per == su { Mappa::default() } else { Mappa::costante(if avanti { per } else { -per }, su) };
                // I punti dei valori restano sulla stessa immagine.
                let valori: Vec<_> = p.valori.iter().cloned().collect();
                for (q, mut v) in valori {
                    v.punti.iter_mut().for_each(|x| x.t = da + k(x.t - p.da, lungo, p.lungo));
                    p.valori.metti(q, v);
                }
                (di, p.da) = (lungo - p.lungo, da);
            }
            *film.cambia::<Pezzo>(i).unwrap() = p;
        }
        if di != 0 {
            let bordi: Vec<_> = suoi.iter().map(|i| (*i, Lato::Coda)).collect();
            film.tira(&bordi, di, modo.unwrap_or(Modo { spinge: false, unito: false }));
        }
    }
}

impl Moviola {
    /// Su chi vale ciò che si cambia: i pezzi scelti, coi legati.
    pub(crate) fn scelti_ora(&self) -> Vec<Id> {
        self.film.insieme(&self.bersagli())
    }
    /// Quanto vale adesso per un pezzo; `None` se non è cosa sua.
    pub(crate) fn vale(&self, che: Che, id: Id) -> Option<f64> {
        let p = self.film.get::<Pezzo>(id)?;
        let suono = self.film.get::<Traccia>(p.traccia)?.specie == "a";
        let d = p.dentro(self.v.t.clamp(p.a, (p.fine() - 1).max(p.a)));
        let s = |t: Tempo| t as f64 / SECONDO as f64;
        let titolo = p.genera == "titolo";
        let num = |n: &str, z: f64| dato(&p.dati, n).and_then(|v| v.parse().ok()).unwrap_or(z) * 100.0;
        Some(match che {
            Che::Par(k @ (Par::Volume | Par::Pan)) if suono => p.valori.a(k, d) as f64 * if k == Par::Pan { 100.0 } else { 1.0 },
            Che::Entra if suono => s(p.entra),
            Che::Esce if suono => s(p.esce),
            Che::Appare if !suono => s(p.entra),
            Che::Sparisce if !suono => s(p.esce),
            Che::Par(Par::Volume | Par::Pan) | Che::Entra | Che::Esce | Che::Appare | Che::Sparisce => return None,
            Che::Durata if !suono || self.scelti_ora().len() == 1 => s(p.lungo),
            Che::Velocita if p.fonte != 0 && self.film.get::<Ripresa>(p.fonte).is_none_or(|r| r.lunga > 0) => {
                (p.quando(p.fine()) - p.quando(p.a)).abs() as f64 / p.lungo.max(1) as f64 * 100.0
            }
            Che::Corpo if titolo => num("corpo", 0.1),
            Che::Giu if titolo => num("y", 0.0),
            Che::Par(k) if !suono => p.valori.a(k, d) as f64 * match k { Par::X | Par::Y => self.formato().alta as f64, Par::Giro => 1.0, _ => 100.0 },
            Che::Scala if !suono => p.valori.a(Par::ScalaX, d) as f64 * 100.0,
            _ => return None,
        })
    }
    /// Lo cambia a tutti quelli che ce l'hanno: `v`, o quanto aveva più `v`.
    pub(crate) fn scrivi(&mut self, che: Che, v: f64, piu: bool) {
        let modo = self.v.spinge.then_some(self.modo_taglio());
        let ids: Vec<(Id, f64)> = self.scelti_ora().into_iter().filter_map(|i| self.vale(che, i).map(|x| (i, x))).collect();
        if let (Che::Velocita, Some(&(_, x))) = (che, ids.first()) {
            let n = che.dentro(if piu { x + v } else { v });
            let ids: Vec<Id> = ids.iter().map(|x| x.0).collect();
            return velocita(&mut self.film, &ids, libm::round(n) as i64, 100, false, modo);
        }
        let (alta, fps, t) = (self.formato().alta.max(1) as f64, self.formato().fps, self.v.t);
        for (id, x) in ids {
            let v = che.dentro(if piu { x + v } else { v });
            let Some(p) = self.film.get::<Pezzo>(id) else { continue };
            let tempo = fps.posa((v * SECONDO as f64) as Tempo);
            if che == Che::Durata {
                let di = tempo.max(fps.fot()) - p.lungo;
                let bordi = self.film.bordi(id, Lato::Coda, true, false);
                self.film.tira(&bordi, di, self.modo_taglio());
                continue;
            }
            let d = p.dentro(t.clamp(p.a, (p.fine() - 1).max(p.a)));
            let p = self.film.cambia::<Pezzo>(id).unwrap();
            let mut par = |k: Par, v: f64| {
                let mut x = p.valori.di(k).cloned().unwrap_or_default();
                if x.punti.is_empty() { x.fisso = v as f32 } else { x.punta(d, v as f32) }
                p.valori.metti(k, x);
            };
            match che {
                Che::Par(k) => par(k, v / match k { Par::X | Par::Y => alta, Par::Giro | Par::Volume => 1.0, _ => 100.0 }),
                Che::Scala => (par(Par::ScalaX, v / 100.0), par(Par::ScalaY, v / 100.0)).0,
                Che::Entra | Che::Appare => p.entra = tempo.min(p.lungo),
                Che::Esce | Che::Sparisce => p.esce = tempo.min(p.lungo),
                Che::Corpo | Che::Giu => {
                    let n = if che == Che::Corpo { "corpo" } else { "y" };
                    let mut r: Vec<String> = p.dati.lines().filter(|r| r.split('=').next() != Some(n)).map(Into::into).collect();
                    r.push(format!("{n}={:.3}", v / 100.0));
                    p.dati = r.join("\n");
                }
                _ => {}
            }
        }
    }
    fn scritto(&self, che: Che, v: f64) -> String {
        match che {
            Che::Par(Par::Volume) => in_db(v as f32),
            Che::Par(Par::Pan) if v == 0.0 => "Centro".into(),
            Che::Par(Par::Pan) => format!("{} {}", tondo(v.abs(), 0), if v < 0.0 { "S" } else { "D" }),
            Che::Par(Par::Giro) => format!("{}°", tondo(v, 1)),
            Che::Par(Par::X | Par::Y) => tondo(v, 0),
            Che::Corpo => format!("{}%", tondo(v, 1)),
            _ if che.a_tempo() => ora((v * SECONDO as f64) as Tempo, Some((self.fot(), 0))),
            _ => format!("{}%", tondo(v, 0)),
        }
    }

    /// Mentre la mano tira la corsa o il numero.
    pub(crate) fn corsa_a(&mut self, che: Che, u: f64) {
        self.scrivi(che, che.dalla_corsa(u.clamp(0.0, 1.0)), false);
    }
    pub(crate) fn numero_di(&mut self, che: Che, punti: f64) {
        self.scrivi(che, punti * che.per_punto(), true);
    }
    pub(crate) fn nome_del(&self, che: Che) -> &'static str {
        match che {
            Che::Par(Par::X | Par::Y) => "Posizione",
            _ => che.voce().0,
        }
    }
    /// Che cosa c'è nella casella quando la si apre.
    pub(crate) fn da_scrivere(&self, che: Che) -> String {
        let ids = self.scelti_ora();
        let p = ids.first().and_then(|i| self.film.get::<Pezzo>(*i));
        match che {
            Che::Testo => ids.iter().filter_map(|i| self.film.get::<Pezzo>(*i)).find(|p| p.genera == "titolo").map_or(String::new(), |p| p.testo.clone()),
            Che::Nome => p.map_or(String::new(), |_| self.detto(ids[0])),
            Che::Film => self.film.titolo().nome,
            Che::Qui => String::new(),
            _ => ids.iter().find_map(|i| self.vale(che, *i)).map_or(String::new(), |v| self.scritto(che, v)),
        }
    }
    /// Una casella finita di scrivere.
    pub(crate) fn scritta(&mut self, che: Che, s: &str) {
        match che {
            Che::Testo => {
                for i in self.scelti_ora() {
                    if self.film.get::<Pezzo>(i).is_some_and(|p| p.genera == "titolo") {
                        self.film.cambia::<Pezzo>(i).unwrap().testo = s.into();
                    }
                }
            }
            Che::Nome => {
                for i in self.scelti_ora() {
                    self.film.cambia::<Pezzo>(i).unwrap().nome = s.trim().into();
                }
            }
            Che::Film => self.film.cambia::<haiku_moviola::film::Titolo>(haiku_moviola::film::TITOLO).unwrap().nome = s.trim().into(),
            Che::Qui => {
                if let Some(t) = self.leggi_tempo(s, self.v.t) {
                    self.vai(t);
                }
                return;
            }
            _ if che.a_tempo() => {
                let Some(t) = self.leggi_tempo(s, 0) else { return };
                self.scrivi(che, t as f64 / SECONDO as f64, false);
            }
            _ => {
                let n: String = s.replace(['−', '–'], "-").replace(',', ".").chars().filter(|c| c.is_ascii_digit() || matches!(c, '-' | '.')).collect();
                let Ok(v) = n.parse::<f64>() else { return };
                self.scrivi(che, if che == Che::Par(Par::Pan) && s.to_uppercase().contains('S') { -v.abs() } else { v }, false);
            }
        }
        self.segna(self.nome_del(che));
    }

    /// Una riga: nome, corsa, numero.
    pub(crate) fn riga_valore(&self, d: &mut Penna, r: Rect, che: Che, ids: &[Id]) {
        let v: Vec<f64> = ids.iter().filter_map(|i| self.vale(che, *i)).collect();
        let Some(&x) = v.first() else { return };
        let (nome, a, _, zero) = che.voce();
        if che == Che::Par(Par::X) {
            d.testo(Rect::new(r.x + 14, r.y, 100, r.h), 12, "Posizione", INK2, false);
            for (i, k) in [che, Che::Par(Par::Y)].into_iter().enumerate() {
                let q = Rect::new(r.x + 116 + 78 * i as i32, r.y + 1, 72, r.h - 2);
                self.casella(d, q, k, ids, k.voce().0);
            }
            return;
        }
        d.testo(Rect::new(r.x + 14, r.y, 100, r.h), 12, nome, INK2, false);
        if che == Che::Durata {
            return self.casella(d, Rect::new(r.x + 116, r.y + 1, 76, r.h - 2), che, ids, "");
        }
        let q = Rect::new(r.x + 116, r.y, r.w - 210, r.h);
        // Ciò che va da niente a tanto si riempie da sinistra, ciò che va di qua e di là dal mezzo.
        let da = if a < 0.0 || che == Che::Velocita { che.sulla_corsa(zero) } else { 0.0 };
        d.corsa(q, che.sulla_corsa(x) as f32, da as f32);
        d.zona(q.inset_xy(-7, 0), Cosa::Corsa(che));
        let q = Rect::new(r.r() - 86, r.y, 64, r.h);
        if !self.nel_campo(d, q.inset_xy(0, 2), che) {
            let uguali = v.iter().all(|y| (y - x).abs() < 1e-6);
            let fermo = (x - zero).abs() < 1e-6;
            d.destra(Rect::new(q.x, q.y, q.w - 6, q.h), 12, &if uguali { self.scritto(che, x) } else { "—".into() }, if fermo { INK2 } else { INK });
            d.zona(q, Cosa::Numero(che));
        }
    }
    /// Una casella con un numero dentro.
    fn casella(&self, d: &mut Penna, r: Rect, che: Che, ids: &[Id], segno: &str) {
        d.p.rrect(r, 5, FONDO);
        if self.nel_campo(d, r, che) {
            return;
        }
        let v: Vec<f64> = ids.iter().filter_map(|i| self.vale(che, *i)).collect();
        let Some(&x) = v.first() else { return };
        let s = if v.iter().all(|y| (y - x).abs() < 1e-6) { self.scritto(che, x) } else { "—".into() };
        if segno.is_empty() {
            d.centro(r, 12, &s, INK2, false);
        } else {
            d.testo(Rect::new(r.x + 8, r.y, 20, r.h), 11, segno, INK3, false);
            d.destra(Rect::new(r.x, r.y, r.w - 8, r.h), 12, &s, if x == 0.0 { INK2 } else { INK });
        }
        d.zona(r, Cosa::Numero(che));
    }

    pub(crate) fn disegna_aspetto(&mut self, d: &mut Penna, r: Rect) {
        d.p.fill(r, CARTA);
        let ids = self.scelti_ora();
        let Some(p) = ids.first().and_then(|i| self.film.get::<Pezzo>(*i)) else {
            let (n, f) = (self.film.titolo().nome, self.formato());
            d.testo(Rect::new(r.x + 14, r.y + 8, r.w - 28, 18), 13, &n, INK, true);
            let s = format!("{} × {}, {} al secondo", f.larga, f.alta, tondo(f.fps.n as f64 / f.fps.d.max(1) as f64, 2));
            d.testo(Rect::new(r.x + 14, r.y + 25, r.w - 28, 16), 11, &s, INK3, false);
            return;
        };
        // Chi si sta guardando.
        let principale = self.v.scelti.first().copied().unwrap_or(ids[0]);
        let nome = if self.v.scelti.len() > 1 { format!("{} pezzi", self.v.scelti.len()) } else { self.detto(principale) };
        d.testo(Rect::new(r.x + 14, r.y + 8, r.w - 28, 18), 13, &nome, INK, true);
        let come = if self.v.scelti.is_empty() { "Quello che vedi" } else if p.genera == "titolo" { "Titolo" } else { "Ripresa" };
        let lungo = self.film.get::<Pezzo>(principale).map_or(0, |p| p.lungo);
        d.testo(Rect::new(r.x + 14, r.y + 25, r.w - 28, 16), 11, &format!("{come}, {}", ora(lungo, Some((self.fot(), 0)))), INK3, false);

        let ha = |che: Che| ids.iter().any(|i| self.vale(che, *i).is_some());
        let (immagine, suono, testo) = (ha(Che::Par(Par::Opacita)), ha(Che::Par(Par::Volume)), ha(Che::Corpo));
        let schede: Vec<(u8, &str)> = [(2, "Testo", testo), (0, "Immagine", immagine), (1, "Suono", suono), (3, "Dati", true)].into_iter().filter(|x| x.2).map(|x| (x.0, x.1)).collect();
        let su = schede.iter().position(|x| x.0 == self.v.scheda_a).unwrap_or(0);
        let voci: Vec<_> = schede.iter().map(|x| (None, x.1, Cosa::Cmd("scheda-a", x.0 as i64))).collect();
        d.segmenti(Rect::new(r.x + 8, r.y + 47, 0, 24), &voci, su, (CARTA, ALZATA));

        let corpo = Rect::new(r.x, r.y + 79, r.w, r.h - 79);
        d.p.fill(Rect::new(corpo.x, corpo.y - 1, corpo.w, 1), LINEA);
        let vecchio = d.p.clip_to(corpo);
        let mut y = corpo.y - self.v.asp_giu;
        let gruppi = match schede[su].0 { 0 => IMMAGINE, 1 => SUONO, 2 => TESTO, _ => &[] };
        for (g, voci) in gruppi {
            if !voci.iter().any(|c| c.a_parole() || ha(*c)) {
                continue;
            }
            let bit = IMMAGINE.iter().chain(SUONO).chain(TESTO).position(|x| x.0 == *g).unwrap_or(0);
            let chiuso = self.v.chiusi >> bit & 1 == 1;
            let q = Rect::new(r.x, y, r.w, 28);
            d.segno(Rect::new(r.x + 9, y, 14, 28), 12, if chiuso { Sym::Chevron } else { Sym::ChevronDown }, INK3);
            d.testo(Rect::new(r.x + 28, y, r.w - 40, 28), 13, g, INK, true);
            d.zona(q, Cosa::Cmd("chiudi-gruppo", bit as i64));
            y += 28;
            if !chiuso {
                for &c in *voci {
                    if c == Che::Testo {
                        let q = Rect::new(r.x + 14, y, r.w - 28, 64);
                        d.p.rrect(q, 6, FONDO);
                        if !self.nel_campo(d, q, c) {
                            for (i, s) in self.da_scrivere(c).lines().take(3).enumerate() {
                                d.testo(Rect::new(q.x + 10, q.y + 6 + 18 * i as i32, q.w - 20, 18), 13, s, INK, false);
                            }
                            d.zona(q, Cosa::Numero(c));
                        }
                        y += 72;
                    } else if ha(c) {
                        self.riga_valore(d, Rect::new(r.x, y, r.w, 26), c, &ids);
                        y += 26;
                    }
                }
                if *g == "Trasparenza" {
                    d.testo(Rect::new(r.x + 14, y, 100, 28), 12, "Fusione", INK2, false);
                    let ora = FUSIONI.iter().position(|f| *f == self.film.get::<Pezzo>(principale).map_or("", |p| &p.fonde)).map_or(0, |i| i + 1);
                    d.tendina(Rect::new(r.x + 14, y + 2, r.w - 34, 24), "", NOMI_FUSIONI[ora], Cosa::Cmd("menu", 2));
                    y += 30;
                }
                if *g == "Tempo" && ha(Che::Velocita) {
                    d.bottone(Rect::new(r.x + 14, y + 4, 110, 26), "Al contrario", Cosa::Cmd("contrario", 0), false);
                    y += 34;
                }
                y += 5;
            }
            d.p.fill(Rect::new(r.x, y, r.w, 1), LINEA);
            y += 1;
        }
        if gruppi.is_empty() {
            for (n, v) in self.dati_di(principale) {
                d.testo(Rect::new(r.x + 14, y + 6, 90, 24), 12, n, INK3, false);
                d.testo(Rect::new(r.x + 104, y + 6, r.w - 116, 24), 12, &v, INK, false);
                y += 24;
            }
        }
        self.asp_lungo = y + self.v.asp_giu - corpo.y;
        d.p.restore(vecchio);
    }
    /// Ciò che si sa di un pezzo e della sua ripresa.
    fn dati_di(&self, id: Id) -> Vec<(&'static str, String)> {
        let Some(p) = self.film.get::<Pezzo>(id) else { return Vec::new() };
        let f = self.formato();
        let mut v = alloc::vec![("Comincia", f.fps.timecode(f.tc + p.a, f.df)), ("Dura", ora(p.lungo, Some((f.fps.fot(), 0))))];
        if let Some(r) = self.film.get::<Ripresa>(p.fonte) {
            v.push(("File", r.file.clone()));
            v.push(("Dal timecode", r.fps.timecode(r.tc + p.quando(p.a), false)));
            if r.larga > 0 {
                v.push(("Quadro", format!("{} × {}", r.larga, r.alta)));
                v.push(("Cadenza", format!("{} al secondo", tondo(r.fps.n as f64 / r.fps.d.max(1) as f64, 2))));
            }
            if r.canali > 0 {
                v.push(("Suono", format!("{} Hz, {} canali", r.hz, r.canali)));
            }
            v.extend([("Bobina", &r.bobina), ("Scena", &r.scena), ("Ciak", &r.ciak), ("Nota", &r.nota)].into_iter().filter(|x| !x.1.is_empty()).map(|x| (x.0, x.1.clone())));
        }
        v
    }
}

/// «Normale» e le fusioni, nell'ordine di `FUSIONI`.
pub const NOMI_FUSIONI: [&str; 17] = [
    "Normale", "Moltiplica", "Scolora", "Sovrapponi", "Scurisci", "Schiarisci", "Scherma", "Brucia", "Luce intensa", "Luce soffusa", "Differenza", "Esclusione",
    "Tonalità", "Saturazione", "Colore", "Luminosità", "Somma",
];
