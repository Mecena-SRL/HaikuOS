//! Le funzioni "da studio" sopra il brano: traccia accordi e strisce di accordi,
//! Session Player (basso, tastiere, chitarra) che seguono gli accordi, sequencer a
//! passi, Live Loops (celle, scene, quantizzazione dell'avvio, esecuzione registrata
//! nell'arrangiamento), gruppi di tracce, campionatori da file (SF2, SFZ, Quick
//! Sampler), quantizzazione alla scala, assistente di mastering e suoneria.
use super::sound::{render_with, Bank};
use super::mano::{arco, chitarra, Aria, Corde, Mano, Presa, S};
use super::musicisti::{variante, Modo};
use super::{gen, plugin, Body, Kind, Note, Region, Song, Track, G};
use alloc::{format, string::String, vec, vec::Vec};
use prisma::audio::dsp::Loudness;
use prisma::Pcm;

// ------------------------------------------------------------ accordi

/// Un accordo della traccia accordi: da `at` (tick) fino al successivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    pub at: u32,
    pub root: u8,
    pub q: u8,
}

/// Qualità: suffisso, intervalli dalla fondamentale.
pub const QUALITIES: [(&str, &[u8]); 9] = [("", &[0, 4, 7]), ("m", &[0, 3, 7]), ("7", &[0, 4, 7, 10]), ("maj7", &[0, 4, 7, 11]), ("m7", &[0, 3, 7, 10]), ("sus4", &[0, 5, 7]), ("°", &[0, 3, 6]), ("sus2", &[0, 2, 7]), ("6", &[0, 4, 7, 9])];

/// Gli accordi con le corde a vuoto: fondamentale, qualità, tasti dalla corda grave.
const APERTI: [(u8, u8, &[u8; 6]); 15] = [
    (0, 0, b"x32010"), (0, 2, b"x32310"), (0, 3, b"x32000"), (7, 0, b"320033"), (7, 2, b"320001"), (7, 3, b"320002"), (2, 0, b"xx0232"), (2, 1, b"xx0231"),
    (2, 2, b"xx0212"), (2, 3, b"xx0222"), (2, 4, b"xx0211"), (2, 5, b"xx0233"), (2, 7, b"xx0230"), (5, 3, b"xx3210"), (7, 8, b"320000"),
];
/// Le forme da spostare col barré, qualità per qualità (`QUALITIES`): quella di Mi e quella di La.
const BARRE: [[&[u8; 6]; 2]; 9] = [
    [b"022100", b"x02220"], [b"022000", b"x02210"], [b"020100", b"x02020"], [b"021100", b"x02120"], [b"020000", b"x02010"], [b"022200", b"x02230"],
    [b"0120xx", b"x0121x"], [b"024400", b"x02200"], [b"022120", b"x02222"],
];

const NAMES: [&str; 12] = ["Do", "Do#", "Re", "Mib", "Mi", "Fa", "Fa#", "Sol", "Lab", "La", "Sib", "Si"];

impl Chord {
    pub fn name(&self) -> String {
        format!("{}{}", NAMES[self.root as usize % 12], QUALITIES[self.q as usize % QUALITIES.len()].0)
    }
    pub fn intervals(&self) -> &'static [u8] {
        QUALITIES[self.q as usize % QUALITIES.len()].1
    }
    /// Note dell'accordo dalla prima fondamentale sopra `base`, `n` voci (rivolto stretto).
    pub fn voicing(&self, base: u8, n: usize) -> Vec<u8> {
        let iv = self.intervals();
        let root = base + (self.root + 12 - base % 12) % 12;
        (0..n).map(|i| root + iv[i % iv.len()] + 12 * (i / iv.len()) as u8).collect()
    }
    /// L'accordo nel rivolto che muove meno le dita da come stavano (`prima`), una voce per nota.
    fn rivolto(&self, prima: &[u8]) -> Vec<u8> {
        vicino(self.root, self.intervals(), prima)
    }
    /// Come lo prende la mano sinistra di un chitarrista: aperto se si può, se no col barré più vicino al capotasto.
    pub fn corde(&self) -> Corde {
        const VUOTE: Corde = [40, 45, 50, 55, 59, 64];
        let (mi, la) = ((self.root + 8) % 12, (self.root + 3) % 12);
        let (forma, tasto) = match APERTI.iter().find(|a| (a.0, a.1) == (self.root, self.q)) {
            Some(a) => (a.2, 0),
            None if mi <= la => (BARRE[self.q as usize % BARRE.len()][0], mi),
            None => (BARRE[self.q as usize % BARRE.len()][1], la),
        };
        core::array::from_fn(|q| if forma[q] == b'x' { 0 } else { VUOTE[q] + tasto + forma[q] - b'0' })
    }
    /// Fondamentale, quinta e ottava sulle corde gravi: il power chord.
    fn quinta(&self) -> Corde {
        let (mi, la) = ((self.root + 8) % 12, (self.root + 3) % 12);
        if mi <= la { [40 + mi, 47 + mi, 52 + mi, 0, 0, 0] } else { [0, 45 + la, 52 + la, 57 + la, 0, 0] }
    }
    /// Fondamentale più vicina a `around` (per le linee di basso).
    pub fn bass(&self, around: u8) -> u8 {
        let r = around - around % 12 + self.root;
        if r > around + 6 { r - 12 } else if r + 6 < around { r + 12 } else { r }
    }
}

/// Le note `iv` sopra `root`, nel rivolto più vicino a `prima`.
pub(super) fn vicino(root: u8, iv: &[u8], prima: &[u8]) -> Vec<u8> {
    (52..64u8).filter_map(|giu| {
        let i = iv.iter().position(|v| (root + v) % 12 == giu % 12)?;
        Some((i..i + iv.len()).map(|k| giu + iv[k % iv.len()] + 12 * (k / iv.len()) as u8 - iv[i]).collect::<Vec<u8>>())
    }).min_by_key(|v| v.iter().zip(prima).map(|(a, b)| a.abs_diff(*b) as u32).sum::<u32>()).unwrap_or_default()
}

/// Le sette triadi della tonalità, come le strisce di accordi delle Smart Instrument.
pub fn diatonic(key: u8, minor: bool) -> [Chord; 7] {
    let sc: [u8; 7] = if minor { [0, 2, 3, 5, 7, 8, 10] } else { [0, 2, 4, 5, 7, 9, 11] };
    core::array::from_fn(|d| {
        let (a, b, c) = (sc[d], sc[(d + 2) % 7] + if d + 2 >= 7 { 12 } else { 0 }, sc[(d + 4) % 7] + if d + 4 >= 7 { 12 } else { 0 });
        let q = match (b - a, c - a) {
            (3, 7) => 1,
            (3, 6) => 6,
            _ => 0,
        };
        Chord { at: 0, root: (key + a) % 12, q }
    })
}

/// Grado in numeri romani (I, ii, V...) di un accordo nella tonalità, se c'è.
pub fn roman(key: u8, minor: bool, c: &Chord) -> Option<String> {
    let d = diatonic(key, minor).iter().position(|x| x.root == c.root)?;
    let r = ["I", "II", "III", "IV", "V", "VI", "VII"][d];
    Some(if matches!(c.q, 1 | 4 | 6) { r.to_lowercase() } else { r.into() })
}

/// Accordo in vigore al tick `t`: quello della traccia accordi o il giro della
/// tonalità (I–V–vi–IV, in minore i–VI–III–VII) battuta per battuta.
pub fn chord_at(song: &Song, t: u32) -> Chord {
    if let Some(c) = song.chords.iter().rev().find(|c| c.at <= t).or(song.chords.first()) {
        return *c;
    }
    let d = diatonic(song.key, song.minor);
    let prog = if song.minor { [0, 5, 2, 6] } else { [0, 4, 5, 3] };
    d[prog[(t / song.bar()) as usize % 4]]
}

/// Accordi da testo: "Do Lam Fa Sol" o con le battute "1:Do 3:Lam" (una battuta l'uno).
pub fn parse_chords(song: &Song, s: &str) -> Result<Vec<Chord>, String> {
    let mut out = Vec::new();
    for (i, w) in s.split_whitespace().enumerate() {
        let (bar, name) = match w.split_once(':') {
            Some((b, n)) => (b.parse::<u32>().map_err(|_| format!("battuta? {w}"))?.max(1) - 1, n),
            None => (i as u32, w),
        };
        out.push(parse_chord(name).map(|(root, q)| Chord { at: bar * song.bar(), root, q }).ok_or_else(|| format!("accordo sconosciuto / unknown chord: {name}"))?);
    }
    out.sort_by_key(|c| c.at);
    Ok(out)
}

/// "Lam7" → (9, m7), "Fa#" → (6, maggiore), "Sib6", "Si°".
pub fn parse_chord(s: &str) -> Option<(u8, u8)> {
    let low = s.to_lowercase();
    let roots = [("do#", 1), ("reb", 1), ("re#", 3), ("mib", 3), ("fa#", 6), ("solb", 6), ("sol#", 8), ("lab", 8), ("la#", 10), ("sib", 10), ("do", 0), ("re", 2), ("mi", 4), ("fa", 5), ("sol", 7), ("la", 9), ("si", 11)];
    let (pre, root) = roots.iter().find(|(p, _)| low.starts_with(p))?;
    let rest = &low[pre.len()..];
    let q = QUALITIES.iter().enumerate().rev().find(|(_, (suf, _))| rest == suf.to_lowercase() || (rest == "min" && *suf == "m") || (rest == "dim" && *suf == "°"))?.0;
    Some((*root as u8, q as u8))
}

// ------------------------------------------------------------ Session Player

/// Session Player di una regione: strumento (0 basso, 1 tastiere, 2 chitarra), stile
/// (`STYLES`), complessità e intensità (0..=100).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Player {
    pub kind: u8,
    pub style: u8,
    pub x: u8,
    pub y: u8,
    pub modo: Modo,
}

/// Stili: (strumento, nome, descrizione).
pub const STYLES: [(u8, &str, &str); 13] = [
    (0, "Tonico", "Fondamentali sul battere, solido."),
    (0, "Groove", "Ottave e note di passaggio pop."),
    (0, "Walking", "Quarti che camminano, jazz."),
    (0, "Funk", "Sedicesimi sincopati e note morte."),
    (1, "Accordi", "Accordi pieni a ogni battuta."),
    (1, "Ballata", "Basso a sinistra, accordi spezzati."),
    (1, "Pop", "Ottavi ritmici con le spinte."),
    (1, "Arpeggio", "Arpeggi in ottavi o sedicesimi."),
    (2, "Pennata", "Pennate su e giù da cantautore."),
    (2, "Arpeggio", "Fingerpicking dolce."),
    (2, "Power", "Power chord in ottavi, rock."),
    (2, "Reggae", "Colpi in levare."),
    (1, "Tenuto", "Note lunghe legate: archi, organi e tappeti."),
];

pub const PLAYERS: [&str; 3] = ["Basso", "Tastiere", "Chitarra"];

impl Player {
    pub fn new(kind: u8) -> Player {
        Player { kind: kind.min(2), style: STYLES.iter().position(|s| s.0 == kind.min(2)).unwrap_or(0) as u8, x: 45, y: 60, modo: Modo::default() }
    }
    pub fn style_name(&self) -> &'static str {
        STYLES[self.style as usize % STYLES.len()].1
    }
}

/// Che cosa suonano, stile per stile (`STYLES`), un sedicesimo per lettera: due battute tranquille e due piene.
/// - Tutti: `-` la nota continua, `.` niente.
/// - Basso: `R` fondamentale, `3` terza, `5` quinta, `8` ottava, `n` verso l'accordo dopo, `x` colpo muto.
/// - Tastiere: `X` due mani, `B` la sinistra, `b` la sua quinta, `C` la destra, `c` la destra piano, `1`-`4` le sue dita.
/// - Chitarra: vedi `mano::chitarra`.
static PARTI: [[&[u8; 16]; 4]; 13] = [
    [b"R-------R-R-----", b"R-------R---5-n-", b"R-----R-R---R-R-", b"R-----R-R---5-nn"],
    [b"R-----.xR-R---5-", b"R-R---..R-.x8-n-", b"R--xR-5-R-8-5-n-", b"R-R---8-R-.xR-nn"],
    [b"R---3---5---n---", b"8---5---3---n---", b"R---3---5--xn---", b"R---5--x8---5-n-"],
    [b"R..xR-....8-.xn-", b"R..xR-.xR..x8.n-", b"R.x8.xR-.x5.8xn-", b"R..xR.x8.xR-5.nn"],
    [b"X---------------", b"X---------c-----", b"X-----c-X-------", b"X-----c---c-c---"],
    [b"X...1.2.3...2...", b"X...2.3.b...1.2.", b"B.1.2.3.b.3.2.1.", b"B.2.3.1.b.2.3.2."],
    [b"X---c---B---c---", b"X---c--cB---c-c-", b"X--c--C-B--c--C-", b"X--c--C-B-cC--c-"],
    [b"B.1.2.3.2.1.2.3.", b"B.1.2.3.b.3.2.1.", b"B123b321B123b323", b"B213b213B123b321"],
    [b"D...d.u..ud.D.u.", b"D...D.u..u.uD.du", b"D.duD..u..duD.du", b"D..uD.du.uduD..u"],
    [b"P..32.1.p.3.2.3.", b"P.3.2...p..3.1..", b"P..32.1.p.3.2.31", b"P.3.21..p..3.12."],
    [b"D.D.D.D.D.D.D.D.", b"D.D.D.DD.D.D.D.D", b"D.DDD.DDD.DDD.DD", b"D..D..D.D..D.DDD"],
    [b"..d...d...d...d.", b"..d...d...d...du", b"..du..d...du..d.", b"..du..du..du..du"],
    [b"X---------------"; 4],
];

/// Il tempo che si sente nella regione `r`, sedicesimo per sedicesimo: quello del batterista che suona lì.
pub(super) fn tempo(song: &Song, r: &Region) -> Aria {
    let mut arie: Vec<(*const Presa, Aria)> = Vec::new();
    Aria((0..=r.len.div_ceil(S)).map(|s| {
        let at = r.at + s * S;
        let Some((p, b)) = gen::guida(song, at) else { return Aria::GRIGLIA };
        let i = arie.iter().position(|a| a.0 == p as *const Presa).unwrap_or_else(|| {
            arie.push((p, p.aria()));
            arie.len() - 1
        });
        arie[i].1.qui(b, at % song.bar() / S)
    }).collect())
}

/// La nota che porta a `dopo` venendo da `da`: `passi` gradi della scala prima di arrivarci.
fn verso(song: &Song, da: u8, dopo: u8, passi: u32) -> u8 {
    let scala: [u8; 7] = if song.minor { [0, 2, 3, 5, 7, 8, 10] } else { [0, 2, 4, 5, 7, 9, 11] };
    let giu = da > dopo;
    (0..passi).fold(dopo, |k, _| (1..4).map(|i| if giu { k + i } else { k - i }).find(|k| scala.contains(&((k + 12 - song.key % 12) % 12))).unwrap_or(k))
}

/// Note del Session Player sulla regione `r` (tick relativi all'inizio della regione): la parte la scrive lo stile, il
/// tempo lo dà il batterista, e ognuno ci arriva a modo suo.
pub fn session_notes(song: &Song, r: &Region, p: &Player) -> Vec<Note> {
    let stile = p.style as usize % STYLES.len();
    let aria = if p.modo.segue { tempo(song, r) } else { Aria([Aria::GRIGLIA].into()) };
    let (bar, forza, voce) = (song.bar(), 45.0 + p.y as f32 * 0.6, if p.modo.spazio { song.canta(r.at, r.end()) } else { Vec::new() });
    let passi = r.len.div_ceil(S);
    // La lettera di ogni sedicesimo; ogni quattro battute si cambia qualcosa. Un accordo nuovo si suona comunque.
    let accordo = |s: u32| chord_at(song, r.at + s * S);
    let lettera = |s: u32| {
        let (b, q) = ((r.at + s * S) / bar % 4, s * S % bar / S % 16);
        // Sotto la voce si suona di meno.
        let x = if voce.iter().any(|v| (v.0..v.1).contains(&(r.at + s * S))) { p.x.min(30) } else { p.x };
        let parte = PARTI[stile][match p.modo.idea {
            0 => (if x > 60 { 2 } else { 0 }) + if b == 3 && x > 30 { 3 - 2 * (x > 60) as usize } else { b as usize % 2 },
            i => variante(i, x, b, q),
        }];
        match parte[q as usize] {
            b'-' | b'.' if q > 0 && s > 0 && accordo(s) != accordo(s - 1) && stile != 11 => [b'R', b'X', b'D'][STYLES[stile].0 as usize],
            c => c,
        }
    };
    let mut v = if STYLES[stile].0 == 2 {
        let mano: Vec<(Corde, u8)> = (0..passi).map(|s| (if stile == 10 { accordo(s).quinta() } else { accordo(s).corde() }, lettera(s))).collect();
        let mut v = chitarra(&aria, Mano(1 + p.style as u32, -4, 7.0, 6.0), 0, 0, &mano, forza - 8.0);
        if stile >= 10 {
            // Il palmo sulle corde, o le dita che si alzano: colpi corti.
            v.iter_mut().for_each(|n| n.len = n.len.min(if stile == 10 { S * 7 / 4 } else { S }));
        }
        v
    } else if STYLES[stile].0 == 1 {
        tastiera(&aria, stile, passi, forza - 6.0, &accordo, &lettera)
    } else {
        let io = Mano(3, 5, 4.0, 5.0);
        (0..passi).filter_map(|s| {
            let (c, at) = (lettera(s), s * S);
            let (b, a) = (accordo(s).bass(34), accordo(s));
            let key = match c {
                b'R' | b'x' => b,
                b'3' => b + a.intervals()[1],
                b'5' if b > 33 => b + a.intervals()[2] - 12,
                b'5' => b + a.intervals()[2],
                b'8' => b + 12,
                b'n' => verso(song, b, accordo((at / bar + 1) * bar / S).bass(34), 1 + (s + 1 < passi && lettera(s + 1) == b'n') as u32),
                _ => return None,
            };
            let muto = c == b'x';
            let dura = (s + 1..passi).take_while(|&q| lettera(q) == b'-').count() as u32 + 1;
            let f = forza + 6.0 * arco(r.at + at) + if at % bar == 0 { 5.0 } else if muto { -38.0 } else if s % 4 != 0 { -5.0 } else { 0.0 };
            Some(Note { at: io.quando(&aria, at, 0, 0), len: if muto { S / 5 } else { dura * S - S / 6 }, key: key.max(28), vel: io.forza(f, at, 0, 5.0) })
        }).collect()
    };
    v.retain(|n| n.at < r.len);
    v.iter_mut().for_each(|n| n.len = n.len.min(r.len - n.at));
    v.sort_by_key(|n| (n.at, n.key));
    v
}

/// Le due mani sulla tastiera: la destra cerca il rivolto più vicino, il canto sta sopra, e il pedale si cambia a ogni
/// accordo.
fn tastiera(aria: &Aria, stile: usize, passi: u32, forza: f32, accordo: &dyn Fn(u32) -> Chord, lettera: &dyn Fn(u32) -> u8) -> Vec<Note> {
    // Chi tiene le note lunghe parte un poco prima, perché il suono ci mette a uscire, e quelle in comune non le ribatte.
    let tenuto = stile == 12;
    let io = if tenuto { Mano(44, -30, 14.0, 12.0) } else { Mano(5, -2, 9.0, 7.0) };
    let (mut v, mut destra, mut prima): (Vec<Note>, Vec<u8>, _) = (Vec::new(), vec![57, 60, 64, 67], None);
    for s in 0..passi {
        let (a, c, at) = (accordo(s), lettera(s), s * S);
        if prima != Some((a.root, a.q)) {
            (destra, prima) = (a.rivolto(&destra), Some((a.root, a.q)));
        }
        // Col pedale si tiene fino all'accordo dopo; nel pop fino al colpo dopo.
        let fine = (s + 1..passi).find(|&q| if stile == 6 { !matches!(lettera(q), b'-' | b'.') } else { accordo(q) != a }).unwrap_or(passi);
        let fine = io.quando(aria, fine * S, 0, 0) + if stile == 6 { 0 } else { 60 };
        let mut nota = |key: u8, f: f32, i: u32| {
            let da = io.quando(aria, at, 0, i) + 4 * i;
            if let Some(n) = v.iter_mut().rev().take(12).find(|n: &&mut Note| tenuto && n.key == key && n.end() + S > da) {
                n.len = fine.saturating_sub(n.at);
                return;
            }
            // Un tasto ribattuto prima si alza.
            v.iter_mut().rev().take(24).filter(|n: &&mut Note| n.key == key && n.end() > da).for_each(|n| n.len = da.saturating_sub(n.at + 6).max(6));
            v.push(Note { at: da, len: fine.saturating_sub(da).max(S / 2), key, vel: io.forza(forza + 7.0 * arco(at) + f, at, i, 4.0) });
        };
        let (basso, forte) = (a.bass(43), if s % 16 == 0 { 4.0 } else { 0.0 });
        if matches!(c, b'X' | b'B') {
            nota(basso, forte - 4.0, 0);
            if !tenuto {
                nota(basso - 12, forte - 8.0, 1);
            }
        }
        match c {
            b'b' => nota(basso + a.intervals()[2], -10.0, 0),
            b'X' | b'C' | b'c' => {
                let piano = if c == b'c' { -13.0 } else { 0.0 };
                (0..destra.len()).for_each(|i| nota(destra[i], piano + forte + if i + 1 == destra.len() { 3.0 } else { -7.0 }, 2 + i as u32));
            }
            b'1'..=b'4' => nota(destra[(c - b'1') as usize % destra.len()] + 12, -6.0, 2),
            _ => {}
        }
    }
    v
}

// ------------------------------------------------------------ sequencer a passi

/// Sequencer a passi: ventiquattresimi di movimento per passo (6 = sedicesimo), numero di passi, righe (nota, intensità
/// per passo; 0 = spento).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Steps {
    pub grid: u8,
    pub len: u8,
    pub rows: Vec<(u8, Vec<u8>)>,
}

impl Steps {
    /// Schema di batteria di partenza: cassa, rullante, charleston chiuso e aperto, battimani.
    pub fn drums() -> Steps {
        let row = |key: u8, pat: &[u8; 16]| (key, pat.iter().map(|&c| match c {
            b'X' => 110,
            b'x' => 75,
            _ => 0,
        }).collect());
        Steps { grid: 6, len: 16, rows: vec![row(36, b"X......xX.x....."), row(38, b"....X.......X..x"), row(42, b"x.x.x.x.x.x.x.xX"), row(46, b"..............x."), row(39, b"................")] }
    }
    pub fn notes(&self, len: u32) -> Vec<Note> {
        let passo = self.grid as u32 * G;
        let cycle = passo * self.len as u32;
        let mut v = Vec::new();
        let mut at = 0;
        while at < len && cycle > 0 {
            for (key, vels) in &self.rows {
                for (i, &vel) in vels.iter().enumerate() {
                    let t = at + i as u32 * passo;
                    if vel > 0 && t < len {
                        v.push(Note::new(t as i64, ((passo - G) as i64).max(1), *key as i64, vel as i64));
                    }
                }
            }
            at += cycle;
        }
        v.sort_by_key(|n| (n.at, n.key));
        v
    }
}

// ------------------------------------------------------------ campionatori, gruppi

/// Strumento a campioni da file: nome, percorso (`.sf2`, `.sfz` o audio per il Quick
/// Sampler), preset del SoundFont, nota radice del Quick Sampler (0 = trovala) e loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sampler {
    pub name: String,
    pub path: String,
    pub preset: u16,
    pub root: u8,
    pub looped: bool,
}

impl Sampler {
    pub fn kind(&self) -> &'static str {
        let p = self.path.to_lowercase();
        if p.ends_with(".sf2") {
            "SoundFont"
        } else if p.ends_with(".sfz") {
            "SFZ"
        } else {
            "Quick Sampler"
        }
    }
}

/// Gruppo di tracce (Track Stack): identificatore, nome, aperto, volume del gruppo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stack {
    pub id: u8,
    pub name: String,
    pub open: bool,
    pub vol: u8,
}

/// Raggruppa le tracce `ids` in un nuovo gruppo; ritorna il suo identificatore.
pub fn stack(song: &mut Song, ids: &[usize], name: &str) -> u8 {
    let id = (1..=255).find(|i| !song.stacks.iter().any(|s| s.id == *i)).unwrap_or(255);
    song.stacks.push(Stack { id, name: name.into(), open: true, vol: 80 });
    for &i in ids {
        if let Some(t) = song.tracks.get_mut(i) {
            t.stack = id;
        }
    }
    id
}

/// Guadagno del gruppo di una traccia (1 se non è in un gruppo).
pub fn stack_gain(song: &Song, t: &Track) -> f32 {
    song.stacks.iter().find(|s| s.id == t.stack && t.stack > 0).map_or(1.0, |s| super::sound::gain(s.vol))
}

// ------------------------------------------------------------ Live Loops

/// Una cella della griglia: traccia, scena, il suo contenuto (una regione che si ripete).
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub track: u8,
    pub scene: u8,
    pub region: Region,
}

/// Griglia Live Loops: quantizzazione dell'avvio (0 battuta, 1 battito, 2 subito),
/// scene e celle.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub quant: u8,
    pub scenes: u8,
    pub cells: Vec<Cell>,
}

impl Default for Live {
    fn default() -> Live {
        Live { quant: 0, scenes: 4, cells: Vec::new() }
    }
}

impl Live {
    pub fn cell(&self, track: usize, scene: usize) -> Option<&Cell> {
        self.cells.iter().find(|c| c.track as usize == track && c.scene as usize == scene)
    }
    /// Tick in cui parte una cella lanciata al tick `t`.
    pub fn launch_at(&self, song: &Song, t: u32) -> u32 {
        let q = match self.quant {
            0 => song.bar(),
            1 => song.beat(),
            _ => 1,
        };
        t.div_ceil(q) * q
    }
    /// Riempie la griglia con le regioni del brano: una scena per sezione.
    pub fn from_song(song: &Song) -> Live {
        let bar = song.bar();
        let mut cells = Vec::new();
        let marks: Vec<(u32, u32)> = if song.markers.is_empty() { vec![(0, song.bars().min(8))] } else { song.markers.iter().map(|m| (m.at, m.len)).collect() };
        let mut scene = 0u8;
        for (at, _) in marks.iter().take(8) {
            for (ti, t) in song.tracks.iter().enumerate() {
                if let Some(r) = t.regions.iter().find(|r| r.at == at * bar) {
                    let mut r = r.clone();
                    r.at = 0;
                    cells.push(Cell { track: ti as u8, scene, region: r });
                }
            }
            scene += 1;
        }
        Live { quant: 0, scenes: scene.max(4), cells }
    }
}

/// Il brano che suona la griglia: ogni traccia ripete la sua cella attiva (`active[t]` =
/// scena) a partire dal tick `from`, per `bars` battute.
pub fn live_song(song: &Song, active: &[Option<u8>], from: u32, bars: u32) -> Song {
    let mut s = song.clone();
    let bar = s.bar();
    for (ti, t) in s.tracks.iter_mut().enumerate() {
        t.regions.clear();
        let Some(c) = active.get(ti).copied().flatten().and_then(|sc| song.live.cell(ti, sc as usize)) else { continue };
        let len = c.region.len.max(1);
        let mut at = from / len * len;
        while at < from + bars * bar {
            let mut r = c.region.clone();
            r.at = at;
            t.regions.push(r);
            at += len;
        }
    }
    s.cycle_on = false;
    s
}

/// Esecuzione nell'arrangiamento: le scene in ordine (scena, battute) diventano regioni
/// e sezioni del brano.
pub fn perform(song: &mut Song, order: &[(u8, u32)]) {
    let bar = song.bar();
    let mut at = 0;
    for t in song.tracks.iter_mut() {
        t.regions.clear();
    }
    song.markers.clear();
    for &(sc, bars) in order {
        let len = bars.max(1) * bar;
        for c in song.live.cells.iter().filter(|c| c.scene == sc) {
            if let Some(t) = song.tracks.get_mut(c.track as usize) {
                let mut r = c.region.clone();
                r.at = at;
                r.len = len;
                t.regions.push(r);
            }
        }
        let name = super::SECTIONS.get(sc as usize).copied().unwrap_or("Scena");
        song.markers.push(super::Marker { at: at / bar, len: bars.max(1), name: name.into() });
        at += len;
    }
}

// ------------------------------------------------------------ editing

/// Porta le note di una regione MIDI nella scala del brano.
pub fn scale_quantize(song: &mut Song, t: usize, r: usize) {
    let sc = song.scale();
    let key = song.key;
    if let Some(Body::Midi(n)) = song.tracks.get_mut(t).and_then(|t| t.regions.get_mut(r)).map(|r| &mut r.body) {
        for n in n.iter_mut() {
            n.key = plugin::snap(n.key, key, &sc);
        }
    }
}

// ------------------------------------------------------------ mastering

/// Obiettivi dell'assistente: nome, loudness integrata (LUFS), carattere.
pub const MASTER_STYLES: [(&str, f32); 4] = [("Bilanciato", -14.0), ("Caldo", -14.0), ("Brillante", -13.0), ("Potente", -10.0)];

/// Esito dell'assistente: loudness prima e dopo, picco, correzioni.
#[derive(Debug, Clone, PartialEq)]
pub struct MasterReport {
    pub before: f32,
    pub after: f32,
    pub peak_db: f32,
    pub eq: [f32; 3],
    pub gain: f32,
}

/// Energia relativa (dB) di gravi (<200 Hz), medi e acuti (>4 kHz).
fn balance(p: &Pcm) -> [f32; 3] {
    use prisma::audio::math::{exp, to_db};
    let rate = p.rate as f32;
    let (kl, kh) = (1.0 - exp(-core::f32::consts::TAU * 200.0 / rate), 1.0 - exp(-core::f32::consts::TAU * 4000.0 / rate));
    let (mut lo, mut mid) = (0.0f32, 0.0f32);
    let mut e = [1e-12f64; 3];
    for c in p.data.chunks(2) {
        let x = (c[0] as f32 + c[c.len() - 1] as f32) / 65536.0;
        lo += (x - lo) * kl;
        mid += (x - mid) * kh;
        e[0] += (lo * lo) as f64;
        e[1] += ((mid - lo) * (mid - lo)) as f64;
        e[2] += ((x - mid) * (x - mid)) as f64;
    }
    let tot = e.iter().sum::<f64>();
    core::array::from_fn(|i| to_db((e[i] / tot) as f32) * 0.5)
}

fn lufs(p: &Pcm) -> (f32, f32) {
    let mut l = Loudness::new(p.rate, 2);
    l.push_pcm(p);
    (l.integrated(), l.peak())
}

/// Assistente di mastering: misura il mix, corregge l'equilibrio tonale (±4 dB),
/// comprime con dolcezza e porta la loudness all'obiettivo con il limitatore a -1 dBTP.
/// Scrive la catena sul master, ne riporta il volume a 0 dB e ritorna il resoconto.
pub fn master(song: &mut Song, bank: &mut Bank, style: usize) -> MasterReport {
    let (name, target) = MASTER_STYLES[style.min(MASTER_STYLES.len() - 1)];
    let rate = 22_050;
    song.master.fxs.retain(|s| !matches!(s.id.as_str(), "eq" | "comp" | "limiter"));
    // Il volume del master sta dopo il limitatore: abbassato, costringerebbe a schiacciare il brano per arrivare all'obiettivo.
    song.master.vol = 80;
    let dry = render_with(song, rate, bank);
    let (before, _) = lufs(&dry);
    let bal = balance(&dry);
    // equilibrio di riferimento di un mix pop (gravi, medi, acuti relativi) più il carattere
    let tilt = match name {
        "Caldo" => [1.5, 0.0, -1.5],
        "Brillante" => [-0.5, 0.0, 2.0],
        "Potente" => [1.0, 0.0, 1.0],
        _ => [0.0; 3],
    };
    let refb = [-3.5, -1.8, -12.0];
    let eq: [f32; 3] = core::array::from_fn(|i| ((refb[i] - bal[i]) * 0.5 + tilt[i]).clamp(-4.0, 4.0));
    let mut e = plugin::Slot::new("eq").unwrap_or_else(|| unreachable!());
    e.vals = vec![30.0, eq[0], 0.0, eq[1] * 0.5, eq[2], 0.0];
    let mut c = plugin::Slot::new("comp").unwrap_or_else(|| unreachable!());
    c.vals = vec![-20.0, if name == "Potente" { 3.0 } else { 2.0 }, 20.0, 180.0, 2.0];
    let mut lim = plugin::Slot::new("limiter").unwrap_or_else(|| unreachable!());
    let mut gain = 0.0f32;
    let mut after = before;
    let mut peak = 0.0;
    // tre passate: ognuna impara quanto rende un dB in più, perché il limitatore ne mangia una parte
    let mut yields = 1.0f32;
    for _ in 0..3 {
        let (was, had) = (gain, after);
        gain = (gain + (target - after) / yields).clamp(0.0, 18.0);
        lim.vals = vec![gain, -1.0, 80.0];
        song.master.fxs = vec![e.clone(), c.clone(), lim.clone()];
        let wet = render_with(song, rate, bank);
        (after, peak) = lufs(&wet);
        if gain - was > 0.1 {
            yields = ((after - had) / (gain - was)).clamp(0.3, 1.0);
        }
    }
    MasterReport { before, after, peak_db: peak, eq, gain }
}

// ------------------------------------------------------------ suoneria

/// Suoneria: 30 secondi dal ritornello (o dall'inizio), con dissolvenze.
pub fn ringtone(song: &Song, bank: &mut Bank, rate: u32) -> Pcm {
    let bar = song.bar();
    let end = song.tracks.iter().flat_map(|t| t.regions.iter().map(|r| r.end())).max().unwrap_or(0);
    let from = song.markers.iter().find(|m| m.name.starts_with("Ritornello") && m.at * bar + 4 * bar < end).map_or(0, |m| m.at * bar);
    let mut s = song.clone();
    s.cycle_on = false;
    for t in s.tracks.iter_mut() {
        t.regions.retain(|r| r.end() > from);
        for r in t.regions.iter_mut() {
            if r.at < from {
                // la parte prima dell'inizio si taglia (le note restano allineate)
                let cut = from - r.at;
                if let Body::Midi(n) = &mut r.body {
                    n.retain(|n| n.at >= cut);
                    n.iter_mut().for_each(|n| n.at -= cut);
                }
                (r.at, r.len) = (from, r.len - cut);
            }
            r.at -= from;
        }
    }
    s.markers.clear();
    let mut p = render_with(&s, rate, bank);
    let n = (rate as usize * 30).min(p.data.len() / 2);
    p.data.truncate(n * 2);
    let (fi, fo) = (rate as usize / 2, rate as usize * 2);
    for f in 0..n {
        let g = (f as f32 / fi as f32).min((n - f) as f32 / fo as f32).min(1.0);
        p.data[2 * f] = (p.data[2 * f] as f32 * g) as i16;
        p.data[2 * f + 1] = (p.data[2 * f + 1] as f32 * g) as i16;
    }
    p
}

/// Nuova traccia con un Session Player su tutto il brano (o 8 battute).
pub fn add_session(song: &mut Song, kind: u8) -> usize {
    let patch = super::sound::patch(["Basso elettrico", "Pianoforte a coda", "Chitarra acustica"][kind.min(2) as usize]);
    let t = song.add_track(Kind::Inst, Some(patch));
    let bars = song.bars().max(8);
    let p = Player::new(kind);
    song.tracks[t].name = format!("{} (sessione)", PLAYERS[p.kind as usize]);
    let bar = song.bar();
    song.tracks[t].regions.push(Region::new(0, bars * bar, p.style_name(), Body::Session(p)));
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diapason::{Region, TEMPLATES, TPQ};

    #[test]
    fn chords_names_and_strips() {
        let d = diatonic(0, false);
        assert_eq!(d.iter().map(Chord::name).collect::<Vec<_>>(), ["Do", "Rem", "Mim", "Fa", "Sol", "Lam", "Si°"]);
        assert_eq!(diatonic(9, true)[0].name(), "Lam");
        assert_eq!(parse_chord("Lam7"), Some((9, 4)));
        assert_eq!(parse_chord("fa#"), Some((6, 0)));
        assert_eq!(parse_chord("Sib6"), Some((10, 8)));
        assert_eq!(parse_chord("Xyz"), None);
        let s = Song::default();
        let c = parse_chords(&s, "Do Lam 4:Fa").unwrap();
        assert_eq!((c[1].at, c[2].at, c[2].root), (4 * TPQ, 12 * TPQ, 5));
        assert_eq!(Chord { at: 0, root: 7, q: 2 }.voicing(48, 4), [55, 59, 62, 65]);
        assert_eq!(roman(0, false, &c[1]).as_deref(), Some("vi"));
    }

    #[test]
    fn session_players_follow_the_chords() {
        let mut s = Song::default();
        s.chords = parse_chords(&s, "Do Fa Sol Do").unwrap();
        for (i, st) in STYLES.iter().enumerate() {
            let p = Player { style: i as u8, x: 70, ..Player::new(st.0) };
            let r = Region::new(0, 16 * TPQ, "s", Body::Session(p));
            let n = session_notes(&s, &r, &p);
            assert!(n.len() >= 4, "{}", st.1);
            assert!(n.iter().all(|n| n.end() <= 16 * TPQ), "{}", st.1);
            // sul primo battito della seconda battuta la nota più grave è dell'accordo (Fa)
            let low = n.iter().filter(|n| (4 * TPQ - S / 2..5 * TPQ).contains(&n.at)).map(|n| n.key).min();
            assert!(low.is_some_and(|k| [5, 9, 0].contains(&(k % 12))) || st.1 == "Tenuto", "{}: {low:?}", st.1);
        }
    }

    #[test]
    fn players_follow_the_drummer_and_the_hand() {
        // L'ottavo in levare: con una macchina sta a metà del battito, col jazz di Bruno sull'ultima terzina.
        let levare = |who| {
            let mut s = Song::default();
            s.add_track(Kind::Drummer, None);
            s.tracks[0].regions.push(Region::new(0, 32 * TPQ, "b", Body::Drums(crate::diapason::Groove { who, ..Default::default() })));
            let p = Player { style: 1, x: 70, ..Player::new(0) };
            let v = session_notes(&s, &Region::new(0, 32 * TPQ, "s", Body::Session(p)), &p);
            v.iter().filter(|n| (440..540).contains(&(n.at % TPQ))).count()
        };
        assert!(levare(4) > 8 && levare(6) == 0, "{} {}", levare(4), levare(6));
        // Il Do aperto e il Fa col barré; il La minore dopo il Fa muove un dito solo.
        let (c, f, am) = (Chord { at: 0, root: 0, q: 0 }, Chord { at: 0, root: 5, q: 0 }, Chord { at: 0, root: 9, q: 1 });
        assert_eq!((c.corde(), f.corde()), ([0, 48, 52, 55, 60, 64], [41, 48, 53, 57, 60, 65]));
        assert_eq!(am.rivolto(&f.rivolto(&[57, 60, 64])).iter().zip(f.rivolto(&[57, 60, 64])).filter(|(a, b)| **a != *b).count(), 1);
    }

    #[test]
    fn steps_live_and_perform() {
        let st = Steps::drums();
        let n = st.notes(8 * TPQ);
        assert_eq!(n.iter().filter(|n| n.key == 36).count(), 8);
        let mut s = (TEMPLATES[6].make)();
        s.live = Live::from_song(&s);
        assert!(s.live.cells.len() >= 6);
        let ls = live_song(&s, &[Some(1), None, Some(1)], 12 * TPQ, 4);
        assert!(!ls.tracks[0].regions.is_empty() && ls.tracks[1].regions.is_empty());
        assert_eq!(s.live.launch_at(&s, 100 * G), 8 * TPQ);
        s.live.quant = 1;
        assert_eq!(s.live.launch_at(&s, 100 * G), 5 * TPQ);
        perform(&mut s, &[(0, 4), (1, 8), (2, 8)]);
        assert_eq!(s.markers.len(), 3);
        assert_eq!(s.bars(), 20);
        let back = Song::from_text(&s.to_text()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn mastering_reaches_the_target_without_clipping() {
        let mut s = (TEMPLATES[4].make)();
        for t in s.tracks.iter_mut() {
            t.regions.retain(|r| r.at < 32 * TPQ);
            t.regions.iter_mut().for_each(|r| r.len = r.len.min(32 * TPQ - r.at));
        }
        s.master.vol = 50;
        let mut bank = Bank::new();
        let r = master(&mut s, &mut bank, 0);
        assert!((r.after - -14.0).abs() < 1.5, "{r:?}");
        assert!(r.peak_db <= -0.5, "{r:?}");
        assert_eq!(s.master.fxs.len(), 3);
        let p = ringtone(&s, &mut bank, 8000);
        assert!(p.data.len() <= 8000 * 2 * 30 && p.data.len() > 8000 * 2 * 5);
    }
}
