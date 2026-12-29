//! AAF, in scrittura: il montaggio coi suoni dentro, un file solo per chi fa il missaggio, o coi rimandi alle riprese.
//! Com'è fatto un AAF: AMWA MS-01; che cosa ci si mette: AMWA AS-01 (Edit Protocol). Dove lascia scegliere si fa come Avid:
//! si conta in fotogrammi, un canale per traccia, e chi appare o sparisce ha un passaggio col vuoto.
use crate::cantiere::base;
use crate::cfb::{Cartella, Dato, Nastro};
use crate::xml::url;
use crate::Resoconto;
use alloc::{collections::BTreeMap, format, string::String, vec, vec::Vec};
use haiku_moviola::film::{Effetto, Passaggio, Pezzo, Ripresa, Segno, Serie, Traccia};
use haiku_moviola::piano::Tratto;
use haiku_moviola::valori::{Par, Valori};
use haiku_moviola::{Cadenza, Film, Id, Tempo, SECONDO};

/// Le definizioni di classi ed effetti, uguali in ogni AAF: vengono dalla libreria ufficiale (`strumenti/aaf_vuoto.cpp`).
const DEFINIZIONI: &[u8] = include_bytes!("aaf_vuoto.z");
/// Quanto suono in più si mette ai lati di un pezzo, se la ripresa ne ha.
const MANIGLIA: Tempo = 2 * SECONDO;
const HZ: u32 = 48_000;
const CAMPIONE: Tempo = SECONDO / HZ as Tempo;

const fn uid(a: u32, b: u16, c: u16, d: u64) -> [u8; 16] {
    let (a, b, c, d) = (a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes(), d.to_be_bytes());
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]
}
/// Gli elenchi a cui si può rimandare; il numero in un [`Rif`] è il posto qui. I primi quattro li usano anche le definizioni.
const ELENCHI: [&[u16]; 8] =
    [&[1, 3], &[1, 4], &[2, 0x3b04, 0x2605], &[2, 0x3b04, 0x2604], &[2, 0x3b04, 0x2603], &[2, 0x3b04, 0x2609], &[2, 0x3b04, 0x2608], &[2, 0x3b04, 0x2607]];
type Rif = (u16, [u8; 16]);
const SMPTE: u64 = 0x060e_2b34_0401_0101;
const IMMAGINI: Rif = (2, uid(0x0103_0202, 0x0100, 0, SMPTE));
const SUONI: Rif = (2, uid(0x0103_0202, 0x0200, 0, SMPTE));
const TEMPI: Rif = (2, uid(0x0103_0201, 0x0100, 0, SMPTE));
const SEGNI: Rif = (2, uid(0x0103_0201, 0x1000, 0, SMPTE));
const VOLUME: Rif = (4, uid(0x9d2e_a894, 0x0968, 0x11d3, 0x8a38_0050_040e_f7d2));
const PAN: Rif = (4, uid(0x9d2e_a893, 0x0968, 0x11d3, 0x8a38_0050_040e_f7d2));
const VELOCITA: Rif = (4, uid(0x9d2e_a890, 0x0968, 0x11d3, 0x8a38_0050_040e_f7d2));
const SFUMA_V: Rif = (4, uid(0x0c3b_ea40, 0xfc05, 0x11d2, 0x8a29_0050_040e_f7d2));
const SFUMA_A: Rif = (4, uid(0x0c3b_ea41, 0xfc05, 0x11d2, 0x8a29_0050_040e_f7d2));
const DRITTA: Rif = (5, uid(0x5b6c_85a4, 0x0ede, 0x11d3, 0x80a9_0060_0814_3e6f));
const POTENZA: Rif = (5, uid(0xc091_53f7, 0xbd18, 0x4e5a, 0xad09_cbdd_654f_a001));
const DENTRO: Rif = (6, uid(0x4313_b571, 0xd8ba, 0x11d2, 0x809b_0060_0814_3e6f));
const FUORI: Rif = (6, uid(0x4313_b572, 0xd8ba, 0x11d2, 0x809b_0060_0814_3e6f));
const WAVE: Rif = (7, uid(0x820f_09b1, 0xeb9b, 0x11d2, 0x809f_0060_0814_3e6f));
// Che cosa cambia un effetto.
const LIVELLO: [u8; 16] = uid(0xe496_2320, 0x2267, 0x11d3, 0x8a4c_0050_040e_f7d2);
const AMPIEZZA: [u8; 16] = uid(0xe496_2321, 0x2267, 0x11d3, 0x8a4c_0050_040e_f7d2);
const LATO: [u8; 16] = uid(0xe496_2322, 0x2267, 0x11d3, 0x8a4c_0050_040e_f7d2);
const RAPPORTO: [u8; 16] = uid(0x7255_9a80, 0x24d7, 0x11d3, 0x8a50_0050_040e_f7d2);

/// Il numero di un mob: uno solo al mondo.
type Mob = [u8; 32];
const NESSUNO: Mob = [0; 32];
/// Un punto di un valore: quando (una parte del tutto) e quanto.
type Punto = (i32, i32, f32);

fn mob_id(seme: u64, che: u32, di: Id) -> Mob {
    let mut m = [6, 0x0a, 0x2b, 0x34, 1, 1, 1, 1, 1, 1, 0x0f, 0, 0x13, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    m[16..20].copy_from_slice(&di.to_le_bytes());
    m[20..24].copy_from_slice(&che.to_le_bytes());
    m[24..].copy_from_slice(&seme.to_be_bytes());
    m
}
/// FNV-1a: lo stesso film dà sempre gli stessi numeri.
fn impasta(v: impl IntoIterator<Item = u8>) -> u64 {
    v.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}
fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().take(30_000).chain([0]).flat_map(u16::to_le_bytes).collect()
}
fn raz(n: i32, d: i32) -> [u8; 8] {
    (n as u32 as u64 | (d as u64) << 32).to_le_bytes()
}
/// Un valore che si porta dietro il suo tipo: rapporto o testo.
fn indiretto(tipo: u32, v: &[u8]) -> Vec<u8> {
    [&[0x4c], &uid(tipo, 0, 0, 0x060e_2b34_0104_0101)[..], v].concat()
}
fn quanto(v: f32) -> Vec<u8> {
    indiretto(0x0301_0100, &raz(libm::roundf(v * 1e6) as i32, 1_000_000))
}
/// Anno, mese, giorno, ore, minuti e secondi, dai secondi dal 1970.
fn orologio(s: u64) -> [u8; 8] {
    let g = s / 86_400 + 719_468;
    let (era, d) = (g / 146_097, g % 146_097);
    let y = (d - d / 1460 + d / 36_524 - d / 146_096) / 365;
    let d = d - (365 * y + y / 4 - y / 100);
    let m = (5 * d + 2) / 153;
    let (giorno, mese) = (d - (153 * m + 2) / 5 + 1, if m < 10 { m + 3 } else { m - 9 });
    let [a, b] = ((y + era * 400 + (mese <= 2) as u64) as u16).to_le_bytes();
    [a, b, mese as u8, giorno as u8, (s / 3600 % 24) as u8, (s / 60 % 60) as u8, (s % 60) as u8, 0]
}

/// Un oggetto dell'AAF: una cartella, con le sue proprietà in un flusso.
struct Ogg {
    c: Cartella,
    indice: Vec<u8>,
    valori: Vec<u8>,
}

impl Ogg {
    fn nuovo(classe: u8) -> Ogg {
        Ogg { c: Cartella { classe: uid(0x0d01_0101, 0x0101, (classe as u16) << 8, 0x060e_2b34_0206_0101), ..Default::default() }, indice: vec![], valori: vec![] }
    }
    fn metti(mut self, pid: u16, forma: u16, v: &[u8]) -> Ogg {
        self.indice.extend([pid, forma, v.len() as u16].into_iter().flat_map(u16::to_le_bytes));
        self.valori.extend_from_slice(v);
        self
    }
    fn b(self, pid: u16, v: impl AsRef<[u8]>) -> Ogg {
        self.metti(pid, 0x82, v.as_ref())
    }
    fn n(self, pid: u16, v: i64) -> Ogg {
        self.b(pid, v.to_le_bytes())
    }
    fn u(self, pid: u16, v: u32) -> Ogg {
        self.b(pid, v.to_le_bytes())
    }
    fn testo(self, pid: u16, v: &str) -> Ogg {
        self.b(pid, utf16(v))
    }
    /// Il rimando a una definizione, per la sua chiave.
    fn rif(self, pid: u16, (elenco, id): Rif) -> Ogg {
        self.metti(pid, 2, &[&elenco.to_le_bytes()[..], &[1, 0x1b, 16], &id].concat())
    }
    fn dentro(mut self, pid: u16, c: Cartella) -> Ogg {
        let nome = utf16(&c.nome);
        self.c.dentro.push(c);
        self.metti(pid, 0x22, &nome)
    }
    fn uno(self, pid: u16, nome: &str, o: Ogg) -> Ogg {
        self.dentro(pid, o.chiudi(format!("{nome}-{pid:x}")))
    }
    /// Un elenco in ordine; con `chiave`, un insieme in cui ognuno si cerca per quella proprietà.
    fn tanti(mut self, pid: u16, nome: &str, chiave: u16, v: Vec<(Vec<u8>, Ogg)>) -> Ogg {
        let Some(n) = v.first().map(|x| x.0.len()) else { return self };
        let nome = format!("{nome}-{pid:x}");
        let mut indice: Vec<u8> = [v.len() as u32, v.len() as u32, u32::MAX].into_iter().flat_map(u32::to_le_bytes).collect();
        if chiave != 0 {
            indice.extend([chiave as u8, (chiave >> 8) as u8, n as u8]);
        }
        for (i, (k, o)) in v.into_iter().enumerate() {
            indice.extend((i as u32).to_le_bytes());
            if chiave != 0 {
                indice.extend([1, 0, 0, 0]);
                indice.extend(k);
            }
            self.c.dentro.push(o.chiudi(format!("{nome}{{{i:x}}}")));
        }
        self.c.flussi.push((format!("{nome} index"), Dato::Qui(indice)));
        self.metti(pid, if chiave != 0 { 0x3a } else { 0x32 }, &utf16(&nome))
    }
    fn fila(self, pid: u16, nome: &str, v: Vec<Ogg>) -> Ogg {
        self.tanti(pid, nome, 0, v.into_iter().map(|o| (vec![], o)).collect())
    }
    fn chiudi(mut self, nome: String) -> Cartella {
        let quante = (self.indice.len() / 6) as u16;
        self.c.flussi.push(("properties".into(), Dato::Qui([&[0x4c, 0x20], &quante.to_le_bytes()[..], &self.indice, &self.valori].concat())));
        self.c.nome = nome;
        self.c
    }
}

// I pezzi di una traccia: ognuno dice che cosa porta e quanto è lungo.
fn comp(classe: u8, che: Rif, lungo: i64) -> Ogg {
    Ogg::nuovo(classe).rif(0x201, che).n(0x202, lungo)
}
fn clip(che: Rif, lungo: i64, mob: &Mob, slot: u32, da: i64) -> Ogg {
    comp(0x11, che, lungo).b(0x1101, mob).u(0x1102, slot).n(0x1201, da)
}
fn effetto(che: Rif, lungo: i64, quale: Rif, su: Vec<Ogg>, (cosa, curva, punti): ([u8; 16], Rif, &[Punto])) -> Ogg {
    let par = match punti {
        [(.., v)] => Ogg::nuovo(0x3d).b(0x4c01, cosa).b(0x4d01, quanto(*v)),
        _ => {
            let punti = punti.iter().map(|&(n, d, v)| Ogg::nuovo(0x19).b(0x1a02, quanto(v)).b(0x1a03, raz(n, d))).collect();
            Ogg::nuovo(0x3e).b(0x4c01, cosa).rif(0x4e01, curva).fila(0x4e02, "PointList", punti)
        }
    };
    comp(0x0a, che, lungo).rif(0xb01, quale).fila(0xb02, "InputSegments", su).tanti(0xb03, "Parameters", 0x4c01, vec![(cosa.to_vec(), par)])
}
fn slot(id: u32, nome: &str, posto: u32, c: Cadenza, s: Ogg) -> Ogg {
    Ogg::nuovo(0x3b).u(0x4801, id).testo(0x4802, nome).uno(0x4803, "Segment", s).u(0x4804, posto).b(0x4b01, raz(c.n as i32, c.d as i32)).n(0x4b02, 0)
}
fn timecode(c: Cadenza, da: i64, lungo: i64, salta: bool) -> Ogg {
    comp(0x14, TEMPI, lungo).n(0x1501, da).b(0x1502, (c.base() as u16).to_le_bytes()).b(0x1503, [salta as u8])
}

/// Come comincia o finisce un pezzo.
#[derive(Clone)]
struct Bordo {
    lungo: i64,
    /// Quanto ne sta prima del taglio.
    prima: i64,
    /// Il passaggio che ha con un altro pezzo; 0 = appare o sparisce da solo.
    quale: Id,
    sale: Vec<Punto>,
    curva: Rif,
}
impl Bordo {
    /// Da niente a tutto in `lungo`; `come` è la forma ([`Pezzo::entra_come`]).
    fn solo(lungo: i64, come: f32) -> Bordo {
        let lungo = lungo.max(1);
        let n = if come.abs() < 0.01 { 1 } else { 8 };
        let sale = (0..=n).map(|i| (i, n, i as f32 / n as f32)).map(|(i, n, u)| (i, n, u + come * u * (1.0 - u))).collect();
        Bordo { lungo, quale: 0, prima: 0, sale, curva: DRITTA }
    }
}
struct Clip {
    da: i64,
    a: i64,
    che: Ogg,
    capo: Option<Bordo>,
    coda: Option<Bordo>,
}

/// I pezzi in fila, coi vuoti e i passaggi in mezzo. Un passaggio copre la fine di chi esce e l'inizio di chi entra.
fn in_fila(che: Rif, sfuma: Rif, clip: Vec<Clip>, tutto: i64) -> Ogg {
    let passa = |b: &Bordo| {
        comp(0x17, che, b.lungo).uno(0x1801, "OperationGroup", effetto(che, b.lungo, sfuma, vec![], (LIVELLO, b.curva, &b.sale))).n(0x1802, b.prima)
    };
    let vuoto = |v: &mut Vec<Ogg>, esce: Option<Bordo>, largo: i64, entra: Option<&Bordo>| {
        let tanto = largo + esce.as_ref().map_or(0, |b| b.lungo) + entra.map_or(0, |b| b.lungo);
        v.extend(esce.map(|b| passa(&b)));
        v.extend((tanto > 0).then(|| comp(9, che, tanto)));
        v.extend(entra.map(passa));
    };
    let (mut v, mut qui, mut esce): (Vec<Ogg>, i64, Option<Bordo>) = (vec![], 0, None);
    for c in clip {
        match (esce.take(), &c.capo) {
            (Some(x), Some(y)) if x.quale != 0 && x.quale == y.quale => v.push(passa(y)),
            (x, y) => vuoto(&mut v, x, c.da - qui, y.as_ref()),
        }
        v.push(c.che);
        (qui, esce) = (c.a, c.coda);
    }
    vuoto(&mut v, esce, tutto - qui, None);
    comp(0x0f, che, tutto).fila(0x1001, "Components", v)
}

/// Un suono da mettere dentro: un canale solo, a 48 kHz e 24 bit, com'è nella ripresa ma alla velocità del pezzo.
#[derive(Clone, Debug, PartialEq)]
pub struct Suono {
    pub pezzo: Id,
    /// Il canale della ripresa, da 1. Di una sequenza messa dentro un'altra: 1 la sinistra, 2 la destra.
    pub canale: u32,
    /// L'istante del montaggio da cui comincia: prima del pezzo, se la ripresa ne ha.
    pub da: Tempo,
    pub campioni: u64,
}
impl Suono {
    /// Ciò che gli sta davanti: nel file ognuno è un WAV intero.
    pub fn testa(&self) -> [u8; 44] {
        let n = 3 * self.campioni as u32;
        let mut t = *b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\0\0\0\0\0\0\0\0\x03\0\x18\0data\0\0\0\0";
        for (i, v) in [(4, n + 36), (24, HZ), (28, 3 * HZ), (40, n)] {
            t[i..i + 4].copy_from_slice(&v.to_le_bytes());
        }
        t
    }
}

/// I suoni che [`chiudi`] vuole, in ordine: ognuno è un flusso di un [`Nastro`], con la sua testa davanti.
pub fn suoni(film: &Film, serie: Id, tratto: (Tempo, Tempo)) -> Vec<Suono> {
    let u = passo(film, serie, tratto);
    let mut v = Vec::new();
    for (s, p) in pezzi(film, serie, tratto) {
        let lunga = film.get::<Ripresa>(p.fonte).map_or_else(|| film.lunga(p.fonte), |r| r.lunga);
        // Fin dove la ripresa ha del suono, a passi interi da dove comincia il montaggio.
        let (x, y) = p.velocita.corsa(lunga);
        let (x, y) = (x + p.a - p.da - tratto.0, y + p.a - p.da - tratto.0);
        let h = u.da(u.a(MANIGLIA - 1) + 1);
        let da = (s.da - h).max(u.da(u.a(x - 1) + 1) + tratto.0).min(s.da);
        let a = (s.a + h).min(u.da(u.a(y)) + tratto.0).max(s.a);
        // Pari, e abbastanza da non essere un flusso piccolo.
        let campioni = ((a - da) as u64).div_ceil(CAMPIONE as u64).max(1400).next_multiple_of(2);
        let mut canali: Vec<u32> = voci(film, p).iter().map(|v| v.0).collect();
        canali.dedup();
        v.extend(canali.into_iter().map(|canale| Suono { pezzo: s.pezzo, canale, da, campioni }));
    }
    v
}

/// I pezzi che si sentono e hanno un suono loro, traccia per traccia.
fn pezzi(film: &Film, serie: Id, (da, a): (Tempo, Tempo)) -> Vec<(Tratto, &Pezzo)> {
    let posti: BTreeMap<Id, usize> = film.tracce(serie).iter().enumerate().map(|(i, t)| (t.0, i)).collect();
    let mut v: Vec<_> = film.tratti(serie, 0, "a", da, a).into_iter().filter_map(|s| Some((s, film.get::<Pezzo>(s.pezzo)?))).collect();
    v.retain(|(_, p)| film.get::<Ripresa>(p.fonte).is_some() || (p.fonte != serie && film.get::<Serie>(p.fonte).is_some()));
    v.sort_by_key(|(s, p)| (posti.get(&p.traccia).copied(), s.da, s.pezzo));
    v
}

/// In che cosa si conta il suono: in fotogrammi, o in campioni se un taglio cade fra due fotogrammi.
fn passo(film: &Film, serie: Id, tratto: (Tempo, Tempo)) -> Cadenza {
    let fps = film.get::<Serie>(serie).map_or_else(Cadenza::default, |s| s.fps);
    let tondi = pezzi(film, serie, tratto).iter().all(|(s, _)| (s.da - tratto.0) % fps.fot() == 0 && (s.a - tratto.0) % fps.fot() == 0);
    if tondi { fps } else { Cadenza { n: HZ, d: 1 } }
}

/// Le voci di un pezzo: il canale, dove sta (0 sinistra, 1 destra), e quale dei due volumi di [`Film::forza`] segue.
fn voci(film: &Film, p: &Pezzo) -> Vec<(u32, f32, usize)> {
    let r = film.get::<Ripresa>(p.fonte);
    let n = r.map_or(2, |r| r.canali.max(1));
    let mut c: Vec<u32> = p.canali.split(',').filter_map(|c| c.trim().parse().ok()).filter(|c| r.is_some() && (1..=n).contains(c)).collect();
    let posti: &[f32] = match (c.len(), n) {
        (0, 2) | (2, _) => &[0.0, 1.0],
        // Sinistra, destra, centro, bassi, dietro a sinistra e a destra.
        (0, 6) => &[0.0, 1.0, 0.5, 0.5, 0.0, 1.0],
        _ => &[],
    };
    if c.is_empty() {
        c = (1..=n).collect();
    }
    let zero = Valori::default();
    let t = film.get::<Traccia>(p.traccia).map_or(&zero, |t| &t.valori);
    let fermo = [&p.valori, t].iter().all(|v| v.di(Par::Pan).is_none_or(|v| v.punti.len() < 2));
    let pan = (1.0 + (p.valori.a(Par::Pan, p.da) + t.a(Par::Pan, p.a)).clamp(-1.0, 1.0)) / 2.0;
    c.into_iter()
        .enumerate()
        .flat_map(|(i, c)| match posti.get(i) {
            Some(&x) if x != 0.5 => vec![(c, x, x as usize)],
            _ if fermo => vec![(c, pan, (pan > 0.5) as usize)],
            // Si sposta mentre suona: due voci, e il volume di ognuna fa il resto.
            _ => vec![(c, 0.0, 0), (c, 1.0, 1)],
        })
        .collect()
}

/// I punti che bastano perché le rette fra l'uno e l'altro seguano `f`, che ha gli spigoli solo ai `nodi`.
fn essenziali(f: impl Fn(Tempo) -> f32, nodi: &[Tempo]) -> Vec<Punto> {
    let (da, a) = (nodi[0], nodi[nodi.len() - 1]);
    let mut v = vec![(da, f(da))];
    let mut fare: Vec<Tempo> = nodi[1..].iter().rev().copied().collect();
    while let Some(&z) = fare.last() {
        let ((a, x), y) = (v[v.len() - 1], f(z));
        let storto = |k: Tempo| (f(a + (z - a) / 4 * k) - x - (y - x) * k as f32 / 4.0).abs() > 0.002;
        if z - a > SECONDO / 100 && (1..4).any(storto) {
            fare.push(a + (z - a) / 2);
        } else {
            v.push((z, y));
            fare.pop();
        }
    }
    if v.iter().all(|x| (x.1 - v[0].1).abs() < 1e-4) {
        return vec![(0, 1, v[0].1)];
    }
    let passo = (a - da) / (1 << 30) + 1;
    v.into_iter().map(|(t, y)| (((t - da) / passo) as i32, ((a - da) / passo) as i32, y)).collect()
}

/// Un pezzo fra `da` e `a`: ciò che ai capi diventa un passaggio, e il pezzo da solo in un film suo, con ciò che resta da
/// fare al volume.
fn capi(film: &Film, id: Id, p: &Pezzo, (da, a): (Tempo, Tempo), u: Cadenza, curva: Rif) -> ([Option<Bordo>; 2], Film, Id) {
    let tondo = |t: Tempo| u.a(t + u.fot() / 2);
    let q = [true, false].map(|entra| film.tutti::<Passaggio>().find(|(_, q)| id == if entra { q.entra } else { q.esce }));
    let taglio = q[1].and_then(|(_, q)| film.get::<Pezzo>(q.entra)).map_or(p.fine(), |x| x.a);
    let passa = |(i, q): (Id, &Passaggio)| Bordo { quale: i, prima: tondo(q.avanti), curva, ..Bordo::solo(tondo(q.avanti + q.dopo), 0.0) };
    // Un passaggio è intero se comincia e finisce dentro il tratto.
    let mut b = [
        match q[0] {
            Some(q) => (da == p.a - q.1.avanti).then(|| passa(q)),
            None => (p.entra > 0 && da == p.a).then(|| Bordo::solo(tondo(p.entra), p.entra_come)),
        },
        match q[1] {
            Some(q) => (a == taglio + q.1.dopo).then(|| passa(q)),
            None => (p.esce > 0 && a == p.fine()).then(|| Bordo { prima: tondo(p.esce).max(1), ..Bordo::solo(tondo(p.esce), p.esce_come) }),
        },
    ];
    if b.iter().flatten().map(|b| b.lungo).sum::<i64>() > u.a(a - da) {
        b = [None, None];
    }
    let mut resta = Film::default();
    let traccia = resta.metti(film.get::<Traccia>(p.traccia).cloned().unwrap_or_default());
    let ancora = |i: usize, quanto: Tempo| if q[i].is_none() && b[i].is_some() { 0 } else { quanto };
    let io = resta.metti(Pezzo { traccia, entra: ancora(0, p.entra), esce: ancora(1, p.esce), ..p.clone() });
    for (i, a) in [p.a, taglio].into_iter().enumerate() {
        if let (Some((_, q)), None) = (q[i], &b[i]) {
            let altro = resta.metti(Pezzo { a, ..Default::default() });
            let (entra, esce) = if i == 0 { (io, altro) } else { (altro, io) };
            resta.metti(Passaggio { entra, esce, ..q.clone() });
        }
    }
    (b, resta, io)
}

/// Un nome che non c'è ancora.
fn unico(nomi: &mut BTreeMap<String, u32>, nome: &str) -> String {
    let nome = if nome.is_empty() { "Suono" } else { nome };
    let n = nomi.entry(nome.into()).or_default();
    *n += 1;
    if *n == 1 { nome.into() } else { format!("{nome}.{n}") }
}

/// Scena, ciak, nota e bobina, dove Avid tiene le colonne del contenitore.
fn note(r: &Ripresa) -> Vec<Ogg> {
    [("Scene", &r.scena), ("Take", &r.ciak), ("Comments", &r.nota), ("TapeID", &r.bobina)]
        .into_iter()
        .filter(|x| !x.1.is_empty())
        .map(|(n, v)| Ogg::nuovo(0x3f).testo(0x5001, n).b(0x5003, indiretto(0x0110_0200, &utf16(v))))
        .collect()
}

/// Lo slot delle immagini in una clip: i suoni hanno il numero del loro canale.
const VIDEO: u32 = 1000;

struct Scrive<'a> {
    film: &'a Film,
    serie: Id,
    s: Serie,
    tratto: (Tempo, Tempo),
    /// In che cosa si conta il suono.
    u: Cadenza,
    ora: [u8; 8],
    mob: Vec<(Vec<u8>, Ogg)>,
    essenze: Vec<(Vec<u8>, Ogg)>,
    /// Le clip già fatte, e l'istante del montaggio da cui cominciano: per pezzo se i suoni stanno dentro, se no per ripresa.
    clip: BTreeMap<Id, (Mob, Tempo)>,
    nastri: BTreeMap<Id, Mob>,
    nomi: BTreeMap<String, u32>,
    r: Resoconto,
}

impl Scrive<'_> {
    fn mob(&mut self, classe: u8, id: Mob, nome: &str, slots: Vec<Ogg>, resto: impl FnOnce(Ogg) -> Ogg) -> Mob {
        let o = Ogg::nuovo(classe).b(0x4401, id).testo(0x4402, nome).fila(0x4403, "Slots", slots).b(0x4404, self.ora).b(0x4405, self.ora);
        self.mob.push((id.to_vec(), resto(o)));
        id
    }

    /// Da dove viene una ripresa: il nastro o il file, col suo timecode. Così chi apre l'AAF ritrova l'originale.
    fn nastro(&mut self, id: Id, r: &Ripresa) -> Mob {
        if let Some(m) = self.nastri.get(&id) {
            return *m;
        }
        let madre = self.film.get::<Ripresa>(r.madre);
        let c = if r.fps.n > 0 { r.fps } else { self.s.fps };
        let tc = if r.tc == 0 { madre.map_or(0, |m| m.tc + r.da) } else { r.tc };
        let file = base(madre.map_or(&r.file, |m| &m.file));
        let nome = [&r.bobina[..], file.rsplit_once('.').map_or(file, |x| x.0), &r.nome].into_iter().find(|n| !n.is_empty()).unwrap_or("Suono");
        let (u, n, lunga) = (self.u, r.canali.max(1), lunga(r));
        let mut slots: Vec<Ogg> = (1..=n).map(|i| slot(i, &format!("A{i}"), i, u, clip(SUONI, u.a(lunga), &NESSUNO, 0, 0))).collect();
        slots.push(slot(n + 1, "TC1", 1, c, timecode(c, c.a(tc), c.a(lunga), self.s.df && c.salta())));
        if r.larga > 0 {
            slots.push(slot(VIDEO, "V1", 1, c, clip(IMMAGINI, c.a(lunga), &NESSUNO, 0, 0)));
        }
        let m = mob_id(impasta(nome.bytes().chain(file.bytes()).chain(r.impronta.to_le_bytes())), 1, id);
        self.nastri.insert(id, m);
        self.mob(0x37, m, nome, slots, |o| o.uno(0x4701, "EssenceDescription", Ogg::nuovo(0x2e)))
    }

    /// Una clip coi suoi suoni dentro, uno per canale.
    fn clip_piena(&mut self, seme: u64, v: &[(Suono, Dato)]) {
        let (film, u, id) = (self.film, self.u, v[0].0.pezzo);
        let Some(p) = film.get::<Pezzo>(id) else { return };
        let r = film.get::<Ripresa>(p.fonte);
        let nome = unico(&mut self.nomi, r.map_or(&p.nome, |r| &r.nome));
        let mut slots = vec![];
        for (s, d) in v {
            let (io, tanto) = (mob_id(seme, 0x10 + s.canale, id), u.a(s.campioni as Tempo * CAMPIONE));
            let da = match r {
                Some(r) if p.velocita.0.is_empty() => clip(SUONI, tanto, &self.nastro(p.fonte, r), s.canale, u.a(p.quando(s.da)).max(0)),
                _ => clip(SUONI, tanto, &NESSUNO, 0, 0),
            };
            let com_e = Ogg::nuovo(0x2c).b(0x3001, raz(HZ as i32, 1)).n(0x3002, s.campioni as i64).rif(0x3004, DENTRO).rif(0x3005, WAVE).b(0x3801, s.testa());
            self.mob(0x37, io, &format!("{nome}.A{}", s.canale), vec![slot(1, "A1", 1, u, da)], |o| o.uno(0x4701, "EssenceDescription", com_e));
            let mut e = Ogg::nuovo(0x23).b(0x2701, io).metti(0x2702, 0x42, &[&[0x55], &utf16("Data-2702")[..]].concat());
            e.c.flussi.push(("Data-2702".into(), d.clone()));
            self.essenze.push((io.to_vec(), e));
            slots.push(slot(s.canale, &format!("A{}", s.canale), s.canale, u, clip(SUONI, tanto, &io, 1, 0)));
        }
        let m = self.mob(0x36, mob_id(seme, 2, id), &nome, slots, |o| o.fila(0x4406, "UserComments", r.map_or(vec![], note)));
        self.clip.insert(id, (m, v[0].0.da));
    }

    /// Una clip che rimanda al file della ripresa.
    fn clip_vuota(&mut self, id: Id, r: &Ripresa) -> Mob {
        if let Some(m) = self.clip.get(&id) {
            return m.0;
        }
        let (u, nastro, lunga) = (self.u, self.nastro(id, r), lunga(r));
        let seme = impasta(r.nome.bytes().chain(r.file.bytes()).chain(r.impronta.to_le_bytes()));
        let file = self.film.get::<Ripresa>(r.madre).map_or(&r.file, |m| &m.file);
        let dove = |o: Ogg| if file.is_empty() { o } else { o.fila(0x2f01, "Locator", vec![Ogg::nuovo(0x32).testo(0x4001, &url(file))]) };
        let nome = unico(&mut self.nomi, &r.nome);
        let mut slots = vec![];
        if r.larga > 0 {
            let c = if r.fps.n > 0 { r.fps } else { self.s.fps };
            let com_e = Ogg::nuovo(0x28).b(0x3001, raz(c.n as i32, c.d as i32)).n(0x3002, c.a(lunga)).rif(0x3004, FUORI);
            let com_e = com_e.u(0x3202, r.alta).u(0x3203, r.larga).b(0x320c, [0]).b(0x320d, raz(0, 0)).b(0x320e, raz(r.larga as i32, r.alta as i32)).u(0x3301, 8).u(0x3302, 2);
            let s = slot(1, "V1", 1, c, clip(IMMAGINI, c.a(lunga), &nastro, VIDEO, 0));
            let m = self.mob(0x37, mob_id(seme, 3, id), &format!("{nome}.V1"), vec![s], |o| o.uno(0x4701, "EssenceDescription", dove(com_e)));
            slots.push(slot(VIDEO, "V1", 1, c, clip(IMMAGINI, c.a(lunga), &m, 1, 0)));
        }
        if r.canali > 0 {
            let (hz, n) = (if r.hz > 0 { r.hz } else { HZ }, r.canali);
            let com_e = Ogg::nuovo(0x48).b(0x3001, raz(hz as i32, 1)).n(0x3002, Cadenza { n: hz, d: 1 }.a(lunga)).rif(0x3004, FUORI);
            let com_e = com_e.u(0x3d01, 24).b(0x3d03, raz(hz as i32, 1)).u(0x3d07, 1).u(0x3d09, 3 * hz).b(0x3d0a, [3, 0]);
            let uno = |c: u32, m: &Mob, sua: u32| slot(c, &format!("A{c}"), c, u, clip(SUONI, u.a(lunga), m, sua, 0));
            let m = self.mob(0x37, mob_id(seme, 4, id), &format!("{nome}.A1"), (1..=n).map(|c| uno(c, &nastro, c)).collect(), |o| o.uno(0x4701, "EssenceDescription", dove(com_e)));
            slots.extend((1..=n).map(|c| uno(c, &m, c)));
        }
        let m = self.mob(0x36, mob_id(seme, 2, id), &nome, slots, |o| o.fila(0x4406, "UserComments", note(r)));
        self.clip.insert(id, (m, 0));
        m
    }

    /// Le tracce del suono: una per canale, ognuna col suo pan attorno. Due suoni che si toccano senza un passaggio
    /// loro (o due canali dello stesso posto) stanno su due tracce.
    fn suoni(&mut self, slots: &mut Vec<Ogg>, pieno: bool) {
        let (film, u, (t0, t1)) = (self.film, self.u, self.tratto);
        let nomi: BTreeMap<Id, (usize, &str)> = film.tracce(self.serie).into_iter().enumerate().map(|(i, (id, t))| (id, (i, &t.nome[..]))).collect();
        let mut file: BTreeMap<(usize, bool, u32, u32), (&str, Vec<Clip>)> = BTreeMap::new();
        for (s, p) in pezzi(film, self.serie, self.tratto) {
            let (mob, da) = match (self.clip.get(&s.pezzo), film.get::<Ripresa>(p.fonte)) {
                (Some(&(m, t)), _) if pieno => (m, u.a(s.da - t)),
                (_, Some(r)) if !pieno => {
                    if !p.velocita.0.is_empty() {
                        self.r.vicino("suono a velocità cambiata: passa a quella normale", &p.nome);
                    }
                    (self.clip_vuota(p.fonte, r), u.a(p.quando(s.da)).max(0))
                }
                _ => {
                    self.r.perso("sequenza dentro una sequenza", &p.nome);
                    continue;
                }
            };
            self.r.pezzi += 1;
            let (b, resta, io) = capi(film, s.pezzo, p, (s.da, s.a), u, POTENZA);
            let zero = Valori::default();
            let t = film.get::<Traccia>(p.traccia).map_or(&zero, |t| &t.valori);
            // Gli istanti in cui il volume cambia passo.
            let punti = |v: &Valori, di: Tempo| [Par::Volume, Par::Pan].into_iter().filter_map(|x| v.di(x)).flat_map(|v| &v.punti).map(|x| x.t + di).collect::<Vec<_>>();
            let mut nodi = [punti(&p.valori, p.a - p.da), punti(t, 0)].concat();
            nodi.extend([p.a + p.entra, p.fine() - p.esce]);
            nodi.extend(resta.tutti::<Passaggio>().filter_map(|(_, q)| Some((resta.get::<Pezzo>(q.entra)?.a, q))).flat_map(|(t, q)| [t - q.avanti, t + q.dopo]));
            nodi.retain(|t| (s.da + 1..s.a - 1).contains(t));
            nodi.extend([s.da, s.a - 1]);
            nodi.sort();
            nodi.dedup();
            let (x, y) = (u.a(s.da - t0), u.a(s.a - t0));
            for (canale, pan, lato) in voci(film, p) {
                let g = essenziali(|t| resta.forza(io, t)[lato], &nodi);
                let che = clip(SUONI, y - x, &mob, canale, da);
                let che = if matches!(g[..], [(.., v)] if (v - 1.0).abs() < 1e-4) { che } else { effetto(SUONI, y - x, VOLUME, vec![che], (AMPIEZZA, DRITTA, &g)) };
                let che = Clip { da: x, a: y, che, capo: b[0].clone(), coda: b[1].clone() };
                let (n, nome) = nomi[&p.traccia];
                let ci_sta = |c: &Clip| c.a <= x || matches!((&c.coda, &che.capo), (Some(a), Some(b)) if a.quale == b.quale && a.quale != 0);
                let di = (0..).map(|k| (n, pan != 0.0 && pan != 1.0, k, (pan * 1000.0) as u32)).find(|k| file.get(k).is_none_or(|f| f.1.last().is_none_or(ci_sta)));
                file.entry(di.unwrap_or_default()).or_insert((nome, vec![])).1.push(che);
            }
        }
        let mut nomi = BTreeMap::new();
        for (i, ((.., pan), (nome, v))) in file.into_iter().enumerate() {
            let nome = if nome.is_empty() { "Audio" } else { nome };
            let nome = unico(&mut nomi, &format!("{nome}{}", match pan { 0 => ".L", 1000 => ".R", _ => "" }));
            let fila = in_fila(SUONI, SFUMA_A, v, u.a(t1 - t0));
            let fila = effetto(SUONI, u.a(t1 - t0), PAN, vec![fila], (LATO, DRITTA, &[(0, 1, pan as f32 / 1000.0)]));
            slots.push(slot(slots.len() as u32 + 1, &nome, i as u32 + 1, u, fila));
        }
    }

    /// Le tracce delle immagini, dal basso, coi rimandi alle riprese.
    fn immagini(&mut self, slots: &mut Vec<Ogg>) {
        let (film, c, (t0, t1)) = (self.film, self.s.fps, self.tratto);
        let dal = |t: Tempo| c.a(t - t0 + c.fot() / 2);
        let mut nomi = BTreeMap::new();
        let tratti = film.tratti(self.serie, 0, "v", t0, t1);
        let tracce: Vec<_> = film.tracce(self.serie).into_iter().rev().filter(|t| t.1.specie == "v").collect();
        for (i, (traccia, t)) in tracce.into_iter().enumerate() {
            let mut v: Vec<_> = tratti.iter().filter_map(|s| Some((s, film.get::<Pezzo>(s.pezzo).filter(|p| p.traccia == traccia)?))).collect();
            v.sort_by_key(|(s, _)| s.da);
            let mut fila: Vec<Clip> = vec![];
            for (s, p) in v {
                let (x, y) = (dal(s.da).max(fila.last().map_or(0, |c| if c.coda.as_ref().is_some_and(|b| b.quale != 0) { 0 } else { c.a })), dal(s.a));
                let Some(r) = film.get::<Ripresa>(p.fonte) else {
                    self.r.perso("titolo, colore o sequenza: resta un buco", &p.nome);
                    continue;
                };
                if y <= x {
                    continue;
                }
                self.r.pezzi += 1;
                let (mut b, ..) = capi(film, s.pezzo, p, (s.da, s.a), c, DRITTA);
                if let Some(b) = b[1].as_mut().filter(|b| b.quale == 0) {
                    // Di un'immagine che sparisce si dice quanto c'è di ciò che viene dopo.
                    b.sale = Bordo::solo(b.lungo, -p.esce_come).sale;
                }
                for q in b.iter().flatten().filter_map(|b| film.get::<Passaggio>(b.quale)).filter(|q| q.tipo != "dissolvenza") {
                    self.r.vicino("passaggio reso come dissolvenza", &q.tipo);
                }
                if p.valori.iter().any(|(x, _)| !matches!(x, Par::Volume | Par::Pan)) {
                    self.r.perso("posizione, scala e opacità", &p.nome);
                }
                // Di quale fotogramma della ripresa si tratta, al primo e dopo l'ultimo.
                let dove = |f: i64| c.a(p.quando(t0 + c.da(f)) + c.fot() / 100);
                let (da, a, mob) = (dove(x), dove(y), self.clip_vuota(p.fonte, r));
                let che = if p.velocita.0.is_empty() {
                    clip(IMMAGINI, y - x, &mob, VIDEO, da.max(0))
                } else {
                    if p.velocita.0.len() > 2 {
                        self.r.vicino("velocità variabile resa costante", &p.nome);
                    }
                    let quanti = (a - da).abs().max(1);
                    let v = (y - x) as f32 / if a < da { -quanti } else { quanti } as f32;
                    effetto(IMMAGINI, y - x, VELOCITA, vec![clip(IMMAGINI, quanti, &mob, VIDEO, da.min(a).max(0))], (RAPPORTO, DRITTA, &[(0, 1, v)]))
                };
                let [capo, coda] = b;
                fila.push(Clip { da: x, a: y, che, capo, coda });
            }
            if !fila.is_empty() {
                let nome = unico(&mut nomi, if t.nome.is_empty() { "Video" } else { &t.nome });
                slots.push(slot(slots.len() as u32 + 1, &nome, i as u32 + 1, c, in_fila(IMMAGINI, SFUMA_V, fila, dal(t1))));
            }
        }
    }
}

/// Quanto dura una ripresa; un'immagine ferma, quanto serve.
fn lunga(r: &Ripresa) -> Tempo {
    if r.lunga > 0 { r.lunga } else { 12 * 3600 * SECONDO }
}

/// Mette in fondo al nastro tutto il resto, e dà la testa del file (4096 byte). `dentro`: dove stanno i suoni che chiede
/// [`suoni`]; senza, le clip rimandano ai file delle riprese. `ora`: i secondi dal 1970.
pub fn chiudi(film: &Film, serie: Id, tratto: (Tempo, Tempo), ora: u64, nastro: &mut Nastro, dentro: Option<Vec<Dato>>) -> (Vec<u8>, Resoconto) {
    let (da, a) = tratto;
    let s = film.get::<Serie>(serie).cloned().unwrap_or_default();
    let (fps, u, pieno) = (s.fps, passo(film, serie, tratto), dentro.is_some());
    let mut x = Scrive { film, serie, tratto, u, ora: orologio(ora), mob: vec![], essenze: vec![], clip: BTreeMap::new(), nastri: BTreeMap::new(), nomi: BTreeMap::new(), r: Resoconto::default(), s };
    let seme = impasta(film.testo().bytes().chain([da, a, ora as i64, pieno as i64].into_iter().flat_map(i64::to_le_bytes)));
    let mut slots = vec![slot(1, "TC1", 1, fps, timecode(fps, fps.a(x.s.tc + da), fps.a(a - da), x.s.df && fps.salta()))];
    if let Some(d) = dentro {
        let v: Vec<(Suono, Dato)> = suoni(film, serie, tratto).into_iter().zip(d).collect();
        v.chunk_by(|a, b| a.0.pezzo == b.0.pezzo).for_each(|v| x.clip_piena(seme, v));
    } else {
        x.immagini(&mut slots);
    }
    x.suoni(&mut slots, pieno);
    let mia = |id: Id| film.get::<Traccia>(film.get::<Pezzo>(id).map_or(id, |p| p.traccia)).is_some_and(|t| t.serie == serie && (!pieno || t.specie == "a"));
    for (_, p) in film.tutti::<Pezzo>().filter(|(id, p)| p.spento && mia(*id)) {
        x.r.perso("pezzo spento", &p.nome);
    }
    for (_, e) in film.tutti::<Effetto>().filter(|(_, e)| !e.spento && (e.su == serie || mia(e.su))) {
        x.r.perso("effetto", if e.nome.is_empty() { &e.tipo } else { &e.nome });
    }
    let segni: Vec<Ogg> = film
        .tutti::<Segno>()
        .filter(|(_, g)| g.su == serie && (da..a).contains(&g.a))
        .map(|(_, g)| Ogg::nuovo(0x41).rif(0x201, SEGNI).n(0x601, fps.a(g.a - da)).testo(0x602, [&g.nome, " ", &g.nota].concat().trim()).u(0x6102, 1))
        .collect();
    if !segni.is_empty() {
        let fila = Ogg::nuovo(0x0f).rif(0x201, SEGNI).fila(0x1001, "Components", segni);
        slots.push(Ogg::nuovo(0x39).u(0x4801, slots.len() as u32 + 1).testo(0x4802, "Segni").uno(0x4803, "Segment", fila).u(0x4804, 1).b(0x4901, raz(fps.n as i32, fps.d as i32)));
    }
    let nome = if x.s.nome.is_empty() { film.titolo().nome } else { x.s.nome.clone() };
    x.mob(0x35, mob_id(seme, 0, serie), &nome, slots, |o| o.b(0x4408, uid(0x0d01_0102, 0x0101, 0x0700, SMPTE)));

    let versione = [0, 0, 1, 0, 0, 0, 0, 0, 1];
    let chi = Ogg::nuovo(0x30)
        .testo(0x3c01, "HaikuOS")
        .testo(0x3c02, "Moviola")
        .b(0x3c03, versione)
        .testo(0x3c04, "0.1.0")
        .b(0x3c05, uid(0x6d6f_7669, 0x6f6c, 0x6100, 0x8000_6861_696b_7500))
        .b(0x3c06, x.ora)
        .b(0x3c07, versione)
        .testo(0x3c08, "HaikuOS")
        .b(0x3c09, uid(seme as u32, (seme >> 32) as u16, (seme >> 48) as u16, 0x8000_6861_696b_7500));
    let contenuto = Ogg::nuovo(0x18).tanti(0x1901, "Mobs", 0x4401, x.mob).tanti(0x1902, "EssenceData", 0x2701, x.essenze);
    let definizioni = miniz_oxide::inflate::decompress_to_vec(DEFINIZIONI).unwrap_or_default();
    let [classi, dizionario] = <[Cartella; 2]>::try_from(srotola(&mut &definizioni[..]).dentro).unwrap_or_default();
    let testa = Ogg::nuovo(0x2f)
        .b(0x3b01, [0x49, 0x49])
        .b(0x3b02, x.ora)
        .uno(0x3b03, "Content", contenuto)
        .dentro(0x3b04, dizionario)
        .b(0x3b05, [1, 1])
        .fila(0x3b06, "Identifi-ionList", vec![chi])
        .u(0x3b07, 1)
        .b(0x3b09, uid(0x0d01_1201, 0x0100, 0, 0x060e_2b34_0401_0105));
    let mut radice = Ogg::nuovo(0).dentro(1, classi).uno(2, "Header", testa);
    radice.c.classe = uid(0xb3b3_98a5, 0x1c90, 0x11d4, 0x8053_0800_3621_0804);
    let voci: Vec<u16> = ELENCHI.iter().flat_map(|e| e.iter().copied().chain([0])).collect();
    let elenchi = [&[0x4c, ELENCHI.len() as u8, 0], &(voci.len() as u32).to_le_bytes()[..], &voci.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()].concat();
    radice.c.flussi.push(("referenced properties".into(), Dato::Qui(elenchi)));
    (nastro.chiudi(radice.chiudi(String::new())), x.r)
}

/// Le cartelle come le mette in fila `strumenti/aaf_vuoto.py`.
fn srotola(b: &mut &[u8]) -> Cartella {
    let prendi = |b: &mut &[u8], n: usize| {
        let (x, y) = b.split_at(n.min(b.len()));
        let x = x.to_vec();
        *b = y;
        x
    };
    let mut c = Cartella::default();
    while let [che @ 1..=2] = prendi(b, 1)[..] {
        let n = prendi(b, 1).first().map_or(0, |n| *n as usize);
        let nome = String::from_utf8_lossy(&prendi(b, n)).into_owned();
        if che == 1 {
            let classe = prendi(b, 16).try_into().unwrap_or_default();
            c.dentro.push(Cartella { nome, classe, ..srotola(b) });
        } else {
            let n = prendi(b, 2).iter().rev().fold(0, |n, x| n << 8 | *x as usize);
            c.flussi.push((nome, Dato::Qui(prendi(b, n))));
        }
    }
    c
}
