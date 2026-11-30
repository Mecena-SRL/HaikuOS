//! Carte napoletane disegnate a vettori sul `Canvas` di `haiku-gui`: semi (denari, coppe, spade,
//! bastoni), figure (fante, cavallo, re) e dorso. Solo poligoni, dischi e rettangoli: nessuna
//! immagine. Colori solo da token (bibbia grafica §3.1): A(1) oro, A(11) rosso, A(4) blu, A(13) legno.

use crate::card::{Card, Suit};
use crate::layout::R;
use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;
use haiku_gui::vfont;

pub const ORO: Tok = Tok::A(1);
pub const ROSSO: Tok = Tok::A(11);
pub const BLU: Tok = Tok::A(4);
pub const VERDE: Tok = Tok::A(8);
pub const LEGNO: Tok = Tok::A(13);
pub const PANNO: Tok = Tok::A(12);

pub fn rect(r: R) -> Rect {
    Rect::new(r.x, r.y, r.w, r.h)
}

/// Seno in millesimi per angoli multipli di 15° (0..=90).
const SIN15: [i32; 7] = [0, 259, 500, 707, 866, 966, 1000];

/// (seno, coseno) ×1000 per l'angolo `k`×15°.
fn sc(k: i32) -> (i32, i32) {
    let k = k.rem_euclid(24);
    let s = |k: i32| -> i32 {
        let k = k.rem_euclid(24);
        match k {
            0..=6 => SIN15[k as usize],
            7..=12 => SIN15[(12 - k) as usize],
            13..=18 => -SIN15[(k - 12) as usize],
            _ => -SIN15[(24 - k) as usize],
        }
    };
    (s(k), s(k + 6))
}

/// Disco pieno di raggio `r` (poligono a 24 lati).
pub fn disc<C: Canvas>(c: &mut C, cx: i32, cy: i32, r: i32, t: Tok) {
    if r <= 1 {
        c.fill(Rect::new(cx - r, cy - r, 2 * r.max(1), 2 * r.max(1)), t);
        return;
    }
    let mut pts = [(0, 0); 24];
    for (k, p) in pts.iter_mut().enumerate() {
        let (s, co) = sc(k as i32);
        *p = (cx + co * r / 1000, cy + s * r / 1000);
    }
    c.poly(&pts, t);
}

/// Poligono in coordinate relative (millesimi di `s`) attorno a `(cx, cy)`.
fn shape<C: Canvas>(c: &mut C, cx: i32, cy: i32, s: i32, rel: &[(i32, i32)], t: Tok) {
    let mut pts = [(0, 0); 16];
    let n = rel.len().min(16);
    for i in 0..n {
        pts[i] = (cx + rel[i].0 * s / 1000, cy + rel[i].1 * s / 1000);
    }
    c.poly(&pts[..n], t);
}

fn suit_tok(s: Suit) -> Tok {
    match s {
        Suit::Denari => ORO,
        Suit::Coppe => ROSSO,
        Suit::Spade => BLU,
        Suit::Bastoni => LEGNO,
    }
}

/// Simbolo del seme centrato in `(cx, cy)`, alto circa `s` px.
pub fn pip<C: Canvas>(c: &mut C, suit: Suit, cx: i32, cy: i32, s: i32) {
    let s = s.max(4);
    match suit {
        Suit::Denari => {
            // Moneta: bordo rosso, campo d'oro, rosetta al centro.
            disc(c, cx, cy, s / 2, ROSSO);
            disc(c, cx, cy, s * 45 / 100, ORO);
            disc(c, cx, cy, s * 26 / 100, ROSSO);
            disc(c, cx, cy, s * 20 / 100, ORO);
            for k in 0..8 {
                let (sn, co) = sc(k * 3);
                disc(c, cx + co * s * 34 / 100_000, cy + sn * s * 34 / 100_000, (s / 22).max(1), ROSSO);
            }
            disc(c, cx, cy, (s / 14).max(1), ROSSO);
        }
        Suit::Coppe => {
            // Coppa: calice rosso con bordo d'oro, fusto e piede.
            shape(c, cx, cy, s, &[(-430, -330), (430, -330), (380, -120), (250, 40), (90, 110), (-90, 110), (-250, 40), (-380, -120)], ROSSO);
            shape(c, cx, cy, s, &[(-450, -420), (450, -420), (430, -320), (-430, -320)], ORO);
            shape(c, cx, cy, s, &[(-70, 100), (70, 100), (70, 330), (-70, 330)], ORO);
            shape(c, cx, cy, s, &[(-130, 300), (130, 300), (300, 470), (-300, 470)], ROSSO);
            disc(c, cx, cy + s * 22 / 100, (s / 12).max(1), ROSSO);
        }
        Suit::Spade => {
            // Spada: lama blu, elsa d'oro, impugnatura di legno.
            shape(c, cx, cy, s, &[(0, -500), (95, -380), (95, 170), (-95, 170), (-95, -380)], BLU);
            shape(c, cx, cy, s, &[(-10, -440), (10, -440), (10, 150), (-10, 150)], Tok::T1);
            shape(c, cx, cy, s, &[(-270, 160), (270, 160), (300, 240), (-300, 240)], ORO);
            shape(c, cx, cy, s, &[(-50, 240), (50, 240), (50, 420), (-50, 420)], LEGNO);
            disc(c, cx, cy + s * 45 / 100, (s / 14).max(1), ORO);
        }
        Suit::Bastoni => {
            // Bastone nodoso, un po' inclinato, con due foglie verdi.
            shape(c, cx, cy, s, &[(40, -500), (230, -470), (80, 480), (-80, 470)], LEGNO);
            for (x, y) in [(150, -320), (-10, -90), (110, 120), (-50, 300)] {
                disc(c, cx + x * s / 1000, cy + y * s / 1000, (s / 10).max(1), LEGNO);
            }
            shape(c, cx, cy, s, &[(160, -250), (330, -330), (290, -190)], VERDE);
            shape(c, cx, cy, s, &[(-20, 40), (-220, -30), (-170, 100)], VERDE);
        }
    }
}

/// Posizioni dei semi per le carte 1..=7 (millesimi dell'area interna).
fn pips(rank: u8) -> &'static [(i32, i32)] {
    match rank {
        1 => &[(500, 500)],
        2 => &[(500, 220), (500, 780)],
        3 => &[(500, 180), (500, 500), (500, 820)],
        4 => &[(290, 230), (710, 230), (290, 770), (710, 770)],
        5 => &[(290, 200), (710, 200), (500, 500), (290, 800), (710, 800)],
        6 => &[(290, 180), (710, 180), (290, 500), (710, 500), (290, 820), (710, 820)],
        _ => &[(290, 160), (710, 160), (500, 330), (290, 500), (710, 500), (290, 840), (710, 840)],
    }
}

/// Figura (fante, cavallo, re) nell'area `r`.
fn figure<C: Canvas>(c: &mut C, card: Card, r: R) {
    let st = suit_tok(card.suit());
    let (cx, _) = r.center();
    // Unità: millesimi di `s`, scelto perché la figura stia nel campo sia in altezza sia in larghezza.
    let s = r.h.min(r.w * 14 / 10);
    let top = r.y + (r.h - s) / 2;
    let px = |v: i32| v * s / 1000;
    let head = |c: &mut C, x: i32, y: i32, rr: i32| {
        disc(c, x, y, rr, Tok::T0);
        disc(c, x, y, rr * 82 / 100, Tok::T1);
    };
    match card.rank() {
        9 => {
            // Cavallo visto di lato (testa a destra) con il cavaliere.
            let (hx, hy) = (cx, top + px(640));
            shape(c, hx, hy, s, &[(-330, -60), (-200, -130), (150, -130), (260, -60), (250, 60), (120, 110), (-220, 110), (-330, 50)], LEGNO);
            shape(c, hx, hy, s, &[(120, -120), (230, -380), (310, -410), (420, -330), (400, -270), (300, -280), (260, -60)], LEGNO);
            shape(c, hx, hy, s, &[(-320, -40), (-430, 160), (-370, 170), (-300, 40)], Tok::T0);
            for x in [-260, -170, 120, 200] {
                c.fill(Rect::new(hx + px(x), hy + px(90), px(55).max(1), px(260)), LEGNO);
            }
            disc(c, hx + px(330), hy - px(330), px(22).max(1), Tok::T0);
            // Cavaliere.
            shape(c, hx, hy, s, &[(-150, -120), (90, -120), (60, -420), (-120, -420)], st);
            c.fill(Rect::new(hx - px(60), hy - px(120), px(60).max(1), px(200)), st);
            head(c, hx - px(30), hy - px(500), px(90));
        }
        _ => {
            // Fante e re: veste del colore del seme con banda chiara, cintura d'oro, testa.
            let y0 = top + px(520);
            shape(c, cx, y0, s, &[(-170, -250), (170, -250), (320, 420), (-320, 420)], st);
            shape(c, cx, y0, s, &[(-40, -250), (40, -250), (70, 420), (-70, 420)], Tok::T1);
            c.fill(Rect::new(cx - px(230), y0 + px(20), px(460), px(45).max(1)), ORO);
            head(c, cx, top + px(170), px(110));
            if card.rank() == 10 {
                shape(c, cx, top + px(55), s, &[(-130, 40), (-130, -70), (-65, -5), (0, -90), (65, -5), (130, -70), (130, 40)], ORO);
            } else {
                shape(c, cx, top + px(70), s, &[(-150, 30), (150, 30), (70, -70), (-70, -70)], st);
            }
        }
    }
    // Il seme in mano alla figura.
    pip(c, card.suit(), cx + px(270), top + px(430), px(250));
}

/// Fronte di una carta.
pub fn face<C: Canvas>(c: &mut C, card: Card, r: R) {
    let rad = (r.w / 10).max(1);
    c.rect_rounded(rect(r), rad, Tok::T0);
    let b = (r.w / 40).max(1);
    let inner = R::new(r.x + b, r.y + b, r.w - 2 * b, r.h - 2 * b);
    c.rect_rounded(rect(inner), rad - b / 2, Tok::T1);
    let st = suit_tok(card.suit());
    // Indice nell'angolo: grado e seme piccolo.
    let fs = (r.h / 7).max(6);
    let tx = inner.x + r.w / 14;
    c.vtext(tx, inner.y + r.h / 40, fs, card.rank_short(), if card.suit() == Suit::Denari { Tok::T0 } else { st });
    if r.h >= 40 {
        pip(c, card.suit(), tx + fs / 3, inner.y + fs + fs * 2 / 3, fs * 3 / 4);
    }
    // Campo centrale.
    let field = R::new(inner.x + r.w * 22 / 100, inner.y + r.h * 9 / 100, inner.w - r.w * 30 / 100, inner.h - r.h * 16 / 100);
    if card.rank() >= 8 {
        c.rect_rounded(rect(field), rad / 2, Tok::T3);
        figure(c, card, field);
        return;
    }
    let k = card.rank();
    // Spade e bastoni sono stretti: si disegnano più alti.
    let slim = matches!(card.suit(), Suit::Spade | Suit::Bastoni);
    let size = match k {
        1 => field.w * 85 / 100,
        2 | 3 => field.h * if slim { 30 } else { 24 } / 100,
        _ if slim => field.h * 26 / 100,
        _ => (field.w * 42 / 100).min(field.h * 20 / 100),
    };
    for &(x, y) in pips(k) {
        pip(c, card.suit(), field.x + field.w * x / 1000, field.y + field.h * y / 1000, size);
    }
}

/// Dorso della carta.
pub fn back<C: Canvas>(c: &mut C, r: R) {
    let rad = (r.w / 10).max(1);
    c.rect_rounded(rect(r), rad, Tok::T0);
    let b = (r.w / 14).max(1);
    let inner = R::new(r.x + b, r.y + b, r.w - 2 * b, r.h - 2 * b);
    c.rect_rounded(rect(inner), (rad - b / 2).max(1), Tok::T2);
    let (cx, cy) = inner.center();
    let s = inner.w.min(inner.h);
    if s >= 10 {
        // Rombo centrale e quattro rombi negli angoli.
        shape(c, cx, cy, s, &[(0, -420), (300, 0), (0, 420), (-300, 0)], Tok::T3);
        shape(c, cx, cy, s, &[(0, -260), (180, 0), (0, 260), (-180, 0)], Tok::T2);
        disc(c, cx, cy, s / 10, Tok::T3);
        for (dx, dy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
            let (x, y) = (cx + dx * inner.w * 33 / 100, cy + dy * inner.h * 36 / 100);
            shape(c, x, y, s, &[(0, -90), (70, 0), (0, 90), (-70, 0)], Tok::T3);
        }
    }
}

/// Contorno di selezione attorno a `r`.
pub fn outline<C: Canvas>(c: &mut C, r: R, w: i32, t: Tok) {
    let rad = (r.w / 10).max(1) + w;
    c.rect_rounded(Rect::new(r.x - w, r.y - w, r.w + 2 * w, r.h + 2 * w), rad, t);
}

/// Testo centrato orizzontalmente in `x`.
pub fn text_c<C: Canvas>(c: &mut C, x: i32, y: i32, size: i32, s: &str, t: Tok) {
    let w = vfont::advance(size, s);
    c.vtext(x - w / 2, y, size, s, t);
}

pub fn text_w(size: i32, s: &str) -> i32 {
    vfont::advance(size, s)
}
