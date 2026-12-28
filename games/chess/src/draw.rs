//! Disegno dell'applicazione su una `Surface` a 32 bit: scacchiera, pezzi, evidenze, animazioni,
//! pannello (giocatori, orologi, mosse in SAN, stato, pulsanti) e finestre di scelta.
//! Testo: font vettoriale di sistema di `haiku-gui` (`vfont`, Inter), con i token della palette.

use crate::app::{App, Player, Rect, BUTTONS, MODES};
use crate::clock::Clock;
use crate::pieces::{draw_piece, ink};
use crate::raster::{mix, sqrt, Path, Surface};
use crate::search;
use crate::text::Text;
use crate::theme::*;
use crate::types::*;
use core::fmt::Write;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;

/// Ponte verso `haiku_gui::render::Canvas`, per usare il font vettoriale di sistema.
/// Il secondo campo è il colore del testo: il `Tok` chiesto dal font si ignora.
struct TextCanvas<'a, S: Surface + ?Sized>(&'a mut S, u32);

impl<S: Surface + ?Sized> Canvas for TextCanvas<'_, S> {
    fn fill(&mut self, r: haiku_gui::layout::Rect, t: Tok) {
        self.0.fill_rect(r.x, r.y, r.w, r.h, t.rgb());
    }
    fn text(&mut self, _x: i32, _y: i32, _s: &str, _t: Tok) {}
    fn blend(&mut self, x: i32, y: i32, a: u8, _t: Tok) {
        if x >= 0 && y >= 0 && x < self.0.width() && y < self.0.height() && a > 0 {
            self.0.blend(x, y, self.1, a);
        }
    }
    fn smooth(&self) -> bool {
        true
    }
}

/// Scrive `s` con la riga alta a `y`; ritorna la larghezza.
pub fn text<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, size: i32, txt: &str, rgb: u32) -> i32 {
    TextCanvas(s, rgb).vtext(x, y, size, txt, Tok::T0)
}

pub fn text_w(size: i32, txt: &str) -> i32 {
    haiku_gui::vfont::advance(size, txt)
}

/// Testo centrato verticalmente in `r`, allineato a sinistra (o al centro se `center`).
fn text_in<S: Surface + ?Sized>(s: &mut S, r: Rect, size: i32, txt: &str, rgb: u32, center: bool) {
    // Riduce il corpo finché il testo non entra nella larghezza.
    let mut size = size;
    while size > 8 && text_w(size, txt) > r.w {
        size -= 1;
    }
    let w = text_w(size, txt);
    let x = if center { r.x + (r.w - w) / 2 } else { r.x };
    let y = r.y + (r.h - size) / 2 - size / 12;
    text(s, x, y, size, txt, rgb);
}

fn round_rect<S: Surface + ?Sized>(s: &mut S, r: Rect, radius: f32, rgb: u32, a: u8) {
    let mut p = Path::new();
    p.round_rect(r.x as f32, r.y as f32, r.w as f32, r.h as f32, radius, false);
    p.fill(s, rgb, a);
}

fn round_frame<S: Surface + ?Sized>(s: &mut S, r: Rect, radius: f32, w: f32, rgb: u32) {
    let mut p = Path::new();
    p.round_rect(r.x as f32, r.y as f32, r.w as f32, r.h as f32, radius, false);
    p.round_rect(r.x as f32 + w, r.y as f32 + w, r.w as f32 - 2.0 * w, r.h as f32 - 2.0 * w, (radius - w).max(0.0), true);
    p.fill(s, rgb, 255);
}

fn circle<S: Surface + ?Sized>(s: &mut S, cx: f32, cy: f32, r: f32, rgb: u32, a: u8) {
    let mut p = Path::new();
    p.circle(cx, cy, r, false);
    p.fill(s, rgb, a);
}

/// Disegna tutto lo schermo.
pub fn draw<S: Surface + ?Sized>(s: &mut S, app: &App) {
    s.fill_rect(0, 0, s.width(), s.height(), app.tinte.fondo);
    draw_board(s, app);
    draw_panel(s, app);
    if app.promo.is_some() {
        draw_promotion(s, app);
    } else if app.anim.is_none() {
        if let Some(o) = app.game.outcome() {
            draw_result(s, app, o);
        }
    }
}

fn sq_light(s: Square) -> bool {
    (file_of(s) + rank_of(s)) % 2 == 1
}

fn draw_board<S: Surface + ?Sized>(s: &mut S, app: &App) {
    let l = &app.layout;
    let q = l.sq;
    let qf = q as f32;
    round_rect(s, l.frame, (l.frame.x - l.board.x).abs() as f32 + qf * 0.12, FRAME, 255);
    for sqr in 0..64u8 {
        let (x, y) = app.square_xy(sqr);
        s.fill_rect(x, y, q, q, if sq_light(sqr) { SQ_LIGHT } else { SQ_DARK });
    }
    // Ultima mossa e selezione.
    if let Some(m) = app.game.last_move() {
        for t in [m.from(), m.to()] {
            let (x, y) = app.square_xy(t);
            overlay(s, x, y, q, LAST_MOVE);
        }
    }
    if let Some(sel) = app.sel {
        let (x, y) = app.square_xy(sel);
        overlay(s, x, y, q, SELECTED);
    }
    // Scacco: alone attorno al re.
    let pos = &app.game.pos;
    if pos.in_check() && app.anim.is_none() {
        let (x, y) = app.square_xy(pos.king(pos.side));
        let (cx, cy) = (x as f32 + qf / 2.0, y as f32 + qf / 2.0);
        for i in 0..6 {
            circle(s, cx, cy, qf * (0.50 - i as f32 * 0.06), CHECK, 60);
        }
    }
    draw_coords(s, app);
    // Destinazioni legali del pezzo selezionato.
    if let Some(sel) = app.sel {
        for m in app.game.legal_moves().iter().filter(|m| m.from() == sel) {
            let (x, y) = app.square_xy(m.to());
            let (cx, cy) = (x as f32 + qf / 2.0, y as f32 + qf / 2.0);
            let mut p = Path::new();
            if pos.board[m.to() as usize] != NONE {
                p.circle(cx, cy, qf * 0.49, false);
                p.circle(cx, cy, qf * 0.40, true);
            } else {
                p.circle(cx, cy, qf * 0.15, false);
            }
            p.fill(s, LEGAL.0, LEGAL.1);
        }
    }
    // Pezzi (quelli in animazione dopo).
    let anim = app.anim_progress();
    for sqr in 0..64u8 {
        let pc = pos.board[sqr as usize];
        if pc == NONE {
            continue;
        }
        if let Some((a, _)) = anim {
            if a.mv.to() == sqr || app.anim_rook.is_some_and(|r| r.1 == sqr) {
                continue;
            }
        }
        let (x, y) = app.square_xy(sqr);
        piece_at(s, app, pc, x as f32, y as f32, 255);
    }
    if let Some((a, t)) = anim {
        let tf = t as f32 / 1000.0;
        // Il pezzo preso svanisce sotto quello che arriva.
        if a.captured != NONE {
            let cs = if a.mv.flags() == EN_PASSANT {
                if color_of(a.piece) == WHITE {
                    a.mv.to() - 8
                } else {
                    a.mv.to() + 8
                }
            } else {
                a.mv.to()
            };
            let (x, y) = app.square_xy(cs);
            piece_at(s, app, a.captured, x as f32, y as f32, ((1.0 - tf) * 255.0) as u8);
        }
        if let Some((rf, rt)) = app.anim_rook {
            slide(s, app, piece(color_of(a.piece), ROOK), rf, rt, tf);
        }
        let shown = pos.board[a.mv.to() as usize];
        // Promozione: il pedone scivola e diventa il nuovo pezzo all'arrivo.
        let pc = if tf < 0.999 { a.piece } else { shown };
        slide(s, app, pc, a.mv.from(), a.mv.to(), tf);
    }
    if let Some(h) = app.hint {
        if !h.best.is_null() && app.anim.is_none() {
            arrow(s, app, h.best.from(), h.best.to());
        }
    }
    if app.keyboard {
        let (x, y) = app.square_xy(app.cursor);
        let w = (qf * 0.06).max(2.0);
        round_frame(s, Rect::new(x, y, q, q), qf * 0.08, w, CURSOR.0);
    }
}

fn overlay<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, q: i32, c: (u32, u8)) {
    for yy in y.max(0)..(y + q).min(s.height()) {
        for xx in x.max(0)..(x + q).min(s.width()) {
            s.blend(xx, yy, c.0, c.1);
        }
    }
}

fn piece_at<S: Surface + ?Sized>(s: &mut S, app: &App, pc: Piece, x: f32, y: f32, a: u8) {
    let q = app.layout.sq as f32;
    draw_piece(s, kind_of(pc), ink(color_of(pc)), x + q * 0.05, y + q * 0.04, q * 0.9, a);
}

fn slide<S: Surface + ?Sized>(s: &mut S, app: &App, pc: Piece, from: Square, to: Square, t: f32) {
    let (x0, y0) = app.square_xy(from);
    let (x1, y1) = app.square_xy(to);
    let x = x0 as f32 + (x1 - x0) as f32 * t;
    let y = y0 as f32 + (y1 - y0) as f32 * t;
    piece_at(s, app, pc, x, y, 255);
}

fn draw_coords<S: Surface + ?Sized>(s: &mut S, app: &App) {
    let q = app.layout.sq;
    let size = (q / 5).clamp(8, 28);
    let pad = (q / 18).max(1);
    let mut buf = [0u8; 4];
    for i in 0..8u8 {
        // Colonne sulla traversa in basso, traverse sulla colonna di sinistra.
        let (f, r) = if app.flipped { (i, 7) } else { (i, 0) };
        let sqf = sq(f, r);
        let (x, y) = app.square_xy(sqf);
        let ch = (b'a' + f) as char;
        let tok = if sq_light(sqf) { T2 } else { T1 };
        let w = text_w(size, ch.encode_utf8(&mut buf));
        text(s, x + q - w - pad, y + q - size - pad / 2, size, ch.encode_utf8(&mut buf), tok);
        let (f2, r2) = if app.flipped { (7, i) } else { (0, i) };
        let sqr = sq(f2, r2);
        let (x, y) = app.square_xy(sqr);
        let ch = (b'1' + r2) as char;
        let tok = if sq_light(sqr) { T2 } else { T1 };
        text(s, x + pad, y + pad / 2, size, ch.encode_utf8(&mut buf), tok);
    }
}

/// Freccia dal centro di `a` al centro di `b` (suggerimento).
fn arrow<S: Surface + ?Sized>(s: &mut S, app: &App, a: Square, b: Square) {
    let q = app.layout.sq as f32;
    let (ax, ay) = app.square_xy(a);
    let (bx, by) = app.square_xy(b);
    let (x0, y0) = (ax as f32 + q / 2.0, ay as f32 + q / 2.0);
    let (x1, y1) = (bx as f32 + q / 2.0, by as f32 + q / 2.0);
    let (dx, dy) = (x1 - x0, y1 - y0);
    let l = sqrt(dx * dx + dy * dy);
    if l < 1.0 {
        return;
    }
    let (ux, uy) = (dx / l, dy / l);
    let (nx, ny) = (-uy, ux);
    let (hw, hh, head) = (q * 0.09, q * 0.24, q * 0.38);
    let (x0, y0) = (x0 + ux * q * 0.2, y0 + uy * q * 0.2);
    let (bx2, by2) = (x1 - ux * head, y1 - uy * head);
    let mut p = Path::new();
    p.polygon(
        &[
            (x0 + nx * hw, y0 + ny * hw),
            (bx2 + nx * hw, by2 + ny * hw),
            (bx2 + nx * hh, by2 + ny * hh),
            (x1, y1),
            (bx2 - nx * hh, by2 - ny * hh),
            (bx2 - nx * hw, by2 - ny * hw),
            (x0 - nx * hw, y0 - ny * hw),
        ],
        false,
    );
    p.fill(s, HINT.0, HINT.1);
}

fn draw_promotion<S: Surface + ?Sized>(s: &mut S, app: &App) {
    let l = &app.layout;
    overlay_rect(s, l.board, (T0, 150));
    let Some(choices) = app.promo_squares() else { return };
    let q = l.sq as f32;
    let side = app.game.pos.side;
    for (sqr, k) in choices {
        let (x, y) = app.square_xy(sqr);
        circle(s, x as f32 + q / 2.0, y as f32 + q / 2.0, q * 0.48, app.tinte.carta, 255);
        draw_piece(s, k, ink(side), x as f32 + q * 0.08, y as f32 + q * 0.07, q * 0.84, 255);
    }
}

fn overlay_rect<S: Surface + ?Sized>(s: &mut S, r: Rect, c: (u32, u8)) {
    for y in r.y.max(0)..(r.y + r.h).min(s.height()) {
        for x in r.x.max(0)..(r.x + r.w).min(s.width()) {
            s.blend(x, y, c.0, c.1);
        }
    }
}

fn draw_result<S: Surface + ?Sized>(s: &mut S, app: &App, o: crate::game::Outcome) {
    use crate::game::Reason::*;
    let l = &app.layout;
    let q = l.sq;
    let w = q * 6;
    let h = q * 2;
    let r = Rect::new(l.board.x + (l.board.w - w) / 2, l.board.y + (l.board.h - h) / 2, w, h);
    round_rect(s, Rect::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6), q as f32 * 0.25 + 3.0, T0, 230);
    round_rect(s, r, q as f32 * 0.25, app.tinte.carta, 250);
    let title = match o.reason {
        Checkmate => "Scacco matto",
        Stalemate => "Stallo",
        Repetition => "Triplice ripetizione",
        FiftyMoves => "Regola delle 50 mosse",
        Insufficient => "Materiale insufficiente",
        Resignation => "Abbandono",
        Timeout | TimeoutInsufficient => "Tempo scaduto",
        Agreement => "Patta d'accordo",
        Adjudicated => "Partita conclusa",
    };
    let mut sub: Text<64> = Text::new();
    let _ = match o.winner {
        Some(WHITE) => write!(sub, "Vince il bianco · {}", o.pgn()),
        Some(_) => write!(sub, "Vince il nero · {}", o.pgn()),
        None => write!(sub, "Patta · ½-½"),
    };
    let fs = (q / 2).clamp(12, 64);
    text_in(s, Rect::new(r.x, r.y + q / 6, r.w, q), fs, title, app.tinte.inchiostro, true);
    text_in(s, Rect::new(r.x, r.y + q - q / 10, r.w, q * 2 / 3), fs * 3 / 5, sub.as_str(), T2, true);
}

// ---------- pannello ----------

fn draw_panel<S: Surface + ?Sized>(s: &mut S, app: &App) {
    let l = &app.layout;
    let (f, c) = (l.font, app.tinte);
    round_rect(s, l.panel, f as f32 * 0.8, c.carta, 255);
    // Titolo e modo (in finestra il nome è già nel titolo).
    let nome = if app.ospite { "" } else { "Scacchi" };
    text(s, l.title.x, l.title.y, f * 8 / 5, nome, c.inchiostro);
    let mut sub: Text<96> = Text::new();
    let _ = write!(sub, "{}", MODES[app.mode].1);
    if app.players.contains(&Player::Engine) {
        let _ = write!(sub, " · livello {} {}", app.level, search::level_name(app.level));
    }
    if l.title.h >= f * 3 {
        text_in(s, Rect::new(l.title.x, l.title.y + f * 2, l.title.w, f), f * 4 / 5, sub.as_str(), T2, false);
    } else {
        // Compatto: il modo va accanto al titolo.
        let tw = text_w(f * 8 / 5, nome) + f;
        text_in(s, Rect::new(l.title.x + tw, l.title.y + f / 4, l.title.w - tw, f * 3 / 2), f * 4 / 5, sub.as_str(), T2, false);
    }

    let top = if app.flipped { WHITE } else { BLACK };
    draw_card(s, app, l.card_top, top);
    draw_card(s, app, l.card_bottom, top ^ 1);
    draw_moves(s, app, l.moves);
    // Stato.
    let st = l.status;
    let urgent = app.game.outcome().is_some() || app.game.pos.in_check();
    if urgent {
        round_rect(s, st, f as f32 * 0.5, mix(c.carta, c.accento, 70), 255);
    }
    text_in(s, Rect::new(st.x + f / 2, st.y, st.w - f, st.h), f, app.message.as_str(), c.inchiostro, false);
    // Pulsanti.
    for (i, r) in l.buttons.iter().enumerate().filter(|b| b.1.w > 0) {
        let (b, label) = BUTTONS[i];
        let on = app.button_enabled(b);
        round_rect(s, *r, f as f32 * 0.45, if on { c.inchiostro } else { c.rialzo }, 255);
        text_in(s, Rect::new(r.x + f / 4, r.y, r.w - f / 2, r.h), f * 9 / 10, label, if on { c.carta } else { Tok::A(6).rgb() }, true);
    }
}

fn draw_card<S: Surface + ?Sized>(s: &mut S, app: &App, r: Rect, c: Color) {
    let (f, k) = (app.layout.font, app.tinte);
    let ff = f as f32;
    let to_move = app.game.outcome().is_none() && app.side() == c;
    round_rect(s, r, ff * 0.6, k.rialzo, 255);
    if to_move {
        round_frame(s, r, ff * 0.6, (ff * 0.15).max(2.0), k.accento);
    }
    // Re del colore come avatar.
    let av = r.h as f32 * 0.86;
    draw_piece(s, KING, ink(c), r.x as f32 + ff * 0.4, r.y as f32 + (r.h as f32 - av) / 2.0, av, 255);
    let tx = r.x + f / 2 + av as i32 + f / 3;
    let mut name: Text<48> = Text::new();
    app.player_name(c, &mut name);
    // Orologio a destra.
    let mut right = r.x + r.w - f / 2;
    if app.clock.enabled() {
        let t = Clock::format(app.clock.left[c as usize]);
        let cw = text_w(f * 6 / 5, "00:00") + f;
        let cr = Rect::new(right - cw, r.y + f / 2, cw, r.h - f);
        let running = app.clock.running == Some(c);
        let low = app.clock.left[c as usize] < 10_000;
        let (bg, tok) = match (running, low) {
            (true, true) => (k.accento, if app.ospite { 0xFF_FF_FF } else { T0 }),
            (true, false) => (k.inchiostro, k.carta),
            _ => (k.carta, k.inchiostro),
        };
        round_rect(s, cr, ff * 0.4, bg, 255);
        text_in(s, cr, f * 6 / 5, t.as_str(), tok, true);
        right = cr.x - f / 2;
    }
    text_in(s, Rect::new(tx, r.y + f / 4, right - tx, f * 3 / 2), f, name.as_str(), k.inchiostro, false);
    // Pezzi presi e vantaggio di materiale.
    let caps = app.captured_by(c);
    let compact = r.h < f * 3;
    let ps = if compact { ff * 0.95 } else { ff * 1.15 };
    let mut x = tx as f32;
    let y = r.y as f32 + if compact { ff * 1.35 } else { ff * 1.55 };
    for k in (PAWN..=QUEEN).rev() {
        for _ in 0..caps[k as usize] {
            if x + ps > right as f32 - ff * 2.0 {
                break;
            }
            draw_piece(s, k, ink(c ^ 1), x, y, ps, 255);
            x += ps * 0.55;
        }
        if caps[k as usize] > 0 {
            x += ps * 0.35;
        }
    }
    let bal = app.material_balance() * if c == WHITE { 1 } else { -1 };
    if bal > 0 {
        let mut t: Text<8> = Text::new();
        let _ = write!(t, "+{bal}");
        text(s, x as i32 + f / 4, y as i32 + f / 12, f * 4 / 5, t.as_str(), T2);
    }
}

fn draw_moves<S: Surface + ?Sized>(s: &mut S, app: &App, r: Rect) {
    let f = app.layout.font;
    let row_h = f * 3 / 2;
    let g = &app.game;
    let first_black = g.start.side == BLACK;
    let plies = g.ply();
    let rows_total = (plies + first_black as usize).div_ceil(2);
    let visible = (r.h / row_h).max(1) as usize;
    let first_row = rows_total.saturating_sub(visible);
    if plies == 0 {
        text_in(s, Rect::new(r.x + f / 2, r.y, r.w, row_h), f * 9 / 10, "Nessuna mossa. Clicca un pezzo per muoverlo.", app.tinte.inchiostro, false);
        return;
    }
    let num_w = text_w(f, "888.") + f / 2;
    let col_w = (r.w - num_w - f) / 2;
    for row in first_row..rows_total.min(first_row + visible) {
        let y = r.y + (row - first_row) as i32 * row_h;
        if row % 2 == 1 {
            round_rect(s, Rect::new(r.x, y, r.w, row_h), f as f32 * 0.3, app.tinte.rialzo, 255);
        }
        let (n, _) = g.move_number(if row == 0 && first_black { 0 } else { row * 2 - first_black as usize });
        let mut t: Text<8> = Text::new();
        let _ = write!(t, "{n}.");
        text_in(s, Rect::new(r.x + f / 2, y, num_w, row_h), f, t.as_str(), T2, false);
        for side in 0..2usize {
            let ply = (row * 2 + side) as isize - first_black as isize;
            if ply < 0 || ply as usize >= plies {
                continue;
            }
            let ply = ply as usize;
            let cx = r.x + num_w + f / 2 + side as i32 * col_w;
            let cell = Rect::new(cx, y + 1, col_w - f / 2, row_h - 2);
            let mut tok = app.tinte.inchiostro;
            if ply + 1 == plies {
                round_rect(s, cell, f as f32 * 0.35, app.tinte.accento, 255);
                tok = if app.ospite { 0xFF_FF_FF } else { T0 };
            }
            text_in(s, Rect::new(cell.x + f / 3, cell.y, cell.w - f / 2, cell.h), f, g.san(ply), tok, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Img {
        w: i32,
        h: i32,
        px: Vec<u32>,
    }
    impl Surface for Img {
        fn width(&self) -> i32 {
            self.w
        }
        fn height(&self) -> i32 {
            self.h
        }
        fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
            let i = (y * self.w + x) as usize;
            self.px[i] = mix(self.px[i], rgb, a as u32);
        }
    }

    fn render(app: &App) -> Img {
        let mut img = Img { w: app.w, h: app.h, px: vec![0; (app.w * app.h) as usize] };
        draw(&mut img, app);
        img
    }

    #[test]
    fn draws_board_and_pieces_at_many_sizes() {
        for (w, h) in [(480, 272), (640, 480), (1280, 800), (800, 1280), (1920, 1080)] {
            let app = App::new(w, h);
            let img = render(&app);
            let at = |x: i32, y: i32| img.px[(y * w + x) as usize];
            // Casa vuota e4: colore pieno della casa chiara.
            let (x, y) = app.square_xy(sq(4, 3));
            assert_eq!(at(x + 2, y + app.layout.sq / 2), SQ_LIGHT, "{w}x{h}");
            // Il re bianco in e1 copre il centro della casa col colore del corpo o del contorno.
            let (x, y) = app.square_xy(sq(4, 0));
            let c = at(x + app.layout.sq / 2, y + app.layout.sq * 3 / 4);
            assert!(c != SQ_DARK && c != SQ_LIGHT, "{w}x{h}");
            // Il pannello c'è.
            assert_eq!(at(app.layout.panel.x + app.layout.panel.w / 2, app.layout.panel.y + 2), PANEL);
        }
    }

    #[test]
    fn overlays_do_not_panic() {
        let mut app = App::new(1024, 768);
        app.players = crate::app::MODES[2].0;
        app.load("4k3/1P6/8/8/8/8/8/4K3 w - - 0 1");
        app.select(sq(1, 6));
        app.select(sq(1, 7));
        assert!(app.promo.is_some());
        render(&app);
        app.select(sq(1, 7));
        app.tick(10_000);
        render(&app);
        app.resign();
        render(&app);
        app.flipped = true;
        app.keyboard = true;
        render(&app);
    }
}
