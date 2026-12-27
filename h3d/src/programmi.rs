//! I programmi del 3D (docs/grafica-3d.md §2), scritti nella nostra lingua: [`vertici`], [`triangoli`], [`visibile`], [`colori`] e
//! [`mescola`]. Il primo e gli ultimi due portano dentro il programma dell'app ([`Fase`]).
use crate::miscela::Uscita;
use alloc::vec::Vec;
use haiku_gpu::typed::{Buf, Shader, Var, Writer, V};
use haiku_gpu::AtomOp::Or;

pub type U<'a> = V<'a, u32>;
pub type I<'a> = V<'a, i32>;
pub type F<'a> = V<'a, f32>;
pub type B<'a> = V<'a, bool>;

/// Parole di un disegno, scritte dal processore ([`crate::quadro`]).
pub const DISEGNO: u32 = 32;
/// Quanti triangoli ha, quante parole un suo angolo, dove cominciano gli angoli, il numero del primo triangolo.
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
/// I segni uguali per tutti i suoi triangoli: il suo numero, [`PASSA`], [`SCRIVE`], [`TAGLIO`].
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
const FONDO: u32 = 28;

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

/// Un rettangolo di pixel può toccare il triangolo? Ogni lato si guarda dall'angolo che gli sta più dentro.
fn tocca<'a>(g: &'a Writer, stato: U<'a>, lati: [[U<'a>; 3]; 3], [x0, y0, x1, y1]: [U<'a>; 4]) -> B<'a> {
    let esatto = || {
        let e = lati.map(|[a, b, c]| i(a).gt(0).sel(x1, x0) * a + i(b).gt(0).sel(y1, y0) * b + c);
        i(e[0] | e[1] | e[2]).ge(0).sel(1u32, 0u32)
    };
    let mobile = || {
        let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|v| v.f());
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
pub fn triangoli() -> Shader {
    Shader::write(BLOCCO, prepara)
}
fn prepara<'a>(g: &'a Writer) {
    let [disegno, riga, passo] = g.params();
    let [disegni, angoli, pronti, maschere] = [0, 1, 2, 3].map(|k| g.buf(k));
    let p = |k: u32| disegni.at(disegno + k);
    let t = g.gid();
    g.once(|| {
        g.stop_if(t.ge(p(TRIANGOLI)));
        let (n, largo) = (p(PRIMO) + t, p(PASSO));
        let dove = p(ANGOLI) + t * 3 * largo;
        let v = [0, 1, 2].map(|k| [0, 1, 2, 3].map(|c| f(angoli.at(dove + largo * k + c))));
        let [x, y, z, w] = [0, 1, 2, 3].map(|c| v.map(|v| v[c]));
        // Tutto alle spalle, troppo vicino o troppo lontano.
        let (vicini, lontani) = (z.map(|z| z.lt(0.0)), v.map(|[_, _, z, w]| w.lt(z)));
        g.stop_if(tutti(w.map(|w| w.le(0.0))) | tutti(vicini) | tutti(lontani));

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

        // I pixel il cui centro può starci dentro, fra le forbici. Chi passa dalle spalle può essere ovunque.
        let forbici = [p(FORBICI), p(FORBICI + 1)];
        let primo = |v: I<'a>, forbici: U<'a>| davanti.sel((v + 127) >> 8, 0).max(i(forbici & 0x7FFF));
        let ultimo = |v: I<'a>, forbici: U<'a>| davanti.sel((v - 129) >> 8, 0x7FFF).min(i(forbici & 0x7FFF));
        let (x0, y0) = (primo(r[0], forbici[0]), primo(r[1], forbici[0] >> 16));
        let (x1, y1) = (ultimo(r[2], forbici[1]), ultimo(r[3], forbici[1] >> 16));
        g.stop_if(x0.gt(x1) | y0.gt(y1));

        let pronto = n * TRI;
        let scrivi = |k: u32, v: U<'a>| pronti.put(pronto + k, v);
        let piano = |k: u32, v: [F<'a>; 3]| v.into_iter().enumerate().for_each(|(j, v)| scrivi(k + j as u32, v.bits()));
        let segni = g.var(p(SEGNI));
        let lati = [[(); 3]; 3].map(|r| r.map(|_| g.var(0u32)));
        let accendi = |c: B<'a>, bit: u32| segni.set(segni.get() | c.sel(bit, 0u32));
        // Da che parte gira: se quella faccia si butta non c'è altro da fare.
        let facce = p(FACCE);
        let guarda = |contrario: B<'a>| {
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
            accendi(c, SCAMBIO);
            let (basso, alto) = (c.sel(0 - basso, basso), c.sel(!alto + basso.eq(0).sel(1u32, 0u32), alto));
            let [ax, ay, bx, by] = [(bx, ax), (by, ay), (ax, bx), (ay, by)].map(|(a, b)| c.sel(a, b));
            // Un lato diviso per 256 arrotondando in giù tiene il segno, e nei pixel cambia di `a` e di `b` giusti.
            let (fx, fy, ix, iy) = (128 - (px[0] & 255), 128 - (py[0] & 255), px[0] >> 8, py[0] >> 8);
            let lato = |k: usize, a: I<'a>, b: I<'a>, area: Option<(U<'a>, U<'a>)>| {
                let h = a * fx + b * fy - tiene!(a, b, 0).sel(0, 1);
                let c = match area {
                    None => h >> 8,
                    Some((basso, alto)) => {
                        let s = basso + u(h);
                        i((alto + u(h >> 31) + s.lt(basso).sel(1u32, 0u32)) << 24 | s >> 8)
                    }
                };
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
            let insieme = |v: [F<'a>; 3]| [v[0], b[0] * (v[1] - v[0]) + c2[0] * (v[2] - v[0]), b[1] * (v[1] - v[0]) + c2[1] * (v[2] - v[0])];
            let zero = g.k(0.0f32);
            scrivi(DA, (px[0].f() * (1.0 / 256.0) - 0.5).bits());
            scrivi(DA + 1, (py[0].f() * (1.0 / 256.0) - 0.5).bits());
            piano(Z, insieme(zs));
            piano(PESI, [zero, b[0] * iw[1], b[1] * iw[1]]);
            piano(PESI + 3, [zero, c2[0] * iw[2], c2[1] * iw[2]]);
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
            piano(PESI, piana(zero, uno, zero));
            piano(PESI + 3, piana(zero, zero, uno));
            piano(PESI + 6, piana(uno, uno, uno));
        });
        g.when(uno(vicini) | uno(lontani), || {
            accendi(g.k(true), OLTRE);
            scrivi(FONDO, p(LIMITI));
            scrivi(FONDO + 1, p(LIMITI + 1));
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
            g.when(tante, || g.next_if(!tocca(g, stato, lati, qui)));
            let t = (b * riga + a) * passo;
            maschere.atom(Or, t + 1 + finestra * 64 + parola, bit);
            maschere.atom(Or, t, g.k(1u32) << finestra);
        });
    });
}

/// Dove sta un filo: il primo pixel del suo blocco, e il suo.
struct Qui<'a> {
    blocco: [U<'a>; 2],
    x: U<'a>,
    y: U<'a>,
}
/// Il filo `l` del blocco `b` in un'immagine a blocchi di 8×8 pixel, `largo` per riga: `b / largo` si fa con [`inverso`].
fn qui<'a>(b: U<'a>, l: U<'a>, [largo, molti, scorri]: [U<'a>; 3]) -> Qui<'a> {
    let riga = b.mul_hi(molti) >> scorri;
    let blocco = [(b - riga * largo) << 3, riga << 3];
    Qui { blocco, x: blocco[0] + (l & 7), y: blocco[1] + (l >> 3 & 7) }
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

/// Passa in ordine i triangoli che coprono il pixel, e per ognuno chiama `f1` col suo posto e i suoi segni: lì dentro `next_if` va
/// al prossimo. I fili del blocco si dividono i triangoli della tessera e segnano quelli che lo toccano, poi li guardano tutti
/// insieme: perché chi compila lo veda, nel tratto in cui si guardano nessuno scrive nella memoria del blocco. Nella tessera c'è
/// almeno un triangolo.
fn passa<'a>(g: &'a Writer, pronti: Buf<'a>, maschere: Buf<'a>, t: U<'a>, q: &Qui<'a>, f1: impl FnOnce(U<'a>, U<'a>)) {
    let l = g.lid();
    let [bx, by] = q.blocco;
    let (primo, ultimo) = (bx | by << 16, (bx | by << 16) + 0x7_0007);
    let (xf, yf) = (q.x.f(), q.y.f());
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
            g.next_if(!tocca(g, r(STATO), lati, dentro));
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
                let lato = |i: u32| [0, 1, 2].map(|k| r(LATI + i * 3 + k));
                let esatto = || {
                    let e = [0, 1, 2].map(|i| lato(i)).map(|[a, b, c]| q.x * a + q.y * b + c);
                    (e[0] | e[1] | e[2]) >> 31
                };
                let mobile = || {
                    let e = [0, 1, 2].map(|i| {
                        let [a, b, c] = lato(i).map(f);
                        (a * xf + b * yf + c).ge(0.0) ^ (stato & 1 << (GIRO + i)).ne(0)
                    });
                    tutti(e).sel(0u32, 1u32)
                };
                g.next_if(g.either((stato & MOBILE).eq(0), esatto, mobile).ne(0));
                g.when((stato & TAGLIO).ne(0), || {
                    let p = q.x | q.y << 16;
                    g.next_if(!incontra(p, p, [r(RETTANGOLO), r(RETTANGOLO + 1)]));
                });
                f1(posto, stato);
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

/// La profondità in un pixel: chi c'è adesso, se c'è un'immagine per tenerla.
struct Fondo<'a> {
    g: &'a Writer,
    mem: Buf<'a>,
    posto: U<'a>,
    ce: B<'a>,
    ora: Var<'a, f32>,
}
impl<'a> Fondo<'a> {
    fn leggi(g: &'a Writer, mem: Buf<'a>, da: U<'a>, n: U<'a>) -> Self {
        let (ce, posto) = (da.ne(NESSUNO), da + n);
        Fondo { g, mem, posto, ce, ora: g.var(f(g.either(ce, || mem.at(posto), || 0u32))) }
    }
    /// Quella di un triangolo. Se lì è fuori dai limiti si va al prossimo.
    fn triangolo(&self, r: impl Fn(u32) -> U<'a>, stato: U<'a>, q: &Qui<'a>) -> F<'a> {
        let (dx, dy) = (q.x.f() - f(r(DA)), q.y.f() - f(r(DA + 1)));
        let z = f(r(Z + 2)).mad(dy, f(r(Z + 1)).mad(dx, f(r(Z))));
        self.g.when((stato & OLTRE).ne(0), || self.g.next_if(z.lt(f(r(FONDO))) | z.gt(f(r(FONDO + 1)))));
        z
    }
    /// Se non passa si va al prossimo.
    fn prova(&self, z: F<'a>, stato: U<'a>) {
        let ora = self.ora.get();
        let come = z.lt(ora).sel(1u32 << PASSA, z.eq(ora).sel(2u32 << PASSA, 4u32 << PASSA));
        self.g.next_if((stato & come).eq(0));
    }
    fn segna(&self, z: F<'a>, stato: U<'a>) {
        self.ora.set((stato & SCRIVE).ne(0).sel(z, self.ora.get()));
    }
    fn scrivi(&self) {
        self.g.when(self.ce, || self.mem.put(self.posto, self.ora.get()));
    }
}

/// Un filo per pixel: chi si vede, di tutti i triangoli opachi di un tratto.
///
/// Memorie: 0 i triangoli pronti, 1 le maschere, 2 chi si vede (programma e triangolo, 0 = nessuno), 3 quella dell'app, con la
/// profondità.
pub fn visibile() -> Shader {
    Shader::write(BLOCCO, vede)
}
fn vede<'a>(g: &'a Writer) {
    let [largo, molti, scorri, riga, passo, fondo] = g.params();
    let [pronti, maschere, chi, mem] = [0, 1, 2, 3].map(|k| g.buf(k));
    let (n, q) = (g.gid(), qui(g.block(), g.lid(), [largo, molti, scorri]));
    let t = q.tessera(riga, passo);
    let nome = g.var(0u32);
    g.when(maschere.at(t).ne(0), || {
        let fondo = Fondo::leggi(g, mem, fondo, n);
        passa(g, pronti, maschere, t, &q, |posto, stato| {
            let z = fondo.triangolo(|k| pronti.at(posto + k), stato, &q);
            fondo.prova(z, stato);
            fondo.segna(z, stato);
            nome.set(pronti.at(posto + NOME));
        });
        g.when(nome.get().ne(0), || fondo.scrivi());
    });
    chi.put(n, nome.get());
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
    /// Se [`presto`](Fase::presto): salta con `next_if` i pixel che il triangolo non copre davvero.
    fn copre(&self, _: &Pixel) {}
    /// Colorare scrive anche nella memoria dell'app: i pixel fuori dalla tela, che di solito finiscono nel resto dei blocchi, si notano.
    fn scrive(&self) -> bool {
        false
    }
}

/// Che cosa dà chi colora un pixel: un colore per ogni immagine su cui si disegna, se il pixel si butta, la sua profondità.
#[derive(Default)]
pub struct Tinta<'a> {
    pub colori: Vec<[F<'a>; 4]>,
    pub scarta: Option<B<'a>>,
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
    /// Quanto c'è già di sommato all'indice e all'istanza, e che triangolo è della sua istanza.
    pub primo: U<'a>,
    pub prima: U<'a>,
    pub triangolo: U<'a>,
    /// Il numero del disegno.
    pub numero: U<'a>,
}

/// Come tre angoli diventano un triangolo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fila {
    /// Tre vertici nuovi ogni volta.
    #[default]
    Sciolti,
    /// Uno nuovo, e gli ultimi due.
    Striscia,
    /// Uno nuovo, l'ultimo e il primo di tutti.
    Ventaglio,
}
impl Fila {
    pub fn triangoli(self, vertici: u32) -> u32 {
        if self == Fila::Sciolti { vertici / 3 } else { vertici.saturating_sub(2) }
    }
}

/// Un filo per angolo: sceglie il vertice, chiama il programma dell'app e mette via ciò che dà.
///
/// Memorie: 0 quella dell'app, 1 i disegni, 2 gli angoli, 3 quella dell'app, dove si scrive.
pub fn vertici(app: &dyn Fase) -> Shader {
    // Una funzione con un nome: i valori della lingua vivono quanto chi scrive.
    fn corpo<'a>(g: &'a Writer, app: &dyn Fase) {
        let [disegno] = g.params();
        let [mem, disegni, angoli, viva] = [0, 1, 2, 3].map(|k| g.buf(k));
        let p = |k: u32| disegni.at(disegno + k);
        let n = g.gid();
        g.when(n.lt(p(TRIANGOLI) * 3), || {
            let (dove, n) = (p(ANGOLI) + n * (4 + app.valori()), n + p(SALTO));
            // Quasi sempre l'istanza è una sola: la divisione si fa se serve.
            let per = p(ISTANZA);
            let istanza = g.either(n.lt(per), || 0u32, || n / per);
            let n1 = n - istanza * per;
            let (t, k) = (n1 / 3, n1 % 3);
            // In una striscia nei dispari si scambiano gli ultimi due, così girano tutti dalla stessa parte.
            let (fila, striscia, ventaglio) = (p(FILA), t + (k.ne(0) & (t & 1).ne(0)).sel(3 - k, k), k.eq(2).sel(0u32, t + k + 1));
            let v = fila.eq(Fila::Sciolti as u32).sel(n1, fila.eq(Fila::Striscia as u32).sel(striscia, ventaglio));
            let larghi = p(LARGHI);
            let v = g.either(larghi.eq(0), || v, || {
                let byte = p(INDICI) + v * larghi;
                let parola = mem.at(byte >> 2) >> (byte << 3);
                larghi.eq(4).sel(parola, parola & (g.k(1u32) << (larghi << 3)) - 1)
            });
            let (primo, prima) = (p(VERTICE), p(PRIMA));
            let (posto, valori) = app.vertice(&Vertice { g, mem, viva, costanti: p(COSTANTI), indice: v + primo, istanza: istanza + prima, primo, prima, triangolo: t, numero: p(NUMERO) });
            posto.into_iter().chain(valori).take(4 + app.valori() as usize).enumerate().for_each(|(k, v)| angoli.put(dove + k as u32, v));
        });
    }
    Shader::write(BLOCCO, |g| corpo(g, app))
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
    /// Il centro del pixel.
    pub qui: Punto<'a>,
    piani: [[F<'a>; 3]; 3],
    fondo: [F<'a>; 3],
    lontano: [F<'a>; 2],
    angoli: Buf<'a>,
    dove: [U<'a>; 3],
}
/// Un punto del triangolo: quanto c'è del secondo e del terzo vertice, e quanto vale 1/w.
#[derive(Clone, Copy)]
pub struct Punto<'a> {
    secondo: F<'a>,
    terzo: F<'a>,
    pub q: F<'a>,
}
impl<'a> Pixel<'a> {
    fn nuovo(g: &'a Writer, [mem, disegni, pronti, angoli, viva]: [Buf<'a>; 5], primo: U<'a>, valori: u32, posto: U<'a>, q: &Qui<'a>) -> Self {
        let r = |k: u32| pronti.at(posto + k);
        let (stato, dove) = (r(STATO), r(DOVE));
        let (passo, altro) = (4 + valori, (stato & SCAMBIO).ne(0));
        let (secondo, terzo) = (dove + passo, dove + 2 * passo);
        let mut p = Pixel {
            g,
            mem,
            viva,
            costanti: disegni.at(primo + (stato & 0xFFFF) * DISEGNO + COSTANTI),
            x: q.x,
            y: q.y,
            davanti: (stato & RETRO).eq(0),
            qui: Punto { secondo: g.k(0.0), terzo: g.k(0.0), q: g.k(0.0) },
            piani: [0, 1, 2].map(|i| [0, 1, 2].map(|k| f(r(PESI + i * 3 + k)))),
            fondo: [0, 1, 2].map(|k| f(r(Z + k))),
            lontano: [q.x.f() - f(r(DA)), q.y.f() - f(r(DA + 1))],
            angoli,
            dove: [dove, altro.sel(terzo, secondo), altro.sel(secondo, terzo)],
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
        let [a, b, c] = [0, 1, 2].map(|k| f(self.angolo(i, k)));
        (c - a).mad(p.terzo, (b - a).mad(p.secondo, a))
    }
}

/// I parametri di [`colori`] e [`mescola`]: blocchi per riga e il loro [`inverso`], numero del programma, tessere per riga, parole di
/// una tessera, dove comincia la profondità (`!0` = non c'è), dove comincia ogni immagine su cui si disegna, il colore fisso, il primo
/// disegno del tratto.
struct Lancio<'a>([U<'a>; 20]);
impl<'a> Lancio<'a> {
    fn griglia(&self) -> [U<'a>; 3] {
        [self.0[0], self.0[1], self.0[2]]
    }
    fn uscita(&self, k: usize, u: &Uscita, n: U<'a>) -> U<'a> {
        self.0[7 + k] + n * u.formato.parole()
    }
    fn fisso(&self) -> [F<'a>; 4] {
        [15, 16, 17, 18].map(|k| f(self.0[k]))
    }
}

/// Un filo per pixel: chiama il programma dell'app dove si vede un suo triangolo.
///
/// Memorie: 0 quella dell'app, 1 i disegni, 2 i triangoli pronti, 3 gli angoli, 4 chi si vede, 5 quella dell'app, dove si scrive.
pub fn colori(app: &dyn Fase, uscite: &[Uscita]) -> Shader {
    fn corpo<'a>(g: &'a Writer, app: &dyn Fase, uscite: &[Uscita]) {
        let l = Lancio(g.params());
        let memorie = [0, 1, 2, 3, 5].map(|k| g.buf(k));
        let (chi, mem, n) = (g.buf(4), memorie[4], g.gid());
        let v = chi.at(n);
        g.when((v >> 16).eq(l.0[3]), || {
            let p = Pixel::nuovo(g, memorie, l.0[19], app.valori(), (v & 0xFFFF) * TRI, &qui(n >> 6, n, l.griglia()));
            for (k, (c, u)) in app.colore(&p).colori.into_iter().zip(uscite).enumerate() {
                u.scrivi(g, mem, l.uscita(k, u, n), c);
            }
        });
    }
    Shader::write(BLOCCO, |g| corpo(g, app, uscite))
}

/// Come [`colori`], per chi ha bisogno dell'ordine: chi si mescola a ciò che c'è sotto, chi butta dei pixel, chi decide la profondità.
/// Ogni pixel passa in ordine i triangoli di un programma solo.
///
/// Memorie: le stesse, e al posto di chi si vede le maschere.
pub fn mescola(app: &dyn Fase, uscite: &[Uscita]) -> Shader {
    fn corpo<'a>(g: &'a Writer, app: &dyn Fase, uscite: &[Uscita]) {
        let l = Lancio(g.params());
        let memorie = [0, 1, 2, 3, 5].map(|k| g.buf(k));
        let (pronti, maschere, mem, n) = (memorie[2], g.buf(4), memorie[4], g.gid());
        let q = qui(g.block(), g.lid(), l.griglia());
        let t = q.tessera(l.0[4], l.0[5]);
        g.when(maschere.at(t).ne(0), || {
            let fondo = Fondo::leggi(g, mem, l.0[6], n);
            let posto = |k: usize| l.uscita(k, &uscite[k], n);
            let sotto: Vec<[Var<'a, f32>; 4]> = uscite.iter().enumerate().map(|(k, u)| if u.miscela.is_some() { u.leggi(g, mem, posto(k)).map(|v| g.var(v)) } else { [0.0; 4].map(|v: f32| g.var(v)) }).collect();
            let toccato = g.var(false);
            passa(g, pronti, maschere, t, &q, |dove, stato| {
                let z = fondo.triangolo(|k| pronti.at(dove + k), stato, &q);
                let pixel = || Pixel::nuovo(g, memorie, l.0[19], app.valori(), dove, &q);
                if app.presto() {
                    app.copre(&pixel());
                }
                if !app.tardi() {
                    fondo.prova(z, stato);
                }
                if app.presto() {
                    fondo.segna(z, stato);
                }
                let tinta = app.colore(&pixel());
                if let Some(c) = tinta.scarta {
                    g.next_if(c);
                }
                let z = tinta.fondo.unwrap_or(z);
                if app.tardi() {
                    fondo.prova(z, stato);
                }
                if !app.presto() {
                    fondo.segna(z, stato);
                }
                for ((c, u), s) in tinta.colori.into_iter().zip(uscite).zip(&sotto) {
                    u.sopra(g, c, s.map(|v| v.get()), l.fisso()).into_iter().zip(s).for_each(|(v, s)| s.set(v));
                }
                toccato.set(true);
            });
            g.when(toccato.get(), || {
                uscite.iter().zip(&sotto).enumerate().for_each(|(k, (u, s))| u.scrivi(g, mem, posto(k), s.map(|v| v.get())));
                if !app.presto() {
                    fondo.scrivi();
                }
            });
            if app.presto() {
                fondo.scrivi();
            }
        });
    }
    Shader::write(BLOCCO, |g| corpo(g, app, uscite))
}
