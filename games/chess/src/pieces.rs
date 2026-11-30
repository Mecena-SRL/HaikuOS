//! Pezzi disegnati a vettori: forme originali di HaikuOS (piene e tondeggianti, come le icone).
//! Ogni pezzo è una pila di parti su un riquadro 100×100 (y in basso, base a y = 90):
//! ogni parte viene riempita col colore del corpo e poi contornata, dalla più lontana alla più vicina.

use crate::raster::{Path, Surface};
use crate::types::*;

/// Colori di un pezzo: corpo, contorno, dettagli (fessura dell'alfiere, occhio del cavallo).
#[derive(Clone, Copy, Debug)]
pub struct Ink {
    pub body: u32,
    pub line: u32,
    pub detail: u32,
}

type Part = fn(&mut Path);

fn base(p: &mut Path) {
    p.round_rect(19.0, 80.0, 62.0, 11.0, 4.5, false);
}

fn pawn_body(p: &mut Path) {
    p.move_to(29.0, 81.0);
    p.cubic_to(31.0, 68.0, 41.0, 63.0, 42.0, 54.0);
    p.line_to(58.0, 54.0);
    p.cubic_to(59.0, 63.0, 69.0, 68.0, 71.0, 81.0);
    p.close_auto();
}
fn pawn_collar(p: &mut Path) {
    p.round_rect(35.0, 48.0, 30.0, 8.0, 4.0, false);
}
fn pawn_head(p: &mut Path) {
    p.circle(50.0, 34.0, 13.5, false);
}

fn rook_foot(p: &mut Path) {
    p.round_rect(24.0, 71.0, 52.0, 10.0, 3.0, false);
}
fn rook_body(p: &mut Path) {
    p.polygon(&[(30.0, 72.0), (33.0, 40.0), (67.0, 40.0), (70.0, 72.0)], false);
}
fn rook_top(p: &mut Path) {
    p.move_to(25.0, 41.0);
    p.line_to(25.0, 16.0);
    p.line_to(36.0, 16.0);
    p.line_to(36.0, 24.0);
    p.line_to(44.5, 24.0);
    p.line_to(44.5, 16.0);
    p.line_to(55.5, 16.0);
    p.line_to(55.5, 24.0);
    p.line_to(64.0, 24.0);
    p.line_to(64.0, 16.0);
    p.line_to(75.0, 16.0);
    p.line_to(75.0, 41.0);
    p.close_auto();
}
fn rook_band(p: &mut Path) {
    p.round_rect(27.0, 36.0, 46.0, 7.0, 2.5, false);
}

fn skirt(p: &mut Path) {
    p.move_to(28.0, 81.0);
    p.cubic_to(32.0, 71.0, 37.0, 63.0, 38.0, 56.0);
    p.line_to(62.0, 56.0);
    p.cubic_to(63.0, 63.0, 68.0, 71.0, 72.0, 81.0);
    p.close_auto();
}

fn bishop_foot(p: &mut Path) {
    p.move_to(30.0, 81.0);
    p.cubic_to(34.0, 73.0, 40.0, 71.0, 41.0, 66.0);
    p.line_to(59.0, 66.0);
    p.cubic_to(60.0, 71.0, 66.0, 73.0, 70.0, 81.0);
    p.close_auto();
}
fn bishop_collar(p: &mut Path) {
    p.round_rect(33.0, 60.0, 34.0, 8.0, 4.0, false);
}
fn bishop_mitre(p: &mut Path) {
    p.move_to(50.0, 15.0);
    p.cubic_to(64.0, 25.0, 70.0, 37.0, 67.0, 48.0);
    p.cubic_to(65.0, 56.0, 58.0, 61.0, 50.0, 61.0);
    p.cubic_to(42.0, 61.0, 35.0, 56.0, 33.0, 48.0);
    p.cubic_to(30.0, 37.0, 36.0, 25.0, 50.0, 15.0);
    p.close_auto();
}
fn bishop_ball(p: &mut Path) {
    p.circle(50.0, 12.0, 5.5, false);
}

fn knight_body(p: &mut Path) {
    p.move_to(27.0, 81.0);
    p.cubic_to(27.0, 69.0, 35.0, 61.0, 45.0, 55.0);
    p.cubic_to(39.0, 54.0, 29.0, 59.0, 23.0, 58.0);
    p.cubic_to(15.0, 57.0, 12.0, 49.0, 17.0, 44.0);
    p.line_to(35.0, 25.0);
    p.cubic_to(39.0, 20.0, 44.0, 17.0, 48.0, 16.0);
    p.line_to(50.0, 7.0);
    p.cubic_to(53.0, 9.0, 56.0, 12.0, 58.0, 16.0);
    p.cubic_to(73.0, 20.0, 81.0, 37.0, 79.0, 56.0);
    p.cubic_to(78.0, 66.0, 75.0, 74.0, 75.0, 81.0);
    p.close_auto();
}

fn queen_collar(p: &mut Path) {
    p.round_rect(31.0, 50.0, 38.0, 8.0, 4.0, false);
}
fn queen_crown(p: &mut Path) {
    p.polygon(
        &[(33.0, 52.0), (22.0, 23.0), (33.0, 37.0), (36.0, 17.0), (44.0, 34.0), (50.0, 12.0), (56.0, 34.0), (64.0, 17.0), (67.0, 37.0), (78.0, 23.0), (67.0, 52.0)],
        false,
    );
}
fn queen_balls(p: &mut Path) {
    for (x, y) in [(22.0, 21.0), (36.0, 15.0), (50.0, 10.0), (64.0, 15.0), (78.0, 21.0)] {
        p.circle(x, y, 4.6, false);
    }
}

fn king_collar(p: &mut Path) {
    p.round_rect(30.0, 50.0, 40.0, 8.0, 4.0, false);
}
fn king_crown(p: &mut Path) {
    p.move_to(33.0, 52.0);
    p.cubic_to(22.0, 44.0, 23.0, 27.0, 38.0, 27.0);
    p.cubic_to(45.0, 27.0, 50.0, 32.0, 50.0, 38.0);
    p.cubic_to(50.0, 32.0, 55.0, 27.0, 62.0, 27.0);
    p.cubic_to(77.0, 27.0, 78.0, 44.0, 67.0, 52.0);
    p.close_auto();
}
fn king_cross(p: &mut Path) {
    p.polygon(
        &[(46.5, 5.0), (53.5, 5.0), (53.5, 11.0), (60.0, 11.0), (60.0, 18.0), (53.5, 18.0), (53.5, 31.0), (46.5, 31.0), (46.5, 18.0), (40.0, 18.0), (40.0, 11.0), (46.5, 11.0)],
        false,
    );
}

/// Parti di ogni pezzo, dal fondo al davanti.
fn parts(k: Kind) -> &'static [Part] {
    match k {
        PAWN => &[base, pawn_body, pawn_collar, pawn_head],
        KNIGHT => &[base, knight_body],
        BISHOP => &[base, bishop_foot, bishop_mitre, bishop_collar, bishop_ball],
        ROOK => &[base, rook_foot, rook_body, rook_top, rook_band],
        QUEEN => &[base, skirt, queen_crown, queen_balls, queen_collar],
        _ => &[base, skirt, king_cross, king_crown, king_collar],
    }
}

/// Dettagli disegnati col colore `detail` sopra il pezzo.
fn details(k: Kind, p: &mut Path) {
    match k {
        BISHOP => p.segment(53.0, 29.0, 60.0, 41.0, 4.0),
        KNIGHT => {
            p.circle(41.0, 31.0, 3.3, false);
            p.circle(22.0, 49.0, 2.0, false);
            // Criniera: tre tratti lungo il collo.
            p.segment(61.0, 22.0, 68.0, 30.0, 2.6);
            p.segment(67.0, 34.0, 72.0, 43.0, 2.6);
            p.segment(71.0, 48.0, 73.0, 58.0, 2.6);
        }
        QUEEN => p.circle(50.0, 43.0, 3.0, false),
        KING => p.circle(50.0, 41.0, 3.0, false),
        _ => {}
    }
}

/// Disegna il pezzo `k` di lato `size` pixel con l'angolo in alto a sinistra in (x, y).
pub fn draw_piece<S: Surface + ?Sized>(s: &mut S, k: Kind, ink: Ink, x: f32, y: f32, size: f32, alpha: u8) {
    let sc = size / 100.0;
    let line_w = (size * 0.045).max(1.2);
    let mut stroke = Path::new();
    for part in parts(k) {
        let mut p = Path::with_transform(sc, x, y);
        part(&mut p);
        p.close();
        p.fill(s, ink.body, alpha);
        stroke.clear();
        p.stroke_into(&mut stroke, line_w);
        stroke.fill(s, ink.line, alpha);
    }
    let mut d = Path::with_transform(sc, x, y);
    details(k, &mut d);
    if !d.is_empty() {
        d.fill(s, ink.detail, alpha);
    }
}

/// Colori standard: bianco = superficie T1 con contorno T0; nero = T0 con contorno ardesia.
pub fn ink(c: Color) -> Ink {
    use crate::theme::*;
    if c == WHITE {
        Ink { body: PIECE_LIGHT, line: PIECE_LINE, detail: PIECE_LINE }
    } else {
        Ink { body: PIECE_DARK, line: PIECE_DARK_LINE, detail: PIECE_DARK_DETAIL }
    }
}
