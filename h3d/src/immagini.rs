//! Le immagini: come stanno in memoria e come si legge un punto.
//!
//! Un'immagine sta in memoria a blocchi di 8×8 pixel, uno dopo l'altro riga per riga: chi disegna un blocco scrive di fila, e chi
//! legge un punto trova i vicini accanto. Un pixel occupa parole intere, coi bit nell'ordine del suo formato. Un livello ha una fetta
//! dopo l'altra: gli strati di una fila, le facce di un cubo, i piani di un'immagine a tre dimensioni.
use crate::formati::{Formato, CASI, PAROLE};
use crate::parola::{Caso, Parola};
use crate::programmi::{B, F, I, U};
use alloc::{vec, vec::Vec};
use haiku_gpu::typed::{Arg, Buf, Word, Writer, V};

/// Oltre il bordo di un'immagine. Il numero è quello di Vulkan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bordo {
    Ripete = 0,
    Specchio = 1,
    /// Resta l'ultimo pixel.
    Fermo = 2,
    /// Un colore.
    Colore = 3,
    /// Uno specchio solo, poi resta l'ultimo.
    SpecchioFermo = 4,
}

/// Come si legge un'immagine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lettura {
    pub bordo: [Bordo; 3],
    /// Fra i pixel vicini si sfuma: quando l'immagine è ingrandita, e quando è rimpicciolita.
    pub sfuma: [bool; 2],
    /// Fra due livelli si sfuma?
    pub sfuma_livelli: bool,
    /// Un confronto invece di un colore, coi numeri di Vulkan (0 = mai, 1 = minore… 7 = sempre).
    pub confronta: Option<u32>,
    /// Il punto è in pixel, non da 0 a 1.
    pub pixel: bool,
    /// Le tre parole dopo [`Lettura::stato`] contano: quanto si somma al livello, e i suoi limiti.
    pub limiti: bool,
    /// Un'immagine piana vista di sbieco: al più quanti punti si leggono lungo il lato lungo di ciò che copre un pixel, da 2 a 16.
    pub tanti: u32,
}
/// Parole di chi dice come leggere: [`Lettura::stato`], quanto si somma al livello, il minimo e il massimo, il colore del bordo.
pub const LETTORE: u32 = 8;
impl Default for Lettura {
    fn default() -> Lettura {
        Lettura { bordo: [Bordo::Fermo; 3], sfuma: [true; 2], sfuma_livelli: true, confronta: None, pixel: false, limiti: false, tanti: 0 }
    }
}
const SFUMA: [u32; 3] = [0, 1, 2];
const BORDI: u32 = 3;
const CONFRONTA: u32 = 12;
const IN_PIXEL: u32 = 16;
const LIMITI: u32 = 17;
const COLORATO: u32 = 18;
const TANTI: u32 = 19;
/// Un lato lungo appena più dell'altro non vale un punto in più.
const QUASI: f32 = 0.2;
impl Lettura {
    pub fn stato(&self) -> u32 {
        let bit = |c: bool, k: u32| (c as u32) << k;
        let [u, v, w] = self.bordo.map(|b| b as u32);
        bit(self.sfuma[0], SFUMA[0]) | bit(self.sfuma[1], SFUMA[1]) | bit(self.sfuma_livelli, SFUMA[2]) | (u | v << 3 | w << 6) << BORDI
            | self.confronta.map_or(0, |c| 1 << CONFRONTA | c << (CONFRONTA + 1))
            | bit(self.pixel, IN_PIXEL) | bit(self.limiti, LIMITI) | bit(self.bordo.contains(&Bordo::Colore), COLORATO)
            | self.tanti.min(16) << TANTI
    }
}

/// Le misure di un'immagine in memoria.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Misure {
    pub lati: [u32; 3],
    pub livelli: u32,
    /// Strati (le facce di un cubo contano una per una) e campioni per pixel: ogni campione è una fetta.
    pub strati: u32,
    pub campioni: u32,
    /// Parole di un pixel.
    pub parole: u32,
}
impl Misure {
    pub fn piana(larga: u32, alta: u32, livelli: u32, parole: u32) -> Misure {
        Misure { lati: [larga, alta, 1], livelli, strati: 1, campioni: 1, parole }
    }
    pub fn lati(&self, l: u32) -> [u32; 3] {
        self.lati.map(|v| (v >> l).max(1))
    }
    pub fn fette(&self, l: u32) -> u32 {
        self.lati(l)[2] * self.strati * self.campioni
    }
    /// Parole di una fetta di un livello.
    pub fn fetta(&self, l: u32) -> u64 {
        let [x, y, _] = self.lati(l);
        let (largo, alto) = blocchi(x, y);
        largo as u64 * alto as u64 * 64 * self.parole as u64
    }
    /// Da che parola comincia un livello. Quello dopo l'ultimo: quante parole sono in tutto.
    pub fn livello(&self, l: u32) -> u64 {
        (0..l).map(|l| self.fetta(l) * self.fette(l) as u64).sum()
    }
}
/// Blocchi per riga e righe di blocchi.
pub fn blocchi(larga: u32, alta: u32) -> (u32, u32) {
    (larga.div_ceil(8).max(2), alta.div_ceil(8))
}

/// Parole di chi descrive un'immagine: `larga | alta << 16` (per un buffer, quanti pixel), `livelli | campioni << 8 | fette << 16`,
/// [`come`], e da che parola comincia ogni livello, al più 16.
pub const DESCRITTA: u32 = 20;
const LATI: u32 = 0;
const CONTA: u32 = 1;
pub const COME: u32 = 2;
const BASI: u32 = 4;
/// In [`come`]: il caso del formato, quanti byte ha un pixel (è una potenza di due: quale), per ognuno dei quattro valori il campo da cui
/// si prende, per ogni campo il suo valore, e tre cose da sapere.
const BYTE: u32 = 5;
const VOLTA: u32 = 8;
const DRITTO: u32 = 20;
const UNO_SOLO: u32 = 28;
const DRITTI: u32 = 29;
const TRA_0_E_1: u32 = 30;

/// Com'è fatto un pixel, in una parola. `volta` dice da dove si prende ogni valore: 0-3 un altro, 4 zero, 5 uno. `uno_solo`: c'è un
/// livello solo. `intera`: la profondità in origine era un intero, e i confronti si tengono fra 0 e 1.
pub fn come(f: &Formato, byte: u32, volta: [u32; 4], uno_solo: bool, intera: bool) -> Option<u32> {
    let (caso, campi) = f.caso()?;
    let v = volta.map(|k| campi.get(k as usize).copied().unwrap_or(k));
    let dritto = |j: u32| campi.iter().position(|c| *c == j).unwrap_or(j as usize) as u32;
    let bit = |c: bool, k: u32| (c as u32) << k;
    let per = |da: u32, n: u32, v: [u32; 4]| v.iter().rev().fold(0, |t, v| t << n | v) << da;
    Some(caso | byte.ilog2() << BYTE | per(VOLTA, 3, v) | per(DRITTO, 2, [0, 1, 2, 3].map(dritto)) | bit(uno_solo, UNO_SOLO) | bit(v == [0, 1, 2, 3], DRITTI) | bit(intera, TRA_0_E_1))
}
/// Una parola letta dalla memoria può venire da [`come`]?
pub fn vera(come: u32) -> bool {
    come & (1 << BYTE) - 1 < CASI.len() as u32 && (0..4).all(|k| come >> (VOLTA + 3 * k) & 7 < 6)
}
/// Una parte di un'immagine che comincia alla parola `da`: i livelli e le fette dati, primo e quanti.
pub fn descrivi(m: &Misure, da: u32, come: u32, livelli: [u32; 2], fette: [u32; 2]) -> [u32; DESCRITTA as usize] {
    let mut d = [0; DESCRITTA as usize];
    let [x, y, _] = m.lati(livelli[0]);
    d[..3].copy_from_slice(&[x | y << 16, livelli[1] | m.campioni << 8 | fette[1] << 16, come]);
    for (k, l) in (livelli[0]..livelli[0] + livelli[1]).enumerate() {
        d[BASI as usize + k] = da + (m.livello(l) + m.fetta(l) * (fette[0] * m.campioni) as u64) as u32;
    }
    d
}

/// Che forma ha un'immagine per chi la legge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forma {
    Riga,
    Piana,
    Solida,
    Cubo,
    /// Una memoria dell'app, un pixel dopo l'altro.
    Memoria,
}

/// Un'immagine da leggere.
#[derive(Clone, Copy)]
pub struct Vista<'a> {
    pub g: &'a Writer,
    pub mem: Buf<'a>,
    /// Chi la descrive sta in `chi`, dalla parola `posto`; [`come`] a volte si sa già.
    pub chi: Buf<'a>,
    pub posto: U<'a>,
    pub come: Parola<'a>,
    pub forma: Forma,
    /// È una fila di immagini?
    pub fila: bool,
    /// Il programma vuole interi.
    pub intera: bool,
}
/// Come leggerla: le parole dopo la prima stanno in memoria, se ci sono.
#[derive(Clone, Copy)]
pub struct Lettore<'a> {
    pub stato: Parola<'a>,
    pub resto: Option<(Buf<'a>, U<'a>)>,
}
impl<'a> Lettore<'a> {
    pub fn noto(l: Lettura) -> Lettore<'a> {
        Lettore { stato: Parola::Nota(l.stato()), resto: None }
    }
    fn parola(&self, g: &'a Writer, k: U<'a>) -> U<'a> {
        self.resto.map_or(g.k(0u32), |(chi, posto)| chi.at(posto + k))
    }
}

/// Quanto è rimpicciolita.
#[derive(Clone, Copy)]
pub enum Lontana<'a> {
    /// Lo dice quanto cambia il punto andando a destra e in giù di un pixel.
    Cambia([[F<'a>; 3]; 2]),
    Livello(F<'a>),
}
/// Che cosa si chiede a un'immagine.
#[derive(Clone, Copy)]
pub struct Domanda<'a> {
    /// Il punto. In una fila il numero dello strato viene dopo.
    pub punto: [F<'a>; 4],
    pub lontana: Option<Lontana<'a>>,
    /// Quanto si somma al livello, e il più basso che si può leggere.
    pub piu: Option<F<'a>>,
    pub minimo: Option<F<'a>>,
    /// Di quanti pixel ci si sposta.
    pub sposta: Option<[I<'a>; 3]>,
}
impl<'a> Domanda<'a> {
    pub fn nuova(g: &'a Writer, punto: [F<'a>; 2], lontana: Option<Lontana<'a>>) -> Domanda<'a> {
        let zero = g.k(0.0f32);
        Domanda { punto: [punto[0], punto[1], zero, zero], lontana, piu: None, minimo: None, sposta: None }
    }
}

/// Dove si legge: il punto sull'immagine, e la fetta.
struct Posto<'a> {
    p: [F<'a>; 3],
    fetta: Option<U<'a>>,
    faccia: Option<U<'a>>,
    sposta: Option<[I<'a>; 3]>,
    /// Importa anche quale pixel viene prima: dentro uno specchio l'ordine si rovescia.
    ordine: bool,
}
/// Un livello: dove comincia, le sue misure, e quante parole è lunga una fetta.
#[derive(Clone, Copy)]
struct Livello<'a> {
    da: U<'a>,
    lati: [U<'a>; 3],
}
/// I due pixel fra cui cade un punto su un lato, quanto è vicino al secondo, e se sono oltre il bordo.
#[derive(Clone, Copy)]
struct Asse<'a> {
    i: [U<'a>; 2],
    t: F<'a>,
    fuori: [Option<B<'a>>; 2],
}
/// Un pixel da leggere: da che byte, e se non c'è. Al suo posto si mette il colore del bordo; in un cubo la media degli altri tre.
type Pixel<'a> = (U<'a>, Option<B<'a>>);
/// Che cosa si fa dei pixel letti.
#[derive(Clone, Copy)]
enum Fine<'a> {
    Colore,
    /// Uno se il numero dato passa il confronto col primo valore.
    Confronto(F<'a>),
}

fn oppure<'a>(a: Option<B<'a>>, b: Option<B<'a>>) -> Option<B<'a>> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a | b),
        (a, b) => a.or(b),
    }
}
/// Il logaritmo in base due, a meno di un decimillesimo e giusto sulle potenze di due: basta a scegliere un livello. Di zero è -127.
fn circa_log2(x: F<'_>) -> F<'_> {
    // Esponente e mantissa letti insieme sono già il logaritmo, ma dritto fra una potenza e l'altra: resta da aggiungere la pancia.
    let l = x.bits::<i32>().f().mad(1.0 / 8_388_608.0, -127.0);
    let t = l - l.floor();
    (t * (1.0 - t)).mad(t.mad(t.mad(0.082_130_72, -0.239_058_27), 0.438_725_75), l)
}
fn verso<'a>(a: U<'a>, b: U<'a>, t: F<'a>) -> U<'a> {
    let (a, b) = (a.bits::<f32>(), b.bits::<f32>());
    (b - a).mad(t, a).bits()
}

impl<'a> Vista<'a> {
    /// Un'immagine piana di cui si sa già il formato.
    pub fn nota(g: &'a Writer, mem: Buf<'a>, chi: Buf<'a>, posto: U<'a>, f: &Formato) -> Vista<'a> {
        let come = come(f, f.parole() * 4, [0, 1, 2, 3], false, false).expect("un formato fra quelli da leggere");
        Vista { g, mem, chi, posto, come: Parola::Nota(come), forma: Forma::Piana, fila: false, intera: false }
    }
    fn campo(&self, k: u32) -> U<'a> {
        self.chi.at(self.posto + k)
    }
    /// Le misure di un livello, e quanti strati (o cubi) ci sono.
    pub fn lati(&self, l: Option<U<'a>>) -> [U<'a>; 3] {
        let (m, fette) = (self.campo(LATI), self.fette());
        if self.forma == Forma::Memoria {
            return [m, self.g.k(1), self.g.k(1)];
        }
        let giu = |v: U<'a>| l.map_or(v, |l| (v >> l).max(1));
        [giu(m & 0xFFFF), giu(m >> 16), if self.forma == Forma::Solida { giu(fette) } else { self.g.k(1) }]
    }
    fn fette(&self) -> U<'a> {
        self.campo(CONTA) >> 16
    }
    pub fn strati(&self) -> U<'a> {
        if self.forma == Forma::Cubo { self.fette() / 6 } else { self.fette() }
    }
    pub fn livelli(&self) -> U<'a> {
        self.campo(CONTA) & 0xFF
    }
    pub fn campioni(&self) -> U<'a> {
        self.campo(CONTA) >> 8 & 0xFF
    }

    fn livello(&self, l: U<'a>) -> Livello<'a> {
        Livello { da: self.chi.at(self.posto + BASI + l), lati: self.lati(Some(l)) }
    }
    /// Da che parola comincia una fetta di un livello.
    fn fetta(&self, l: &Livello<'a>, fetta: Option<U<'a>>) -> U<'a> {
        let Some(k) = fetta else { return l.da };
        let blocchi = (l.lati[0] + 7 >> 3).max(2) * (l.lati[1] + 7 >> 3);
        l.da + self.larga().volte(k * blocchi << 6)
    }
    /// Quante parole ha un pixel: è una potenza di due.
    fn larga(&self) -> Parola<'a> {
        match self.come.pezzo(BYTE, 3) {
            Parola::Nota(n) => Parola::Nota(n.saturating_sub(2)),
            Parola::Viva(n) => Parola::Viva(n - 2),
        }
    }

    /// I quattro valori di ogni pixel, nell'ordine dei campi.
    fn campi(&self, lett: &Lettore<'a>, v: &[Pixel<'a>], f: &Formato) -> Vec<[U<'a>; 4]> {
        let colorato = self.forma != Forma::Cubo && v.iter().any(|v| v.1.is_some());
        let bordo = if colorato { Some([0, 1, 2, 3].map(|j| lett.parola(self.g, self.come.pezzo(DRITTO + 2 * j, 2).v(self.g) + 4))) } else { None };
        let uno = |&(p, fuori): &Pixel<'a>| {
            let w: Vec<_> = (0..f.parole()).map(|k| self.mem.bytes().at(p + 4 * k)).collect();
            let c = f.leggi(self.g, &w);
            match (fuori, bordo) {
                (Some(fuori), Some(b)) => core::array::from_fn(|j| fuori.sel(b[j], c[j])),
                _ => c,
            }
        };
        v.iter().map(uno).collect()
    }
    /// I casi che questa immagine può avere.
    fn casi(&self) -> Vec<u32> {
        if self.intera { (PAROLE..CASI.len() as u32).collect() } else { (0..=PAROLE).collect() }
    }
    fn caso(&self, n: usize, f: &dyn Fn(u32) -> Vec<U<'a>>) -> Vec<U<'a>> {
        self.come.pezzo(0, BYTE).scegli(self.g, &self.casi(), n, f)
    }
    /// I valori nell'ordine in cui li vuole il programma.
    fn volta(&self, c: &[U<'a>]) -> [U<'a>; 4] {
        let g = self.g;
        let uno = if self.intera { g.k(1u32) } else { g.k(1.0f32).bits() };
        let tutti = [c[0], c[1], c[2], c[3], g.k(0u32), uno];
        self.come.bit(DRITTI).rami(g, || [0, 1, 2, 3].map(|k| c[k]), || {
            [0, 1, 2, 3].map(|k| match self.come.pezzo(VOLTA + 3 * k, 3) {
                Parola::Nota(s) => tutti[s as usize],
                Parola::Viva(s) => (1..6).fold(tutti[0], |v, n| s.eq(n).sel(tutti[n as usize], v)),
            })
        })
    }

    /// Uno, quattro o otto pixel sfumati insieme: `pesi` è quanto si è vicini al secondo di ogni lato.
    fn mescola(&self, lett: &Lettore<'a>, v: &[Pixel<'a>], pesi: &[F<'a>], fine: Fine<'a>) -> Vec<U<'a>> {
        let g = self.g;
        let insieme = |mut c: Vec<Vec<U<'a>>>| {
            for &t in pesi {
                c = c.chunks(2).map(|c| c[0].iter().zip(&c[1]).map(|(a, b)| verso(*a, *b, t)).collect()).collect();
            }
            c.swap_remove(0)
        };
        let media = |v: [U<'a>; 3]| (v.map(|v| v.bits::<f32>()).into_iter().reduce(|a, b| a + b).unwrap() * (1.0 / 3.0)).bits();
        match fine {
            Fine::Confronto(r) => {
                let c = self.caso(v.len(), &|k| self.campi(lett, v, &CASI[k as usize]).into_iter().map(|c| c[0]).collect());
                insieme(self.angoli(v, c.into_iter().map(|v| vec![self.passa(lett, r, v)]).collect(), &media))
            }
            Fine::Colore => self.caso(4, &|k| {
                if k > 0 || pesi.is_empty() {
                    return insieme(self.angoli(v, self.campi(lett, v, &CASI[k as usize]).into_iter().map(|c| c.to_vec()).collect(), &media));
                }
                // Quattro numeri da 8 bit: due per volta in una parola, coi pesi che fanno 256.
                let bordo = v[0].1.filter(|_| self.forma != Forma::Cubo).map(|_| {
                    let campo = |j: u32| (lett.parola(g, self.come.pezzo(DRITTO + 2 * j, 2).v(g) + 4).bits::<f32>().clamp(0.0, 1.0) * 255.0).round().u() << (8 * j);
                    campo(0) | campo(1) | campo(2) | campo(3)
                });
                let w: Vec<_> = v.iter().map(|(p, fuori)| (self.mem.bytes().at(*p), fuori)).map(|(w, fuori)| if let (Some(f), Some(b)) = (fuori, bordo) { vec![f.sel(b, w)] } else { vec![w] }).collect();
                let w = self.angoli(v, w, &|v| {
                    // Un terzo, senza uscire da 16 bit: 85/256, per eccesso.
                    let due = |s: u32| v.map(|v| v >> s & 0xFF_00FF).into_iter().reduce(|a, b| a + b).unwrap() * 85 + 0xFF_00FF >> 8 & 0xFF_00FF;
                    due(0) | due(8) << 8
                })
                .concat();
                // Arrotondati: chi è proprio su un pixel, a meno di un soffio, prende solo quello.
                let [tx, ty] = [0, 1].map(|k| pesi.get(k).map_or(g.k(0), |t| t.mad(256.0, 0.5).u()));
                let d = tx * ty >> 8;
                let quattro = |w: &[U<'a>]| {
                    let pesi = [256 - tx - ty + d, tx - d, ty - d, d];
                    let due = |s: u32| w.iter().zip(pesi).map(|(w, p)| (if s == 0 { *w } else { *w >> s } & 0xFF_00FF) * p).reduce(|a, b| a + b).unwrap();
                    let (pari, dispari) = (due(0), due(8));
                    [pari & 0xFFFF, dispari & 0xFFFF, pari >> 16, dispari >> 16].map(|v| (v.f() * (1.0 / 65280.0)).bits::<u32>())
                };
                match w.chunks(4).map(quattro).collect::<Vec<_>>()[..] {
                    [a, b] => a.into_iter().zip(b).map(|(a, b)| verso(a, b, pesi[2])).collect(),
                    ref v => v[0].to_vec(),
                }
            }),
        }
    }
    /// All'angolo di un cubo si incontrano tre facce: il quarto pixel vale la media degli altri.
    fn angoli(&self, v: &[Pixel<'a>], c: Vec<Vec<U<'a>>>, media: &dyn Fn([U<'a>; 3]) -> U<'a>) -> Vec<Vec<U<'a>>> {
        let fuori: Vec<_> = v.iter().filter_map(|v| v.1).collect();
        if self.forma != Forma::Cubo || fuori.is_empty() {
            return c;
        }
        let r: Vec<Vec<_>> = c.iter().map(|c| c.iter().map(|c| self.g.var(*c)).collect()).collect();
        self.g.when(fuori[0] | fuori[1] | fuori[2] | fuori[3], || {
            for (k, j) in (0..4).flat_map(|k| (0..c[k].len()).map(move |j| (k, j))) {
                r[k][j].set(fuori[k].sel(media([1, 2, 3].map(|i| c[(k + i) % 4][j])), c[k][j]));
            }
        });
        r.into_iter().map(|r| r.into_iter().map(|r| r.get()).collect()).collect()
    }
    fn passa(&self, lett: &Lettore<'a>, r: F<'a>, d: U<'a>) -> U<'a> {
        let g = self.g;
        let r = self.come.bit(TRA_0_E_1).sel(r.clamp(0.0, 1.0), r);
        let (d, quale) = (d.bits::<f32>(), lett.stato.pezzo(CONFRONTA + 1, 3));
        let esito = |c: B<'a>| c.sel(1.0f32, 0.0f32).bits::<u32>();
        match quale {
            Parola::Nota(k) => esito([g.k(false), r.lt(d), r.eq(d), r.le(d), r.gt(d), r.ne(d), r.ge(d), g.k(true)][k as usize & 7]),
            // Un bit per caso: minore, uguale, maggiore.
            Parola::Viva(k) => esito((r.lt(d).sel(1u32, r.eq(d).sel(2u32, 4u32)) & k).ne(0)),
        }
    }

    /// Un lato. `s` va da 0 a 1, o in pixel.
    fn asse(&self, lett: &Lettore<'a>, k: u32, d: &Posto<'a>, lato: U<'a>, sfuma: bool) -> Asse<'a> {
        let (g, s, sposta) = (self.g, d.p[k as usize], d.sposta.map(|s| s[k as usize]));
        let (n, ultimo) = (lato.f(), lato - 1);
        let in_pixel = lett.stato.bit(IN_PIXEL);
        // Spostarsi prima di fare il giro dell'immagine è come farlo dopo.
        let s = sposta.map_or(s, |d| s + in_pixel.sel(d.f(), d.f() / n));
        // Oltre il bordo di un cubo c'è la faccia accanto: ci pensa chi legge i pixel.
        let cubo = self.forma == Forma::Cubo;
        let modo = if cubo { Parola::Nota(Bordo::Fermo as u32) } else { lett.stato.pezzo(BORDI + 3 * k, 3) };
        let (ripete, colore) = (modo.e(0), modo.e(3));
        let (giro, largo) = (s - (s * 0.5).round() * 2.0, in_pixel.sel(g.k(1.0), n));
        // Sfumando si cade fra il pixel prima di `x` e quello dopo, se no dentro uno. Il conto resta sempre fra zero e la fine, anche per
        // un punto che non è un numero: così l'intero si trova in un'operazione. Chi ha un bordo colorato conta da uno in più.
        let (mezzo, fine) = if sfuma { (0.5, n + 0.5) } else { (0.0, n - 1.0) };
        let per = |a: F<'a>, b: F<'a>| if sfuma { a.mad(b, mezzo) } else { a * b };
        let x = modo.scegli(g, &[0, 1, 2, 3, 4], 1, &|m| {
            vec![match m {
                0 => per(s - s.floor(), n).min(fine),
                1 => per(giro.abs(), n).min(fine),
                2 => per(s, largo).clamp(0.0, fine),
                3 => s.mad(largo, 1.0 + mezzo).clamp(0.0, n + if sfuma { 2.0 } else { 1.0 }),
                _ => ((s * largo).abs() + mezzo).min(fine),
            }
            .bits()]
        })[0]
            .bits::<f32>();
        let i = x.u();
        let t = x - i.f();
        let dopo = colore.sel(i - 1, i);
        let prima = dopo - 1;
        let fuori = |i: U<'a>| if let Caso::Certo(false) = colore { None } else { Some(colore.b(g) & i.gt(ultimo)) };
        if cubo || !sfuma {
            let uno = if fuori(dopo).is_some() { dopo.min(ultimo) } else { dopo };
            return Asse { i: if sfuma { [prima, dopo] } else { [uno; 2] }, t, fuori: [fuori(dopo); 2] };
        }
        // Se l'immagine si ripete, prima del primo c'è l'ultimo e dopo l'ultimo il primo.
        let a = ripete.o(colore).sel(prima.min(ultimo), prima.bits::<i32>().max(0).bits());
        let b = ripete.sel(dopo.le(ultimo).sel(dopo, g.k(0)), dopo.min(ultimo));
        let fuori = [fuori(prima), fuori(dopo)];
        if d.ordine {
            let gira = modo.e(1).b(g) & giro.lt(0.0) | modo.e(4).b(g) & s.lt(0.0);
            return Asse { i: [gira.sel(b, a), gira.sel(a, b)], t, fuori };
        }
        Asse { i: [a, b], t, fuori }
    }

    /// I pixel attorno a un punto di un livello, con quanto si è vicini al secondo di ogni lato.
    fn vicini(&self, lett: &Lettore<'a>, d: &Posto<'a>, l: U<'a>, sfuma: bool) -> (Vec<Pixel<'a>>, Vec<F<'a>>) {
        let g = self.g;
        let l = self.livello(l);
        let n = if self.forma == Forma::Riga { 1 } else if self.forma == Forma::Solida { 3 } else { 2 };
        let assi: Vec<_> = (0..n).map(|k| self.asse(lett, k as u32, d, l.lati[k], sfuma)).collect();
        let quali: &[usize] = if sfuma { &[0, 1] } else { &[0] };
        let pesi = if sfuma { assi.iter().map(|a| a.t).collect() } else { Vec::new() };
        if let (Forma::Cubo, true) = (self.forma, sfuma) {
            return (self.cubo(&l, d, &assi), pesi);
        }
        // Prima le righe di ogni fetta, poi i pixel di ogni riga.
        let lato = |k: usize, uno: u32, otto: U<'a>| -> Vec<Pixel<'a>> {
            let [uno, otto] = [g.k(uno), otto].map(|v| self.come.pezzo(BYTE, 3).volte(v));
            assi.get(k).map_or(vec![(g.k(0), None)], |a| quali.iter().map(|q| (passi(a.i[*q], uno, otto), a.fuori[*q])).collect())
        };
        let (righe, colonne) = (lato(1, 8, salto(l.lati[0])), lato(0, 1, g.k(56)));
        let mut v = Vec::new();
        for q in 0..if n == 3 { quali.len() } else { 1 } {
            let (z, fz) = assi.get(2).map_or((d.fetta, None), |a| (Some(a.i[q]), a.fuori[q]));
            let da = self.fetta(&l, z) << 2;
            for (y, fy) in &righe {
                let da = da + *y;
                v.extend(colonne.iter().map(|(x, fx)| (da + *x, oppure(oppure(*fx, *fy), fz))));
            }
        }
        (v, pesi)
    }
    /// Quattro pixel di un cubo: quelli oltre il bordo di una faccia stanno su quella accanto.
    fn cubo(&self, l: &Livello<'a>, d: &Posto<'a>, assi: &[Asse<'a>]) -> Vec<Pixel<'a>> {
        let (g, lato) = (self.g, l.lati[0]);
        let (faccia, fetta) = (d.faccia.unwrap(), d.fetta.unwrap());
        let mut v = Vec::new();
        for y in assi[1].i {
            for x in assi[0].i {
                let (x1, y1, f1) = (g.var(x), g.var(y), g.var(faccia));
                // Un numero negativo, senza segno, è enorme.
                g.when(x.ge(lato) | y.ge(lato), || {
                    let [s, t] = [x, y].map(|v| (v.bits::<i32>().f() * 2.0 + 1.0) / lato.f() - 1.0);
                    let c = |a: [F<'a>; 6]| (1..6).fold(a[0], |v, k| faccia.eq(k as u32).sel(a[k], v));
                    let (uno, meno) = (g.k(1.0f32), g.k(-1.0f32));
                    let r = [c([uno, meno, s, s, s, -s]), c([-t, -t, uno, meno, -t, -t]), c([-s, s, t, -t, uno, meno])];
                    let q = Faccia::di(r);
                    let [s, t] = q.punto(r);
                    let dentro = |s: F<'a>| ((s * lato.f()).u()).min(lato - 1);
                    (x1.set(dentro(s)), y1.set(dentro(t)), f1.set(q.numero(g)));
                });
                let da = self.fetta(l, Some(fetta - faccia + f1.get()));
                v.push((da + self.larga().volte(colonna(x1.get()) + riga(y1.get(), lato)) << 2, Some(x.ge(lato) & y.ge(lato))));
            }
        }
        v
    }

    /// Il punto sull'immagine: in un cubo quello sulla faccia che si guarda, e quanto cambia lì.
    fn posto(&self, d: &Domanda<'a>) -> (Posto<'a>, Option<Lontana<'a>>) {
        let [x, y, z, w] = d.punto;
        let strato = |v: F<'a>, n: U<'a>| v.max(0.0).round().u().min(n - 1);
        let quale = [y, z, w, w][self.forma as usize & 3];
        if self.forma != Forma::Cubo {
            let fetta = self.fila.then(|| strato(quale, self.fette()));
            return (Posto { p: [x, y, z], fetta, faccia: None, sposta: d.sposta, ordine: false }, d.lontana);
        }
        let f = Faccia::di([x, y, z]);
        let ([s, t], n) = (f.punto([x, y, z]), f.numero(self.g));
        let lontana = d.lontana.map(|l| match l {
            Lontana::Livello(l) => Lontana::Livello(l),
            Lontana::Cambia(c) => Lontana::Cambia(c.map(|c| {
                let [a, b] = f.punto([x + c[0], y + c[1], z + c[2]]);
                [a - s, b - t, self.g.k(0.0)]
            })),
        });
        let fetta = if self.fila { strato(w, self.fette() / 6) * 6 + n } else { n };
        (Posto { p: [s, t, z], fetta: Some(fetta), faccia: Some(n), sposta: None, ordine: false }, lontana)
    }

    /// Quanti pixel copre andando a destra, e in giù: i quadrati.
    fn coperti(&self, lett: &Lettore<'a>, c: [[F<'a>; 3]; 2]) -> [F<'a>; 2] {
        let lati = self.lati(None).map(|v| v.f());
        let quanti = [1, 2, 3, 2, 1][self.forma as usize];
        c.map(|c| (0..quanti).map(|k| lett.stato.bit(IN_PIXEL).sel(c[k], c[k] * lati[k])).map(|v| v * v).reduce(|a, b| a + b).unwrap())
    }
    /// Il quadrato del lato corto di ciò che copre, tanto allungato da bastarci i punti di chi guarda di sbieco. Niente se non ci si pensa.
    fn corto(&self, lett: &Lettore<'a>, [a, b]: [F<'a>; 2]) -> Option<(F<'a>, F<'a>)> {
        let tanti = lett.stato.pezzo(TANTI, 5);
        if self.intera || !matches!(self.forma, Forma::Piana | Forma::Cubo) || matches!(tanti, Parola::Nota(0 | 1)) {
            return None;
        }
        let tanti = tanti.v(self.g).f().max(1.0);
        Some((a.min(b).max(a.max(b) * (tanti * tanti).rcp()), tanti))
    }
    /// Quanti punti si leggono di sbieco, e di quanto ci si sposta dal primo all'ultimo. Chi copre poco si accontenta di un punto per pixel.
    fn sbieco(&self, lett: &Lettore<'a>, d: &Domanda<'a>, l: Lontana<'a>) -> Option<(F<'a>, [F<'a>; 3])> {
        let (Lontana::Cambia(c), Some(Lontana::Cambia(per))) = (l, d.lontana) else { return None };
        let [a, b] = self.coperti(lett, c);
        let (corto, tanti) = self.corto(lett, [a, b])?;
        let quanti = ((a.max(b) / corto.max(1.0)).sqrt() - QUASI).ceil().max(1.0).min(tanti);
        let lungo = a.ge(b);
        Some((quanti, [0, 1, 2].map(|k| lungo.sel(per[0][k], per[1][k]))))
    }

    /// Di quanti livelli è rimpicciolita, prima di fermarla fra quelli che ci sono; poi lo stesso senza i limiti del lettore.
    fn lontana(&self, lett: &Lettore<'a>, d: &Domanda<'a>, l: Lontana<'a>) -> [F<'a>; 2] {
        let g = self.g;
        let mut l = match l {
            Lontana::Livello(l) => l,
            Lontana::Cambia(c) => {
                let lati = self.coperti(lett, c);
                // Il quadrato di una distanza: il suo logaritmo si dimezza.
                circa_log2(self.corto(lett, lati).map_or(lati[0].max(lati[1]), |c| c.0)) * 0.5
            }
        };
        let limiti = lett.stato.bit(LIMITI);
        let parola = |k: u32| lett.parola(g, g.k(k)).bits::<f32>();
        if !matches!(limiti, Caso::Certo(false)) {
            l = limiti.sel(l + parola(1), l);
        }
        let libera = d.piu.map_or(l, |p| l + p);
        l = libera;
        if !matches!(limiti, Caso::Certo(false)) {
            l = limiti.sel(l.clamp(parola(2), parola(3)), l);
        }
        [d.minimo.map_or(l, |m| l.max(m)), libera]
    }

    /// Un livello che c'è. Conti scritti così dicono a chi compila che è piccolo e non negativo: diventa intero in un'operazione.
    fn fra_i_suoi(&self, l: F<'a>) -> F<'a> {
        l.min(self.livelli().f() - 1.0).max(0.0)
    }
    fn guarda(&self, lett: &Lettore<'a>, d: &Domanda<'a>, fine: Fine<'a>) -> [U<'a>; 4] {
        let g = self.g;
        let (posto, lontana) = self.posto(d);
        let bit = |k: u32| if self.intera { Caso::Certo(false) } else { lett.stato.bit(k) };
        let [ing, rimp, tra] = SFUMA.map(bit);
        let quadro = |posto: &Posto<'a>, l: U<'a>, sfuma: Caso<'a>| -> [U<'a>; 4] {
            let come = |s: bool| {
                let (v, pesi) = self.vicini(lett, posto, l, s);
                let mut c = self.mescola(lett, &v, &pesi, fine);
                c.resize(4, g.k(0u32));
                [c[0], c[1], c[2], c[3]]
            };
            sfuma.rami(g, || come(true), || come(false))
        };
        // Con un livello solo e un modo solo di sfumare non importa quanto è lontana.
        let uguali = match (ing, rimp) {
            (Caso::Certo(a), Caso::Certo(b)) => Caso::Certo(a == b),
            (a, b) => Caso::Forse((a.b(g).mask() ^ b.b(g).mask()).eq(0)),
        };
        let sbieco = lontana.and_then(|l| self.sbieco(lett, d, l));
        let inutile = self.come.bit(UNO_SOLO).e(uguali).e(Caso::Certo(sbieco.is_none()));
        let Some(l) = lontana.filter(|_| !matches!(inutile, Caso::Certo(true))) else { return quadro(&posto, g.k(0), ing) };
        let [l, _] = self.lontana(lett, d, l);
        let vicina = l.le(0.0);
        let l = self.fra_i_suoi(l);
        let sfuma = match uguali {
            Caso::Certo(true) => ing,
            _ => Caso::Forse(vicina.sel(ing.b(g).mask(), rimp.b(g).mask()).ne(0)),
        };
        let sotto = tra.sel(l.floor(), (l + 0.5).ceil() - 1.0).max(0.0);
        let uno = |posto: &Posto<'a>| {
            let a = quadro(posto, sotto.u(), sfuma);
            if let Caso::Certo(false) = tra {
                return a;
            }
            // Il secondo livello si guarda solo se conta qualcosa.
            let (v, t) = (a.map(|a| g.var(a)), tra.sel(l - sotto, g.k(0.0)));
            g.when(t.gt(0.0), || quadro(posto, sotto.u() + 1, sfuma).into_iter().zip(a).zip(v).for_each(|((b, a), v)| v.set(verso(a, b, t))));
            v.map(|v| v.get())
        };
        let Some((quanti, lungo)) = sbieco else { return uno(&posto) };
        // La media dei punti lungo il lato lungo.
        let (somma, passo) = ([0; 4].map(|_| g.var(0.0f32)), (quanti + 1.0).rcp());
        g.each(quanti.u(), |i| {
            let (t, mut punto) = ((i + 1).f().mad(passo, -0.5), d.punto);
            for k in 0..if self.forma == Forma::Cubo { 3 } else { 2 } {
                punto[k] = lungo[k].mad(t, punto[k]);
            }
            let (posto, _) = self.posto(&Domanda { punto, lontana: None, ..*d });
            uno(&posto).into_iter().zip(somma).for_each(|(c, s)| s.set(s.get() + c.bits::<f32>()));
        });
        let per = quanti.rcp();
        somma.map(|s| (s.get() * per).bits())
    }

    /// Il colore in un punto: i bit di quattro float, o quattro interi.
    pub fn leggi(&self, lett: &Lettore<'a>, d: &Domanda<'a>) -> [U<'a>; 4] {
        let c = self.guarda(lett, d, Fine::Colore);
        self.volta(&c)
    }
    /// Quanta luce passa: 1 se `r` passa il confronto con la profondità, 0 se no, una via di mezzo fra pixel diversi.
    pub fn ombra(&self, lett: &Lettore<'a>, d: &Domanda<'a>, r: F<'a>) -> F<'a> {
        self.guarda(lett, d, Fine::Confronto(r))[0].bits()
    }
    /// Lo stesso valore di quattro pixel vicini, o il loro confronto con `r`: in basso a sinistra, a destra, in alto a destra, a sinistra.
    pub fn quattro(&self, lett: &Lettore<'a>, d: &Domanda<'a>, valore: u32, r: Option<F<'a>>) -> [U<'a>; 4] {
        let posto = Posto { ordine: true, ..self.posto(d).0 };
        let (v, _) = self.vicini(lett, &posto, self.g.k(0), true);
        let c = self.caso(16, &|k| self.campi(lett, &v, &CASI[k as usize]).into_iter().flatten().collect());
        [2, 3, 1, 0].map(|k| {
            let c = &c[k * 4..][..4];
            r.map_or_else(|| self.volta(c)[valore as usize], |r| self.passa(lett, r, c[0]))
        })
    }
    /// Il livello che si leggerebbe, e quanto è rimpicciolita prima di fermarla fra quelli che ci sono.
    pub fn quale_livello(&self, lett: &Lettore<'a>, d: &Domanda<'a>) -> [F<'a>; 2] {
        let Some(l) = self.posto(d).1 else { return [self.g.k(0.0); 2] };
        let [l, libera] = self.lontana(lett, d, l);
        let fermo = self.fra_i_suoi(l);
        [lett.stato.bit(SFUMA[2]).sel(fermo, (fermo + 0.5).ceil() - 1.0), libera]
    }

    // ---- Un pixel per volta.

    /// Da che byte comincia un pixel, e se c'è davvero (se no è il primo dell'immagine): `p` ha tante coordinate quante ne ha la forma,
    /// poi lo strato (in un cubo la faccia).
    pub fn dove(&self, p: [U<'a>; 4], livello: Option<U<'a>>, campione: Option<U<'a>>) -> (U<'a>, B<'a>) {
        let g = self.g;
        if self.forma == Forma::Memoria {
            let (primo, dentro) = (self.campo(BASI) << 2, p[0].lt(self.campo(LATI)));
            return (dentro.sel(primo + self.come.pezzo(BYTE, 3).volte(p[0]), primo), dentro);
        }
        let l = self.livello(livello.map_or(g.k(0), |l| l & 15));
        let [x, y, z, _] = p;
        let mut dentro = x.lt(l.lati[0]);
        let mut y = y;
        let (altro, quanti) = match self.forma {
            Forma::Riga => (y, self.fette()),
            Forma::Solida => (z, l.lati[2]),
            _ => (z, self.fette()),
        };
        if self.forma == Forma::Riga {
            y = g.k(0);
        } else {
            dentro = dentro & y.lt(l.lati[1]);
        }
        if let Some(l) = livello {
            dentro = dentro & l.lt(self.livelli());
        }
        let mut fetta = None;
        if self.fila || matches!(self.forma, Forma::Solida | Forma::Cubo) {
            dentro = dentro & altro.lt(quanti);
            fetta = Some(altro);
        }
        if let Some(c) = campione {
            let n = self.campioni();
            dentro = dentro & c.lt(n);
            fetta = Some(fetta.map_or(c, |f| f * n + c));
        }
        let parola = self.fetta(&l, fetta) + self.larga().volte(colonna(x) + riga(y, l.lati[0]));
        (dentro.sel(parola, l.da) << 2, dentro)
    }
    /// Un pixel com'è, senza sfumare. Dove non ce ne sono vale zero.
    pub fn pixel(&self, p: [U<'a>; 4], livello: Option<U<'a>>, campione: Option<U<'a>>) -> [U<'a>; 4] {
        let (g, (byte, dentro)) = (self.g, self.dove(p, livello, campione));
        let parola = byte >> 2;
        let c = self.caso(4, &|k| {
            let f = CASI[k as usize];
            let mut w: Vec<_> = (0..f.parole()).map(|k| self.mem.at(parola + k)).collect();
            if self.forma == Forma::Memoria {
                // Un pixel di uno o due byte comincia anche a metà di una parola.
                w[0] = w[0] >> ((byte & 3) << 3);
            }
            f.leggi(g, &w).to_vec()
        });
        let zero = g.k(0u32);
        self.volta(&c.into_iter().map(|c| dentro.sel(c, zero)).collect::<Vec<_>>())
    }
    /// Scrive un pixel, se c'è.
    pub fn scrivi(&self, p: [U<'a>; 4], c: [U<'a>; 4]) {
        let (g, (byte, dentro)) = (self.g, self.dove(p, None, None));
        let campi = [0, 1, 2, 3].map(|j| match self.come.pezzo(DRITTO + 2 * j, 2) {
            Parola::Nota(k) => c[k as usize],
            Parola::Viva(k) => (1..4).fold(c[0], |v, n| k.eq(n).sel(c[n as usize], v)),
        });
        g.when(dentro, || {
            let quanti = self.come.pezzo(BYTE, 3);
            let scrivi = |k: u32| {
                let w = CASI[k as usize].scrivi(g, campi, 15);
                let parola = byte >> 2;
                let intere = |n: usize| w[..n].iter().enumerate().for_each(|(k, w)| self.mem.put(parola + k as u32, w.0));
                let Parola::Nota(n) = quanti else {
                    // Un formato può avere meno campi del suo caso.
                    let piccolo = quanti.v(g).lt(2);
                    g.when(piccolo, || self.un_pezzo(byte, quanti.v(g), w[0].0));
                    g.when(!piccolo, || intere(1));
                    for k in 1..w.len() {
                        g.when(quanti.v(g).gt(if k > 1 { 3 } else { 2 }), || self.mem.put(parola + k as u32, w[k].0));
                    }
                    return;
                };
                if n < 2 { self.un_pezzo(byte, g.k(n), w[0].0) } else { intere(w.len().min(1 << (n - 2))) }
            };
            self.caso(0, &|k| {
                scrivi(k);
                Vec::new()
            });
        });
    }
    /// Uno o due byte di una parola: gli altri possono essere di un altro filo.
    fn un_pezzo(&self, byte: U<'a>, quanti: U<'a>, v: U<'a>) {
        use haiku_gpu::AtomOp::{And, Or};
        let (g, da) = (self.g, (byte & 3) << 3);
        let bit = (g.k(1u32) << (g.k(8u32) << quanti)) - 1;
        self.mem.atom(And, byte >> 2, !(bit << da));
        self.mem.atom(Or, byte >> 2, (v & bit) << da);
    }
}

/// Quale faccia di un cubo si vede in una direzione: quella del lato più lungo, e da che parte.
struct Faccia<'a> {
    x: B<'a>,
    z: B<'a>,
    meno: B<'a>,
}
impl<'a> Faccia<'a> {
    fn di(d: [F<'a>; 3]) -> Faccia<'a> {
        let [x, y, z] = d.map(|v| v.abs());
        let zz = z.ge(x) & z.ge(y);
        let xx = !zz & x.gt(y);
        Faccia { x: xx, z: zz, meno: tre(xx, zz, d).lt(0.0) }
    }
    fn numero(&self, g: &'a Writer) -> U<'a> {
        tre(self.x, self.z, [g.k(0u32), g.k(2u32), g.k(4u32)]) + self.meno.sel(1u32, 0u32)
    }
    /// Il punto sulla faccia, da 0 a 1, anche per una direzione che ne guarda un'altra.
    fn punto(&self, [x, y, z]: [F<'a>; 3]) -> [F<'a>; 2] {
        let gira = |v: F<'a>, c: B<'a>| c.sel(-v, v);
        let s = tre(self.x, self.z, [gira(z, !self.meno), x, gira(x, self.meno)]);
        let t = (self.x | self.z).sel(-y, gira(z, self.meno));
        let m = tre(self.x, self.z, [x, y, z]).abs().rcp() * 0.5;
        [s * m + 0.5, t * m + 0.5]
    }
}
fn tre<'a, T: Word>(x: B<'a>, z: B<'a>, v: [V<'a, T>; 3]) -> V<'a, T> {
    x.sel(v[0], z.sel(v[2], v[1]))
}

/// Dove sta un pixel nei blocchi: ogni passo vale `uno`, e ogni blocco lasciato indietro `otto` in più.
fn passi<'a>(x: U<'a>, uno: impl Arg<'a, u32>, otto: impl Arg<'a, u32>) -> U<'a> {
    x * uno + (x >> 3) * otto
}
/// Da una riga di blocchi alla riga sotto, oltre alle otto righe di un blocco.
fn salto<'a>(larga: U<'a>) -> U<'a> {
    ((larga + 7) >> 3).max(2) - 1 << 6
}
/// La parte che dipende da `x`, e quella che dipende da `y`.
pub fn colonna<'a>(x: U<'a>) -> U<'a> {
    passi(x, 1, 56)
}
pub fn riga<'a>(y: U<'a>, larga: U<'a>) -> U<'a> {
    passi(y, 8, salto(larga))
}
