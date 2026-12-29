//! I programmi del 3D (docs/grafica-3d.md §2), scritti nella nostra lingua: [`vertici`], [`triangoli`], [`visibile`], [`colori`] e
//! [`mescola`]. Il primo e gli ultimi due portano dentro il programma dell'app ([`Fase`]).
use crate::formati::Numeri;
use crate::miscela::Uscita;
use alloc::vec::Vec;
use core::cell::Cell;
use haiku_gpu::typed::{Buf, Shader, Var, Word, Writer, V};
use haiku_gpu::AtomOp::{Add, Or};

pub type U<'a> = V<'a, u32>;
pub type I<'a> = V<'a, i32>;
pub type F<'a> = V<'a, f32>;
pub type B<'a> = V<'a, bool>;

/// Parole di un disegno, scritte dal processore ([`crate::quadro`]).
pub const DISEGNO: u32 = 64;
/// Quanti triangoli prepara, quante parole ha un suo angolo, dove cominciano gli angoli, il numero del primo triangolo.
pub const TRIANGOLI: u32 = 0;
pub const PASSO: u32 = 1;
pub const ANGOLI: u32 = 2;
pub const PRIMO: u32 = 3;
/// Dallo spazio dell'app ai pixel: tre fattori e tre spostamenti. Poi i limiti della profondità.
pub const VISTA: u32 = 4;
pub const LIMITI: u32 = 10;
/// Primo e ultimo pixel in cui si può disegnare: `x | y << 16`, l'ultimo con [`G`].
pub const FORBICI: u32 = 12;
/// Quali facce si buttano e qual è quella davanti ([`facce`]).
pub const FACCE: u32 = 14;
/// I segni uguali per tutti i suoi triangoli: il suo numero, [`PASSA`], [`SCRIVE`], [`TAGLIO`], [`STAMPA`], [`FERMA`], [`SPINGE`],
/// [`INTERA`].
pub const SEGNI: u32 = 15;
/// Il numero del suo programma, nei 16 bit alti.
pub const PROGRAMMA: u32 = 16;
/// Le costanti dell'app: da che parola della sua memoria.
pub const COSTANTI: u32 = 17;
/// Angoli per istanza, prima istanza, primo vertice (o quanto si somma all'indice), indici: da che byte, e di quanti byte (0 = niente).
/// Con un programma di geometria ([`Fase::geometria`]) qui, in [`SALTO`] e in [`VERTICI`] non si contano angoli, ma figure che entrano.
pub const ISTANZA: u32 = 18;
pub const PRIMA: u32 = 19;
pub const VERTICE: u32 = 20;
pub const INDICI: u32 = 21;
pub const LARGHI: u32 = 22;
/// L'angolo da cui si comincia: un disegno lungo si fa a pezzi.
pub const SALTO: u32 = 23;
/// Come i vertici diventano triangoli ([`Fila`]), e il numero che l'app dà al disegno.
pub const FILA: u32 = 24;
pub const NUMERO: u32 = 25;
/// Lo stampo di chi si vede davanti, poi di chi si vede da dietro ([`Stampo::parole`]).
pub const STAMPI: u32 = 26;
/// Quanto si sposta la profondità: in tutto, in passi dei float, per quanto è inclinato il triangolo; poi il meno e il più che può essere.
pub const SPINTA: u32 = 30;
/// Quanti angoli si calcolano.
pub const VERTICI: u32 = 35;
/// Una linea, un punto o il contorno di un triangolo ([`sottile`]), e quanto è largo (0 = lo dice l'ultimo numero di ogni vertice).
pub const SOTTILE: u32 = 36;
pub const LARGO: u32 = 37;
/// Dove sono i segni di una striscia che riparte ([`riprese`]), `!0` se è una sola.
pub const RIPRESE: u32 = 38;
/// Il tratteggio di una linea: sedici bit, e nei 16 alti quanti pixel dura ognuno. Dove sta quanta strada c'è prima di ogni linea di una
/// striscia ([`strada`]), `!0` se ricomincia ogni volta.
pub const TRATTI: u32 = 39;
pub const STRADA: u32 = 40;
/// Quanti indici ci sono.
pub const QUANTI: u32 = 41;
/// Per chi salva i vertici in memoria: dove ha scritto [`figure`], e quante istanze sono di pezzi già fatti.
pub const SALVA: u32 = 42;
pub const SALTATE: u32 = 43;
/// Dove un programma di geometria lascia quante figure ha creato da ognuna, `!0` se non serve a nessuno.
pub const CREATE: u32 = 44;
/// Per chi sceglie ([`Fase::sceglie`]): quale parola di una figura dice su che strato va, quale in che riquadro (0 = nessuna), e quanti
/// riquadri ci sono. Ognuno ha una copia di queste parole, una dopo l'altra.
pub const STRATO: u32 = 45;
pub const RIQUADRO: u32 = 46;
pub const RIQUADRI: u32 = 47;

/// Parole di un triangolo pronto. Prima i segni: nei 16 bit bassi il disegno, poi…
pub const TRI: u32 = 32;
const STATO: u32 = 0;
/// …i lati sono in virgola mobile, e di quali il dentro è la parte negativa (tre bit)…
const MOBILE: u32 = 1 << 16;
const GIRO: u32 = 17;
/// …si vede da dietro; il secondo e il terzo vertice sono scambiati…
const RETRO: u32 = 1 << 20;
const SCAMBIO: u32 = 1 << 21;
/// …passa se è più vicino, uguale, più lontano di chi c'è (tre bit, come `VkCompareOp`), e scrive la profondità…
pub const PASSA: u32 = 22;
pub const SCRIVE: u32 = 1 << 25;
/// …il rettangolo può finire a metà di un blocco; un pezzo è fuori dai limiti della profondità.
pub const TAGLIO: u32 = 1 << 26;
const OLTRE: u32 = 1 << 27;
/// …guarda lo stampo; la sua profondità si ferma ai limiti, e prima va spostata; chi esce dai limiti non si taglia.
pub const STAMPA: u32 = 1 << 28;
pub const FERMA: u32 = 1 << 29;
pub const SPINGE: u32 = 1 << 30;
pub const INTERA: u32 = 1 << 31;
/// Il suo rettangolo, come [`FORBICI`].
const RETTANGOLO: u32 = 1;
/// I lati opposti a ogni vertice: `a·x + b·y + c` non è negativo per i pixel dentro.
const LATI: u32 = 3;
/// Il punto da cui si misurano i piani, in pixel. Un piano è il valore lì, e quanto cambia andando a destra e in giù.
const DA: u32 = 12;
const Z: u32 = 14;
/// Il peso del secondo vertice, quello del terzo e 1: tutti divisi per w.
const PESI: u32 = 17;
/// Dove comincia il primo angolo, e il nome: programma e numero.
const DOVE: u32 = 26;
const NOME: u32 = 27;
/// Di quanto si è spostata la profondità, se è [`OLTRE`].
const SPOSTA: u32 = 28;
/// Di una linea tratteggiata o sfumata: quale lato della figura è (due bit), e quanta strada c'è prima, in 256esimi di pixel.
const RIGA: u32 = 29;
/// Lo stampo della faccia che si vede.
const STAMPO: u32 = 30;
/// Se un pixel ha più campioni, nei 24 bit bassi: quanto manca a ogni lato, in 256esimi. Lo stampo ha gli altri.
const RESTI: u32 = 31;

/// Una tessera è di 2⁶×2⁶ pixel, cioè 64 blocchi di 8×8. La sua maschera ha un bit per ogni finestra di 2048 triangoli che ha qualcosa,
/// poi un bit per triangolo.
pub const LATO: u32 = 6;
const FINESTRA: u32 = 2048;
/// Al più 32 finestre.
pub const TRATTO: u32 = 32 * FINESTRA;

/// Fili per blocco: uno per pixel. E blocchi per tessera.
pub const BLOCCO: u32 = 64;
/// L'elenco dei triangoli di una tessera ([`affina`]) è a pezzi da 32. Ognuno ha i loro numeri, poi per ogni blocco un bit per triangolo
/// che può toccarlo, poi uno per triangolo che lo copre tutto.
pub const PEZZO: u32 = 32 + 2 * BLOCCO;
/// Due coordinate in una parola: se `a` ha accesi questi bit, in `a - b` lo restano dove `a` non è più piccola.
pub const G: u32 = 0x8000_8000;
const NESSUNO: u32 = !0;

/// L'ultimo passo di una profondità intera di tanti bit.
pub fn ultimo_passo(bit: u8) -> f32 {
    ((1u32 << bit) - 1) as f32
}
/// Quanto vale un passo: diviso per l'ultimo, che è proprio 1. Il primo prodotto è esatto, e si arrotonda una volta sola: su ogni scheda
/// viene lo stesso numero.
pub fn da_passo<'a>(k: F<'a>, bit: u8) -> F<'a> {
    let poco = 1.0 / (1u32 << bit) as f32;
    let k = k * poco;
    k.mad(poco, k)
}

/// Ciò che non tutti i disegni usano: ognuno ha il suo programma, e chi non lo usa non lo paga.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modo {
    /// C'è uno stampo da guardare.
    pub stampo: bool,
    /// La profondità si tiene a passi, interi di tanti bit: 16, 24, o 0 se è un numero qualsiasi.
    pub passi: u8,
    /// Si contano i pixel che passano.
    pub conta: bool,
    pub forma: Forma,
    /// Quante volte raddoppiano i campioni di un pixel, da 0 a 3: più sono, più i bordi sono lisci. Ogni campione ha la sua immagine,
    /// una dopo l'altra.
    pub lisci: u8,
    /// Di solito un pixel si colora una volta, per tutti i campioni che il triangolo copre: qui, una volta per campione.
    pub ogni: bool,
    /// Quanti campioni si coprono lo dice anche l'alfa del primo colore. La soglia cambia un poco fra un pixel e i suoi tre vicini
    /// ([`soglia`]): così le sfumature sono quattro volte tante.
    pub alfa: bool,
    /// I campioni in cui non si disegna, un bit l'uno.
    pub esclusi: u8,
    /// Decisi i campioni, l'alfa diventa 1.
    pub piena: bool,
    /// Ciò che non sfuma da un vertice all'altro lo dice l'ultimo della figura, non il primo.
    pub ultimo: bool,
    /// Come si fanno le linee e i contorni.
    pub linea: Linea,
    /// I vertici si salvano anche nella memoria dell'app ([`Fase::salvati`]).
    pub salva: bool,
    /// Arrivano anche i vertici vicini ([`Fila::LineeVicine`]), e nessun programma di geometria che li guardi.
    pub vicini: bool,
}
/// Come si fa una linea.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Linea {
    pub tipo: Tipo,
    /// Se ne vede solo una parte ([`TRATTI`]).
    pub tratti: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tipo {
    /// Un rettangolo girato come lei.
    #[default]
    Dritta,
    /// A gradini: in ogni colonna tanti pixel quanto è larga, o in ogni riga se è più alta che lunga (Bresenham).
    Gradini,
    /// Un rettangolo coi bordi sfumati: l'alfa dice quanto copre di ogni pixel.
    Sfumata,
}
impl Tipo {
    /// Una linea a gradini comincia e finisce sui 256esimi di pixel.
    fn passi<'a>(self, v: F<'a>) -> F<'a> {
        if self == Tipo::Gradini { (v * 256.0).round() * (1.0 / 256.0) } else { v }
    }
}
impl Linea {
    /// Chi la colora deve sapere a che punto della linea è.
    pub fn misurata(self) -> bool {
        self.tratti || self.tipo == Tipo::Sfumata
    }
}
/// Dove sta ogni campione dentro il pixel, in orizzontale e in verticale: una cifra l'uno, in sedicesimi. Gli stessi posti per tutte le
/// schede.
const POSTI: [[u32; 2]; 4] = [[0x8, 0x8], [0x4C, 0x4C], [0xA2E6, 0xEA62], [0xFB13_5D79, 0x1F7D_39B5]];
impl Modo {
    pub fn campioni(self) -> u32 {
        1 << self.lisci
    }
    /// Una linea a gradini o sfumata prende tutti i campioni di un pixel, o nessuno: si guarda solo il centro.
    pub fn interi(self) -> bool {
        self.linea.tipo != Tipo::Dritta
    }
    fn cifre(self) -> [u32; 2] {
        if self.interi() { [0x8888_8888; 2] } else { POSTI[self.lisci as usize] }
    }
    /// Quanto è lontano dal centro ogni campione, in sedicesimi di pixel.
    fn posti(self) -> impl Iterator<Item = [i32; 2]> {
        (0..self.campioni()).map(move |s| self.cifre().map(|p| (p >> (4 * s) & 15) as i32 - 8))
    }
    /// Dove sta il campione `s`, da 0 a 1.
    fn posto<'a>(self, g: &'a Writer, s: U<'a>) -> [F<'a>; 2] {
        self.cifre().map(|p| (g.k(p) >> (s << 2) & 15).f() * (1.0 / 16.0))
    }
}
/// Di che cosa è fatto un disegno.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Forma {
    Punti = 1,
    Linee,
    #[default]
    Triangoli,
}

/// Lo stampo: un numero da 0 a 255 per pixel, che dice dove si può disegnare e cambia disegnando.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stampo {
    /// Passa se `valore` è minore (1), uguale (2), maggiore (4) di ciò che c'è, guardando solo i bit accesi in `guarda`.
    pub passa: u32,
    pub valore: u32,
    pub guarda: u32,
    /// I bit che può cambiare.
    pub scrive: u32,
    /// Che cosa diventa se non passa, se non passa la profondità, se passano tutti e due: resta, 0, `valore`, uno di più e uno di meno
    /// fermandosi in fondo, il contrario, uno di più e uno di meno ricominciando (da 0 a 7, come `VkStencilOp`).
    pub mosse: [u32; 3],
}
impl Stampo {
    pub fn parole(&self) -> [u32; 2] {
        let [no, dietro, si] = self.mosse.map(|m| m & 7);
        [self.valore & 255 | (self.guarda & 255) << 8 | (self.scrive & 255) << 16 | (self.passa & 7) << 24 | no << 27, dietro << 24 | si << 27]
    }
}

fn f<'a>(v: U<'a>) -> F<'a> {
    v.bits()
}
fn i<'a>(v: U<'a>) -> I<'a> {
    v.bits()
}
fn u<'a>(v: I<'a>) -> U<'a> {
    v.bits()
}
fn tutti<'a>([a, b, c]: [B<'a>; 3]) -> B<'a> {
    a & b & c
}
fn uno<'a>([a, b, c]: [B<'a>; 3]) -> B<'a> {
    a | b | c
}
/// Chi tiene i pixel che stanno proprio sul lato: quello a sinistra, o in alto se è piatto.
macro_rules! tiene {
    ($a:expr, $b:expr, $zero:expr) => {
        $a.gt($zero) | $a.eq($zero) & $b.gt($zero)
    };
}

/// Le facce da buttare e quella davanti, dai due giri possibili: 1 se sullo schermo gira in senso orario, 2 se antiorario.
pub fn facce(butta_davanti: bool, butta_dietro: bool, davanti_orario: bool) -> u32 {
    let (davanti, dietro) = if davanti_orario { (1, 2) } else { (2, 1) };
    (if butta_davanti { davanti } else { 0 }) | (if butta_dietro { dietro } else { 0 }) | davanti << 2
}

/// Il rettangolo dal pixel `a` al pixel `b` ne tocca un altro?
fn incontra<'a>(a: U<'a>, b: U<'a>, [primo, ultimo]: [U<'a>; 2]) -> B<'a> {
    (((b | G) - primo) & (ultimo - a) & G).eq(G)
}

/// Un rettangolo di pixel può toccare il triangolo? Ogni lato si guarda dall'angolo che gli sta più dentro: il centro di un pixel, o se
/// ha più campioni (`lisci`) un angolo del pixel. E se è un blocco intero, sta tutto dentro? Si guarda dall'angolo opposto. I lati si
/// chiedono uno per volta: tutti insieme sono troppi registri per una Adreno.
fn tocca<'a>(g: &'a Writer, stato: U<'a>, lato: &dyn Fn(u32) -> [U<'a>; 3], [x0, y0, x1, y1]: [U<'a>; 4], lisci: bool) -> [B<'a>; 2] {
    let esatto = || {
        let e = [0, 1, 2].map(|k| {
            let [a, b, c] = lato(k);
            let (e, largo) = (i(a).gt(0).sel(x1, x0) * a + i(b).gt(0).sel(y1, y0) * b + c, u(i(a).abs() + i(b).abs()));
            let e = if lisci { e + (largo >> 1) + 1 } else { e };
            [e, e - if lisci { largo * 8 + 2 } else { largo * 7 }]
        });
        [0, 1].map(|k| i(e[0][k] | e[1][k] | e[2][k]).ge(0)).into()
    };
    let mobile = || {
        let [x0, y0, x1, y1] = [(x0, -0.5), (y0, -0.5), (x1, 0.5), (y1, 0.5)].map(|(v, mezzo)| if lisci { v.f() + mezzo } else { v.f() });
        let e = [0, 1, 2].map(|k| {
            let ([a, b, c], giro) = (lato(k).map(f), (stato & 1 << (GIRO + k)).ne(0));
            let (destra, sotto) = (a.gt(0.0) ^ giro, b.gt(0.0) ^ giro);
            let e = |x: F<'a>, y: F<'a>| a * x + b * y + c;
            // Chi conta un pixel può arrotondare in un altro modo: per dire che è dentro ne deve restare.
            let (lontano, resta) = (e(destra.sel(x0, x1), sotto.sel(y0, y1)), (a.abs() * x1 + b.abs() * y1 + c.abs()) * 1e-6);
            [e(destra.sel(x1, x0), sotto.sel(y1, y0)).ge(0.0) ^ giro, giro.sel(-lontano, lontano).gt(resta)]
        });
        [0, 1].map(|k| tutti([e[0][k], e[1][k], e[2][k]])).into()
    };
    let r = g.either_all((stato & MOBILE).eq(0), esatto, mobile);
    [r[0], r[1]]
}

/// Un filo per triangolo: butta quelli che non si vedono, prepara gli altri e accende il loro bit nelle tessere che toccano. Ogni tessera
/// che la sua passata tocca per la prima volta va in fila.
///
/// Memorie: 0 i disegni, 1 gli angoli, 2 i triangoli pronti, 3 le maschere. Parametri: il disegno, tessere per riga e parole di una
/// maschera, lo strato, dove cominciano le maschere; della passata il conto delle tessere, i bit di quelle già in fila, la fila.
///
/// `sottili`: non triangoli, ma linee, punti e contorni, ognuno fatto di due triangoli; se la linea è a tratti c'è anche la memoria di
/// [`strada`]. `lisci`: un pixel ha più campioni. `sceglie`: solo le figure di uno strato, ognuna nel suo riquadro ([`Fase::sceglie`]).
pub fn triangoli(sottili: Option<Linea>, lisci: bool, sceglie: bool) -> Shader {
    Shader::write(BLOCCO, |g| prepara(g, sottili, lisci, sceglie))
}
fn prepara<'a>(g: &'a Writer, sottili: Option<Linea>, lisci: bool, sceglie: bool) {
    let [disegno, riga, passo, strato, base, conto, segnate, lista] = g.params();
    let [disegni, angoli, pronti, maschere] = [0, 1, 2, 3].map(|k| g.buf(k));
    let t = g.gid();
    g.once(|| {
        g.stop_if(t.ge(disegni.at(disegno + TRIANGOLI)));
        let disegno = if sceglie {
            let p = |k: u32| disegni.at(disegno + k);
            let (quanti, figura) = (p(SOTTILE) & 3, if sottili.is_some() { t / (p(SOTTILE) & 3).eq(3).sel(6u32, 2u32) } else { t });
            let prima = p(ANGOLI) + figura * quanti * p(PASSO);
            let scelta = |k: u32| p(k).eq(0).sel(0u32, angoli.at(prima + p(k)));
            g.stop_if(scelta(STRATO).ne(strato));
            // Un riquadro che non c'è è il primo.
            disegno + scelta(RIQUADRO).lt(p(RIQUADRI)).sel(scelta(RIQUADRO), 0u32) * DISEGNO
        } else {
            disegno
        };
        let p = |k: u32| disegni.at(disegno + k);
        // Linee e punti si tagliano da sé.
        let (n, largo, suoi) = (p(PRIMO) + t, p(PASSO), p(SEGNI) | if sottili.is_some() { INTERA } else { 0 });
        let suo = sottili.map(|linea| sottile(g, p, angoli, t, linea));
        let (dove, v) = suo.as_ref().map_or_else(
            || {
                let dove = p(ANGOLI) + t * 3 * largo;
                (dove, [0, 1, 2].map(|k| [0, 1, 2, 3].map(|c| f(angoli.at(dove + largo * k + c)))))
            },
            |s| (s.dove, s.v),
        );
        let [x, y, z, w] = [0, 1, 2, 3].map(|c| v.map(|v| v[c]));
        // Tutto alle spalle, troppo vicino o troppo lontano.
        let (vicini, lontani) = (z.map(|z| z.lt(0.0)), v.map(|[_, _, z, w]| w.lt(z)));
        g.stop_if(tutti(w.map(|w| w.le(0.0))) | (suoi & INTERA).eq(0) & (tutti(vicini) | tutti(lontani)));

        // Sullo schermo, in 256esimi di pixel.
        let [kx, ky, kz, ox, oy, oz] = [0, 1, 2, 3, 4, 5].map(|k| f(p(VISTA + k)));
        let davanti = tutti(w.map(|w| w.gt(0.0)));
        let iw = w.map(|w| w.rcp());
        let limite = 4_194_304.0;
        let (sx, sy) = ([0, 1, 2].map(|k| (x[k] * iw[k] * kx + ox) * 256.0), [0, 1, 2].map(|k| (y[k] * iw[k] * ky + oy) * 256.0));
        let grande = sx.into_iter().chain(sy).map(|v| v.abs()).reduce(|a, b| a.max(b)).unwrap();
        let (px, py) = (sx.map(|v| v.clamp(-limite, limite).round().i()), sy.map(|v| v.clamp(-limite, limite).round().i()));
        let (minimo, massimo) = (|[a, b, c]: [I<'a>; 3]| a.min(b).min(c), |[a, b, c]: [I<'a>; 3]| a.max(b).max(c));
        let r = [minimo(px), minimo(py), massimo(px), massimo(py)];

        // Coi vertici a un 256° di pixel e lati da 32 bit si arriva a rettangoli da otto milioni di pixel: tutti, o quasi.
        let misura = |a: I<'a>, b: I<'a>| (u(b - a) >> 8) + 9;
        let esatto = davanti & grande.lt(limite) & (misura(r[0], r[2]) * misura(r[1], r[3])).lt(1 << 23);

        // I pixel il cui centro può starci dentro, fra le forbici. Chi passa dalle spalle può essere ovunque. Un campione arriva a sette
        // sedicesimi dal centro.
        let (forbici, largo_a) = ([p(FORBICI), p(FORBICI + 1)], if lisci { 7 * 16 } else { 0 });
        let primo = |v: I<'a>, forbici: U<'a>| davanti.sel((v + 127 - largo_a) >> 8, 0).max(i(forbici & 0x7FFF));
        let ultimo = |v: I<'a>, forbici: U<'a>| davanti.sel((v - 129 + largo_a) >> 8, 0x7FFF).min(i(forbici & 0x7FFF));
        let (x0, y0) = (primo(r[0], forbici[0]), primo(r[1], forbici[0] >> 16));
        let (x1, y1) = (ultimo(r[2], forbici[1]), ultimo(r[3], forbici[1] >> 16));
        g.stop_if(x0.gt(x1) | y0.gt(y1));

        let pronto = n * TRI;
        let scrivi = |k: u32, v: U<'a>| pronti.put(pronto + k, v);
        let piano = |k: u32, v: [F<'a>; 3]| v.into_iter().enumerate().for_each(|(j, v)| scrivi(k + j as u32, v.bits()));
        let segni = g.var(suoi);
        let lati = [[(); 3]; 3].map(|r| r.map(|_| g.var(0u32)));
        let resti = lisci.then(|| g.var(0u32));
        let accendi = |c: B<'a>, bit: u32| segni.set(segni.get() | c.sel(bit, 0u32));
        // Da che parte gira: se quella faccia si butta non c'è altro da fare.
        let facce = p(FACCE);
        let guarda = |contrario: B<'a>| {
            if let Some(s) = &suo {
                return accendi(s.dietro, RETRO);
            }
            let giro = contrario.sel(2u32, 1u32);
            g.stop_if((facce & giro).ne(0));
            accendi((facce >> 2 & giro).eq(0), RETRO);
        };

        g.when(esatto, || {
            let [ax, ay, bx, by] = [px[1] - px[0], py[1] - py[0], px[2] - px[0], py[2] - py[0]];
            // Due volte l'area, a 64 bit. Se è negativa si scambiano due vertici.
            let (m, n) = (u(ax * by), u(bx * ay));
            let (basso, alto) = (m - n, u(ax.mul_hi(by) - bx.mul_hi(ay)) - m.lt(n).sel(1u32, 0u32));
            g.stop_if((basso | alto).eq(0));
            let c = i(alto).lt(0);
            guarda(c);
            if sottili.is_none() {
                accendi(c, SCAMBIO);
            }
            let (basso, alto) = (c.sel(0 - basso, basso), c.sel(!alto + basso.eq(0).sel(1u32, 0u32), alto));
            let [ax, ay, bx, by] = [(bx, ax), (by, ay), (ax, bx), (ay, by)].map(|(a, b)| c.sel(a, b));
            // Un lato diviso per 256 arrotondando in giù tiene il segno, e nei pixel cambia di `a` e di `b` giusti.
            let (fx, fy, ix, iy) = (128 - (px[0] & 255), 128 - (py[0] & 255), px[0] >> 8, py[0] >> 8);
            let lato = |k: usize, a: I<'a>, b: I<'a>, area: Option<(U<'a>, U<'a>)>| {
                let h = a * fx + b * fy - tiene!(a, b, 0).sel(0, 1);
                let (c, basso) = match area {
                    None => (h >> 8, u(h)),
                    Some((basso, alto)) => {
                        let s = basso + u(h);
                        (i((alto + u(h >> 31) + s.lt(basso).sel(1u32, 0u32)) << 24 | s >> 8), s)
                    }
                };
                // Fuori dal centro serve anche ciò che la divisione butta.
                if let Some(r) = resti {
                    r.set(r.get() | (basso & 255) << (8 * k as u32));
                }
                [a, b, c - a * ix - b * iy].into_iter().zip(lati[k]).for_each(|(v, l)| l.set(u(v)));
            };
            lato(0, ay - by, bx - ax, Some((basso, alto)));
            lato(1, by, -bx, None);
            lato(2, -ay, ax, None);
            // Quanto cambiano i pesi del secondo e del terzo vertice in un pixel.
            let k = 256.0 / (alto.f() * 4_294_967_296.0 + basso.f());
            let (b, c2) = ([by.f() * k, -bx.f() * k], [-ay.f() * k, ax.f() * k]);
            let scelto = |v: [F<'a>; 3]| [v[0], c.sel(v[2], v[1]), c.sel(v[1], v[2])];
            let (iw, zs) = (scelto(iw), scelto([0, 1, 2].map(|k| z[k] * iw[k] * kz + oz)));
            // Un vertice può stare a migliaia di pixel da qui, con numeri cento volte più grandi: ciò che resta quando si cancellano
            // non deve perdere niente. Si ripesca quanto il primo prodotto ha arrotondato (Kahan).
            let croce = |a: I<'a>, b: F<'a>, c: I<'a>, d: F<'a>| {
                let p = c.f() * d;
                a.f().mad(b, -p) + (-c.f()).mad(d, p)
            };
            let insieme = |v: [F<'a>; 3]| {
                let [v1, v2] = [v[1] - v[0], v[2] - v[0]];
                [v[0], croce(by, v1, ay, v2) * k, croce(ax, v2, bx, v1) * k]
            };
            let zero = g.k(0.0f32);
            scrivi(DA, (px[0].f() * (1.0 / 256.0) - 0.5).bits());
            scrivi(DA + 1, (py[0].f() * (1.0 / 256.0) - 0.5).bits());
            piano(Z, insieme(zs));
            if let Some(s) = &suo {
                s.pesi.into_iter().zip([PESI, PESI + 3, PESI + 6]).for_each(|(v, k)| piano(k, insieme(scelto(v))));
            } else {
                piano(PESI, [zero, b[0] * iw[1], b[1] * iw[1]]);
                piano(PESI + 3, [zero, c2[0] * iw[2], c2[1] * iw[2]]);
                piano(PESI + 6, insieme(iw));
            }
        });
        // Gli altri: enormi, o in parte alle spalle di chi guarda. I lati si calcolano prima della divisione per w. Due triangoli
        // vicini fanno gli stessi conti nello stesso ordine sul lato che hanno in comune, e non lasciano fessure.
        g.when(!esatto, || {
            // Chi sta davanti ha un posto sullo schermo: gli stessi 256esimi dei triangoli esatti, che possono avere un lato in comune.
            let s = [(sx, px), (sy, py)].map(|(s, p)| [0, 1, 2].map(|k| s[k].abs().lt(limite).sel(p[k].f(), s[k]) * (1.0 / 256.0) - 0.5));
            let fino = |k: usize, m: f32| w[k].gt(0.0) & sx[k].abs().max(sy[k].abs()).lt(m);
            let (vicino, visto) = ([0, 1, 2].map(|k| fino(k, limite)), [0, 1, 2].map(|k| fino(k, 1e12)));
            let h = [0, 1, 2].map(|k| {
                let dove = |i: usize, v: F<'a>, scala: F<'a>, o: F<'a>| visto[k].sel(s[i][k] * w[k], v * scala + (o - 0.5) * w[k]);
                [dove(0, x[k], kx, ox), dove(1, y[k], ky, oy), w[k]]
            });
            let lato = |k: usize| {
                let (i, j) = ((k + 1) % 3, (k + 2) % 3);
                let (a, b) = (h[i], h[j]);
                let prima = a[0].lt(b[0]) | a[0].eq(b[0]) & (a[1].lt(b[1]) | a[1].eq(b[1]) & a[2].lt(b[2]));
                let ordina = |a: F<'a>, b: F<'a>| [prima.sel(a, b), prima.sel(b, a)];
                let [x, y, w] = [0, 1, 2].map(|k| ordina(a[k], b[k]));
                let e = [y[0] * w[1] - y[1] * w[0], x[1] * w[0] - x[0] * w[1], x[0] * y[1] - x[1] * y[0]];
                // Se sono sullo schermo tutti e due bastano le differenze, e se uno è vicino il lato passa proprio di lì: sui lati
                // dritti e sui vertici lo zero è zero, come negli interi.
                let ([x, y], due) = (s.map(|s| ordina(s[i], s[j])), visto[i] & visto[j]);
                let [a, b] = [due.sel(y[0] - y[1], e[0]), due.sel(x[1] - x[0], e[1])];
                let (primo, altro) = (prima & vicino[i] | !prima & vicino[j], prima & vicino[j] | !prima & vicino[i]);
                let quale = |v: [F<'a>; 2]| (primo | !altro).sel(v[0], v[1]);
                let c = [a, b, (due | primo | altro).sel(-(a * quale(x) + b * quale(y)), e[2])];
                let su = tiene!(c[0], c[1], 0.0);
                c.map(|v| su.sel(v, -v)).into_iter().zip(lati[k]).for_each(|(v, l)| l.set(v.bits::<u32>()));
                (prima ^ su, e.map(|v| prima.sel(v, -v)))
            };
            let l = [lato(0), lato(1), lato(2)];
            let e = l.map(|l| l.1);
            let d = h[0][0] * e[0][0] + h[0][1] * e[0][1] + h[0][2] * e[0][2];
            g.stop_if(!d.ne(0.0));
            let c = d.lt(0.0);
            guarda(c);
            // Il rettangolo si guarda pixel per pixel: dietro una punta sottile i float non bastano a dire che si è fuori.
            accendi(g.k(true), MOBILE | TAGLIO);
            l.into_iter().enumerate().for_each(|(k, l)| accendi(l.0 ^ c, 1 << (GIRO + k as u32)));
            let k = d.rcp();
            // Un piano `a·x + b·y + c` nell'ordine degli altri: valore, a destra, in giù.
            let piana = |a: F<'a>, b: F<'a>, c: F<'a>| [2, 0, 1].map(|j: usize| (e[0][j] * a + e[1][j] * b + e[2][j] * c) * k);
            let ([zero, uno], zs) = ([0.0f32, 1.0].map(|v| g.k(v)), piana(z[0], z[1], z[2]));
            scrivi(DA, zero.bits());
            scrivi(DA + 1, zero.bits());
            piano(Z, [zs[0] * kz + oz, zs[1] * kz, zs[2] * kz]);
            let pesi = suo.as_ref().map_or([[zero, uno, zero], [zero, zero, uno], [uno; 3]], |s| s.pesi);
            pesi.into_iter().zip([PESI, PESI + 3, PESI + 6]).for_each(|([a, b, c], k)| piano(k, piana(a, b, c)));
        });
        g.when(uno(vicini) | uno(lontani), || {
            accendi(g.k(true), OLTRE);
            scrivi(SPOSTA, g.k(0));
        });
        g.when((suoi & SPINGE).ne(0), || {
            let ([da, dx, dy], [basso, alto]) = ([0, 1, 2].map(|k| f(pronti.at(pronto + Z + k))), [0, 1].map(|k| f(p(LIMITI + k))));
            // Il passo dei float dove il triangolo è più lontano: 2²³ in ogni raddoppio. Di un contorno conta tutto il triangolo.
            let alti = |zw: [[F<'a>; 2]; 3]| zw.map(|[z, w]| w.gt(0.0).sel(z * w.rcp() * kz + oz, alto));
            let qui = alti([0, 1, 2].map(|k| [z[k], w[k]]));
            let tutti = if sottili.is_some() { alti([0, 1, 2].map(|k| [2, 3].map(|c| f(angoli.at(dove + largo * k + c))))) } else { qui };
            let piu_lontano = tutti.map(|z| z.abs()).into_iter().reduce(|a, b| a.max(b)).unwrap();
            let passo = f(piu_lontano.bits::<u32>() & 0x7F80_0000) * (1.0 / 8_388_608.0);
            let [tutto, passi, inclinato, meno, piu] = [0, 1, 2, 3, 4].map(|k| f(p(SPINTA + k)));
            let quanto = suo.as_ref().map_or_else(|| dx.abs().max(dy.abs()), |s| s.inclinato);
            let spinta = (tutto + passi * passo + inclinato * quanto).clamp(meno, piu);
            scrivi(Z, (da + spinta).bits());
            scrivi(SPOSTA, spinta.bits());
            // Può arrivare dove non si può stare ([`Fondo::posti`]).
            let ferma = (suoi & FERMA).ne(0);
            let (basso, alto) = (ferma.sel(basso, 0.0), ferma.sel(alto, 1.0));
            accendi(uno(qui.map(|z| (z + spinta).lt(basso) | (z + spinta).gt(alto))), OLTRE);
        });
        suo.as_ref().and_then(|s| s.riga).into_iter().for_each(|v| scrivi(RIGA, v));
        let resti = resti.map(|r| r.get());
        resti.into_iter().for_each(|r| scrivi(RESTI, r));
        g.when((suoi & STAMPA).ne(0), || {
            let faccia = STAMPI + (segni.get() & RETRO).ne(0).sel(2u32, 0u32);
            let [a, b] = [0, 1].map(|k| disegni.at(disegno + faccia + k));
            scrivi(STAMPO, a);
            scrivi(STAMPO + 1, resti.map_or(b, |r| b | r));
        });
        let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(u);
        let (stato, lati) = (segni.get(), lati.map(|l| l.map(|v| v.get())));
        lati.into_iter().flatten().enumerate().for_each(|(k, v)| scrivi(LATI + k as u32, v));
        scrivi(STATO, stato);
        scrivi(RETTANGOLO, x0 | y0 << 16);
        scrivi(RETTANGOLO + 1, x1 | y1 << 16 | G);
        scrivi(DOVE, dove);
        scrivi(NOME, p(PROGRAMMA) | n);

        // Le tessere che tocca, una per una.
        let (tx0, ty0, tx1, ty1) = (x0 >> LATO, y0 >> LATO, x1 >> LATO, y1 >> LATO);
        let tante = ((tx1 - tx0) * (ty1 - ty0)).ne(0);
        let (tx, ty, suoi_bit) = (g.var(tx0), g.var(ty0), bit_fra(g, n >> 5, [n - t, n - t + p(TRIANGOLI)]));
        g.repeat(|| {
            let (a, b) = (tx.get(), ty.get());
            g.stop_if(b.gt(ty1));
            let fine = a.ge(tx1);
            tx.set(fine.sel(tx0, a + 1));
            ty.set(b + fine.sel(1u32, 0u32));
            let (a0, b0) = (a << LATO, b << LATO);
            let qui = [a0.max(x0), b0.max(y0), (a0 + 63).min(x1), (b0 + 63).min(y1)];
            g.when(tante, || g.next_if(!tocca(g, stato, &|k| lati[k as usize], qui, lisci)[0]));
            let quale = b * riga + a;
            let (t, bit) = (base + quale * passo, g.k(1u32) << quale);
            // Il resto tocca al primo di questo disegno in ogni parola: i suoi vicini di solito sono nelle stesse tessere.
            let prima = maschere.atom(Or, t + 1 + (n >> 5), g.k(1u32) << n);
            g.when((prima & suoi_bit).eq(0), || {
                maschere.atom(Or, t, g.k(1u32) << n / FINESTRA);
                g.when((maschere.atom(Or, segnate + (quale >> 5), bit) & bit).eq(0), || {
                    let posto = maschere.atom(Add, conto, 1);
                    maschere.put(lista + posto, a | b << 16);
                    g.when(posto.eq(0), || [1, 2].into_iter().for_each(|k| maschere.put(conto + k, 1u32)));
                });
            });
        });
    });
}

/// Toglie il primo bit acceso, e dice quale.
fn togli<'a>(v: Var<'a, u32>) -> U<'a> {
    let m = v.get();
    v.set(m & (m - 1));
    m.lsb()
}
/// I bit dei triangoli da `da` ad `a`, escluso, nella parola `k` di una maschera.
fn bit_fra<'a>(g: &'a Writer, k: U<'a>, [da, a]: [U<'a>; 2]) -> U<'a> {
    let prima = |t: U<'a>| {
        let t = t.max(k << 5) - (k << 5);
        t.gt(31).sel(!0u32, (g.k(1u32) << t) - 1)
    };
    prima(a) & !prima(da)
}

/// Un blocco di fili per tessera, un filo per ogni suo blocco di pixel: guarda in ordine i triangoli che una passata ha lì, ne fa l'elenco
/// ([`PEZZO`]) e mette in fila i blocchi che qualcuno può toccare. Un triangolo si legge una volta per tutti e 64.
///
/// Memorie: 0 i triangoli pronti, 1 le maschere, 2 ancora le maschere, dove si scrive. La loro prima parola conta i pezzi presi. Parametri:
/// dove cominciano, tessere per riga e parole di una maschera; della passata il conto delle tessere e la fila, il conto dei blocchi e la
/// fila ([`Passata`]), il primo triangolo e quello dopo l'ultimo; il primo pezzo libero, e quanti ce ne sono. Se non bastano una tessera
/// resta senza elenco.
pub fn affina(lisci: bool) -> Shader {
    fn corpo<'a>(g: &'a Writer, lisci: bool) {
        let [base, riga, passo, tessere, fila, blocchi, in_fila, da, a, primo, tanti] = g.params();
        let [pronti, maschere, scrivi] = [0, 1, 2].map(|k| g.buf(k));
        let (l, comune) = (g.lid(), g.shared(2));
        // Una scheda può lanciarne più di quelle contate.
        g.stop_if(g.block().ge(maschere.at(tessere)));
        let tessera = maschere.at(fila + g.block());
        let (tx, ty) = (tessera & 0xFFFF, tessera >> 16);
        let inizio = base + (ty * riga + tx) * passo;
        let (x, y) = ((tx << LATO) + ((l & 7) << 3), (ty << LATO) + (l >> 3 << 3));
        // Le parole della maschera che hanno triangoli suoi.
        let ogni = |f: &dyn Fn(U<'a>, U<'a>)| {
            let prossima = g.var(da >> 5);
            g.repeat(|| {
                let k = prossima.get();
                g.stop_if(k.gt((a - 1) >> 5));
                let piena = (maschere.at(inizio) >> (k >> 6) & 1).ne(0);
                prossima.set(piena.sel(k, k | 63) + 1);
                g.next_if(!piena);
                f(k << 5, maschere.at(inizio + 1 + k) & bit_fra(g, k, [da, a]));
            });
        };
        let quanti = g.var(0u32);
        ogni(&|_, bit| quanti.set(quanti.get() + bit.ones()));
        let pezzi = (quanti.get() + 31) >> 5;
        g.when(l.eq(0), || comune.put(0, scrivi.atom(Add, 0, pezzi)));
        g.barrier();
        let preso = comune.at(0);
        let (ce, elenco) = ((preso + pezzi).le(tanti), primo + preso);

        let [visti, toccano, coprono, tocco] = [(); 4].map(|_| g.var(0u32));
        let salva = || {
            let dove = (elenco + ((visti.get() - 1) >> 5)) * PEZZO + 32 + l;
            g.when(ce, || {
                scrivi.put(dove, toccano.get());
                scrivi.put(dove + BLOCCO, coprono.get());
            });
            tocco.set(tocco.get() | toccano.get());
            [toccano, coprono].into_iter().for_each(|v| v.set(0));
        };
        ogni(&|parola, bit| {
            let bit = g.var(bit);
            g.repeat(|| {
                g.stop_if(bit.get().eq(0));
                let (n, visto) = (parola + togli(bit), visti.get());
                let r = |k: u32| pronti.at(n * TRI + k);
                let suo = [r(RETTANGOLO), r(RETTANGOLO + 1)];
                let (basso, alto) = (|v: U<'a>| v & 0x7FFF, |v: U<'a>| v >> 16 & 0x7FFF);
                let [x0, y0, x1, y1] = [x.max(basso(suo[0])), y.max(alto(suo[0])), (x + 7).min(basso(suo[1])), (y + 7).min(alto(suo[1]))];
                let lato = |i: u32| [0, 1, 2].map(|k| r(LATI + i * 3 + k));
                let (vicino, intero) = (incontra(x | y << 16, (x | y << 16) + 0x7_0007, suo), (x1 - x0 + (y1 - y0)).eq(14));
                let [tocca, copre] = tocca(g, r(STATO), &lato, [x0, y0, x1, y1], lisci);
                let tocca = tocca & vicino;
                let segna = |v: Var<'a, u32>, c: B<'a>| v.set(v.get() | c.sel(g.k(1u32) << visto, 0u32));
                segna(toccano, tocca);
                segna(coprono, tocca & intero & copre);
                g.when(ce & l.eq(0), || scrivi.put((elenco + (visto >> 5)) * PEZZO + (visto & 31), n));
                visti.set(visto + 1);
                g.when((visto & 31).eq(31), salva);
            });
        });
        g.when((visti.get() & 31).ne(0), salva);

        // Dei blocchi toccati si prende il posto tutto insieme.
        g.barrier();
        let (suo, posto) = (tocco.get().ne(0), g.var(0u32));
        g.when(suo, || posto.set(comune.atom(Add, 1, 1)));
        g.barrier();
        let tutti = comune.at(1);
        g.when(l.eq(0) & tutti.ne(0), || {
            let prima = scrivi.atom(Add, blocchi, tutti);
            comune.put(0, prima);
            g.when(prima.eq(0), || [1, 2].into_iter().for_each(|k| scrivi.put(blocchi + k, 1u32)));
        });
        g.barrier();
        g.when(suo, || {
            let dove = in_fila + 2 * (comune.at(0) + posto.get());
            scrivi.put(dove, x | y << 16);
            scrivi.put(dove + 1, ce.sel(elenco | (pezzi - 1) << 18, NESSUNO));
        });
    }
    Shader::write(BLOCCO, |g| g.once(|| corpo(g, lisci)))
}

/// Uno dei triangoli di cui è fatta una linea o un punto, non troppo lontano dallo schermo e già diviso per w.
struct Sottile<'a> {
    /// Dove comincia il primo angolo della sua figura, dove cadono i tre vertici, e in ognuno quanto contano il secondo e il terzo
    /// angolo, e 1, divisi per w.
    dove: U<'a>,
    v: [[F<'a>; 4]; 3],
    pesi: [[F<'a>; 3]; 3],
    dietro: B<'a>,
    inclinato: F<'a>,
    /// La parola [`RIGA`], se serve.
    riga: Option<U<'a>>,
}
/// Nella parola [`SOTTILE`] c'è quanti angoli ha la figura (1, 2 o 3) e se da uno all'altro si tirano linee.
pub const TIRA: u32 = 4;
/// Un punto è largo al più tanti pixel.
pub const GROSSO: f32 = 1024.0;
/// Il triangolo `t`: due per ogni linea o punto, che nel contorno di un triangolo sono tre.
///
/// ```text
/// 0───2    una linea va da sinistra a destra, comunque sia girata; un punto è una linea lunga quanto è larga
/// │ ╱ │    il primo triangolo è 0 1 2, il secondo 2 1 3
/// 1───3
/// ```
fn sottile<'a>(g: &'a Writer, p: impl Fn(u32) -> U<'a>, angoli: Buf<'a>, t: U<'a>, linea: Linea) -> Sottile<'a> {
    let (come, largo, facce) = (p(SOTTILE), p(PASSO), p(FACCE));
    let (quanti, linee) = (come & 3, (come & TIRA).ne(0));
    let contorno = quanti.eq(3);
    let pezzi = contorno.sel(6u32, 2u32);
    // Dei lati si comincia dall'ultimo, come fa Mesa: negli angoli, dove si coprono, si vede.
    let (figura, pezzo) = (t / pezzi, (t + (contorno & linee).sel(4u32, 0u32)) % pezzi);
    let (lato, meta) = (pezzo >> 1, (pezzo & 1).ne(0));
    let dove = p(ANGOLI) + figura * quanti * largo;
    let leggi = |k: U<'a>| [0, 1, 2, 3].map(|c| f(angoli.at(dove + k * largo + c)));
    // Un punto comincia e finisce nello stesso vertice.
    let altro = linee.sel((lato + 1) % quanti.max(2), lato);
    let (a, b) = (leggi(lato), leggi(altro));
    let [kx, ky, kz, ox, oy, _] = [0, 1, 2, 3, 4, 5].map(|k| f(p(VISTA + k)));

    // Di un contorno conta com'è il triangolo: da che parte gira, e quanto è inclinato.
    let (dietro, inclinato) = (g.var(false), g.var(0.0f32));
    g.when(contorno, || {
        let intera = [0, 1, 2].map(|k| leggi(g.k(k)));
        // Di un triangolo tutto fuori dalla vista non si vede nemmeno il contorno, per quanto largo.
        for c in [0, 1] {
            let oltre = |parte: f32| tutti(intera.map(|v| (v[c] * parte).gt(v[3])));
            g.stop_if(oltre(1.0) | oltre(-1.0));
        }
        // Il volume di tre colonne; con le parti tutte positive, quanto erano grandi i numeri che si cancellano.
        let volume = |[a, b, c]: [[F<'a>; 4]; 3], [k, i, j]: [usize; 3], segno: f32| {
            let per = |a: [F<'a>; 4], b: [F<'a>; 4]| a[i] * b[j] + b[i] * a[j] * segno;
            a[k] * per(b, c) + b[k] * per(c, a) + c[k] * per(a, b)
        };
        let area = volume(intera, [3, 0, 1], -1.0);
        let niente = area.abs().le(volume(intera.map(|v| v.map(|c| c.abs())), [3, 0, 1], 1.0) * 2e-7);
        // Chi non ha area si vede da dietro: così vuole Vulkan.
        let gira = niente.sel(facce >> 2 ^ 3, (area.gt(0.0) ^ (kx * ky).lt(0.0)).sel(1u32, 2u32));
        g.stop_if((facce & gira & 3).ne(0));
        dietro.set((facce >> 2 & gira).eq(0));
        // La profondità è un piano sullo schermo: z = (x·a + y·b + w·c) / w.
        let [dx, dy] = [([2, 1, 3], kx), ([2, 3, 0], ky)].map(|(c, k)| volume(intera, c, -1.0) * kz / (area * k));
        inclinato.set(niente.sel(0.0, dx.abs().max(dy.abs())));
    });

    let suo = p(LARGO);
    let meta_largo = g.either(suo.eq(0), || f(angoli.at(dove + lato * largo + largo - 1)).clamp(1.0, GROSSO), || f(suo)) * 0.5;
    let s = Segmento::nuovo(g, [a, b], [kx, ky, ox, oy], meta_largo, (p(SEGNI) & INTERA).ne(0), linea.tipo);
    g.stop_if(s.niente);
    let (pezzo, y) = (s.pezzo, s.y);
    let x = [linee.sel(s.x[0], s.x[0] - meta_largo), linee.sel(s.x[1], s.x[1] + meta_largo)];
    let [dx, dy] = [x, y].map(|v| v[1] - v[0]);
    let lunga = dx * dx + dy * dy;
    g.stop_if(!lunga.gt(0.0));
    // Quanto si allarga da una parte e dall'altra, e dove finisce davvero: 0 è il primo capo, 1 il secondo.
    let di_traverso = |meta: F<'a>| {
        let k = meta * lunga.rsq();
        [-dy * k, dx * k]
    };
    let (zero, uno) = (g.k(0.0f32), g.k(1.0f32));
    let ([ux, uy], capi) = match linea.tipo {
        Tipo::Dritta => (di_traverso(meta_largo), [zero, uno]),
        // Mezzo pixel in più tutto intorno.
        Tipo::Sfumata => (di_traverso(meta_largo + 0.5), [0.0, 1.0].map(|c| c + (c - 0.5) * lunga.rsq())),
        Tipo::Gradini => {
            let meta_largo = (meta_largo * 2.0).round().max(1.0) * 0.5;
            let alta = dy.abs().gt(dx.abs());
            let va = alta.sel(dy, dx);
            let indietro = va.lt(0.0);
            // Un pixel è suo se la linea esce dal suo rombo: da un capo che ci sta dentro esce sempre, un capo in cui arriva non conta.
            // Dove il centro del pixel direbbe altro, il capo va al bordo da cui si arriva.
            // Una linea larga è tante linee: la prima sta a metà della larghezza da qui.
            let capo = |c: usize| {
                let [u, v] = [alta.sel(y[c], x[c]), alta.sel(x[c], y[c]) - (meta_largo - 0.5)].map(|v| v - v.floor() - 0.5);
                let dentro = (u.abs() + v.abs()).lt(0.5);
                let sposta = dentro & indietro.sel(-u, u).gt(0.0) | indietro & u.eq(0.0);
                sposta.sel(-u - indietro.sel(-0.5, 0.5), 0.0) / va + c as f32
            };
            let verso = |v: F<'a>| v.lt(0.0).sel(-meta_largo, meta_largo);
            ([alta.sel(-verso(dy), 0.0), alta.sel(0.0, verso(dx))], [capo(0), capo(1)])
        }
    };
    // Ciò che si divide per w sullo schermo cambia in linea retta, anche oltre i capi.
    let ai_capi = |[a, b]: [F<'a>; 2]| if linea.tipo == Tipo::Dritta { [a, b] } else { capi.map(|t| a + (b - a) * t) };
    let diviso = |[a, b]: [F<'a>; 2]| ai_capi([a * s.iw[0], b * s.iw[1]]);
    let ([x, y], z) = ([x, y].map(|v| ai_capi(v).map(|v| linea.tipo.passi(v))), diviso(fra(pezzo, a[2], b[2])));

    // Quale capo e quale parte tocca a ogni vertice.
    let vertici = [(meta, g.k(false)), (g.k(false), g.k(true)), (g.k(true), meta)];
    let v = vertici.map(|(capo, sotto)| {
        let (x, y) = (capo.sel(x[1], x[0]) + sotto.sel(ux, -ux), capo.sel(y[1], y[0]) + sotto.sel(uy, -uy));
        [(x - ox) / kx, (y - oy) / ky, capo.sel(z[1], z[0]), uno]
    });
    let (dietro, inclinato) = (dietro.get(), inclinato.get());
    let riga = linea.misurata().then(|| {
        let strada = if linea.tratti { g.either(p(STRADA).eq(NESSUNO), || 0u32, || g.buf(4).at(p(STRADA) + figura)) } else { g.k(0) };
        lato | strada << 2
    });
    // Un punto non ha altri angoli: al loro posto dice dove si è dentro al punto.
    let conta = |quale: u32| fra(pezzo, lato.eq(quale).sel(uno, zero), altro.eq(quale).sel(uno, zero));
    let ([secondo, terzo, tutto], solo) = ([conta(1), conta(2), [uno; 2]].map(diviso), quanti.eq(1));
    let pesi = [
        vertici.map(|(capo, _)| capo.sel(solo.sel(tutto[1], secondo[1]), solo.sel(zero, secondo[0]))),
        vertici.map(|(capo, sotto)| solo.sel(sotto.sel(tutto[0], zero), capo.sel(terzo[1], terzo[0]))),
        vertici.map(|(capo, _)| capo.sel(tutto[1], tutto[0])),
    ];
    Sottile { dove, v, pesi, dietro, inclinato, riga }
}
/// Di due numeri, quelli a questi punti.
fn fra<'a>(punti: [F<'a>; 2], a: F<'a>, b: F<'a>) -> [F<'a>; 2] {
    punti.map(|t| a * (1.0 - t) + b * t)
}
/// Il pezzo che si vede di una linea, da 0 a 1, e i suoi due capi sullo schermo.
struct Segmento<'a> {
    niente: B<'a>,
    pezzo: [F<'a>; 2],
    x: [F<'a>; 2],
    y: [F<'a>; 2],
    iw: [F<'a>; 2],
}
impl<'a> Segmento<'a> {
    /// Si vede anche chi sta fuori dalla vista, se è così largo da arrivarci. `intera`: la profondità può uscire dai limiti.
    fn nuovo(g: &'a Writer, [a, b]: [[F<'a>; 4]; 2], [kx, ky, ox, oy]: [F<'a>; 4], meta_largo: F<'a>, intera: B<'a>, tipo: Tipo) -> Self {
        let (mut pezzo, mut niente) = ([0.0f32, 1.0].map(|v| g.k(v)), g.k(false));
        let mut taglia = |a: F<'a>, b: F<'a>| {
            let t = a / (a - b);
            pezzo = [a.lt(0.0).sel(t.max(pezzo[0]), pezzo[0]), b.lt(0.0).sel(t.min(pezzo[1]), pezzo[1])];
            niente = niente | a.lt(0.0) & b.lt(0.0);
        };
        for [a, b] in [[a[2], b[2]], [a[3] - a[2], b[3] - b[2]]] {
            taglia(intera.sel(1.0, a), intera.sel(1.0, b));
        }
        taglia(a[3] - 1e-20, b[3] - 1e-20);
        for (c, k) in [(0, kx), (1, ky)] {
            let lungo = k.abs() + meta_largo + 1.0;
            taglia(a[3] * lungo + a[c] * k, b[3] * lungo + b[c] * k);
            taglia(a[3] * lungo - a[c] * k, b[3] * lungo - b[c] * k);
        }
        let ([x, y], iw) = ([0, 1].map(|c| fra(pezzo, a[c], b[c])), fra(pezzo, a[3], b[3]).map(|w| w.rcp()));
        let [x, y] = [(x, kx, ox), (y, ky, oy)].map(|(v, k, o)| [0, 1].map(|c| tipo.passi(v[c] * iw[c] * k + o)));
        Segmento { niente: niente | pezzo[0].ge(pezzo[1]), pezzo, x, y, iw }
    }
}
/// Quanta strada c'è prima di ogni linea di una striscia a tratti, in 256esimi di pixel: un filo solo, dopo i vertici.
///
/// Memorie: 0 i disegni, 1 gli angoli, 2 dove si scrive. Parametri: il disegno, quante linee ha, quante ne ha un'istanza (0: di ognuna,
/// se continua quella prima, l'ha scritto [`Fuori`] dove va la sua strada), e la parola in cui si lascia la strada fatta a chi disegna
/// il pezzo dopo.
pub fn strada(gradini: bool) -> Shader {
    Shader::write(1, |g| {
        let ([disegno, linee, suoi, riporto], [disegni, angoli, fuori]) = (g.params(), [0, 1, 2].map(|k| g.buf(k)));
        let p = |k: u32| disegni.at(disegno + k);
        let (largo, fatta) = (p(PASSO), g.var(f(fuori.at(riporto))));
        g.each(linee, |k| {
            let da = p(ANGOLI) + k * 2 * largo;
            let [a, b] = [0, 1].map(|c| [0, 1, 3].map(|k| f(angoli.at(da + largo * c + k))));
            // Si ricomincia a ogni istanza, dove la striscia riparte, e dopo una linea che passa alle spalle di chi guarda.
            let vuota = a[2].le(0.0) | b[2].le(0.0);
            let continua = g.either(suoi.eq(0), || fuori.at(p(STRADA) + k), || ((p(SALTO) >> 1) + k) % suoi);
            let prima = (vuota | continua.eq(0)).sel(0.0, fatta.get());
            fuori.put(p(STRADA) + k, (prima * 256.0).round().u());
            let [x, y] = [0, 1].map(|c| (b[c] / b[2] - a[c] / a[2]) * f(p(VISTA + c as u32)));
            let quanta = prima + if gradini { x.abs().max(y.abs()) } else { (x * x + y * y).sqrt() };
            // Il disegno dei tratti si ripete ogni 16.
            let giro = (p(TRATTI) >> 16).f() * 16.0;
            fatta.set(vuota.sel(0.0, quanta - (quanta / giro).floor() * giro));
        });
        fuori.put(riporto, fatta.get());
    })
}

/// Dove sta un filo: il primo pixel del suo blocco, e il suo. Anche in virgola mobile: si fa una volta sola, fuori dai cicli.
#[derive(Clone, Copy)]
struct Qui<'a> {
    blocco: [U<'a>; 2],
    x: U<'a>,
    y: U<'a>,
    punto: [F<'a>; 2],
}
/// Una passata: i blocchi di 8×8 pixel che possono toccare certi triangoli di un tratto. Le parole che servono a tutti i suoi programmi, i
/// primi [`PASSATA`] parametri.
struct Passata<'a> {
    /// Dove cominciano le maschere, quante tessere ha una riga, quante parole una maschera.
    griglia: [U<'a>; 3],
    /// Dove sono, scritti da [`affina`], il conto dei blocchi (tre parole, come le vuole `Cmd::DispatchUpTo`), e la loro fila. Ognuno ha il
    /// suo primo pixel, poi dov'è l'elenco dei triangoli della sua tessera: il primo pezzo, e nei bit alti quanti sono dopo quello.
    conto: U<'a>,
    fila: U<'a>,
    /// Il primo triangolo, e quello dopo l'ultimo.
    suoi: [U<'a>; 2],
    /// Dove cominciano la profondità e lo stampo (`!0` = non ci sono), e dove si contano i pixel passati.
    fondo: [U<'a>; 2],
    conta: U<'a>,
    /// Quanti pixel ha un campione di chi si vede: vengono uno dopo l'altro.
    fetta: U<'a>,
    /// Il primo disegno del tratto.
    primo: U<'a>,
}
pub const PASSATA: usize = 12;
impl<'a> Passata<'a> {
    fn nuova(p: &[U<'a>]) -> Self {
        Passata { griglia: [p[0], p[1], p[2]], conto: p[3], fila: p[4], suoi: [p[5], p[6]], fondo: [p[7], p[8]], conta: p[9], fetta: p[10], primo: p[11] }
    }
    /// Il blocco `b` c'è? Una scheda può lanciarne più di quelli contati.
    fn vale(&self, maschere: Buf<'a>, b: U<'a>) -> B<'a> {
        b.lt(maschere.at(self.conto))
    }
    /// Il filo `l` del blocco `b`.
    fn qui(&self, maschere: Buf<'a>, b: U<'a>, l: U<'a>) -> Qui<'a> {
        let blocco = maschere.at(self.fila + 2 * b);
        let blocco = [blocco & 0xFFFF, blocco >> 16];
        let (x, y) = (blocco[0] + (l & 7), blocco[1] + (l >> 3 & 7));
        Qui { blocco, x, y, punto: [i(x).f(), i(y).f()] }
    }
}

impl<'a> Qui<'a> {
    /// L'immagine `k` fra quelle su cui si disegna.
    fn foglio(&self, g: &'a Writer, disegni: Buf<'a>, k: u32) -> Foglio<'a> {
        let lati = disegni.at(k);
        let largo = lati & 0xFFFF;
        Foglio { n: ((self.blocco[1] * largo + self.blocco[0]) << 3) + g.lid(), fetta: largo * (lati >> 16) << 6 }
    }
}
/// Le immagini su cui si disegna possono essere più grandi della tela. Di ognuna, prima dei disegni, c'è una parola: quanti blocchi ha
/// una riga, e nei 16 bit alti quante sono le righe. Le prime otto sono i colori, poi viene la profondità, con lo stampo.
pub const FOGLI: usize = 9;
/// Una di loro: dove sta il pixel di ogni filo, e ogni quante parole comincia un campione.
#[derive(Clone, Copy)]
struct Foglio<'a> {
    n: U<'a>,
    fetta: U<'a>,
}
impl<'a> Foglio<'a> {
    fn campione(&self, s: u32) -> U<'a> {
        self.n + self.fetta * s
    }
}

/// Quali campioni di un pixel copre un triangolo. Con un campione solo non serve tenerlo: se non lo copre si va al prossimo triangolo.
struct Coperti<'a> {
    g: &'a Writer,
    quali: Vec<Var<'a, bool>>,
}
impl<'a> Coperti<'a> {
    /// Tutti, se il triangolo copre il blocco; se no quelli in `quali`, dopo aver visto se il pixel è fra quelli in cui può disegnare.
    fn nuovi(g: &'a Writer, modo: Modo, tutti: B<'a>, quali: impl FnOnce() -> Vec<B<'a>>, taglia: impl FnOnce()) -> Self {
        if modo.lisci == 0 {
            g.when(!tutti, || {
                quali().into_iter().for_each(|c| g.next_if(!c));
                taglia();
            });
            return Coperti { g, quali: Vec::new() };
        }
        let quali = g.either_all(tutti, || modo.posti().map(|_| g.k(true)).collect(), quali);
        let coperti = Coperti { g, quali: quali.into_iter().map(|c| g.var(c)).collect() };
        g.when(!tutti, || {
            coperti.basta();
            taglia();
        });
        coperti
    }
    /// Il campione `s` non è coperto, se `c`.
    fn togli(&self, s: usize, c: B<'a>) {
        match self.quali.get(s) {
            Some(v) => v.set(v.get() & !c),
            None => self.g.next_if(c),
        }
    }
    /// Non ne resta nessuno? Al prossimo.
    fn basta(&self) {
        let qualcuno = self.quali.iter().map(|v| v.get()).reduce(|a, b| a | b);
        qualcuno.into_iter().for_each(|c| self.g.next_if(!c));
    }
    /// `a` se il campione `s` è coperto, se no `b`.
    fn sel<T: Word>(&self, s: usize, a: V<'a, T>, b: V<'a, T>) -> V<'a, T> {
        self.quali.get(s).map_or(a, |v| v.get().sel(a, b))
    }
    /// Un bit per campione.
    fn maschera(&self) -> U<'a> {
        maschera(self.g, self.quali.iter().map(|v| v.get()))
    }
    /// Chiama `f` una volta per tutti, o una volta per ognuno, col suo numero: lì dentro `next_if` va al prossimo.
    fn turni(&self, ogni: bool, f: impl FnOnce(&Coperti<'a>, Option<U<'a>>)) {
        if !ogni || self.quali.is_empty() {
            return f(self, None);
        }
        campioni(self.g, self.maschera(), |s, _| {
            let quali = (0..self.quali.len() as u32).map(|k| self.g.var(s.eq(k))).collect();
            f(&Coperti { g: self.g, quali }, Some(s))
        });
    }
}
fn maschera<'a>(g: &'a Writer, quali: impl Iterator<Item = B<'a>>) -> U<'a> {
    (0..).zip(quali).map(|(k, c)| c.sel(1u32 << k, 0u32)).reduce(|a, b| a | b).unwrap_or(g.k(1))
}
/// `f` per ogni bit acceso, finché ce n'è: ha il primo, e ciò che resta da guardare.
fn campioni<'a>(g: &'a Writer, quali: U<'a>, f: impl FnOnce(U<'a>, Var<'a, u32>)) {
    let resta = g.var(quali);
    g.repeat(|| {
        let r = resta.get();
        g.stop_if(r.eq(0));
        resta.set(r & (r - 1));
        f(r.lsb(), resta);
    });
}

/// Quali campioni di un pixel stanno dentro i lati di un triangolo.
fn dentro<'a>(g: &'a Writer, modo: Modo, r: impl Fn(u32) -> U<'a>, q: &Qui<'a>) -> Vec<B<'a>> {
    let (stato, lato) = (r(STATO), |i: u32| [0, 1, 2].map(|k| r(LATI + i * 3 + k)));
    // Un numero per campione: è negativo se sta fuori.
    let esatto = || {
        let (lati, resti) = ([0, 1, 2].map(lato), r(RESTI));
        let e = lati.map(|[a, b, c]| q.x * a + q.y * b + c);
        let fuori = |[x, y]: [i32; 2]| {
            let e = [0, 1, 2].map(|k| {
                let (resto, [a, b, _]) = (resti >> (8 * k as u32) & 255, lati[k].map(i));
                if [x, y] == [0; 2] { e[k] } else { e[k] + u((i(resto) + a * (16 * x) + b * (16 * y)) >> 8) }
            });
            i(e[0] | e[1] | e[2])
        };
        modo.posti().map(fuori).collect()
    };
    let mobile = || {
        let fuori = |posto: [i32; 2]| {
            let [x, y] = [0, 1].map(|k| if posto[k] == 0 { q.punto[k] } else { q.punto[k] + posto[k] as f32 / 16.0 });
            let e = [0, 1, 2].map(|i| {
                let [a, b, c] = lato(i).map(f);
                (a * x + b * y + c).ge(0.0) ^ (stato & 1 << (GIRO + i)).ne(0)
            });
            tutti(e).sel(0, -1)
        };
        modo.posti().map(fuori).collect()
    };
    g.either_all((stato & MOBILE).eq(0), esatto, mobile).into_iter().map(|e| e.ge(0)).collect()
}

/// Passa in ordine i triangoli che coprono il pixel, e per ognuno chiama `f1` col suo posto, i suoi segni e i campioni che copre: lì
/// dentro `next_if` va al prossimo.
fn passa<'a>(g: &'a Writer, modo: Modo, [pronti, maschere]: [Buf<'a>; 2], p: &Passata<'a>, q: &Qui<'a>, f1: impl FnOnce(U<'a>, U<'a>, &Coperti<'a>)) {
    // Con una barriera il processore va a blocchi: ciò che è uguale per tutto il blocco si conta una volta sola.
    g.barrier();
    let ([bx, by], [base, riga, passo]) = (q.blocco, p.griglia);
    let elenco = maschere.at(p.fila + 2 * g.block() + 1);
    // Senza elenco si guardano tutti i triangoli della tessera.
    let (ce, maschera) = (elenco.ne(NESSUNO), base + ((by >> LATO) * riga + (bx >> LATO)) * passo + 1);
    let (primo, posto) = ((elenco & 0x3_FFFF) * PEZZO, (by & 56) + (bx >> 3 & 7));
    let (parola, fine) = (g.var(ce.sel(0, p.suoi[0] >> 5)), ce.sel((elenco >> 18) + 1, (p.suoi[1] + 31) >> 5));
    g.repeat(|| {
        let k = parola.get();
        g.stop_if(k.ge(fine));
        parola.set(k + 1);
        let pezzo = primo + k * PEZZO;
        let bit = |quale: u32| maschere.at(pezzo + 32 + quale * BLOCCO + posto);
        let bit = g.either_all(ce, || [0, 1].map(bit).into(), || [maschere.at(maschera + k) & bit_fra(g, k, p.suoi), g.k(0)].into());
        let (resta, coprono) = (g.var(bit[0]), bit[1]);
        g.repeat(|| {
            g.stop_if(resta.get().eq(0));
            let quale = togli(resta);
            let n = g.either(ce, || maschere.at(pezzo + quale), || (k << 5) + quale);
            let r = |k: u32| pronti.at(n * TRI + k);
            let (stato, suo) = (r(STATO), [r(RETTANGOLO), r(RETTANGOLO + 1)]);
            g.when(!ce, || g.next_if(!incontra(bx | by << 16, (bx | by << 16) + 0x7_0007, suo)));
            // Dove copre tutto il blocco non c'è niente da guardare.
            let copre = (coprono >> quale & 1).ne(0);
            let coperti = Coperti::nuovi(g, modo, copre, || dentro(g, modo, r, q), || {
                g.when((stato & TAGLIO).ne(0), || {
                    let p = q.x | q.y << 16;
                    g.next_if(!incontra(p, p, suo));
                });
            });
            f1(n * TRI, stato, &coperti);
        });
    });
}

/// La profondità e lo stampo in un pixel, campione per campione: ciò che c'è adesso, se c'è un'immagine per tenerlo.
struct Fondo<'a> {
    g: &'a Writer,
    mem: Buf<'a>,
    /// Il disegno `n` comincia a `primo + n · DISEGNO`.
    disegni: Buf<'a>,
    primo: U<'a>,
    modo: Modo,
    ce: B<'a>,
    ora: Vec<(U<'a>, Var<'a, f32>)>,
    stampi: Vec<Timbro<'a>>,
    /// Quante volte un triangolo è passato.
    passati: Var<'a, u32>,
}
/// Lo stampo di un campione: dove sta, com'era e com'è.
struct Timbro<'a> {
    posto: U<'a>,
    prima: U<'a>,
    ora: Var<'a, u32>,
}
impl<'a> Fondo<'a> {
    /// `da`: dove cominciano la profondità e lo stampo.
    fn leggi(g: &'a Writer, modo: Modo, [mem, disegni]: [Buf<'a>; 2], da: [U<'a>; 2], q: &Qui<'a>, primo: U<'a>) -> Self {
        let foglio = q.foglio(g, disegni, FOGLI as u32 - 1);
        let [(ce, fondo), (_, stampo)] = da.map(|da| {
            let (ce, posti) = (da.ne(NESSUNO), (0..modo.campioni()).map(|s| da + foglio.campione(s)).collect::<Vec<_>>());
            let ora = g.either_all(ce, || posti.iter().map(|p| mem.at(*p)).collect(), || posti.iter().map(|_| g.k(0)).collect());
            (ce, posti.into_iter().zip(ora))
        });
        let stampi = stampo.filter(|_| modo.stampo).map(|(posto, prima)| Timbro { posto, prima, ora: g.var(prima) }).collect();
        Fondo { g, mem, disegni, primo, modo, ce, ora: fondo.map(|(posto, ora)| (posto, g.var(f(ora)))).collect(), stampi, passati: g.var(0u32) }
    }
    /// I limiti del disegno di un triangolo, poi quelli in cui può stare la profondità alla fine: gli stessi per chi ci si ferma, se no
    /// da 0 a 1, anche in un'immagine che terrebbe altro.
    fn limiti(&self, stato: U<'a>) -> [[F<'a>; 2]; 2] {
        let (qui, ferma) = (self.primo + (stato & 0xFFFF) * DISEGNO + LIMITI, (stato & FERMA).ne(0));
        let [a, b] = [0, 1].map(|k| f(self.disegni.at(qui + k)));
        [[a, b], [ferma.sel(a, 0.0), ferma.sel(b, 1.0)]]
    }
    /// La profondità di un triangolo. Dove è fuori dai limiti non copre niente.
    fn triangolo(&self, r: impl Fn(u32) -> U<'a>, stato: U<'a>, q: &Qui<'a>, coperti: &Coperti<'a>) -> Vec<F<'a>> {
        let (g, [z, zx, zy]) = (self.g, [0, 1, 2].map(|k| f(r(Z + k))));
        let [dx, dy] = [0, 1].map(|k| q.punto[k] - f(r(DA + k as u32)));
        let qui = zy.mad(dy, zx.mad(dx, z));
        let z: Vec<F<'a>> = self.modo.posti().map(|p| if p == [0; 2] { qui } else { qui + zy.mad(p[1] as f32 / 16.0, zx * (p[0] as f32 / 16.0)) }).collect();
        let limita = || {
            // Si taglia dov'era prima di spostarla.
            let ([[a, b], [basso, alto]], sposta, taglia) = (self.limiti(stato), f(r(SPOSTA)), (stato & INTERA).eq(0));
            z.iter().enumerate().for_each(|(s, z)| coperti.togli(s, taglia & (z.lt(a + sposta) | z.gt(b + sposta))));
            z.iter().map(|z| z.clamp(basso, alto)).collect()
        };
        let z = g.either_all((stato & OLTRE).ne(0), limita, || z.clone());
        coperti.basta();
        z.into_iter().map(|z| self.tenuta(z)).collect()
    }
    /// Prova la profondità e lo stampo, che può cambiare anche dove non si passa. Se non passa niente si va al prossimo.
    fn prova(&self, z: &[F<'a>], stato: U<'a>, r: impl Fn(u32) -> U<'a>, coperti: &Coperti<'a>) {
        let g = self.g;
        let passa: Vec<B<'a>> = z
            .iter()
            .zip(&self.ora)
            .map(|(z, (_, ora))| {
                let ora = ora.get();
                (stato & z.lt(ora).sel(1u32 << PASSA, z.eq(ora).sel(2u32 << PASSA, 4u32 << PASSA))).ne(0)
            })
            .collect();
        if !self.stampi.is_empty() {
            g.when((stato & STAMPA).ne(0), || {
                let (a, b) = (r(STAMPO), r(STAMPO + 1));
                let (valore, guarda, scrive) = (a & 255, a >> 8 & 255, a >> 16 & 255);
                for (s, (t, passa)) in self.stampi.iter().zip(&passa).enumerate() {
                    let (c, suo) = (t.ora.get(), valore & guarda);
                    let ce = c & guarda;
                    let qui = (a & suo.lt(ce).sel(1u32 << 24, suo.eq(ce).sel(2u32 << 24, 4u32 << 24))).ne(0);
                    let mossa = qui.sel(passa.sel(b >> 27, b >> 24), a >> 27) & 7;
                    let (piu, meno) = (c + 1, c - 1);
                    let tutte = [g.k(0u32), valore, piu.min(255), c.max(1) - 1, c ^ 255, piu & 255, meno & 255];
                    let nuovo = tutte.into_iter().zip(1u32..).fold(c, |v, (m, k)| mossa.eq(k).sel(m, v));
                    t.ora.set(coperti.sel(s, c & (scrive ^ 255) | nuovo & scrive, c));
                    coperti.togli(s, !qui);
                }
            });
        }
        passa.into_iter().enumerate().for_each(|(s, p)| coperti.togli(s, !p));
        coperti.basta();
    }
    /// La profondità come la tiene l'immagine.
    fn tenuta(&self, z: F<'a>) -> F<'a> {
        if self.modo.passi == 0 { z } else { da_passo((z.clamp(0.0, 1.0) * ultimo_passo(self.modo.passi)).round(), self.modo.passi) }
    }
    /// È passato.
    fn segna(&self, z: &[F<'a>], stato: U<'a>, coperti: &Coperti<'a>) {
        let scrive = (stato & SCRIVE).ne(0);
        for (s, (z, (_, v))) in z.iter().zip(&self.ora).enumerate() {
            let ora = v.get();
            v.set(coperti.sel(s, scrive.sel(*z, ora), ora));
            self.passati.set(self.passati.live() + coperti.sel(s, self.g.k(1u32), self.g.k(0u32)));
        }
    }
    fn scrivi(&self, s: usize) {
        let (posto, ora) = self.ora[s];
        self.g.when(self.ce, || self.mem.put(posto, ora.get()));
    }
    /// Lo stampo cambia anche dove non si vede niente di nuovo.
    fn timbra(&self) {
        for t in &self.stampi {
            let ora = t.ora.get();
            self.g.when(ora.ne(t.prima), || self.mem.put(t.posto, ora));
        }
    }
    /// Aggiunge i passati di tutto il blocco alla parola `dove`.
    fn conta(&self, dove: U<'a>) {
        let (g, somma) = (self.g, self.g.shared(1));
        somma.atom(Add, 0, self.passati.get());
        g.barrier();
        let tutti = somma.at(0);
        g.when(g.lid().eq(0) & tutti.ne(0), || _ = self.mem.atom(Add, dove, tutti));
    }
}

/// Un filo per pixel: chi si vede, di tutti i triangoli opachi di un tratto.
///
/// Memorie: 0 i triangoli pronti, 1 le maschere, 2 chi si vede (programma e triangolo, 0 = nessuno), nell'ordine dei fili, 3 quella
/// dell'app, con la profondità, lo stampo e il conto dei pixel passati, 4 i disegni.
pub fn visibile(modo: Modo) -> Shader {
    Shader::write(BLOCCO, |g| vede(g, modo))
}
/// I campioni di un pixel vedono triangoli diversi: di solito è uno solo, e basta scrivere il primo.
const DIVERSI: u32 = 1 << 31;
fn vede<'a>(g: &'a Writer, modo: Modo) {
    let p = Passata::nuova(&g.params::<PASSATA>());
    let [pronti, maschere, chi, mem, disegni] = [0, 1, 2, 3, 4].map(|k| g.buf(k));
    let (n, q) = (g.gid(), p.qui(maschere, g.block(), g.lid()));
    let nomi: Vec<_> = modo.posti().map(|_| g.var(0u32)).collect();
    g.when(p.vale(maschere, g.block()), || {
        let fondo = Fondo::leggi(g, modo, [mem, disegni], p.fondo, &q, p.primo);
        passa(g, modo, [pronti, maschere], &p, &q, |posto, stato, coperti| {
            let r = |k: u32| pronti.at(posto + k);
            let z = fondo.triangolo(r, stato, &q, coperti);
            fondo.prova(&z, stato, r, coperti);
            fondo.segna(&z, stato, coperti);
            nomi.iter().enumerate().for_each(|(s, nome)| nome.set(coperti.sel(s, r(NOME), nome.get())));
        });
        nomi.iter().enumerate().for_each(|(s, nome)| g.when(nome.get().ne(0), || fondo.scrivi(s)));
        fondo.timbra();
        if modo.conta {
            fondo.conta(p.conta);
        }
    });
    let nomi: Vec<U<'a>> = nomi.iter().map(|n| n.get()).collect();
    match nomi[1..].iter().map(|v| v.ne(nomi[0])).reduce(|a, b| a | b) {
        None => chi.put(n, nomi[0]),
        Some(diversi) => {
            chi.put(n, nomi[0] | diversi.sel(DIVERSI, 0));
            g.when(diversi, || (1..).zip(&nomi[1..]).for_each(|(s, nome)| chi.put(n + p.fetta * s, *nome)));
        }
    }
}

/// Un programma dell'app: che cosa fa di un vertice e di un pixel.
pub trait Fase {
    /// Quanti numeri un vertice dà a chi colora, oltre alla posizione.
    fn valori(&self) -> u32;
    /// La posizione (`x`, `y`, `z`, `w`, come in Vulkan) e i valori, poi quelli da salvare.
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>);
    fn salvati(&self) -> Salvati {
        Salvati::default()
    }
    /// Quale valore di un vertice, un numero intero, dice su che strato delle immagini va la sua figura ([`Tela::strati`]), e quale in
    /// che riquadro ([`Disegno::altri`]). Conta il vertice che comanda, come per ciò che non sfuma.
    ///
    /// [`Tela::strati`]: crate::quadro::Tela::strati
    /// [`Disegno::altri`]: crate::quadro::Disegno::altri
    fn sceglie(&self) -> [Option<u32>; 2] {
        [None; 2]
    }
    /// Fra i vertici e i pixel c'è un programma che da ogni figura ne crea altre? Allora non si chiama [`vertice`](Fase::vertice), ma
    /// [`crea`](Fase::crea).
    fn geometria(&self) -> Option<Geometria> {
        None
    }
    /// Dai vertici di una figura, da calcolare, quelle nuove: [`Fuori::vertice`] vuole ciò che darebbe [`vertice`](Fase::vertice). Di
    /// posti dove metterle ce n'è uno per fila ([`Geometria::file`]).
    fn crea<'a>(&self, _: &[Vertice<'a>], _: &[Fuori<'a>]) {}
    fn colore<'a>(&self, p: &Pixel<'a>) -> Tinta<'a>;
    /// Butta dei pixel con [`Tinta::scarta`]?
    fn scarta(&self) -> bool {
        false
    }
    /// La profondità la decide [`Tinta::fondo`]: si prova dopo aver colorato.
    fn tardi(&self) -> bool {
        false
    }
    /// La profondità si prova e si scrive prima di colorare, anche per i pixel che poi si buttano.
    fn presto(&self) -> bool {
        false
    }
    /// Vuole girare una volta per campione, non per pixel?
    fn campione(&self) -> bool {
        false
    }
    /// Dove il triangolo è tagliato, oltre che dai suoi lati: si chiede per ogni campione, e vuole [`scarta`](Fase::scarta).
    fn taglia<'a>(&self, _: &Pixel<'a>) -> Option<B<'a>> {
        None
    }
    /// Colorare scrive anche nella memoria dell'app: i pixel fuori dalla tela, che di solito finiscono nel resto dei blocchi, si notano.
    fn scrive(&self) -> bool {
        false
    }
}

/// Memorie in cui si possono salvare i vertici.
pub const SALVATE: usize = 4;
/// Le parole che [`figure`] lascia a chi salva: quante figure ci stanno, quante ne ha un'istanza, da che parola comincia ogni memoria.
pub const LASCIATE: u32 = 2 + SALVATE as u32;
/// I numeri di un vertice da salvare ([`Modo::salva`]): di ognuno in quale memoria, e a che parola del vertice. E quante parole ha un
/// vertice in ogni memoria (0 = non si usa), e di che fila sono i suoi vertici ([`Geometria::file`]).
#[derive(Clone, Debug, Default)]
pub struct Salvati {
    pub quali: Vec<[u32; 2]>,
    pub passi: [u32; SALVATE],
    pub file: [u32; SALVATE],
}

/// Che cosa dà chi colora un pixel: un colore per ogni immagine su cui si disegna, un secondo per pesare chi si mescola, se il pixel si
/// butta, quali campioni si tengono (un bit l'uno), la sua profondità.
#[derive(Default)]
pub struct Tinta<'a> {
    pub colori: Vec<[F<'a>; 4]>,
    pub secondo: Option<[F<'a>; 4]>,
    pub scarta: Option<B<'a>>,
    pub maschera: Option<U<'a>>,
    pub fondo: Option<F<'a>>,
}

/// Un programma di geometria: quanti vertici ha una figura che entra (1, 2, 3, e coi vicini 4 o 6), quante volte gira per ognuna, quanti
/// vertici dà al più ogni volta, e che cosa fanno: punti, spezzate, strisce di triangoli.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometria {
    pub entrano: u32,
    pub giri: u32,
    pub vertici: u32,
    pub forma: Forma,
    /// Quante file di figure crea, una indipendente dall'altra: si salvano e si contano tutte, e se ne disegna una.
    pub file: u32,
    pub disegna: u32,
}
impl Geometria {
    /// Quale fila sta in quel posto delle memorie di lavoro: quella che si disegna è la prima.
    pub fn fila(self, posto: u32) -> u32 {
        (posto + self.disegna) % self.file
    }
    /// Quante figure vengono al più da una: il posto c'è per tutte, e quelle che mancano stanno alle spalle di chi guarda.
    pub fn posti(self) -> u32 {
        (self.giri * (self.vertici + 1).saturating_sub(self.forma as u32)).max(1)
    }
}
/// Quante parole ha un angolo. Se dopo un programma di geometria i vertici si salvano, ci sono anche i numeri da salvare: chi li copia
/// ([`copia`]) sa dove solo quando si sa quante figure ha creato ogni filo. L'ultimo valore resta in fondo.
pub fn passo(app: &dyn Fase, modo: Modo) -> u32 {
    4 + app.valori() + if modo.salva && app.geometria().is_some() { app.salvati().quali.len() as u32 + 1 } else { 0 }
}

/// Che cosa riceve chi calcola un vertice.
#[derive(Clone, Copy)]
pub struct Vertice<'a> {
    pub g: &'a Writer,
    /// La memoria dell'app: chi la legge soltanto, e chi ci scrive. Poi la parola da cui cominciano le costanti del disegno.
    pub mem: Buf<'a>,
    pub viva: Buf<'a>,
    pub costanti: U<'a>,
    pub indice: U<'a>,
    pub istanza: U<'a>,
    /// Quanto c'è già di sommato all'indice e all'istanza, e che figura è della sua istanza.
    pub primo: U<'a>,
    pub prima: U<'a>,
    pub figura: U<'a>,
    /// Il numero del disegno.
    pub numero: U<'a>,
}

/// Come i vertici diventano triangoli, linee o punti.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fila {
    /// Tre vertici nuovi ogni volta.
    #[default]
    Sciolti,
    /// Uno nuovo, e gli ultimi due.
    Striscia,
    /// Uno nuovo, l'ultimo e il primo di tutti.
    Ventaglio,
    /// Una linea ogni due vertici, o da ogni vertice al prossimo.
    Linee,
    Spezzata,
    Punti,
    /// Le stesse coi vertici vicini, che vede solo chi crea figure ([`Fase::geometria`]). Una linea ha quello prima e quello dopo, un
    /// triangolo uno oltre ogni lato: i suoi sono il primo, il terzo e il quinto.
    LineeVicine,
    SpezzataVicina,
    ScioltiVicini,
    StrisciaVicina,
}
impl Fila {
    pub fn forma(self) -> Forma {
        match self {
            Fila::Punti => Forma::Punti,
            Fila::Linee | Fila::Spezzata | Fila::LineeVicine | Fila::SpezzataVicina => Forma::Linee,
            _ => Forma::Triangoli,
        }
    }
    /// Quanti vertici ha una figura, coi vicini.
    pub fn vertici(self) -> u32 {
        match self {
            Fila::LineeVicine | Fila::SpezzataVicina => 4,
            Fila::ScioltiVicini | Fila::StrisciaVicina => 6,
            _ => self.forma() as u32,
        }
    }
    /// Quella che non lega le figure fra loro, se ognuna ha tanti vertici.
    fn sciolta(vertici: u32) -> Fila {
        match vertici {
            1 => Fila::Punti,
            2 => Fila::Linee,
            3 => Fila::Sciolti,
            4 => Fila::LineeVicine,
            _ => Fila::ScioltiVicini,
        }
    }
    /// Ogni vertice fa una figura con quelli di prima?
    pub fn lega(self) -> bool {
        self != Fila::sciolta(self.vertici())
    }
    /// Quante figure vengono da tanti vertici. Se la striscia riparte si prova da ogni vertice, e non tutte ci sono.
    pub fn figure(self, vertici: u32, riparte: bool) -> u32 {
        let per = self.vertici();
        match self {
            Fila::StrisciaVicina if !riparte => vertici.saturating_sub(4) / 2,
            _ if self.lega() => vertici.saturating_sub(per - 1),
            _ => vertici / per,
        }
    }
}

/// Un indice, che comincia da quel byte e ne ha 1, 2 o 4; e il più grande che ci sta.
/// L'indice `k` di un elenco: dopo la fine valgono zero.
fn indice<'a>(g: &'a Writer, mem: Buf<'a>, [da, larghi, quanti]: [U<'a>; 3], k: U<'a>) -> U<'a> {
    let byte = da + k * larghi;
    g.either(k.lt(quanti), || mem.at(byte >> 2) >> (byte << 3) & massimo(g, larghi), || 0u32)
}
fn massimo<'a>(g: &'a Writer, larghi: U<'a>) -> U<'a> {
    g.k(NESSUNO) >> (g.k(32u32) - (larghi << 3))
}

/// Una striscia riparte da capo dopo un indice con tutti i bit accesi. Un filo per indice, e quattro parole ogni 64: le prime due dicono
/// quali sono fatti così.
///
/// Memorie: 0 quella dell'app, 1 i segni. Parametri: da che byte e di quanti byte sono gli indici, quanti ce ne sono, quanti ne vuole il
/// disegno, dove sono i segni.
pub fn riparte() -> Shader {
    Shader::write(BLOCCO, |g| {
        let [da, larghi, ci_sono, quanti, dove] = g.params();
        let (mem, segni, l, qui) = (g.buf(0), g.buf(1), g.lid(), g.shared(2));
        g.when(g.gid().lt(quanti), || {
            let riparte = indice(g, mem, [da, larghi, ci_sono], g.gid()).eq(massimo(g, larghi));
            g.when(riparte, || _ = qui.atom(Or, l >> 5, g.k(1u32) << l));
        });
        g.barrier();
        g.when(l.lt(2), || segni.put(dove + g.block() * 4 + l, qui.at(l)));
    })
}
/// Un filo solo, dopo [`riparte`]. Le altre due parole: da che indice comincia la striscia aperta all'inizio di quei 64, e quante figure
/// ci sono prima.
///
/// Memorie: 0 i segni. Parametri: dove sono, di quanti gruppi da 64, e quanti indici servono prima di quello che compie una figura.
pub fn riprese() -> Shader {
    Shader::write(1, |g| {
        let ([dove, gruppi, servono], segni) = (g.params(), g.buf(0));
        let (da, figure) = (g.var(0u32), g.var(0u32));
        g.each(gruppi, |k| {
            let (qui, primo) = (dove + k * 4, k << 6);
            let r = [0, 1].map(|k| segni.at(qui + k));
            segni.put(qui + 2, da.get());
            segni.put(qui + 3, figure.get());
            let [a, b] = compie(g, r, primo - da.get(), servono);
            figure.set(figure.get() + a.ones() + b.ones());
            g.when((r[0] | r[1]).ne(0), || da.set(primo + ultimo(r) + 1));
        });
    })
}
/// L'ultimo bit acceso di 64.
fn ultimo<'a>([a, b]: [U<'a>; 2]) -> U<'a> {
    b.ne(0).sel(b.msb() + 32, a.msb())
}
/// Quali di 64 indici compiono una figura: ne vogliono prima `servono`, della stessa striscia. Quella aperta all'inizio ne ha già `tanti`.
fn compie<'a>(g: &'a Writer, r: [U<'a>; 2], tanti: U<'a>, servono: U<'a>) -> [U<'a>; 2] {
    let mut no = [r[0] | tanti.lt(servono).sel((g.k(1u32) << (servono - tanti)) - 1, 0), r[1]];
    for k in 1..6 {
        let serve = servono.ge(k);
        no = [no[0] | serve.sel(r[0] << k, 0), no[1] | serve.sel(r[1] << k | r[0] >> (32 - k), 0)];
    }
    // Coi triangoli e i loro vicini se ne compie una ogni due indici: se la striscia comincia da un posto pari, nei dispari. Quali
    // strisce cominciano così lo dice una somma: 1 al loro primo indice le spegne tutte, fino a dove si riparte.
    let (pari, dentro) = (0x5555_5555, r.map(|r| !r));
    let comincia = [(r[0] << 1 & pari | !tanti & 1) & dentro[0], (r[1] << 1 | r[0] >> 31) & pari & dentro[1]];
    let basso = dentro[0] + comincia[0];
    let somma = [basso, dentro[1] + comincia[1] + basso.lt(comincia[0]).sel(1u32, 0u32)];
    [0, 1].map(|k| !(no[k] | servono.eq(5).sel(dentro[k] & !somma[k] ^ !pari, 0)))
}

/// Dell'indice `fine` in una striscia che riparte: da quale comincia la sua striscia, se compie una figura, e quante ce ne sono prima.
fn ripresa<'a>(g: &'a Writer, segni: Buf<'a>, riprese: U<'a>, fine: U<'a>, servono: U<'a>) -> (U<'a>, B<'a>, U<'a>) {
    let (qui, primo, bit, alto) = (riprese + (fine >> 6) * 4, fine & !63, g.k(1u32) << fine, (fine & 32).ne(0));
    let [a, b, aperta, altre] = [0, 1, 2, 3].map(|k| segni.at(qui + k));
    let sotto = |[a, b]: [U<'a>; 2]| [a & alto.sel(NESSUNO, bit - 1), b & alto.sel(bit - 1, 0)];
    let r = sotto([a, b]);
    let da = (r[0] | r[1]).ne(0).sel(primo + ultimo(r) + 1, aperta);
    let intera = (alto.sel(b, a) & bit).eq(0) & (fine - da).ge(servono) & (servono.ne(5) | ((fine - da) & 1).ne(0));
    let [a, b] = sotto(compie(g, [a, b], primo - aperta, servono));
    (da, intera, altre + a.ones() + b.ones())
}

/// Un filo solo, prima dei vertici di un disegno: conta le figure che escono, e quante ne stanno nelle memorie in cui si salvano. Lascia
/// ai vertici quel numero, quante ce ne sono in un'istanza, e da che parola di ogni memoria si comincia.
///
/// Memorie: 0 quella dell'app, 1 i segni delle strisce che ripartono. Parametri: quante figure ha al più un'istanza, le istanze, i
/// vertici di una figura, i segni della striscia, l'ultimo indice, quanti ne servono prima di quello che compie una figura; dove si
/// lascia ciò che serve ai vertici, e dove l'app dice le memorie: la prima parola delle quattro, quanti byte hanno, quanti sono pieni.
/// Poi a che parole si sommano, a 64 bit, le figure salvate (e subito dopo quelle da salvare) e quelle uscite. In fondo i passi di
/// [`Salvati`]. Ciò che non serve è `!0`.
///
/// `create`: dopo un programma di geometria. Al posto dei segni c'è quante figure ha creato ogni filo, e i fili sono il primo parametro:
/// diventa quante ce n'erano prima, e in fondo quante sono in tutto.
pub fn figure(create: bool) -> Shader {
    Shader::write(1, |g| {
        let [al_piu, istanze, vertici, riprese, ultimo, servono, dove, memorie, salvate, uscite, a, b, c, d] = g.params();
        let passi = [a, b, c, d];
        let (viva, segni) = (g.buf(0), g.buf(1));
        let una = if create {
            let somma = g.var(0u32);
            g.each(al_piu, |k| {
                let (qui, prima) = (riprese + k, somma.get());
                somma.set(prima + segni.at(qui));
                segni.put(qui, prima);
            });
            segni.put(riprese + al_piu, somma.get());
            somma.get()
        } else {
            g.either(riprese.eq(NESSUNO), || al_piu, || {
                let (_, intera, prima) = ripresa(g, segni, riprese, ultimo, servono);
                prima + intera.sel(1u32, 0u32)
            })
        };
        let tutte = [una * istanze, una.mul_hi(istanze)];
        let conta = |dove: U<'_>, n: [U<'_>; 2]| {
            g.when(dove.ne(NESSUNO), || {
                let basso = viva.at(dove) + n[0];
                viva.put(dove, basso);
                viva.put(dove + 1, viva.at(dove + 1) + n[1] + basso.lt(n[0]).sel(1u32, 0u32));
            });
        };
        conta(uscite, tutte);
        g.when(memorie.ne(NESSUNO), || {
            let stanno = g.var(tutte[1].eq(0).sel(tutte[0], NESSUNO));
            let pieni = [0, 1, 2, 3].map(|k| viva.at(memorie + 8 + k));
            for k in 0..SALVATE {
                g.when(passi[k].ne(0), || {
                    let byte = viva.at(memorie + 4 + k as u32);
                    stanno.set(stanno.get().min((byte.max(pieni[k]) - pieni[k]) / (passi[k] * vertici * 4)));
                });
            }
            let stanno = stanno.get();
            segni.put(dove, stanno);
            segni.put(dove + 1, una);
            for k in 0..SALVATE {
                segni.put(dove + 2 + k as u32, viva.at(memorie + k as u32) + (pieni[k] >> 2));
                viva.put(memorie + 8 + k as u32, pieni[k] + stanno * vertici * passi[k] * 4);
            }
            conta(salvate, [stanno, g.k(0)]);
            conta(salvate.eq(NESSUNO).sel(NESSUNO, salvate + 2), tutte);
        });
    })
}

/// Il posto di una figura in una striscia: da che vertice comincia, da quale comincia la striscia, e se è girata: nei triangoli dispari
/// si scambiano due vertici, così vanno tutti dalla stessa parte. Poi il suo numero, e se c'è: dove si riparte ci sono dei buchi.
struct Anello<'a> {
    qui: U<'a>,
    da: U<'a>,
    girata: B<'a>,
    numero: U<'a>,
    intera: B<'a>,
}
impl<'a> Anello<'a> {
    /// La figura `t` di un'istanza, se ognuna ha tanti vertici coi vicini.
    fn nuovo(g: &'a Writer, segni: Buf<'a>, p: &impl Fn(u32) -> U<'a>, t: U<'a>, vertici: u32) -> Self {
        let (qui, da, numero, intera) = (g.var(if vertici == 6 { t * 2 } else { t }), g.var(0u32), g.var(t), g.var(true));
        let riprese = p(RIPRESE);
        g.when(riprese.ne(NESSUNO), || {
            // L'indice che compie la figura.
            let (inizio, c_e, prima) = ripresa(g, segni, riprese, t + (vertici - 1), g.k(vertici - 1));
            qui.set(t);
            da.set(inizio);
            numero.set(prima);
            intera.set(c_e);
        });
        let (qui, da) = (qui.get(), da.get());
        let dispari = |bit: u32| ((qui - da) & bit).ne(0) & p(FILA).ne(Fila::Ventaglio as u32);
        let girata = if vertici % 3 == 0 { dispari(vertici / 3) } else { g.k(false) };
        Anello { qui, da, girata, numero: numero.get(), intera: intera.get() }
    }
}
/// Il vertice `v` di un'istanza, come lo vuole il programma dell'app: se ci sono gli indici, quello che dicono loro.
fn vertice<'a>(g: &'a Writer, [mem, viva]: [Buf<'a>; 2], p: &impl Fn(u32) -> U<'a>, [v, istanza, figura]: [U<'a>; 3]) -> Vertice<'a> {
    let larghi = p(LARGHI);
    let v = g.either(larghi.eq(0), || v, || indice(g, mem, [p(INDICI), larghi, p(QUANTI)], v));
    let (primo, prima) = (p(VERTICE), p(PRIMA));
    let istanza = istanza + prima;
    // A un disegno fatto in più volte si spostano le istanze, ma la prima che dice l'app è sempre quella.
    Vertice { g, mem, viva, costanti: p(COSTANTI), indice: v + primo, istanza, primo, prima: prima - p(SALTATE), figura, numero: p(NUMERO) }
}

/// Un filo per angolo: sceglie il vertice, chiama il programma dell'app e mette via ciò che dà.
///
/// Memorie: 0 quella dell'app, 1 i disegni, 2 gli angoli, 3 quella dell'app, dove si scrive, 4 i segni delle strisce che ripartono e ciò
/// che lascia [`figure`].
pub fn vertici(app: &dyn Fase, modo: Modo) -> Shader {
    // Una funzione con un nome: i valori della lingua vivono quanto chi scrive.
    fn corpo<'a>(g: &'a Writer, app: &dyn Fase, modo: Modo) {
        let ([disegno], forma) = (g.params(), modo.forma);
        let [mem, disegni, angoli, viva, segni] = [0, 1, 2, 3, 4].map(|k| g.buf(k));
        let p = |k: u32| disegni.at(disegno + k);
        let n = g.gid();
        g.when(n.lt(p(VERTICI)), || {
            let (dove, n) = (p(ANGOLI) + n * (4 + app.valori()), n + p(SALTO));
            // Quasi sempre l'istanza è una sola: la divisione si fa se serve.
            let per = p(ISTANZA);
            let istanza = g.either(n.lt(per), || 0u32, || n / per);
            let n1 = n - istanza * per;
            let (t, k) = (n1 / forma as u32, n1 % forma as u32);
            // Se di un triangolo conta l'ultimo vertice, gli angoli girano finché è lui il primo.
            let gira = |quanto: U<'a>| if modo.ultimo && forma == Forma::Triangoli { (k + quanto) % 3 } else { k };
            // I vicini si saltano.
            let fra_i_vicini = |k: U<'a>| match forma {
                _ if !modo.vicini => k,
                Forma::Triangoli => k * 2,
                _ => k + 1,
            };
            let entrano = if modo.vicini { forma as u32 * 2 } else { forma as u32 };
            let primo = if modo.vicini { t * entrano } else { n1 - k };
            let (v, figura, intera, fila) = (g.var(primo + fra_i_vicini(gira(g.k(2)))), g.var(t), g.var(true), p(FILA));
            g.when(fila.ne(Fila::sciolta(entrano) as u32), || {
                let (a, ventaglio) = (Anello::nuovo(g, segni, &p, t, entrano), fila.eq(Fila::Ventaglio as u32));
                intera.set(a.intera);
                figura.set(a.numero);
                let k = gira((ventaglio | a.girata).sel(1u32, 2u32));
                let quale = fra_i_vicini((a.girata & k.ne(0)).sel(3 - k, k));
                v.set(ventaglio.sel(k.eq(2).sel(a.da, t + k + 1), a.qui + quale));
            });
            // Dove si riparte non c'è nessuna figura: gli angoli stanno tutti alle spalle di chi guarda.
            g.when(!intera.get(), || (0..4).for_each(|k| angoli.put(dove + k, 0u32)));
            g.when(intera.get(), || {
                let (posto, valori) = app.vertice(&vertice(g, [mem, viva], &p, [v.get(), istanza, figura.get()]));
                let (tutti, suoi) = (posto.into_iter().chain(valori).collect::<Vec<_>>(), 4 + app.valori() as usize);
                (0..).zip(tutti.iter().take(suoi)).for_each(|(k, v)| angoli.put(dove + k, *v));
                if modo.salva {
                    let (salvati, qui) = (app.salvati(), |k: u32| segni.at(p(SALVA) + k));
                    let figura = (istanza + p(SALTATE)) * qui(1) + figura.get();
                    g.when(figura.lt(qui(0)), || {
                        // In memoria i vertici stanno nell'ordine in cui sono arrivati, senza girare.
                        let n = figura * forma as u32 + gira(g.k(2));
                        for (&[m, parola], v) in salvati.quali.iter().zip(&tutti[suoi..]) {
                            viva.put(qui(2 + m) + n * salvati.passi[m as usize] + parola, *v);
                        }
                    });
                }
            });
        });
    }
    Shader::write(BLOCCO, |g| corpo(g, app, modo))
}

/// Dove un programma di geometria mette i vertici che crea: uno dopo l'altro fanno punti, una spezzata o una striscia di triangoli.
pub struct Fuori<'a> {
    g: &'a Writer,
    angoli: Buf<'a>,
    segni: Buf<'a>,
    modo: Modo,
    /// Quante figure ci stanno, quali parole di un angolo si scrivono, e quale è la sua ultima che serve ai pixel.
    posti: u32,
    scrive: Vec<bool>,
    ultima: usize,
    /// Dove cominciano gli angoli di questo filo, e dove si dice di ogni linea se continua quella prima ([`strada`]).
    da: U<'a>,
    strada: U<'a>,
    /// Le figure delle strisce finite, e i vertici di quella aperta.
    fatte: Var<'a, u32>,
    aperti: Var<'a, u32>,
    /// Finché i vertici si danno uno dopo l'altro, senza condizioni e senza cicli, quei due numeri si sanno già: qui, e a che
    /// profondità di quelli si è cominciato.
    noti: Cell<Option<[u32; 2]>>,
    fondo: Cell<usize>,
}
impl<'a> Fuori<'a> {
    fn quanti(&self) -> [U<'a>; 2] {
        self.noti.set(self.noti.get().filter(|_| self.g.depth() == self.fondo.get()));
        self.noti.get().map_or_else(|| [self.fatte.get(), self.aperti.get()], |n| n.map(|v| self.g.k(v)))
    }
    fn segna(&self, [fatte, aperti]: [U<'a>; 2], noti: impl Fn([u32; 2]) -> [u32; 2]) {
        self.fatte.set(fatte);
        self.aperti.set(aperti);
        self.noti.set(self.noti.get().map(noti));
    }
    /// Un vertice in più: la posizione, e ciò che darebbe [`Fase::vertice`].
    pub fn vertice(&self, posto: [F<'a>; 4], valori: Vec<F<'a>>) {
        let (g, forma, passo, [fatte, aperti]) = (self.g, self.modo.forma as u32, self.scrive.len(), self.quanti());
        let mut tutti: Vec<_> = posto.into_iter().chain(valori).take(passo).collect();
        if tutti.len() < passo {
            tutti.push(tutti[self.ultima]);
        }
        // È l'ultimo di una figura, il secondo di quella dopo e il primo di un'altra ancora: una che non si compie si riscrive, o si butta.
        for j in 0..forma {
            let (quale, posto) = (aperti - j, fatte + aperti - j);
            g.when(aperti.ge(j) & posto.lt(self.posti), || {
                // Il primo angolo è di chi comanda, e i triangoli dispari sono girati.
                let angolo = match (forma, if self.modo.ultimo { (j + 1) % 3 } else { j }) {
                    (3, 1) => (quale & 1) + 1,
                    (3, 2) => 2 - (quale & 1),
                    (3, _) => g.k(0),
                    _ => g.k(j),
                };
                let dove = self.da + (posto * forma + angolo) * passo as u32;
                (0..).zip(&tutti).zip(&self.scrive).filter(|s| *s.1).for_each(|((k, v), _)| self.angoli.put(dove + k, *v));
                if self.modo.linea.tratti && (forma, j) == (2, 0) {
                    self.segni.put(self.strada + posto, aperti.min(1));
                }
            });
        }
        self.segna([fatte, aperti + 1], |[fatte, aperti]| [fatte, aperti + 1]);
    }
    /// La striscia finisce qui, e il prossimo vertice ne comincia un'altra.
    pub fn finisci(&self) {
        let (meno, [fatte, aperti]) = (self.modo.forma as u32 - 1, self.quanti());
        self.segna([fatte + aperti.max(meno) - meno, self.g.k(0)], |[fatte, aperti]| [fatte + aperti.max(meno) - meno, 0]);
    }
}
/// Al posto di [`vertici`], con le stesse memorie: un filo per figura che entra. Dà i suoi vertici al programma dell'app, e mette via le
/// figure che crea.
pub fn geometria(app: &dyn Fase, modo: Modo, e: Geometria) -> Shader {
    fn corpo<'a>(g: &'a Writer, app: &dyn Fase, modo: Modo, e: Geometria) {
        let ([disegno], n, vertici, posti, forma, passo) = (g.params(), g.gid(), e.entrano, e.posti(), modo.forma as u32, passo(app, modo));
        let [mem, disegni, angoli, viva, segni] = [0, 1, 2, 3, 4].map(|k| g.buf(k));
        let p = |k: u32| disegni.at(disegno + k);
        g.when(n.lt(p(VERTICI)), || {
            let (per, qui) = (p(ISTANZA), n + p(SALTO));
            let istanza = g.either(qui.lt(per), || 0u32, || qui / per);
            let t = qui - istanza * per;
            let (v, figura, intera, fila) = ((0..vertici).map(|j| g.var(t * vertici + j)).collect::<Vec<_>>(), g.var(t), g.var(true), p(FILA));
            g.when(fila.ne(Fila::sciolta(vertici) as u32), || {
                let a = Anello::nuovo(g, segni, &p, t, vertici);
                figura.set(a.numero);
                intera.set(a.intera);
                let mut suoi: Vec<_> = (0..vertici).map(|j| a.qui + j).collect();
                if vertici == 6 {
                    // Oltre il primo lato c'è il triangolo prima, e oltre il secondo quello dopo: chi non li ha ha un vertice suo.
                    let dopo = g.either(p(RIPRESE).eq(NESSUNO), || (t + 1).lt(per), || (t + 2).lt(per) & ripresa(g, segni, p(RIPRESE), t + 7, g.k(5)).1);
                    (suoi[1], suoi[3], suoi[5]) = (a.qui.eq(a.da).sel(a.qui + 1, a.qui - 2), a.qui + dopo.sel(6u32, 5u32), a.qui + 3);
                }
                let gira = |j: u32| (vertici + if modo.ultimo { vertici / 3 } else { 0 } - j) % vertici;
                for (j, v) in (0..vertici).zip(&v) {
                    let suo = a.girata.sel(suoi[gira(j) as usize], suoi[j as usize]);
                    let (centro, altri) = if modo.ultimo { (0, 0) } else { (2, 1) };
                    v.set(if vertici == 3 { fila.eq(Fila::Ventaglio as u32).sel(if j == centro { a.da } else { a.qui + j + altri }, suo) } else { suo });
                }
            });
            let (salvati, suoi) = (app.salvati(), 4 + app.valori());
            let posto = |fila: u32| (fila + e.file - e.disegna) % e.file;
            // Solo della fila che si disegna servono la posizione e i valori. Di ognuna, i numeri che vanno nelle sue memorie.
            let serve = |fila: u32, k: u32| match salvati.quali.get(k.wrapping_sub(suoi) as usize) {
                Some(q) => salvati.file[q[0] as usize] == fila,
                None => fila == e.disegna,
            };
            let fuori: Vec<_> = (0..e.file)
                .map(|fila| Fuori {
                    g,
                    angoli,
                    segni,
                    modo,
                    posti,
                    scrive: (0..passo).map(|k| serve(fila, k)).collect(),
                    ultima: suoi as usize - 1,
                    da: p(ANGOLI) + (p(VERTICI) * posto(fila) + n) * (posti * forma * passo),
                    strada: p(STRADA) + n * posti,
                    fatte: g.var(0u32),
                    aperti: g.var(0u32),
                    noti: Cell::new(Some([0; 2])),
                    fondo: Cell::new(g.depth() + 1),
                })
                .collect();
            g.when(intera.get(), || {
                let v: Vec<_> = v.iter().map(|v| vertice(g, [mem, viva], &p, [v.get(), istanza, figura.get()])).collect();
                app.crea(&v, &fuori);
                fuori.iter().for_each(|f| f.finisci());
            });
            let fatte = |f: &Fuori<'a>| f.fatte.get().min(posti);
            // Di quelle che si disegnano, chi manca sta alle spalle di chi guarda.
            let (qui, quante) = (&fuori[e.disegna as usize], fatte(&fuori[e.disegna as usize]));
            g.each(posti - quante, |k| (0..forma).for_each(|c| angoli.put(qui.da + ((quante + k) * forma + c) * passo + 3, 0u32)));
            g.when(p(CREATE).ne(NESSUNO), || (0..).zip(&fuori).for_each(|(fila, f)| segni.put(p(CREATE) + (p(VERTICI) + 1) * posto(fila) + n, fatte(f))));
        });
    }
    Shader::write(BLOCCO, |g| corpo(g, app, modo, e))
}
/// Dopo [`geometria`] e [`figure`]: porta i numeri da salvare dagli angoli alle memorie dell'app. Un filo per ogni posto di una figura,
/// una fila dopo l'altra.
///
/// Memorie: 0 i disegni, 1 gli angoli, 2 quella dell'app, 3 i segni.
pub fn copia(app: &dyn Fase, modo: Modo, e: Geometria) -> Shader {
    Shader::write(BLOCCO, |g| {
        let ([disegno], n, posti, forma, salvati) = (g.params(), g.gid(), e.posti(), modo.forma as u32, app.salvati());
        let [disegni, angoli, viva, segni] = [0, 1, 2, 3].map(|k| g.buf(k));
        let p = |k: u32| disegni.at(disegno + k);
        let (entrano, da) = (p(VERTICI), n / posti);
        g.when(da.lt(entrano * e.file), || {
            let (k, fila) = (n - da * posti, if e.file > 1 { da / entrano } else { g.k(0) });
            let ([prima, dopo], suoi) = ([0, 1].map(|k| segni.at(p(CREATE) + da + fila + k)), p(SALVA) + fila * LASCIATE);
            g.when(k.lt(dopo - prima) & (prima + k).lt(segni.at(suoi)), || {
                for c in 0..forma {
                    // In memoria i vertici stanno nell'ordine in cui sono arrivati, senza girare.
                    let vertice = (prima + k) * forma + if modo.ultimo && forma == 3 { (c + 2) % 3 } else { c };
                    let qui = p(ANGOLI) + (n * forma + c) * passo(app, modo) + 4 + app.valori();
                    for posto in 0..e.file {
                        let sue = (0..).zip(&salvati.quali).filter(|(_, q)| salvati.file[q[0] as usize] == e.fila(posto));
                        g.when(fila.eq(posto), || sue.for_each(|(k, &[m, parola])| viva.put(segni.at(suoi + 2 + m) + vertice * salvati.passi[m as usize] + parola, angoli.at(qui + k))));
                    }
                }
            });
        });
    })
}

/// Che cosa riceve chi colora un pixel.
pub struct Pixel<'a> {
    pub g: &'a Writer,
    pub mem: Buf<'a>,
    pub viva: Buf<'a>,
    pub costanti: U<'a>,
    pub x: U<'a>,
    pub y: U<'a>,
    /// Si vede la faccia davanti?
    pub davanti: B<'a>,
    /// Il punto che si colora: il centro del pixel, o un campione. E dove sta nel pixel, da 0 a 1.
    pub qui: Punto<'a>,
    pub dentro: [F<'a>; 2],
    /// Il numero del campione, se è uno.
    pub quale: Option<U<'a>>,
    piani: [[F<'a>; 3]; 3],
    fondo: [F<'a>; 3],
    lontano: [F<'a>; 2],
    angoli: Buf<'a>,
    dove: [U<'a>; 3],
    /// Quanti numeri ha un angolo.
    passo: u32,
    modo: Modo,
    pronti: Buf<'a>,
    posto: U<'a>,
    /// Le parole del suo disegno.
    disegni: Buf<'a>,
    suo: U<'a>,
    pixel: Qui<'a>,
    /// Se la linea si misura ([`Linea::misurata`]).
    linea: Option<Tratto<'a>>,
}
/// Una linea com'è sullo schermo: da che parte va, con un passo di un pixel, e quanti ne fa. E quale lato della figura è.
struct Tratto<'a> {
    s: Segmento<'a>,
    verso: [F<'a>; 2],
    lunga: F<'a>,
    lato: U<'a>,
}
impl<'a> Tratto<'a> {
    /// Quanti pixel ci sono da dove comincia a lì, e quanto è lontano dal suo asse.
    fn misura(&self, [x, y]: [F<'a>; 2]) -> [F<'a>; 2] {
        let ([x, y], [dx, dy]) = ([x - self.s.x[0], y - self.s.y[0]], self.verso);
        [x * dx + y * dy, y * dx - x * dy]
    }
}
/// Un punto del triangolo: quanto c'è del secondo e del terzo vertice, e quanto vale 1/w.
#[derive(Clone, Copy)]
pub struct Punto<'a> {
    secondo: F<'a>,
    terzo: F<'a>,
    pub q: F<'a>,
}
impl<'a> Pixel<'a> {
    /// Del triangolo che sta in `posto`, dei disegni che cominciano da `primo`.
    fn nuovo(g: &'a Writer, [mem, disegni, pronti, angoli, viva]: [Buf<'a>; 5], primo: U<'a>, passo: u32, modo: Modo, posto: U<'a>, q: &Qui<'a>, quale: Option<U<'a>>) -> Self {
        let r = |k: u32| pronti.at(posto + k);
        let (stato, dove) = (r(STATO), r(DOVE));
        let suo = primo + (stato & 0xFFFF) * DISEGNO;
        // Gli angoli che non ci sono non contano: si legge il primo.
        let dove = match modo.forma {
            Forma::Punti => [dove; 3],
            Forma::Linee => [dove, dove + passo, dove],
            Forma::Triangoli => {
                let (altro, secondo, terzo) = ((stato & SCAMBIO).ne(0), dove + passo, dove + 2 * passo);
                [dove, altro.sel(terzo, secondo), altro.sel(secondo, terzo)]
            }
        };
        let dentro = quale.map(|s| modo.posto(g, s));
        let mut lontano = [0, 1].map(|k| q.punto[k] - f(r(DA + k as u32)));
        if let Some(d) = dentro {
            (0..2).for_each(|k| lontano[k] = lontano[k] + (d[k] - 0.5));
        }
        let mut p = Pixel {
            g,
            mem,
            viva,
            costanti: disegni.at(suo + COSTANTI),
            x: q.x,
            y: q.y,
            davanti: (stato & RETRO).eq(0),
            qui: Punto { secondo: g.k(0.0), terzo: g.k(0.0), q: g.k(0.0) },
            dentro: dentro.unwrap_or([g.k(0.5); 2]),
            quale,
            piani: [0, 1, 2].map(|i| [0, 1, 2].map(|k| f(r(PESI + i * 3 + k)))),
            fondo: [0, 1, 2].map(|k| f(r(Z + k))),
            lontano,
            angoli,
            dove,
            passo,
            modo,
            pronti,
            posto,
            disegni,
            suo,
            pixel: *q,
            linea: modo.linea.misurata().then(|| {
                let (p, lato) = (|k: u32| disegni.at(suo + k), r(RIGA) & 3);
                let capi = [lato, (lato + 1) % (modo.forma as u32)].map(|k| [0, 1, 2, 3].map(|c| f(angoli.at(r(DOVE) + k * passo + c))));
                let s = Segmento::nuovo(g, capi, [0, 1, 3, 4].map(|k| f(p(VISTA + k))), f(p(LARGO)) * 0.5, (p(SEGNI) & INTERA).ne(0), modo.linea.tipo);
                let [dx, dy] = [s.x, s.y].map(|v| v[1] - v[0]);
                // A gradini si contano le colonne, o le righe.
                let (alta, gradini) = (dy.abs().gt(dx.abs()), modo.linea.tipo == Tipo::Gradini);
                let [dx, dy] = if gradini { [alta.sel(0.0, dx), alta.sel(dy, 0.0)] } else { [dx, dy] };
                let k = (dx * dx + dy * dy).rsq();
                Tratto { s, verso: [dx * k, dy * k], lunga: k.rcp(), lato }
            }),
        };
        p.qui = p.punto(None, None);
        p
    }
    /// Dove si è sullo schermo, a tanti pixel da qui.
    fn sullo_schermo(&self, d: [Option<F<'a>>; 2]) -> [F<'a>; 2] {
        [0, 1].map(|k| { let c = self.pixel.punto[k] + self.dentro[k]; d[k].map_or(c, |d| c + d) })
    }
    /// Quanto valgono dei piani a tanti pixel da qui.
    fn piani<const N: usize>(&self, piani: [[F<'a>; 3]; N], [dx, dy]: [Option<F<'a>>; 2]) -> [F<'a>; N] {
        let [x, y] = [(self.lontano[0], dx), (self.lontano[1], dy)].map(|(l, d)| if let Some(d) = d { l + d } else { l });
        piani.map(|[v, dx, dy]| dy.mad(y, dx.mad(x, v)))
    }
    /// Il punto a tanti pixel da qui.
    pub fn punto(&self, dx: Option<F<'a>>, dy: Option<F<'a>>) -> Punto<'a> {
        if let Some(linea) = &self.linea {
            return self.sulla_linea(linea, self.sullo_schermo([dx, dy]));
        }
        let [b, c, q] = self.piani(self.piani, [dx, dy]);
        let w = q.rcp();
        Punto { secondo: b * w, terzo: c * w, q }
    }
    /// Dove si è dentro a un punto grosso: da 0 a 1, verso destra e verso il basso.
    pub fn nel_punto(&self, dx: Option<F<'a>>, dy: Option<F<'a>>) -> [F<'a>; 2] {
        let Punto { secondo, terzo, .. } = self.punto(dx, dy);
        if self.modo.forma == Forma::Punti {
            return [secondo, terzo];
        }
        // Un vertice di un triangolo: ha i valori di quello solo.
        let dove = terzo.gt(0.5).sel(self.dove[2], secondo.gt(0.5).sel(self.dove[1], self.dove[0]));
        let (v, vista, qui) = (|k: u32| f(self.angoli.at(dove + k)), |k: u32| f(self.disegni.at(self.suo + VISTA + k)), self.sullo_schermo([dx, dy]));
        let largo = self.disegni.at(self.suo + LARGO);
        let (iw, uno) = (v(3).rcp(), largo.eq(0).sel(v(self.passo - 1).clamp(1.0, GROSSO), f(largo)).rcp());
        [0, 1].map(|k| (qui[k as usize] - (v(k) * iw * vista(k) + vista(k + 3))) * uno + 0.5)
    }
    /// Lo stesso punto, ma misurato in linea retta sullo schermo invece che in prospettiva.
    pub fn dritto(&self, dx: Option<F<'a>>, dy: Option<F<'a>>) -> Punto<'a> {
        let [b, c, q] = if self.linea.is_some() {
            let p = self.punto(dx, dy);
            [p.secondo * p.q, p.terzo * p.q, p.q]
        } else {
            self.piani(self.piani, [dx, dy])
        };
        let w = |k: usize| f(self.angoli.at(self.dove[k] + 3));
        Punto { secondo: b * w(1), terzo: c * w(2), q }
    }
    fn sulla_linea(&self, linea: &Tratto<'a>, posto: [F<'a>; 2]) -> Punto<'a> {
        let t = linea.misura(posto)[0] / linea.lunga;
        // La sfumatura esce dalla linea, i suoi valori no.
        let t = if self.modo.linea.tipo == Tipo::Sfumata { t.clamp(0.0, 1.0) } else { t };
        let ([a, b], [da, fine]) = (linea.s.iw, linea.s.pezzo);
        // Ciò che si divide per w sullo schermo cambia in linea retta.
        let (q, v) = (a + (b - a) * t, da * a + (fine * b - da * a) * t);
        let v = v / q;
        let (secondo, terzo) = match self.modo.forma {
            // Di un contorno: fra quali vertici è.
            Forma::Triangoli => (linea.lato.eq(0).sel(v, linea.lato.eq(1).sel(1.0 - v, 0.0)), linea.lato.eq(1).sel(v, linea.lato.eq(2).sel(1.0 - v, 0.0))),
            _ => (v, self.g.k(0.0)),
        };
        Punto { secondo, terzo, q }
    }
    /// Il tratteggio: quanti pixel è lungo un suo passo, quanta strada c'era prima di questa linea, e se a un certo passo la linea c'è.
    fn tratteggio(&self) -> (F<'a>, F<'a>, impl Fn(F<'a>) -> B<'a>) {
        let (tratti, prima) = (self.disegni.at(self.suo + TRATTI), self.pronti.at(self.posto + RIGA) >> 2);
        ((tratti >> 16).f(), prima.f() * (1.0 / 256.0), move |quale| (tratti >> (quale.u() & 15) & 1).ne(0))
    }
    /// Quanto copre del pixel una linea sfumata per il lungo, da dove comincia a dove finisce e senza i buchi del tratteggio.
    fn quanta(&self, linea: &Tratto<'a>) -> F<'a> {
        let qui = linea.misura(self.sullo_schermo([None; 2]))[0];
        let (da, a) = ((qui - 0.5).max(0.0), (qui + 0.5).min(linea.lunga));
        if !self.modo.linea.tratti {
            return (a - da).clamp(0.0, 1.0);
        }
        // In un pixel il tratteggio cambia al più una volta: quanta linea c'è prima, e quanta dopo.
        let (passo, prima, acceso) = self.tratteggio();
        let (da, a) = (da + prima, a + prima);
        let quale = (da / passo).floor();
        let cambia = ((quale + 1.0) * passo).min(a);
        (acceso(quale).sel(cambia - da, 0.0) + acceso(quale + 1.0).sel(a - cambia, 0.0)).clamp(0.0, 1.0)
    }
    /// Quanto ne copre in tutto: per il lungo, e di traverso.
    fn copertura(&self, linea: &Tratto<'a>) -> F<'a> {
        let (lontano, meta) = (linea.misura(self.sullo_schermo([None; 2]))[1], f(self.disegni.at(self.suo + LARGO)) * 0.5);
        self.quanta(linea) * ((lontano + 0.5).min(meta) - (lontano - 0.5).max(-meta)).clamp(0.0, 1.0)
    }
    /// È in un buco del tratteggio? Il bordo di un tratto sfumato ci entra: c'è finché ne copre un poco.
    fn spenta(&self, linea: &Tratto<'a>) -> B<'a> {
        if self.modo.linea.tipo == Tipo::Sfumata {
            return self.quanta(linea).lt(1.0 / 256.0);
        }
        let (passo, prima, acceso) = self.tratteggio();
        // Un poco di più: il centro di un pixel cade spesso proprio dove comincia un tratto.
        !acceso((linea.misura(self.sullo_schermo([None; 2]))[0].max(0.0) + prima + 1.0 / 64.0) / passo)
    }
    /// I campioni che il triangolo copre, un bit l'uno, senza quelli esclusi: se se ne colora uno solo, quello.
    pub fn coperti(&self) -> U<'a> {
        self.quale.map_or_else(|| self.tocca() & !(self.modo.esclusi as u32), |s| self.g.k(1u32) << s)
    }
    fn tocca(&self) -> U<'a> {
        let g = self.g;
        if self.modo.lisci == 0 { g.k(1) } else { maschera(g, dentro(g, self.modo, |k| self.pronti.at(self.posto + k), &self.pixel).into_iter()) }
    }
    /// Quanto è lontano da qui il campione `s`.
    pub fn campione(&self, s: U<'a>) -> [F<'a>; 2] {
        let dove = self.modo.posto(self.g, s.min(self.modo.campioni() - 1));
        [0, 1].map(|k| dove[k] - self.dentro[k])
    }
    /// Un punto che il triangolo copre di sicuro: il centro, se copre tutti i campioni, se no il primo di quelli che copre.
    pub fn coperto(&self) -> [F<'a>; 2] {
        if self.modo.lisci == 0 || self.quale.is_some() {
            return [self.g.k(0.0); 2];
        }
        let (tutti, primo) = (self.tocca().eq((1 << self.modo.campioni()) - 1), self.campione(self.coperti().lsb()));
        primo.map(|p| tutti.sel(0.0, p))
    }
    /// La profondità in quel punto.
    pub fn fondo(&self, dx: Option<F<'a>>, dy: Option<F<'a>>) -> F<'a> {
        self.piani([self.fondo], [dx, dy])[0]
    }
    /// Da che parte sono i due pixel accanto, nel quadrato di 2×2 in cui sta questo: 1 o -1.
    pub fn verso(&self) -> [F<'a>; 2] {
        [self.x, self.y].map(|v| 1.0 - (v & 1).f() * 2.0)
    }
    /// I due pixel accanto, e da che parte sono.
    pub fn accanto(&self) -> [(Punto<'a>, F<'a>); 2] {
        let [dx, dy] = self.verso();
        [(self.punto(Some(dx), None), dx), (self.punto(None, Some(dy)), dy)]
    }
    /// Il valore `i` dove non sfuma: lo dice un vertice per tutta la figura.
    pub fn piatto(&self, i: u32) -> U<'a> {
        self.angolo(i, (self.modo.ultimo && self.modo.forma == Forma::Linee) as usize)
    }
    /// Il valore `i` di un angolo, com'è.
    pub fn angolo(&self, i: u32, quale: usize) -> U<'a> {
        self.angoli.at(self.dove[quale] + 4 + i)
    }
    /// Il valore `i` in un punto.
    pub fn valore(&self, i: u32, p: Punto<'a>) -> F<'a> {
        if self.modo.forma == Forma::Punti {
            return f(self.angolo(i, 0));
        }
        let [a, b, c] = [0, 1, 2].map(|k| f(self.angolo(i, k)));
        (c - a).mad(p.terzo, (b - a).mad(p.secondo, a))
    }
    /// Il valore `i` qui è sotto zero, cioè oltre un piano che taglia? Chi sta proprio sul taglio segue la regola dei lati di un
    /// triangolo: è dentro se il dentro è alla sua destra, o sotto di lui. Così chi è tagliato da un piano prende gli stessi pixel di
    /// chi ha un lato su quel piano, e due metà divise dallo stesso piano non ne hanno in comune.
    pub fn sotto_zero(&self, i: u32) -> B<'a> {
        if self.modo.forma != Forma::Triangoli || self.linea.is_some() {
            return self.valore(i, self.qui).lt(0.0);
        }
        // Diviso per w sullo schermo cambia in linea retta: quanto vale, e quanto cresce a ogni pixel verso destra e verso il basso.
        let ([a, b, c], [secondo, terzo, q]) = ([0, 1, 2].map(|k| f(self.angolo(i, k))), self.piani);
        let piano = [0, 1, 2].map(|k| (c - a).mad(terzo[k], (b - a).mad(secondo[k], a * q[k])));
        let ([v], [_, dx, dy]) = (self.piani([piano], [None; 2]), piano);
        let quanto = dx.abs() + dy.abs();
        let (sul_taglio, dritto) = (v.abs().lt(quanto * (1.0 / 512.0)), dx.abs().lt(quanto * 1e-4));
        sul_taglio & dritto.sel(dy, dx).le(0.0) | !sul_taglio & v.lt(0.0)
    }
}

/// I parametri di [`colori`] e [`mescola`]: quelli di una passata, il numero del programma, dove comincia ogni immagine su cui si disegna,
/// il colore fisso.
struct Lancio<'a> {
    passata: Passata<'a>,
    programma: U<'a>,
    immagini: [U<'a>; 8],
    fisso: [F<'a>; 4],
}
impl<'a> Lancio<'a> {
    fn nuovo(g: &'a Writer) -> Self {
        let p = g.params::<{ PASSATA + 13 }>();
        let altri = |da: usize| move |k: usize| p[PASSATA + da + k];
        Lancio { passata: Passata::nuova(&p), programma: p[PASSATA], immagini: core::array::from_fn(altri(1)), fisso: core::array::from_fn(altri(9)).map(f) }
    }
    /// Dove sta il pixel di ogni filo nell'immagine `k`, in ogni campione.
    fn uscita(&self, g: &'a Writer, disegni: Buf<'a>, q: &Qui<'a>, k: usize, u: &Uscita) -> impl Fn(u32) -> U<'a> {
        let (da, foglio, parole) = (self.immagini[k], q.foglio(g, disegni, k as u32), u.formato.parole());
        move |s| da + foglio.campione(s) * parole
    }
}

/// L'alfa di ogni colore, dopo aver deciso i campioni: quanto copre una linea sfumata, o 1.
fn rifinisci<'a>(p: &Pixel<'a>, uscite: &[Uscita], t: &mut Tinta<'a>) {
    let copre = p.linea.as_ref().filter(|_| p.modo.linea.tipo == Tipo::Sfumata).map(|l| p.copertura(l));
    let colori = t.colori.iter_mut().zip(uscite).chain(t.secondo.iter_mut().zip(uscite));
    for (c, _) in colori.filter(|(_, u)| !matches!(u.formato.numeri, Numeri::Uint | Numeri::Sint)) {
        let alfa = if p.modo.piena { p.g.k(1.0) } else { c[3] };
        c[3] = copre.map_or(alfa, |q| alfa * q);
    }
}

/// Un filo per pixel: chiama il programma dell'app dove si vede un suo triangolo.
///
/// Memorie: 0 quella dell'app, 1 i disegni, 2 i triangoli pronti, 3 gli angoli, 4 chi si vede, 5 quella dell'app, dove si scrive, 6 le
/// maschere.
pub fn colori(app: &dyn Fase, uscite: &[Uscita], modo: Modo) -> Shader {
    fn corpo<'a>(g: &'a Writer, app: &dyn Fase, uscite: &[Uscita], modo: Modo) {
        let l = Lancio::nuovo(g);
        let memorie = [0, 1, 2, 3, 5].map(|k| g.buf(k));
        let (chi, mem, n) = (g.buf(4), memorie[4], g.gid());
        // Chi è lanciato in più non mette niente. Lo si chiede per ultimo, se l'app non scrive da sé: ciò che cambia solo da un triangolo
        // all'altro il processore lo conta una volta per triangolo, ma non dentro un ramo che non sceglie il triangolo.
        let vale = l.passata.vale(g.buf(6), n >> 6);
        let prima = app.scrive();
        // Colora un punto di un triangolo, e mette il colore nei campioni che lo vogliono.
        let tinge = |nome: U<'a>, quale: Option<U<'a>>, vogliono: &[B<'a>]| {
            let q = l.passata.qui(g.buf(6), n >> 6, n);
            let p = Pixel::nuovo(g, memorie, l.passata.primo, passo(app, modo), modo, (nome & 0xFFFF) * TRI, &q, quale);
            let mut tinta = app.colore(&p);
            rifinisci(&p, uscite, &mut tinta);
            for (k, (c, u)) in tinta.colori.into_iter().zip(uscite).enumerate() {
                let (parole, dove) = (u.parole(g, c), l.uscita(g, memorie[1], &q, k, u));
                let metti = || match vogliono {
                    [] => u.metti(mem, dove(0), &parole),
                    _ => (0..).zip(vogliono).for_each(|(s, c)| g.when(*c, || u.metti(mem, dove(s), &parole))),
                };
                if prima { metti() } else { g.when(vale, metti) }
            }
        };
        let suo = |nome: U<'a>| (nome >> 16).eq(l.programma);
        let (primo, suo) = (chi.at(n), |nome: U<'a>| if prima { vale & suo(nome) } else { suo(nome) });
        if modo.lisci == 0 {
            return g.when(suo(primo), || tinge(primo, None, &[]));
        }
        // Ogni campione può vedere un triangolo suo: si colora una volta per triangolo.
        let altri = || (1..modo.campioni()).map(|s| chi.at(n + l.passata.fetta * s));
        let nomi = g.either_all(primo.lt(DIVERSI), || modo.posti().map(|_| primo).collect(), || [primo & !DIVERSI].into_iter().chain(altri()).collect());
        campioni(g, maschera(g, nomi.iter().map(|n| suo(*n))), |s, resta| {
            let numeri = (0..modo.campioni()).zip(&nomi);
            let nome = numeri.clone().skip(1).fold(nomi[0], |v, (k, n)| s.eq(k).sel(*n, v));
            if modo.ogni || app.campione() {
                return tinge(nome, Some(s), &numeri.map(|(k, _)| s.eq(k)).collect::<Vec<_>>());
            }
            let vogliono: Vec<B<'a>> = nomi.iter().map(|n| n.eq(nome)).collect();
            resta.set(resta.get() & !maschera(g, vogliono.iter().copied()));
            tinge(nome, None, &vogliono);
        });
    }
    Shader::write(BLOCCO, |g| corpo(g, app, uscite, modo))
}

/// Da quanta alfa in su si copre il campione `s`: in un quadrato di 2×2 pixel ognuno comincia un quarto di passo dopo l'altro.
fn soglia<'a>(g: &'a Writer, s: u32, tanti: u32) -> F<'a> {
    let (x, y) = (g.lid(), g.lid() >> 3);
    let turno = ((x ^ y) << 1 & 2) | (y & 1);
    (turno.f() * 0.25 + (s as f32 + 0.125)) * (1.0 / tanti as f32)
}

/// Come [`colori`], per chi ha bisogno dell'ordine: chi si mescola a ciò che c'è sotto, chi butta dei pixel, chi decide la profondità.
/// Ogni pixel passa in ordine i triangoli di un programma solo.
///
/// Memorie: le stesse, e al posto di chi si vede le maschere.
pub fn mescola(app: &dyn Fase, uscite: &[Uscita], modo: Modo) -> Shader {
    fn corpo<'a>(g: &'a Writer, app: &dyn Fase, uscite: &[Uscita], modo: Modo) {
        let l = Lancio::nuovo(g);
        let memorie = [0, 1, 2, 3, 5].map(|k| g.buf(k));
        let (pronti, maschere, mem) = (memorie[2], g.buf(4), memorie[4]);
        let q = l.passata.qui(maschere, g.block(), g.lid());
        g.when(l.passata.vale(maschere, g.block()), || {
            let fondo = Fondo::leggi(g, modo, [mem, memorie[1]], l.passata.fondo, &q, l.passata.primo);
            // Lo stampo cambia anche per chi non passa, ma non per un pixel che poi si butta: si aspetta di saperlo.
            let tardi = app.tardi() || modo.stampo && (app.scarta() || modo.alfa) && !app.presto();
            // Di ogni campione: che cosa c'è in ogni immagine, e se è cambiato.
            let sotto = |s: u32, (k, u): (usize, &Uscita)| {
                let posto = l.uscita(g, memorie[1], &q, k, u)(s);
                (posto, if u.miscela.is_some() { u.leggi(g, mem, posto) } else { [g.k(0.0); 4] }.map(|v| g.var(v)))
            };
            let sotto: Vec<Vec<_>> = (0..modo.campioni()).map(|s| uscite.iter().enumerate().map(|u| sotto(s, u)).collect()).collect();
            let toccati: Vec<Var<'a, bool>> = modo.posti().map(|_| g.var(false)).collect();
            passa(g, modo, [pronti, maschere], &l.passata, &q, |dove, stato, coperti| {
                let r = |k: u32| pronti.at(dove + k);
                let pixel = |quale| Pixel::nuovo(g, memorie, l.passata.primo, passo(app, modo), modo, dove, &q, quale);
                for s in 0..modo.campioni() {
                    if modo.esclusi >> s & 1 != 0 {
                        coperti.togli(s as usize, g.k(true));
                    }
                    let qui = pixel((modo.lisci > 0).then(|| g.k(s)));
                    let taglia = app.taglia(&qui).into_iter().chain(qui.linea.as_ref().filter(|_| modo.linea.tratti).map(|l| qui.spenta(l)));
                    taglia.for_each(|c| coperti.togli(s as usize, c));
                }
                let z = fondo.triangolo(r, stato, &q, coperti);
                if !tardi {
                    fondo.prova(&z, stato, r, coperti);
                }
                if app.presto() {
                    fondo.segna(&z, stato, coperti);
                }
                coperti.turni(modo.ogni || app.campione(), |coperti, quale| {
                    let qui = pixel(quale);
                    let mut tinta = app.colore(&qui);
                    if let Some(c) = tinta.scarta {
                        g.next_if(c);
                    }
                    let alfa = tinta.colori.first().filter(|_| modo.alfa).map(|c| c[3]);
                    let tanti = modo.campioni();
                    for s in 0..tanti {
                        tinta.maschera.into_iter().for_each(|m| coperti.togli(s as usize, (m & 1 << s).eq(0)));
                        alfa.into_iter().for_each(|a| coperti.togli(s as usize, !a.gt(soglia(g, s, tanti))));
                    }
                    coperti.basta();
                    rifinisci(&qui, uscite, &mut tinta);
                    let secondo = tinta.secondo.unwrap_or([g.k(0.0); 4]);
                    let sua = |z: F<'a>| {
                        let [_, [basso, alto]] = fondo.limiti(stato);
                        fondo.tenuta(z.clamp(basso, alto))
                    };
                    let z = tinta.fondo.map_or(z, |z| alloc::vec![sua(z); tanti as usize]);
                    if tardi {
                        fondo.prova(&z, stato, r, coperti);
                    }
                    if !app.presto() {
                        fondo.segna(&z, stato, coperti);
                    }
                    for (s, sotto) in sotto.iter().enumerate() {
                        for ((c, u), (_, v)) in tinta.colori.iter().zip(uscite).zip(sotto) {
                            let prima = v.map(|v| v.get());
                            u.sopra(g, [*c, secondo, prima, l.fisso]).into_iter().zip(prima).zip(v).for_each(|((c, prima), v)| v.set(coperti.sel(s, c, prima)));
                        }
                        toccati[s].set(coperti.sel(s, g.k(true), toccati[s].get()));
                    }
                });
            });
            for (s, sotto) in sotto.iter().enumerate() {
                g.when(toccati[s].get(), || {
                    uscite.iter().zip(sotto).for_each(|(u, (posto, v))| u.metti(mem, *posto, &u.parole(g, v.map(|v| v.get()))));
                    if !app.presto() {
                        fondo.scrivi(s);
                    }
                });
                if app.presto() {
                    fondo.scrivi(s);
                }
            }
            fondo.timbra();
            if modo.conta {
                fondo.conta(l.passata.conta);
            }
        });
    }
    Shader::write(BLOCCO, |g| corpo(g, app, uscite, modo))
}
