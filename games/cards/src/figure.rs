//! Figure napoletane come contorni vettoriali: poligoni e curve di Bézier cubiche
//! riempiti per scanline. Coordinate in unità `u` (origine al centro della figura, y verso il basso).
//! Il disegno sta dentro il riquadro della carta (CW x CH).
use crate::draw::{dark, suit_color, Pic, GOLD, RED, BLUE};

type P = (f32, f32);
type Seg = (P, P, P);

const PELLE: u32 = 0xFFE8B98A;
const PELLE_OMBRA: u32 = 0xFFC08A5C;
const SCURO: u32 = 0xFF2B2B2B;
const NERO: u32 = 0xFF111111;
const PIZZO: u32 = 0xFFF8F8F0;
const CRINE: u32 = 0xFF4A2E12;
const OCCHIO: u32 = 0xFF2B1A0A;
const CAVALLO: u32 = 0xFFB07A3B;
const CAVALLO_OMBRA: u32 = 0xFF7A4E22;
const CUOIO: u32 = 0xFF6B4A1E;
const MANTO_OMBRA: u32 = 0xFF0E1F5B;
const ORO: u32 = GOLD;

/// Lato di una curva: tratto cubico verso `b` (controlli sulla fine = retta).
fn l(b: P) -> Seg {
    (b, b, b)
}

/// Lato di una curva cubica con due punti di controllo.
fn c(c1: P, c2: P, b: P) -> Seg {
    (c1, c2, b)
}

pub struct Fig {
    cx: i32,
    cy: i32,
    u: f32,
}

impl Fig {
    fn at(&self, x: f32, y: f32) -> (i32, i32) {
        ((self.cx as f32 + x * self.u) as i32, (self.cy as f32 + y * self.u) as i32)
    }

    fn px(&self, v: f32) -> i32 {
        (v * self.u) as i32
    }

    /// Contorno chiuso con curve: parte da `start`, poi ogni segmento; la chiusura è implicita.
    fn bez(&self, pic: &mut Pic, start: P, segs: &[Seg], col: u32) {
        let mut buf = [(0i32, 0i32); 256];
        let mut n = 1;
        buf[0] = self.at(start.0, start.1);
        let mut a = start;
        for &(c1, c2, b) in segs {
            for i in 1..=6 {
                let t = i as f32 / 6.0;
                let m = 1.0 - t;
                let x = m * m * m * a.0 + 3.0 * m * m * t * c1.0 + 3.0 * m * t * t * c2.0 + t * t * t * b.0;
                let y = m * m * m * a.1 + 3.0 * m * m * t * c1.1 + 3.0 * m * t * t * c2.1 + t * t * t * b.1;
                if n < 256 {
                    buf[n] = self.at(x, y);
                    n += 1;
                }
            }
            a = b;
        }
        pic.path(&buf[..n], col);
    }

    /// Poligono (vertici in unità `u`).
    fn poly(&self, pic: &mut Pic, v: &[P], col: u32) {
        if v.len() < 3 {
            return;
        }
        let mut segs = [(v[0], v[0], v[0]); 32];
        let n = (v.len() - 1).min(32);
        for i in 0..n {
            segs[i] = l(v[i + 1]);
        }
        self.bez(pic, v[0], &segs[..n], col);
    }

    /// Cerchio in unità `u`.
    fn disco(&self, pic: &mut Pic, x: f32, y: f32, r: f32, col: u32) {
        let (px, py) = self.at(x, y);
        pic.circle(px, py, self.px(r).max(1), col);
    }

    /// Segmento spesso in unità `u`.
    fn asta(&self, pic: &mut Pic, a: P, b: P, t: f32, col: u32) {
        let (ax, ay) = self.at(a.0, a.1);
        let (bx, by) = self.at(b.0, b.1);
        pic.line(ax, ay, bx, by, self.px(t).max(1), col);
    }

    /// Volto con occhi, sopracciglia, naso e bocca; `r` è il raggio della testa in `u`.
    fn volto(&self, pic: &mut Pic, x: f32, y: f32, r: f32) {
        let (px, py) = self.at(x, y);
        pic.volto(px, py, self.px(r), OCCHIO, PELLE_OMBRA);
    }
}

/// Ombra e terreno sotto i piedi.
fn terreno(f: &Fig, pic: &mut Pic) {
    f.poly(pic, &[(-4.0, 6.0), (4.0, 6.0), (4.0, 6.4), (-4.0, 6.4)], CUOIO);
}

/// Elemento del proprio seme tenuto in mano (coppa, denaro, spada o bastone).
fn oggetto(f: &Fig, pic: &mut Pic, x: f32, y: f32, s: u8) {
    let (px, py) = f.at(x, y);
    // il denaro è già largo; coppa, spada e bastone vanno ingranditi
    // spada e bastone sono sottili: li porto a una dimensione maggiore
    let r = match s { 1 => 1.1, 0 => 1.9, _ => 2.6 };
    pic.suit(px, py, f.px(r).max(4), true, s);
}

/// Medaglione del seme in alto a destra, come nelle carte stampate.
fn medaglione(f: &Fig, pic: &mut Pic, s: u8) {
    let (x, y) = f.at(3.2, -5.2);
    pic.suit(x, y, f.px(0.55).max(3), true, s);
}

/// Fante: giubba con ricami, colletto di pizzo, calze, cappello con piuma, coppa alzata.
fn fante(f: &Fig, pic: &mut Pic, s: u8) {
    let veste = suit_color(true, s);
    let ombra = dark(veste);
    terreno(f, pic);
    // calze e scarpe
    f.poly(pic, &[(-1.8, 1.2), (-0.3, 1.2), (-0.6, 5.6), (-1.8, 5.6)], SCURO);
    f.poly(pic, &[(0.3, 1.2), (1.8, 1.2), (1.8, 5.6), (0.6, 5.6)], SCURO);
    f.poly(pic, &[(-2.1, 5.5), (-0.4, 5.5), (-0.4, 6.0), (-2.2, 6.0)], NERO);
    f.poly(pic, &[(0.4, 5.5), (2.0, 5.5), (2.2, 6.0), (0.4, 6.0)], NERO);
    // braccio sinistro lungo il fianco, destro alzato con la coppa
    f.poly(pic, &[(-2.2, -3.0), (-1.3, -3.3), (-2.6, 1.0), (-3.3, 0.7)], veste);
    f.poly(pic, &[(1.9, -3.3), (2.8, -3.1), (3.8, -6.8), (3.1, -7.0)], veste);
    // giubba: spalle arrotondate, vita stretta, orlo
    f.bez(
        pic,
        (-0.9, -4.1),
        &[
            c((-1.8, -4.1), (-2.4, -3.6), (-2.4, -2.6)),
            l((-2.2, 0.5)),
            l((-1.6, 1.6)),
            l((1.6, 1.6)),
            l((2.2, 0.5)),
            l((2.4, -2.6)),
            c((2.4, -3.6), (1.8, -4.1), (0.9, -4.1)),
        ],
        veste,
    );
    // metà in ombra sul lato destro
    f.poly(pic, &[(0.4, -3.9), (2.0, -3.8), (2.3, -2.6), (2.1, 0.5), (1.6, 1.5), (0.3, 1.5)], ombra);
    // cintura dorata con fibbia
    f.poly(pic, &[(-2.2, 0.9), (2.2, 0.9), (2.2, 1.3), (-2.2, 1.3)], ORO);
    f.disco(pic, 0.0, 1.1, 0.18, RED);
    // ricami: punti d'oro sul davanti
    for y in [-3.0, -2.0, -1.0] {
        for x in [-1.2, -0.6, 0.6, 1.2] {
            f.disco(pic, x, y, 0.09, ORO);
        }
    }
    // colletto di pizzo a festoni
    for x in [-0.9, -0.45, 0.0, 0.45, 0.9] {
        f.disco(pic, x, -4.1, 0.3, PIZZO);
    }
    // polsini di merletto e mani
    f.disco(pic, -2.95, 0.85, 0.42, PIZZO);
    f.disco(pic, -3.05, 1.25, 0.4, PELLE);
    f.disco(pic, 3.45, -6.9, 0.42, PIZZO);
    f.disco(pic, 3.6, -7.4, 0.42, PELLE);
    // elemento del seme in mano
    oggetto(f, pic, 3.6, -8.4, s);
    // capelli ricci, testa e volto
    f.disco(pic, -1.4, -6.1, 0.5, CRINE);
    f.disco(pic, 1.4, -6.1, 0.5, CRINE);
    f.disco(pic, 0.0, -6.2, 1.45, PELLE);
    f.volto(pic, 0.0, -6.2, 1.45);
    // berretto con piuma rossa
    f.bez(
        pic,
        (-1.7, -7.0),
        &[c((-1.6, -8.6), (1.6, -8.6), (1.7, -7.0)), l((1.9, -6.7)), l((-1.9, -6.7))],
        veste,
    );
    f.asta(pic, (1.0, -8.1), (2.5, -10.0), 0.3, RED);
    medaglione(f, pic, s);
}

/// Cavaliere: cavallo con criniera, sella, redini e cavaliere con piuma.
fn cavaliere(f: &Fig, pic: &mut Pic, s: u8) {
    let veste = suit_color(true, s);
    let ombra = dark(veste);
    terreno(f, pic);
    // coda
    f.poly(pic, &[(-3.8, -1.1), (-4.2, -0.7), (-5.5, 0.8), (-5.9, 2.4), (-5.4, 2.0), (-4.3, 0.4), (-3.9, -0.2)], CRINE);
    // zampe posteriori (ombra) e anteriori
    for x0 in [-2.9, -3.5] {
        f.poly(pic, &[(x0 - 0.3, 1.0), (x0 + 0.3, 1.0), (x0 + 0.22, 5.6), (x0 - 0.22, 5.6), (x0 - 0.2, 5.9), (x0 + 0.5, 5.9), (x0 + 0.3, 5.6)], CAVALLO_OMBRA);
    }
    for x0 in [0.9, 1.6] {
        f.poly(pic, &[(x0 - 0.3, 1.0), (x0 + 0.3, 1.0), (x0 + 0.22, 5.6), (x0 - 0.22, 5.6), (x0 - 0.2, 5.9), (x0 + 0.5, 5.9), (x0 + 0.3, 5.6)], CAVALLO);
    }
    // corpo con groppa e petto arrotondati
    f.bez(
        pic,
        (-0.5, -1.6),
        &[
            c((-1.8, -2.0), (-3.0, -1.8), (-3.8, -1.1)),
            c((-4.3, -0.4), (-4.0, 0.6), (-3.6, 1.0)),
            c((-2.6, 2.2), (0.4, 2.2), (1.2, 1.0)),
            c((1.8, 0.6), (1.6, -0.6), (1.4, -1.2)),
            l((0.6, -1.0)),
        ],
        CAVALLO,
    );
    // collo e testa
    f.poly(pic, &[(0.2, -1.6), (1.4, -1.3), (2.9, -4.6), (2.0, -5.1), (0.6, -3.8)], CAVALLO);
    f.poly(pic, &[(2.0, -5.1), (2.6, -5.4), (4.1, -4.2), (4.5, -3.4), (4.1, -3.0), (3.2, -3.4), (2.6, -3.6), (1.8, -3.9)], CAVALLO);
    f.poly(pic, &[(2.1, -5.4), (2.4, -6.0), (2.7, -5.4)], CAVALLO_OMBRA);
    f.disco(pic, 3.2, -4.4, 0.13, OCCHIO);
    // criniera lungo il collo
    f.asta(pic, (0.4, -2.8), (2.3, -5.2), 0.5, CRINE);
    // sella con gualdrappa a motivo rosso
    f.poly(pic, &[(-2.2, -1.9), (-0.2, -1.7), (-0.1, -0.6), (-2.3, -0.4)], ORO);
    for x in [-1.9, -1.2, -0.5] {
        f.disco(pic, x, -1.2, 0.1, RED);
    }
    // cavaliere: busto, gamba sulla sella, braccio con redini
    f.poly(pic, &[(-1.6, -4.4), (0.6, -4.5), (1.0, -2.2), (-1.2, -1.9)], veste);
    f.poly(pic, &[(0.2, -4.4), (0.6, -4.5), (1.0, -2.2), (0.4, -2.3)], ombra);
    f.poly(pic, &[(-1.2, -2.0), (0.6, -2.1), (0.9, -1.0), (-1.0, -0.9)], RED);
    f.poly(pic, &[(0.4, -4.2), (0.9, -4.4), (2.6, -3.8), (2.5, -3.2)], veste);
    f.poly(pic, &[(1.0, -4.4), (1.5, -4.6), (3.2, -5.4), (2.8, -5.8)], veste);
    f.disco(pic, 3.0, -5.6, 0.32, PELLE);
    oggetto(f, pic, 3.1, -7.2, s);
    // testa, capelli, berretto con piuma
    f.disco(pic, -0.3, -6.2, 1.25, PELLE);
    f.volto(pic, -0.3, -6.2, 1.25);
    f.bez(
        pic,
        (-1.5, -7.2),
        &[c((-1.4, -8.4), (1.2, -8.4), (1.5, -7.2)), l((1.6, -6.9)), l((-1.6, -6.9))],
        RED,
    );
    f.asta(pic, (0.2, -8.0), (-1.4, -9.8), 0.3, veste);
    medaglione(f, pic, s);
}

/// Re: mantello azzurro con pieghe, veste rossa con ermellino, scettro e corona.
fn re(f: &Fig, pic: &mut Pic, s: u8) {
    let veste = suit_color(true, s);
    terreno(f, pic);
    // mantello blu con pieghe morbide, a due lembi
    f.bez(
        pic,
        (-1.9, -2.8),
        &[c((-2.6, -1.0), (-3.2, 2.0), (-3.3, 5.6)), l((-1.6, 5.6)), c((-1.9, 3.0), (-1.7, 0.5), (-1.6, -2.8))],
        BLUE,
    );
    f.bez(
        pic,
        (1.9, -2.8),
        &[c((2.6, -1.0), (3.2, 2.0), (3.3, 5.6)), l((1.6, 5.6)), c((1.9, 3.0), (1.7, 0.5), (1.6, -2.8))],
        BLUE,
    );
    f.asta(pic, (-2.5, -1.0), (-2.9, 4.8), 0.14, MANTO_OMBRA);
    f.asta(pic, (2.5, -1.0), (2.9, 4.8), 0.14, MANTO_OMBRA);
    // veste (gonnella) con fianchi curvi e bordo d'oro
    f.bez(
        pic,
        (-1.1, -2.4),
        &[l((1.1, -2.4)), c((1.4, -0.5), (1.9, 2.5), (1.7, 5.6)), l((-1.7, 5.6)), c((-1.9, 2.5), (-1.4, -0.5), (-1.1, -2.4))],
        veste,
    );
    f.poly(pic, &[(-0.15, -2.4), (0.15, -2.4), (0.15, 5.6), (-0.15, 5.6)], ORO);
    for y in [-1.2, -0.2, 0.8, 1.8] {
        f.disco(pic, 0.0, y, 0.15, ORO);
        f.disco(pic, -0.5, y + 0.5, 0.08, ORO);
        f.disco(pic, 0.5, y + 0.5, 0.08, ORO);
    }
    // cintura dorata con fibbia
    f.poly(pic, &[(-1.3, 0.6), (1.3, 0.6), (1.3, 1.1), (-1.3, 1.1)], ORO);
    f.disco(pic, 0.0, 0.85, 0.2, RED);
    // scarpe bianche con punta
    f.poly(pic, &[(-1.0, 5.6), (-0.2, 5.6), (-0.2, 6.1), (-1.4, 6.1)], PIZZO);
    f.poly(pic, &[(0.2, 5.6), (1.0, 5.6), (1.4, 6.1), (0.2, 6.1)], PIZZO);
    // braccio sinistro lungo il corpo, mano
    f.bez(
        pic,
        (-1.6, -2.5),
        &[c((-2.6, -2.2), (-2.9, -0.5), (-2.8, 1.0)), l((-2.3, 1.1)), c((-2.4, -0.4), (-2.1, -1.4), (-1.2, -1.8))],
        veste,
    );
    f.disco(pic, -2.65, 1.45, 0.42, PELLE);
    // braccio destro alzato con l'elemento del seme in mano
    f.bez(
        pic,
        (1.5, -2.5),
        &[c((2.6, -2.2), (3.1, -1.2), (3.0, -0.2)), l((2.6, -0.1)), c((2.4, -1.0), (2.0, -1.5), (1.2, -1.8))],
        veste,
    );
    f.disco(pic, 2.85, -0.2, 0.42, PELLE);
    oggetto(f, pic, 3.4, -1.8, s);
    // collare di ermellino con code scure
    f.bez(
        pic,
        (-1.5, -2.6),
        &[c((-1.2, -3.6), (1.2, -3.6), (1.5, -2.6)), c((1.0, -2.0), (-1.0, -2.0), (-1.5, -2.6))],
        PIZZO,
    );
    for x in [-1.0, -0.5, 0.0, 0.5, 1.0] {
        f.disco(pic, x, -2.6, 0.08, SCURO);
    }
    // collo, testa, barba e baffi
    f.poly(pic, &[(-0.5, -3.0), (0.5, -3.0), (0.5, -2.2), (-0.5, -2.2)], PELLE_OMBRA);
    f.disco(pic, 0.0, -4.5, 1.2, PELLE);
    f.bez(
        pic,
        (-1.2, -4.6),
        &[l((1.2, -4.6)), c((1.2, -3.4), (0.6, -2.6), (0.0, -2.5)), c((-0.6, -2.6), (-1.2, -3.4), (-1.2, -4.6))],
        CRINE,
    );
    f.asta(pic, (-0.5, -3.2), (0.5, -3.2), 0.18, CRINE);
    f.volto(pic, 0.0, -4.6, 1.2);
    // corona d'oro a cinque punte con gemma
    f.poly(pic, &[(-1.2, -5.6), (-1.4, -7.6), (-0.6, -6.6), (0.0, -8.0), (0.6, -6.6), (1.4, -7.6), (1.2, -5.6)], ORO);
    f.disco(pic, 0.0, -6.4, 0.2, RED);
    medaglione(f, pic, s);
}

/// Disegna la figura `r` (8 fante, 9 cavallo, 10 re) centrata in (cx, cy), dentro una carta.
pub fn draw(pic: &mut Pic, cx: i32, cy: i32, r: u8, s: u8) {
    let f = Fig { cx, cy, u: 9.0 };
    match r {
        8 => fante(&f, pic, s),
        9 => cavaliere(&f, pic, s),
        _ => re(&f, pic, s),
    }
}
