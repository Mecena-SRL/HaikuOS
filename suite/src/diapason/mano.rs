//! La mano: come una persona suona ciò che è scritto. Il tempo lo tiene un batterista vero e gli altri
//! lo seguono, ognuno col suo modo di arrivare e il suo tocco. Tutto deterministico: stesso seme, stessa
//! esecuzione.
use super::gen::hash;
use super::{Note, BATTUTA, TPQ};
use alloc::vec::Vec;

/// Un sedicesimo.
pub const S: u32 = TPQ / 4;
/// Chi suona comincia un soffio dopo la griglia, così anche chi anticipa sta dentro il suo pezzo.
const DOPO: i32 = 30;

/// Una presa: un batterista vero che suona, a frasi di otto battute (suite/suoni/presa.py; Groove MIDI Dataset di
/// Google, CC BY 4.0). `piano` e `forte` dicono da quale battuta legge la prima, la seconda, la terza e la quarta
/// frase del brano; chi va in `terzine` suona l'ottavo in levare sull'ultima terzina.
pub struct Presa {
    colpi: &'static [u8],
    piano: [u8; 4],
    forte: [u8; 4],
    terzine: bool,
}

const fn due(colpi: &'static [u8], terzine: bool) -> Presa {
    Presa { colpi, piano: [0, 8, 0, 8], forte: [16, 24, 16, 24], terzine }
}
/// Rhythm and blues: charleston fino alla 39, ride, charleston.
pub static SARA: Presa = Presa { colpi: include_bytes!("prese/sara.bin"), piano: [16, 48, 32, 0], forte: [56, 24, 8, 40], terzine: false };
pub static LUCA: Presa = due(include_bytes!("prese/luca.bin"), false);
pub static GIADA: Presa = due(include_bytes!("prese/giada.bin"), false);
pub static MARCO: Presa = due(include_bytes!("prese/marco.bin"), false);
pub static NINA: Presa = due(include_bytes!("prese/nina.bin"), false);
pub static BRUNO: Presa = due(include_bytes!("prese/bruno.bin"), true);
pub static TONY: Presa = due(include_bytes!("prese/tony.bin"), false);
pub static ROSA: Presa = due(include_bytes!("prese/rosa.bin"), false);
pub static LEO: Presa = due(include_bytes!("prese/leo.bin"), false);

impl Presa {
    /// Ogni colpo: sedicesimo, scarto in tick, pezzo, forza.
    fn colpi(&self) -> impl Iterator<Item = (u32, i32, u8, u8)> {
        self.colpi.chunks_exact(3).scan(0, |passo, c| {
            let x = u32::from_le_bytes([c[0], c[1], c[2], 0]);
            *passo += x >> 19;
            Some((*passo, (x & 255) as i32 - 128, [36, 37, 38, 42, 44, 46, 49, 51, 48, 45, 43][(x >> 15 & 15) as usize % 11], (x >> 8 & 127) as u8))
        }).filter(|c| c.3 > 0)
    }

    /// Da che battuta comincia la frase `n` del brano, suonata piano o forte.
    pub fn frase(&self, n: u32, forte: bool) -> u32 {
        if forte { self.forte[n as usize % 4] as u32 } else { self.piano[n as usize % 4] as u32 }
    }

    /// I colpi dei sedicesimi `passi` della battuta `b`, col tempo dall'inizio di quei sedicesimi.
    pub fn suona(&self, b: u32, passi: core::ops::Range<u32>) -> impl Iterator<Item = (i32, u8, u8)> {
        let (da, a) = (b * 16 + passi.start, b * 16 + passi.end);
        self.colpi().filter(move |c| (da..a).contains(&c.0)).map(move |(p, d, key, vel)| (((p - da) * S) as i32 + d + DOPO, key, vel))
    }

    /// Dove cade davvero ogni suo sedicesimo.
    pub fn aria(&self) -> Aria {
        // Un sedicesimo su quattro, un battito: quanto ci arriva di solito.
        let (mut v, mut solito) = (Vec::new(), [(0, 0); 4]);
        for (p, d, ..) in self.colpi() {
            v.resize(v.len().max((p / 16 + 1) as usize * 16), (0, 0));
            for e in [&mut v[p as usize], &mut solito[p as usize % 4]] {
                *e = (e.0 + d, e.1 + 1);
            }
        }
        let media = |e: (i32, i32)| if e.1 > 0 { e.0 / e.1 } else { 0 };
        Aria(v.iter().enumerate().map(|(i, &e)| match solito.map(media) {
            s if self.terzine && i % 4 == 2 => s[3] + S as i32,
            s if e.1 > 0 => media(e).clamp(s[i % 4] - 45, s[i % 4] + 45),
            s => s[i % 4],
        }).collect())
    }
}

/// Da -1 a 1.
fn caso(x: u32) -> f32 {
    (hash(x) % 2001) as f32 / 1000.0 - 1.0
}

/// Quanto prima o dopo la griglia cade ogni sedicesimo: è quello che gli altri seguono.
pub struct Aria(pub Vec<i32>);

impl Aria {
    /// Senza nessuno da seguire, o con una macchina, si sta sulla griglia.
    pub const GRIGLIA: i32 = 6 - DOPO;
    /// Lo scarto del sedicesimo `s` della battuta `b`.
    pub fn qui(&self, b: u32, s: u32) -> i32 {
        self.0[(b * 16 + s % 16) as usize % self.0.len()]
    }
}

/// Dentro una frase di otto battute la forza cresce fino alla sesta e poi si posa: da 0 a 1.
pub fn arco(at: u32) -> f32 {
    let x = (at % (8 * BATTUTA)) as f32 / (8 * BATTUTA) as f32;
    if x < 0.7 { x / 0.7 } else { (1.0 - x) / 0.3 }
}

/// Una persona: chi è (il seme), quanto sta dietro al batterista, quanto ondeggia piano da un battito
/// all'altro e quanto sbaglia ogni nota (tick: uno e mezzo per millesimo a 94 al minuto).
#[derive(Clone, Copy)]
pub struct Mano(pub u32, pub i32, pub f32, pub f32);

impl Mano {
    /// Quando suona davvero la nota scritta al tick `at`; `i` distingue le note di uno stesso momento.
    pub fn quando(&self, aria: &Aria, at: u32, presa: u32, i: u32) -> u32 {
        let (p, b) = (at + presa * BATTUTA + S / 2, at / TPQ);
        let (a, z) = (caso(self.0 * 7919 + b), caso(self.0 * 7919 + b + 1));
        let piano = (a + (z - a) * (at % TPQ) as f32 / TPQ as f32) * self.2;
        let svelto = (caso(self.0 * 31 + at * 3 + i) + caso(self.0 * 57 + at + i * 5)) * 0.5 * self.3;
        (at as i32 + DOPO + aria.0[(p / S) as usize % aria.0.len()] + self.1 + (piano + svelto) as i32).max(0) as u32
    }
    /// La forza: `v` più un po' di caso, fino a `quanto`.
    pub fn forza(&self, v: f32, at: u32, i: u32, quanto: f32) -> u8 {
        (v + caso(self.0 * 131 + at + i * 977) * quanto).clamp(8.0, 127.0) as u8
    }
}

/// Una mano sulle corde: posizione per posizione, quali corde e quando. `0` = la corda non suona.
pub type Corde = [u8; 6];

/// Un colpo sulla chitarra: tick scritto, corda, nota, forza, ritardo dentro la pennata.
struct Colpo(u32, usize, u8, f32, u32);

/// La chitarra, sedicesimo per sedicesimo da `da`: come sta la mano sinistra e che cosa fa la destra.
/// - `D` pennata piena in giù, `d` in giù leggera sulle corde alte, `u` in su;
/// - `P` pollice e canto insieme, `p` pollice sul basso alternato, `1`-`4` le dita dalla prima corda in giù.
///
/// Una corda suona finché non la si ripizzica o la mano non cambia posizione.
pub fn chitarra(aria: &Aria, m: Mano, da: u32, presa: u32, passi: &[(Corde, u8)], forza: f32) -> Vec<Note> {
    let mut v = Vec::new();
    for (s, (corde, c)) in passi.iter().enumerate() {
        let basso = corde.iter().position(|&k| k > 0).unwrap_or(0);
        let at = da * BATTUTA + s as u32 * S;
        let accento = if s % 8 == 4 && *c == b'D' { 9.0 } else if s % 8 == 0 { 4.0 } else { 0.0 };
        // Le corde una dopo l'altra, più strette se la pennata è forte.
        let apre = 11 + hash(at + m.0) % 7;
        let mut colpo = |q: usize, f: f32, dopo: u32| {
            if corde[q] > 0 {
                v.push(Colpo(at, q, corde[q], forza + accento + f, dopo));
            }
        };
        match c {
            b'D' => (basso..6).enumerate().for_each(|(i, q)| colpo(q, -1.5 * i as f32, i as u32 * apre)),
            b'd' => (2..6).enumerate().for_each(|(i, q)| colpo(q, -12.0 - 1.5 * i as f32, i as u32 * apre)),
            b'u' => (0..4 - hash(at) as usize % 2).for_each(|i| colpo(5 - i, -15.0 - 3.0 * i as f32, i as u32 * apre * 3 / 4)),
            b'P' => [(basso, 6.0, 0), (5, 2.0, 5)].into_iter().for_each(|(q, f, t)| colpo(q, f, t)),
            b'p' => colpo(if basso < 2 { basso + 2 } else { basso + 1 }, 1.0, 0),
            b'1'..=b'4' => colpo(6 - (c - b'0') as usize, -5.0, 0),
            _ => {}
        }
    }
    let fine = da * BATTUTA + passi.len() as u32 * S;
    (0..v.len()).map(|i| {
        let Colpo(at, q, key, f, _) = v[i];
        let quando = |c: &Colpo| m.quando(aria, c.0, presa, 0) + c.4;
        let ancora = v[i + 1..].iter().find(|c| c.1 == q && c.0 > at).map_or(fine + BATTUTA, quando);
        // Cambiata la posizione, la corda che ora fa un'altra nota si ferma.
        let qui = ((at - da * BATTUTA) / S) as usize;
        let cambio = passi[qui..].iter().position(|p| p.0[q] != key).map_or(fine + BATTUTA / 2, |n| m.quando(aria, at + n as u32 * S, presa, 1));
        let da = quando(&v[i]);
        Note { at: da, len: ancora.min(cambio).saturating_sub(da + 8).max(S / 4), key, vel: m.forza(f, at, q as u32, 5.0) }
    }).collect()
}
