//! I programmi del 3D (docs/grafica-3d.md §2), scritti nella nostra lingua: [`vertici`], [`triangoli`], [`visibile`], [`colori`] e
//! [`mescola`]. Il primo e gli ultimi due portano dentro il programma dell'app ([`Fase`]).
use crate::miscela::Uscita;
use alloc::vec::Vec;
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
/// I segni uguali per tutti i suoi triangoli: il suo numero, [`PASSA`], [`SCRIVE`], [`TAGLIO`], [`STAMPA`], [`FERMA`], [`SPINGE`].
pub const SEGNI: u32 = 15;
/// Il numero del suo programma, nei 16 bit alti.
pub const PROGRAMMA: u32 = 16;
/// Le costanti dell'app: da che parola della sua memoria.
pub const COSTANTI: u32 = 17;
/// Angoli per istanza, prima istanza, primo vertice (o quanto si somma all'indice), indici: da che byte, e di quanti byte (0 = niente).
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
/// …guarda lo stampo; fuori dai limiti si ferma lì, invece di sparire; la sua profondità va spostata.
pub const STAMPA: u32 = 1 << 28;
pub const FERMA: u32 = 1 << 29;
pub const SPINGE: u32 = 1 << 30;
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
/// I suoi limiti della profondità, se è [`OLTRE`]; lo stampo della faccia che si vede.
const FONDO: u32 = 28;
const STAMPO: u32 = 30;
/// Se un pixel ha più campioni, nei 24 bit bassi: quanto manca a ogni lato, in 256esimi. Lo stampo ha gli altri.
const RESTI: u32 = 31;

/// Una tessera è di 2⁶×2⁶ pixel. Ha una parola con un bit per finestra che ha qualcosa, poi le finestre: 2048 triangoli l'una, un bit
/// per triangolo. Quelli in fila stanno in parole diverse: le parole si dividono fra i fili, e chi sta vicino di solito è in fila.
pub const LATO: u32 = 6;
pub const FINESTRA: u32 = 2048;
/// Al più 32 finestre.
pub const TRATTO: u32 = 32 * FINESTRA;

/// Fili per blocco: 8×8 pixel.
const BLOCCO: u32 = 64;
/// Due coordinate in una parola: se `a` ha accesi questi bit, in `a - b` lo restano dove `a` non è più piccola.
pub const G: u32 = 0x8000_8000;
const NESSUNO: u32 = !0;

/// Ciò che non tutti i disegni usano: ognuno ha il suo programma, e chi non lo usa non lo paga.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modo {
    /// C'è uno stampo da guardare.
    pub stampo: bool,
    /// La profondità si tiene in passi da 1/65535.
    pub sedici: bool,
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
}
/// Dove sta ogni campione dentro il pixel, in orizzontale e in verticale: una cifra l'uno, in sedicesimi. Gli stessi posti per tutte le
/// schede.
const POSTI: [[u32; 2]; 4] = [[0x8, 0x8], [0x4C, 0x4C], [0xA2E6, 0xEA62], [0xFB13_5D79, 0x1F7D_39B5]];
impl Modo {
    pub fn campioni(self) -> u32 {
        1 << self.lisci
    }
    /// Quanto è lontano dal centro ogni campione, in sedicesimi di pixel.
    fn posti(self) -> impl Iterator<Item = [i32; 2]> {
        (0..self.campioni()).map(move |s| POSTI[self.lisci as usize].map(|p| (p >> (4 * s) & 15) as i32 - 8))
    }
    /// Dove sta il campione `s`, da 0 a 1.
    fn posto<'a>(self, g: &'a Writer, s: U<'a>) -> [F<'a>; 2] {
        POSTI[self.lisci as usize].map(|p| (g.k(p) >> (s << 2) & 15).f() * (1.0 / 16.0))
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
/// ha più campioni (`lisci`) un angolo del pixel.
fn tocca<'a>(g: &'a Writer, stato: U<'a>, lati: [[U<'a>; 3]; 3], [x0, y0, x1, y1]: [U<'a>; 4], lisci: bool) -> B<'a> {
    let esatto = || {
        let e = lati.map(|[a, b, c]| {
            let e = i(a).gt(0).sel(x1, x0) * a + i(b).gt(0).sel(y1, y0) * b + c;
            if lisci { e + (u(i(a).abs() + i(b).abs()) >> 1) + 1 } else { e }
        });
        i(e[0] | e[1] | e[2]).ge(0).sel(1u32, 0u32)
    };
    let mobile = || {
        let [x0, y0, x1, y1] = [(x0, -0.5), (y0, -0.5), (x1, 0.5), (y1, 0.5)].map(|(v, mezzo)| if lisci { v.f() + mezzo } else { v.f() });
        let e = [0, 1, 2].map(|k| {
            let ([a, b, c], giro) = (lati[k].map(f), (stato & 1 << (GIRO + k as u32)).ne(0));
            let (x, y) = ((a.gt(0.0) ^ giro).sel(x1, x0), (b.gt(0.0) ^ giro).sel(y1, y0));
            (a * x + b * y + c).ge(0.0) ^ giro
        });
        tutti(e).sel(1u32, 0u32)
    };
    g.either((stato & MOBILE).eq(0), esatto, mobile).ne(0)
}

/// Un filo per triangolo: butta quelli che non si vedono, prepara gli altri e accende il loro bit nelle tessere che toccano.
///
/// Memorie: 0 i disegni, 1 gli angoli, 2 i triangoli pronti, 3 le maschere.
///
/// `sottili`: non triangoli, ma linee, punti e contorni, ognuno fatto di due triangoli. `lisci`: un pixel ha più campioni.
pub fn triangoli(sottili: bool, lisci: bool) -> Shader {
    Shader::write(BLOCCO, |g| prepara(g, sottili, lisci))
}
fn prepara<'a>(g: &'a Writer, sottili: bool, lisci: bool) {
    let [disegno, riga, passo] = g.params();
    let [disegni, angoli, pronti, maschere] = [0, 1, 2, 3].map(|k| g.buf(k));
    let p = |k: u32| disegni.at(disegno + k);
    let t = g.gid();
    g.once(|| {
        g.stop_if(t.ge(p(TRIANGOLI)));
        let (n, largo, suoi) = (p(PRIMO) + t, p(PASSO), p(SEGNI));
        let suo = sottili.then(|| sottile(g, p, angoli, t));
        let (dove, v) = suo.as_ref().map_or_else(
            || {
                let dove = p(ANGOLI) + t * 3 * largo;
                (dove, [0, 1, 2].map(|k| [0, 1, 2, 3].map(|c| f(angoli.at(dove + largo * k + c)))))
            },
            |s| (s.dove, s.v),
        );
        let [x, y, z, w] = [0, 1, 2, 3].map(|c| v.map(|v| v[c]));
        // Tutto alle spalle, troppo vicino o troppo lontano.
        let (vicini, lontani, ferma) = (z.map(|z| z.lt(0.0)), v.map(|[_, _, z, w]| w.lt(z)), (suoi & FERMA).ne(0));
        g.stop_if(tutti(w.map(|w| w.le(0.0))) | !ferma & (tutti(vicini) | tutti(lontani)));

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
            if !sottili {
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
                let pesi = s.pesi.map(|s| scelto(s));
                (0..2).for_each(|j| piano(PESI + 3 * j, insieme([0, 1, 2].map(|k| pesi[j as usize][k] * iw[k]))));
            } else {
                piano(PESI, [zero, b[0] * iw[1], b[1] * iw[1]]);
                piano(PESI + 3, [zero, c2[0] * iw[2], c2[1] * iw[2]]);
            }
            piano(PESI + 6, insieme(iw));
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
            let pesi = suo.as_ref().map_or([[zero, uno, zero], [zero, zero, uno]], |s| s.pesi);
            pesi.into_iter().zip([PESI, PESI + 3]).for_each(|([a, b, c], k)| piano(k, piana(a, b, c)));
            piano(PESI + 6, piana(uno, uno, uno));
        });
        let limiti = || [0, 1].map(|k| f(p(LIMITI + k)));
        g.when(uno(vicini) | uno(lontani) | ferma, || {
            accendi(g.k(true), OLTRE);
            limiti().into_iter().enumerate().for_each(|(k, v)| scrivi(FONDO + k as u32, v.bits()));
        });
        g.when((suoi & SPINGE).ne(0), || {
            let ([da, dx, dy], limiti) = ([0, 1, 2].map(|k| f(pronti.at(pronto + Z + k))), limiti());
            // Il passo dei float dove il triangolo è più lontano: 2²³ in ogni raddoppio. Di un contorno conta tutto il triangolo.
            let alti = |zw: [[F<'a>; 2]; 3]| zw.map(|[z, w]| w.gt(0.0).sel(z * w.rcp() * kz + oz, limiti[1]));
            let qui = alti([0, 1, 2].map(|k| [z[k], w[k]]));
            let tutti = if sottili { alti([0, 1, 2].map(|k| [2, 3].map(|c| f(angoli.at(dove + largo * k + c))))) } else { qui };
            let piu_lontano = tutti.map(|z| z.abs()).into_iter().reduce(|a, b| a.max(b)).unwrap();
            let passo = f(piu_lontano.bits::<u32>() & 0x7F80_0000) * (1.0 / 8_388_608.0);
            let [tutto, passi, inclinato, meno, piu] = [0, 1, 2, 3, 4].map(|k| f(p(SPINTA + k)));
            let quanto = suo.as_ref().map_or_else(|| dx.abs().max(dy.abs()), |s| s.inclinato);
            let spinta = (tutto + passi * passo + inclinato * quanto).clamp(meno, piu);
            scrivi(Z, (da + spinta).bits());
            // Fuori da 0..1 non si va, nemmeno in un'immagine che ci starebbe.
            accendi(uno(qui.map(|z| (z + spinta).lt(0.0) | (z + spinta).gt(1.0))), OLTRE);
            // Chi sparisce fuori dai limiti lo fa prima della spinta, chi si ferma dopo.
            let prima = ferma.sel(0.0, spinta);
            limiti.into_iter().enumerate().for_each(|(k, v)| scrivi(FONDO + k as u32, (v + prima).bits()));
        });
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
        let (finestra, parola, bit) = (n / FINESTRA, n & 63, g.k(1u32) << (n >> 6 & 31));
        let (tx, ty) = (g.var(tx0), g.var(ty0));
        g.repeat(|| {
            let (a, b) = (tx.get(), ty.get());
            g.stop_if(b.gt(ty1));
            let fine = a.ge(tx1);
            tx.set(fine.sel(tx0, a + 1));
            ty.set(b + fine.sel(1u32, 0u32));
            let (a0, b0) = (a << LATO, b << LATO);
            let qui = [a0.max(x0), b0.max(y0), (a0 + 63).min(x1), (b0 + 63).min(y1)];
            g.when(tante, || g.next_if(!tocca(g, stato, lati, qui, lisci)));
            let t = (b * riga + a) * passo;
            maschere.atom(Or, t + 1 + finestra * 64 + parola, bit);
            maschere.atom(Or, t, g.k(1u32) << finestra);
        });
    });
}

/// Uno dei triangoli di cui è fatta una linea o un punto, davanti a chi guarda e non troppo lontano dallo schermo.
struct Sottile<'a> {
    /// Dove comincia il primo angolo della sua figura, dove cadono i tre vertici, e quanto conta in ognuno il secondo e il terzo angolo.
    dove: U<'a>,
    v: [[F<'a>; 4]; 3],
    pesi: [[F<'a>; 3]; 2],
    dietro: B<'a>,
    inclinato: F<'a>,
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
fn sottile<'a>(g: &'a Writer, p: impl Fn(u32) -> U<'a>, angoli: Buf<'a>, t: U<'a>) -> Sottile<'a> {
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
    // Il pezzo che si vede: dopo si divide per w. Anche chi sta fuori dalla vista, se è così largo da arrivarci.
    let [da, fine] = [0.0f32, 1.0].map(|v| g.var(v));
    let taglia = |a: F<'a>, b: F<'a>| {
        g.stop_if(a.lt(0.0) & b.lt(0.0));
        let t = a / (a - b);
        da.set(a.lt(0.0).sel(t.max(da.get()), da.get()));
        fine.set(b.lt(0.0).sel(t.min(fine.get()), fine.get()));
    };
    g.when((p(SEGNI) & FERMA).eq(0), || {
        taglia(a[2], b[2]);
        taglia(a[3] - a[2], b[3] - b[2]);
    });
    taglia(a[3] - 1e-20, b[3] - 1e-20);
    for (c, k) in [(0, kx), (1, ky)] {
        let lungo = k.abs() + meta_largo + 1.0;
        taglia(a[3] * lungo + a[c] * k, b[3] * lungo + b[c] * k);
        taglia(a[3] * lungo - a[c] * k, b[3] * lungo - b[c] * k);
    }
    let (da, fine) = (da.get(), fine.get());
    g.stop_if(da.ge(fine));
    let fra = |a: F<'a>, b: F<'a>| [da, fine].map(|t| a * (1.0 - t) + b * t);

    // I due capi sullo schermo, e quanto si allarga da una parte e dall'altra.
    let [x, y, z, w] = [0, 1, 2, 3].map(|c| fra(a[c], b[c]));
    let (x, y) = ([0, 1].map(|k| x[k] / w[k] * kx + ox), [0, 1].map(|k| y[k] / w[k] * ky + oy));
    let x = [linee.sel(x[0], x[0] - meta_largo), linee.sel(x[1], x[1] + meta_largo)];
    let (dx, dy) = (x[1] - x[0], y[1] - y[0]);
    let lunga = dx * dx + dy * dy;
    g.stop_if(!lunga.gt(0.0));
    let k = meta_largo * lunga.rsq();
    let (ux, uy) = (-dy * k, dx * k);

    // Quale capo e quale parte tocca a ogni vertice.
    let (zero, uno) = (g.k(0.0f32), g.k(1.0f32));
    let capi = [(meta, g.k(false)), (g.k(false), g.k(true)), (g.k(true), meta)];
    let v = capi.map(|(capo, sotto)| {
        let (x, y, w) = (capo.sel(x[1], x[0]) + sotto.sel(ux, -ux), capo.sel(y[1], y[0]) + sotto.sel(uy, -uy), capo.sel(w[1], w[0]));
        [(x - ox) / kx * w, (y - oy) / ky * w, capo.sel(z[1], z[0]), w]
    });
    // Un punto non ha altri angoli: al loro posto dice dove si è dentro al punto.
    let conta = |quale: u32| fra(lato.eq(quale).sel(uno, zero), altro.eq(quale).sel(uno, zero));
    let ([s, t], solo) = ([conta(1), conta(2)], quanti.eq(1));
    let pesi = [capi.map(|(capo, _)| capo.sel(solo.sel(uno, s[1]), solo.sel(zero, s[0]))), capi.map(|(capo, sotto)| solo.sel(sotto.sel(uno, zero), capo.sel(t[1], t[0])))];
    Sottile { dove, v, pesi, dietro: dietro.get(), inclinato: inclinato.get() }
}

/// Dove sta un filo: il primo pixel del suo blocco, e il suo. Anche in virgola mobile: si fa una volta sola, fuori dai cicli.
#[derive(Clone, Copy)]
struct Qui<'a> {
    blocco: [U<'a>; 2],
    x: U<'a>,
    y: U<'a>,
    punto: [F<'a>; 2],
}
/// Il filo `l` del blocco `b` in un'immagine a blocchi di 8×8 pixel, `largo` per riga: `b / largo` si fa con [`inverso`].
fn qui<'a>(b: U<'a>, l: U<'a>, [largo, molti, scorri]: [U<'a>; 3]) -> Qui<'a> {
    let riga = b.mul_hi(molti) >> scorri;
    let blocco = [(b - riga * largo) << 3, riga << 3];
    let (x, y) = (blocco[0] + (l & 7), blocco[1] + (l >> 3 & 7));
    Qui { blocco, x, y, punto: [i(x).f(), i(y).f()] }
}
/// Due numeri con cui `v / d` diventa `(v · m >> 32) >> s`, per `v` sotto 2²⁷ e `d` da 2 in su (Granlund e Montgomery).
pub fn inverso(d: u32) -> [u32; 2] {
    let s = (32 - (d - 1).leading_zeros()).saturating_sub(5);
    [((1u64 << (32 + s)) / d as u64 + 1) as u32, s]
}

impl<'a> Qui<'a> {
    /// Dove comincia la maschera della tessera: `riga` tessere per riga, da `passo` parole.
    fn tessera(&self, riga: U<'a>, passo: U<'a>) -> U<'a> {
        ((self.blocco[1] >> LATO) * riga + (self.blocco[0] >> LATO)) * passo
    }
}

/// Quali campioni di un pixel copre un triangolo. Con un campione solo non serve tenerlo: se non lo copre si va al prossimo triangolo.
struct Coperti<'a> {
    g: &'a Writer,
    quali: Vec<Var<'a, bool>>,
}
impl<'a> Coperti<'a> {
    fn nuovi(g: &'a Writer, quali: Vec<B<'a>>) -> Self {
        if let [uno] = quali[..] {
            g.next_if(!uno);
            return Coperti { g, quali: Vec::new() };
        }
        let coperti = Coperti { g, quali: quali.into_iter().map(|c| g.var(c)).collect() };
        coperti.basta();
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
/// dentro `next_if` va al prossimo. I fili del blocco si dividono i triangoli della tessera e segnano quelli che lo toccano, poi li
/// guardano tutti insieme: perché chi compila lo veda, nel tratto in cui si guardano nessuno scrive nella memoria del blocco. Nella
/// tessera c'è almeno un triangolo.
fn passa<'a>(g: &'a Writer, modo: Modo, [pronti, maschere]: [Buf<'a>; 2], t: U<'a>, q: &Qui<'a>, f1: impl FnOnce(U<'a>, U<'a>, &Coperti<'a>)) {
    let l = g.lid();
    let [bx, by] = q.blocco;
    let (primo, ultimo) = (bx | by << 16, (bx | by << 16) + 0x7_0007);
    let (segnati, parole) = (g.shared(FINESTRA / 32), g.shared(2));
    let finestre = g.var(maschere.at(t));
    let togli = |v: Var<'a, u32>| {
        let m = v.get();
        v.set(m & (m - 1));
        m.lsb()
    };
    g.repeat(|| {
        let finestra = togli(finestre);
        let base = finestra * FINESTRA;
        let miei = g.var(maschere.at(t + 1 + finestra * 64 + l));
        g.repeat(|| {
            g.stop_if(miei.get().eq(0));
            let n = (togli(miei) << 6) + l;
            let r = (base + n) * TRI;
            let r = |k: u32| pronti.at(r + k);
            let e = [r(RETTANGOLO), r(RETTANGOLO + 1)];
            g.next_if(!incontra(primo, ultimo, e));
            let lati = [0, 1, 2].map(|i| [0, 1, 2].map(|k| r(LATI + i * 3 + k)));
            let (basso, alto) = (|v: U<'a>| v & 0x7FFF, |v: U<'a>| v >> 16 & 0x7FFF);
            let dentro = [bx.max(basso(e[0])), by.max(alto(e[0])), (bx + 7).min(basso(e[1])), (by + 7).min(alto(e[1]))];
            g.next_if(!tocca(g, r(STATO), lati, dentro, modo.lisci > 0));
            segnati.atom(Or, n >> 5, g.k(1u32) << n);
            parole.atom(Or, n >> 10, g.k(1u32) << (n >> 5));
        });
        g.barrier();
        let (prime, altre) = (g.var(parole.at(0)), g.var(parole.at(1)));
        g.repeat(|| {
            let (a, b) = (prime.get(), altre.get());
            g.stop_if((a | b).eq(0));
            let c = a.ne(0);
            prime.set(a & (a - 1));
            altre.set(c.sel(b, b & (b - 1)));
            let parola = c.sel(a.lsb(), b.lsb() + 32);
            let bit = g.var(segnati.at(parola));
            g.repeat(|| {
                g.stop_if(bit.get().eq(0));
                let posto = (base + (parola << 5) + togli(bit)) * TRI;
                let r = |k: u32| pronti.at(posto + k);
                let stato = r(STATO);
                let coperti = Coperti::nuovi(g, dentro(g, modo, r, q));
                g.when((stato & TAGLIO).ne(0), || {
                    let p = q.x | q.y << 16;
                    g.next_if(!incontra(p, p, [r(RETTANGOLO), r(RETTANGOLO + 1)]));
                });
                f1(posto, stato, &coperti);
            });
        });
        // Altre finestre? Si ricomincia da memorie vuote.
        g.stop_if(finestre.get().eq(0));
        g.barrier();
        segnati.put(l, 0u32);
        parole.put(l & 1, 0u32);
        g.barrier();
    });
}

/// La profondità e lo stampo in un pixel, campione per campione: ciò che c'è adesso, se c'è un'immagine per tenerlo.
struct Fondo<'a> {
    g: &'a Writer,
    mem: Buf<'a>,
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
    /// `da`: dove cominciano la profondità e lo stampo. Il pixel `n`, con un'immagine ogni `fetta` parole.
    fn leggi(g: &'a Writer, mem: Buf<'a>, modo: Modo, da: [U<'a>; 2], n: U<'a>, fetta: U<'a>) -> Self {
        let [(ce, fondo), (_, stampo)] = da.map(|da| {
            let (ce, posti) = (da.ne(NESSUNO), (0..modo.campioni()).map(|s| da + n + fetta * s).collect::<Vec<_>>());
            let ora = g.either_all(ce, || posti.iter().map(|p| mem.at(*p)).collect(), || posti.iter().map(|_| g.k(0)).collect());
            (ce, posti.into_iter().zip(ora))
        });
        let stampi = stampo.filter(|_| modo.stampo).map(|(posto, prima)| Timbro { posto, prima, ora: g.var(prima) }).collect();
        Fondo { g, mem, modo, ce, ora: fondo.map(|(posto, ora)| (posto, g.var(f(ora)))).collect(), stampi, passati: g.var(0u32) }
    }
    /// Quella di un triangolo. Dove è fuori dai limiti non copre niente.
    fn triangolo(&self, r: impl Fn(u32) -> U<'a>, stato: U<'a>, q: &Qui<'a>, coperti: &Coperti<'a>) -> Vec<F<'a>> {
        let (g, [z, zx, zy]) = (self.g, [0, 1, 2].map(|k| f(r(Z + k))));
        let [dx, dy] = [0, 1].map(|k| q.punto[k] - f(r(DA + k as u32)));
        let qui = zy.mad(dy, zx.mad(dx, z));
        let z: Vec<F<'a>> = self.modo.posti().map(|p| if p == [0; 2] { qui } else { qui + zy.mad(p[1] as f32 / 16.0, zx * (p[0] as f32 / 16.0)) }).collect();
        let limita = || {
            let ([a, b], sparisce) = ([0, 1].map(|k| f(r(FONDO + k))), (stato & FERMA).eq(0));
            z.iter().enumerate().for_each(|(s, z)| coperti.togli(s, sparisce & (z.lt(a) | z.gt(b))));
            z.iter().map(|z| z.clamp(a, b).clamp(0.0, 1.0)).collect()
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
        if self.modo.sedici { (z.clamp(0.0, 1.0) * 65535.0).round() * (1.0 / 65535.0) } else { z }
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
/// Memorie: 0 i triangoli pronti, 1 le maschere, 2 chi si vede (programma e triangolo, 0 = nessuno), 3 quella dell'app, con la
/// profondità, lo stampo e il conto dei pixel passati.
pub fn visibile(modo: Modo) -> Shader {
    Shader::write(BLOCCO, |g| vede(g, modo))
}
/// I campioni di un pixel vedono triangoli diversi: di solito è uno solo, e basta scrivere il primo.
const DIVERSI: u32 = 1 << 31;
fn vede<'a>(g: &'a Writer, modo: Modo) {
    let [largo, molti, scorri, riga, passo, fondo, stampo, dove, fetta] = g.params();
    let [pronti, maschere, chi, mem] = [0, 1, 2, 3].map(|k| g.buf(k));
    let (n, q) = (g.gid(), qui(g.block(), g.lid(), [largo, molti, scorri]));
    let t = q.tessera(riga, passo);
    let nomi: Vec<_> = modo.posti().map(|_| g.var(0u32)).collect();
    g.when(maschere.at(t).ne(0), || {
        let fondo = Fondo::leggi(g, mem, modo, [fondo, stampo], n, fetta);
        passa(g, modo, [pronti, maschere], t, &q, |posto, stato, coperti| {
            let r = |k: u32| pronti.at(posto + k);
            let z = fondo.triangolo(r, stato, &q, coperti);
            fondo.prova(&z, stato, r, coperti);
            fondo.segna(&z, stato, coperti);
            nomi.iter().enumerate().for_each(|(s, nome)| nome.set(coperti.sel(s, r(NOME), nome.get())));
        });
        nomi.iter().enumerate().for_each(|(s, nome)| g.when(nome.get().ne(0), || fondo.scrivi(s)));
        fondo.timbra();
        if modo.conta {
            fondo.conta(dove);
        }
    });
    let nomi: Vec<U<'a>> = nomi.iter().map(|n| n.get()).collect();
    match nomi[1..].iter().map(|v| v.ne(nomi[0])).reduce(|a, b| a | b) {
        None => chi.put(n, nomi[0]),
        Some(diversi) => {
            chi.put(n, nomi[0] | diversi.sel(DIVERSI, 0));
            g.when(diversi, || (1..).zip(&nomi[1..]).for_each(|(s, nome)| chi.put(n + fetta * s, *nome)));
        }
    }
}

/// Un programma dell'app: che cosa fa di un vertice e di un pixel.
pub trait Fase {
    /// Quanti numeri un vertice dà a chi colora, oltre alla posizione.
    fn valori(&self) -> u32;
    /// La posizione (`x`, `y`, `z`, `w`, come in Vulkan) e i valori.
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>);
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

/// Che cosa dà chi colora un pixel: un colore per ogni immagine su cui si disegna, se il pixel si butta, quali campioni si tengono (un
/// bit l'uno), la sua profondità.
#[derive(Default)]
pub struct Tinta<'a> {
    pub colori: Vec<[F<'a>; 4]>,
    pub scarta: Option<B<'a>>,
    pub maschera: Option<U<'a>>,
    pub fondo: Option<F<'a>>,
}

/// Che cosa riceve chi calcola un vertice.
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
}
impl Fila {
    pub fn forma(self) -> Forma {
        match self {
            Fila::Punti => Forma::Punti,
            Fila::Linee | Fila::Spezzata => Forma::Linee,
            _ => Forma::Triangoli,
        }
    }
    /// Ogni vertice fa una figura con quelli di prima?
    pub fn lega(self) -> bool {
        matches!(self, Fila::Striscia | Fila::Ventaglio | Fila::Spezzata)
    }
    /// Quante figure vengono da tanti vertici.
    pub fn figure(self, vertici: u32) -> u32 {
        let per = self.forma() as u32;
        if self.lega() {
            vertici.saturating_sub(per - 1)
        } else {
            vertici / per
        }
    }
}

/// Un indice, che comincia da quel byte e ne ha 1, 2 o 4; e il più grande che ci sta.
fn indice<'a>(g: &'a Writer, mem: Buf<'a>, byte: U<'a>, larghi: U<'a>) -> U<'a> {
    mem.at(byte >> 2) >> (byte << 3) & massimo(g, larghi)
}
fn massimo<'a>(g: &'a Writer, larghi: U<'a>) -> U<'a> {
    g.k(NESSUNO) >> (g.k(32u32) - (larghi << 3))
}

/// Una striscia riparte da capo dopo un indice con tutti i bit accesi. Un filo per indice, e quattro parole ogni 64: le prime due dicono
/// quali sono fatti così.
///
/// Memorie: 0 quella dell'app, 1 i segni. Parametri: da che byte e di quanti byte sono gli indici, quanti sono, dove sono i segni.
pub fn riparte() -> Shader {
    Shader::write(BLOCCO, |g| {
        let [da, larghi, quanti, dove] = g.params();
        let (mem, segni, l, qui) = (g.buf(0), g.buf(1), g.lid(), g.shared(2));
        g.when(g.gid().lt(quanti), || {
            let riparte = indice(g, mem, da + g.gid() * larghi, larghi).eq(massimo(g, larghi));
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
fn compie<'a>(g: &'a Writer, [a, b]: [U<'a>; 2], tanti: U<'a>, servono: U<'a>) -> [U<'a>; 2] {
    let (due, presto) = (servono.gt(1), tanti.lt(servono).sel((g.k(1u32) << (servono - tanti)) - 1, 0));
    [a | a << 1 | due.sel(a << 2, 0) | presto, b | b << 1 | a >> 31 | due.sel(b << 2 | a >> 30, 0)].map(|v| !v)
}

/// Un filo per angolo: sceglie il vertice, chiama il programma dell'app e mette via ciò che dà.
///
/// Memorie: 0 quella dell'app, 1 i disegni, 2 gli angoli, 3 quella dell'app, dove si scrive, 4 i segni delle strisce che ripartono.
pub fn vertici(app: &dyn Fase, forma: Forma) -> Shader {
    // Una funzione con un nome: i valori della lingua vivono quanto chi scrive.
    fn corpo<'a>(g: &'a Writer, app: &dyn Fase, forma: Forma) {
        let [disegno] = g.params();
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
            let (v, figura, intera) = (g.var(n1), g.var(t), g.var(true));
            let (fila, servono) = (p(FILA), forma as u32 - 1);
            let sciolta = match forma {
                Forma::Triangoli => Fila::Sciolti,
                Forma::Linee => Fila::Linee,
                Forma::Punti => Fila::Punti,
            };
            g.when(fila.ne(sciolta as u32), || {
                // L'indice che compie la figura, e quello da cui comincia la sua striscia.
                let (fine, da, riprese) = (t + servono, g.var(0u32), p(RIPRESE));
                g.when(riprese.ne(NESSUNO), || {
                    let (qui, primo, bit, alto) = (riprese + (fine >> 6) * 4, fine & !63, g.k(1u32) << fine, (fine & 32).ne(0));
                    let [a, b, aperta, altre] = [0, 1, 2, 3].map(|k| segni.at(qui + k));
                    let sotto = |[a, b]: [U<'a>; 2]| [a & alto.sel(NESSUNO, bit - 1), b & alto.sel(bit - 1, 0)];
                    let r = sotto([a, b]);
                    da.set((r[0] | r[1]).ne(0).sel(primo + ultimo(r) + 1, aperta));
                    intera.set((alto.sel(b, a) & bit).eq(0) & (fine - da.get()).ge(servono));
                    let [a, b] = sotto(compie(g, [a, b], primo - aperta, g.k(servono)));
                    figura.set(altre + a.ones() + b.ones());
                });
                // In una striscia nei dispari si scambiano gli ultimi due, così girano tutti dalla stessa parte.
                let dispari = ((fine - servono - da.get()) & 1).ne(0) & k.ne(0) & fila.eq(Fila::Striscia as u32);
                v.set(fila.eq(Fila::Ventaglio as u32).sel(k.eq(2).sel(da.get(), t + k + 1), t + dispari.sel(3 - k, k)));
            });
            // Dove si riparte non c'è nessuna figura: gli angoli stanno tutti alle spalle di chi guarda.
            g.when(!intera.get(), || (0..4).for_each(|k| angoli.put(dove + k, 0u32)));
            g.when(intera.get(), || {
                let (v, larghi) = (v.get(), p(LARGHI));
                let v = g.either(larghi.eq(0), || v, || indice(g, mem, p(INDICI) + v * larghi, larghi));
                let (primo, prima) = (p(VERTICE), p(PRIMA));
                let (posto, valori) = app.vertice(&Vertice { g, mem, viva, costanti: p(COSTANTI), indice: v + primo, istanza: istanza + prima, primo, prima, figura: figura.get(), numero: p(NUMERO) });
                posto.into_iter().chain(valori).take(4 + app.valori() as usize).enumerate().for_each(|(k, v)| angoli.put(dove + k as u32, v));
            });
        });
    }
    Shader::write(BLOCCO, |g| corpo(g, app, forma))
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
    modo: Modo,
    pronti: Buf<'a>,
    posto: U<'a>,
    pixel: Qui<'a>,
}
/// Un punto del triangolo: quanto c'è del secondo e del terzo vertice, e quanto vale 1/w.
#[derive(Clone, Copy)]
pub struct Punto<'a> {
    secondo: F<'a>,
    terzo: F<'a>,
    pub q: F<'a>,
}
impl<'a> Punto<'a> {
    /// Dove si è dentro a un punto grosso: da 0 a 1, verso destra e verso il basso.
    pub fn nel_punto(self) -> [F<'a>; 2] {
        [self.secondo, self.terzo]
    }
}
impl<'a> Pixel<'a> {
    /// Del triangolo che sta in `posto`, dei disegni che cominciano da `primo`.
    fn nuovo(g: &'a Writer, [mem, disegni, pronti, angoli, viva]: [Buf<'a>; 5], primo: U<'a>, valori: u32, modo: Modo, posto: U<'a>, q: &Qui<'a>, quale: Option<U<'a>>) -> Self {
        let r = |k: u32| pronti.at(posto + k);
        let (stato, dove) = (r(STATO), r(DOVE));
        let passo = 4 + valori;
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
            costanti: disegni.at(primo + (stato & 0xFFFF) * DISEGNO + COSTANTI),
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
            modo,
            pronti,
            posto,
            pixel: *q,
        };
        p.qui = p.punto(None, None);
        p
    }
    /// Quanto valgono dei piani a tanti pixel da qui.
    fn piani<const N: usize>(&self, piani: [[F<'a>; 3]; N], [dx, dy]: [Option<F<'a>>; 2]) -> [F<'a>; N] {
        let [x, y] = [(self.lontano[0], dx), (self.lontano[1], dy)].map(|(l, d)| if let Some(d) = d { l + d } else { l });
        piani.map(|[v, dx, dy]| dy.mad(y, dx.mad(x, v)))
    }
    /// Il punto a tanti pixel da qui.
    pub fn punto(&self, dx: Option<F<'a>>, dy: Option<F<'a>>) -> Punto<'a> {
        let [b, c, q] = self.piani(self.piani, [dx, dy]);
        let w = q.rcp();
        Punto { secondo: b * w, terzo: c * w, q }
    }
    /// Lo stesso punto, ma misurato in linea retta sullo schermo invece che in prospettiva.
    pub fn dritto(&self, dx: Option<F<'a>>, dy: Option<F<'a>>) -> Punto<'a> {
        let ([b, c, q], w) = (self.piani(self.piani, [dx, dy]), |k: usize| f(self.angoli.at(self.dove[k] + 3)));
        Punto { secondo: b * w(1), terzo: c * w(2), q }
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
}

/// I parametri di [`colori`] e [`mescola`]: blocchi per riga e il loro [`inverso`], numero del programma, tessere per riga, parole di
/// una tessera, dove comincia la profondità (`!0` = non c'è), dove comincia ogni immagine su cui si disegna, il colore fisso, il primo
/// disegno del tratto, dove comincia lo stampo (`!0` = non c'è), dove si contano i pixel passati, e quanti pixel ha un'immagine: ogni
/// campione ha la sua.
struct Lancio<'a>([U<'a>; 23]);
impl<'a> Lancio<'a> {
    fn griglia(&self) -> [U<'a>; 3] {
        [self.0[0], self.0[1], self.0[2]]
    }
    fn uscita(&self, k: usize, u: &Uscita, n: U<'a>, s: u32) -> U<'a> {
        self.0[7 + k] + (n + self.0[22] * s) * u.formato.parole()
    }
    fn fisso(&self) -> [F<'a>; 4] {
        [15, 16, 17, 18].map(|k| f(self.0[k]))
    }
}

/// Un filo per pixel: chiama il programma dell'app dove si vede un suo triangolo.
///
/// Memorie: 0 quella dell'app, 1 i disegni, 2 i triangoli pronti, 3 gli angoli, 4 chi si vede, 5 quella dell'app, dove si scrive.
pub fn colori(app: &dyn Fase, uscite: &[Uscita], modo: Modo) -> Shader {
    fn corpo<'a>(g: &'a Writer, app: &dyn Fase, uscite: &[Uscita], modo: Modo) {
        let l = Lancio(g.params());
        let memorie = [0, 1, 2, 3, 5].map(|k| g.buf(k));
        let (chi, mem, n) = (g.buf(4), memorie[4], g.gid());
        // Colora un punto di un triangolo, e mette il colore nei campioni che lo vogliono.
        let tinge = |nome: U<'a>, quale: Option<U<'a>>, vogliono: &[B<'a>]| {
            let p = Pixel::nuovo(g, memorie, l.0[19], app.valori(), modo, (nome & 0xFFFF) * TRI, &qui(n >> 6, n, l.griglia()), quale);
            for (k, (c, u)) in app.colore(&p).colori.into_iter().zip(uscite).enumerate() {
                let parole = u.parole(g, c);
                match vogliono {
                    [] => u.metti(mem, l.uscita(k, u, n, 0), &parole),
                    _ => (0..).zip(vogliono).for_each(|(s, c)| g.when(*c, || u.metti(mem, l.uscita(k, u, n, s), &parole))),
                }
            }
        };
        let (primo, suo) = (chi.at(n), |nome: U<'a>| (nome >> 16).eq(l.0[3]));
        if modo.lisci == 0 {
            return g.when(suo(primo), || tinge(primo, None, &[]));
        }
        // Ogni campione può vedere un triangolo suo: si colora una volta per triangolo.
        let altri = || (1..modo.campioni()).map(|s| chi.at(n + l.0[22] * s));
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
        let l = Lancio(g.params());
        let memorie = [0, 1, 2, 3, 5].map(|k| g.buf(k));
        let (pronti, maschere, mem, n) = (memorie[2], g.buf(4), memorie[4], g.gid());
        let q = qui(g.block(), g.lid(), l.griglia());
        let t = q.tessera(l.0[4], l.0[5]);
        g.when(maschere.at(t).ne(0), || {
            let fondo = Fondo::leggi(g, mem, modo, [l.0[6], l.0[20]], n, l.0[22]);
            // Lo stampo cambia anche per chi non passa, ma non per un pixel che poi si butta: si aspetta di saperlo.
            let tardi = app.tardi() || modo.stampo && (app.scarta() || modo.alfa) && !app.presto();
            // Di ogni campione: che cosa c'è in ogni immagine, e se è cambiato.
            let sotto = |s: u32, (k, u): (usize, &Uscita)| {
                let posto = l.uscita(k, u, n, s);
                (posto, if u.miscela.is_some() { u.leggi(g, mem, posto) } else { [g.k(0.0); 4] }.map(|v| g.var(v)))
            };
            let sotto: Vec<Vec<_>> = (0..modo.campioni()).map(|s| uscite.iter().enumerate().map(|u| sotto(s, u)).collect()).collect();
            let toccati: Vec<Var<'a, bool>> = modo.posti().map(|_| g.var(false)).collect();
            passa(g, modo, [pronti, maschere], t, &q, |dove, stato, coperti| {
                let r = |k: u32| pronti.at(dove + k);
                let pixel = |quale| Pixel::nuovo(g, memorie, l.0[19], app.valori(), modo, dove, &q, quale);
                for s in 0..modo.campioni() {
                    if modo.esclusi >> s & 1 != 0 {
                        coperti.togli(s as usize, g.k(true));
                    }
                    let taglia = app.taglia(&pixel((modo.lisci > 0).then(|| g.k(s))));
                    taglia.into_iter().for_each(|c| coperti.togli(s as usize, c));
                }
                let z = fondo.triangolo(r, stato, &q, coperti);
                if !tardi {
                    fondo.prova(&z, stato, r, coperti);
                }
                if app.presto() {
                    fondo.segna(&z, stato, coperti);
                }
                coperti.turni(modo.ogni || app.campione(), |coperti, quale| {
                    let tinta = app.colore(&pixel(quale));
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
                    let sua = |z: F<'a>| fondo.tenuta(g.either((stato & FERMA).ne(0), || z.clamp(f(r(FONDO)), f(r(FONDO + 1))), || z.clamp(0.0, 1.0)));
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
                            u.sopra(g, *c, prima, l.fisso()).into_iter().zip(prima).zip(v).for_each(|((c, prima), v)| v.set(coperti.sel(s, c, prima)));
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
                fondo.conta(l.0[21]);
            }
        });
    }
    Shader::write(BLOCCO, |g| corpo(g, app, uscite, modo))
}
