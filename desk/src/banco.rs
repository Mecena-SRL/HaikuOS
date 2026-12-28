//! Il banco dei programmi grandi (Diapason, poi Moviola): grafite senza tinta, giunti di un punto,
//! i comandi che hanno in comune. Misure e colori: `design/banco/diapason-banco.css`.
use crate::geom::{cos1024, mix, rgb, sin1024, Color, Rect};
use crate::icons::{draw_sym, Icons, Sym};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use alloc::{format, string::String, vec::Vec};

/// Testata di una tessera, righello (sezioni e numeri), testa di traccia, pannello di lato.
pub const CAPO: i32 = 32;
pub const RIGHELLO: i32 = 40;
pub const TESTA: i32 = 232;
pub const LATO: i32 = 236;

/// I colori delle famiglie: percussioni, basso, chitarre, tasti, orchestra, voci, bus.
pub const FAMIGLIE: [Color; 7] = [rgb(0xC99A48), rgb(0x8E7DD2), rgb(0x5FA37C), rgb(0x479FAE), rgb(0x5A8DD8), rgb(0xCB6F8D), rgb(0x88919C)];

#[derive(Clone, Copy)]
pub struct Banco {
    pub notte: bool,
    pub giunto: Color,
    pub carta: Color,
    pub incavo: Color,
    pub viva: Color,
    pub riga: Color,
    pub linea: Color,
    pub forte: Color,
    pub ink: Color,
    pub ink2: Color,
    pub ink3: Color,
    pub accento: Color,
    pub su_accento: Color,
    pub sigillo: Color,
    pub ambra: Color,
    pub pomo: Color,
    /// Le tre misure di testo, seguono quella scelta dalla persona.
    pub t: [i32; 3],
}

impl Banco {
    pub fn di(th: &Theme) -> Banco {
        let v = if th.dark {
            [0x0E0F10, 0x1D1F22, 0x161719, 0x2C2F33, 0x212326, 0x2C2F33, 0x50555C, 0xE8EAED, 0xA2A7AE, 0x6F757D, 0xC9CDD2]
        } else {
            [0xC6CACF, 0xF6F7F8, 0xEBEDEF, 0xFFFFFF, 0xF0F1F3, 0xDDE0E4, 0xA9AFB7, 0x17202B, 0x525B66, 0x858D97, 0xFFFFFF]
        }.map(rgb);
        let [giunto, carta, incavo, viva, riga, linea, forte, ink, ink2, ink3, pomo] = v;
        let t = [11, 12, 13].map(|k| k * th.fs.max(10) / 13);
        Banco { notte: th.dark, giunto, carta, incavo, viva, riga, linea, forte, ink, ink2, ink3, accento: th.accent, su_accento: if th.dark { rgb(0x0A0D12) } else { rgb(0xFFFFFF) }, sigillo: th.seal, ambra: th.yellow, pomo, t }
    }

    /// Un pezzo del colore `c`: il suo fondo e ciò che ci si disegna dentro.
    pub fn pezzo(&self, c: Color) -> (Color, Color) {
        let (fondo, chiaro, q) = if self.notte { (0x17191C, 0xFFFFFF, [77, 214]) } else { (0xFFFFFF, 0x0B1420, [66, 189]) };
        (mix(rgb(fondo), c, q[0]), mix(rgb(chiaro), c, q[1]))
    }

    /// Una riga di testo centrata in altezza dentro `r`; torna dove finisce.
    pub fn testo(&self, p: &mut Painter, r: Rect, k: usize, s: &str, c: Color, forte: bool) -> i32 {
        self.vero(p, r, k, crate::lang::tr(s), c, forte)
    }
    /// Come `testo`, per le parole di chi usa il programma: non si traducono.
    pub fn vero(&self, p: &mut Painter, r: Rect, k: usize, s: &str, c: Color, forte: bool) -> i32 {
        let (fs, wt) = (self.t[k], if forte { Weight::Bold } else { Weight::Regular });
        r.x + p.fit_raw(r.x, r.y + (r.h - fs * 5 / 4) / 2, fs, s, c, r.w, Face::Ui, wt)
    }
    /// Lo stesso, appoggiato a destra; torna dove comincia.
    pub fn destra(&self, p: &mut Painter, r: Rect, k: usize, s: &str, c: Color) -> i32 {
        let w = p.text_w(self.t[k], s).min(r.w);
        self.testo(p, Rect::new(r.r() - w, r.y, w + 1, r.h), k, s, c, false);
        r.r() - w
    }

    /// Un gruppo di scelte: un contorno solo, quella attiva in rilievo.
    pub fn gruppo(&self, p: &mut Painter, ic: &mut Icons, r: Rect, voci: &[(Option<Sym>, &str)], su: usize) -> Vec<Rect> {
        let w: Vec<i32> = voci.iter().map(|v| if v.0.is_some() { 28 } else { p.text_w(self.t[2], v.1) + 26 }).collect();
        let tutto = Rect::new(r.x, r.y, w.iter().sum(), r.h);
        p.rrect(tutto, 8, self.incavo);
        p.stroke(tutto, 8, 1, self.linea);
        let mut x = r.x;
        voci.iter().zip(w).enumerate().map(|(i, (v, w))| {
            let q = Rect::new(x, r.y, w, r.h);
            x += w;
            if i == su {
                let (a, b) = if self.notte { (0x34383D, 0x2B2E33) } else { (0xFFFFFF, 0xFFFFFF) };
                p.rrect_grad(q, 8, rgb(a), rgb(b));
                p.stroke(q, 8, 1, self.forte);
            }
            let c = if i == su { self.ink } else if p.tocco(q) > 0 { self.ink } else { self.ink2 };
            match v.0 {
                Some(s) => {
                    draw_sym(p, ic, s, q.centered(14, 14), if i == su { c } else { self.ink2 });
                    p.nome(q, v.1);
                }
                None => p.center_ex(q, self.t[2], v.1, c, Face::Ui, Weight::Regular),
            }
            q
        }).collect()
    }

    /// Un tasto col solo segno, che si accende.
    pub fn tasto(&self, p: &mut Painter, ic: &mut Icons, r: Rect, s: Sym, nome: &str, c: Color) {
        let t = p.tocco(r);
        if t > 0 {
            p.rrect(r, 7, if t > 1 { self.linea } else { self.riga });
        }
        draw_sym(p, ic, s, r.centered(16, 16), c);
        p.nome(r, nome);
    }

    /// M, S, R: la lettera da sola, il fondo solo se è accesa o se la traccia è quella scelta.
    pub fn lettera(&self, p: &mut Painter, r: Rect, s: &str, su: Option<Color>, piena: bool) {
        match su {
            Some(c) => p.rrect(r, 5, c),
            None if piena || p.tocco(r) > 0 => p.rrect(r, 5, self.incavo),
            None => {}
        }
        let c = if su.is_some() { rgb(0x0E141C) } else if piena { self.ink } else { self.ink3 };
        p.center_ex(r, self.t[0], s, c, Face::Ui, Weight::Bold);
    }

    /// Quanto suona adesso, sdraiato: grigio, ambra sopra −6.
    pub fn misura(&self, p: &mut Painter, r: Rect, liv: f32, binario: Color) {
        let y = r.cy() - 1;
        p.rrect(Rect::new(r.x, y, r.w, 3), 1, binario);
        let x = |db: f32| (r.w as f32 * posto(db)) as i32;
        let (l, caldo) = (x(liv), x(-6.0));
        if l > 0 {
            p.rrect(Rect::new(r.x, y, l.min(caldo).max(2), 3), 1, self.ink3);
        }
        if l > caldo {
            p.fill(Rect::new(r.x + caldo, y, l - caldo, 3), self.ambra);
        }
    }
    /// La corsa di un volume sdraiato: la misura e la tacca di dove sta il volume; sulla traccia
    /// scelta la tacca è un pomello.
    pub fn corsa(&self, p: &mut Painter, r: Rect, vol: f32, liv: f32, scelta: bool) {
        self.misura(p, r, liv, if scelta { mix(self.linea, self.forte, 128) } else { self.linea });
        let k = r.x + ((r.w as f32 * posto(vol)) as i32).clamp(1, r.w - 2);
        let c = if self.notte { self.pomo } else { self.ink };
        if scelta {
            p.rrect(Rect::new(k - 4, r.cy() - 6, 8, 12), 3, c);
        } else {
            p.fill(Rect::new(k - 1, r.cy() - 5, 2, 10), c);
        }
    }

    /// Una corsa da 0 a 1 col suo pomello.
    pub fn cursa(&self, p: &mut Painter, r: Rect, v: f32) {
        let k = r.x + ((r.w as f32 * v) as i32).clamp(4, r.w - 4);
        p.rrect(Rect::new(r.x, r.cy() - 1, r.w, 3), 1, self.linea);
        p.rrect(Rect::new(r.x, r.cy() - 1, k - r.x, 3), 1, self.ink3);
        p.rrect(Rect::new(k - 4, r.cy() - 6, 8, 13), 3, if self.notte { self.pomo } else { self.ink });
    }
    /// Un bottone con una parola: pieno d'accento se è la cosa da fare.
    pub fn bottone(&self, p: &mut Painter, r: Rect, s: &str, pieno: bool) {
        let sopra = p.tocco(r) > 0;
        p.rrect(r, 8, if pieno { self.accento } else if sopra { self.riga } else { self.incavo });
        if !pieno {
            p.stroke(r, 8, 1, self.linea);
        }
        p.center_ex(r, self.t[2], s, if pieno { self.su_accento } else { self.ink }, Face::Ui, if pieno { Weight::Bold } else { Weight::Regular });
    }

    /// Il cursore in piedi con la sua scala e i misuratori accanto; torna il binario.
    pub fn fader(&self, p: &mut Painter, r: Rect, vol: f32, liv: [f32; 2], scala: bool) -> Rect {
        self.fader_di(p, r, vol, liv, scala, None)
    }
    /// Lo stesso; del colore della traccia, `col`, è più grande.
    #[allow(clippy::too_many_arguments)]
    pub fn fader_di(&self, p: &mut Painter, r: Rect, vol: f32, liv: [f32; 2], scala: bool, col: Option<Color>) -> Rect {
        let y = |db: f32| r.b() - (r.h as f32 * posto(db)) as i32;
        for (db, s) in [(0.0, "0"), (-12.0, "12"), (-24.0, "24"), (-99.0, "∞")].into_iter().filter(|_| scala) {
            self.destra(p, Rect::new(r.x, y(db).min(r.b() - 6) - 8, 18, 16), 0, s, self.ink3);
        }
        let bin = Rect::new(r.x + 34, r.y, 2, r.h);
        p.rrect(bin, 1, self.forte);
        let (w, h, m) = if col.is_some() { (36, 46, 5) } else { (20, 32, 3) };
        for (i, l) in liv.into_iter().enumerate() {
            let q = Rect::new(bin.cx() + 1 + (w - m) / 2 + (m + 1) * i as i32 + if m > 3 { 16 } else { 10 }, r.y, m, r.h);
            p.rrect(q, 1, self.linea);
            let (su, caldo) = (y(l), y(-6.0));
            if su < r.b() {
                let t = su.max(caldo);
                p.fill(Rect::new(q.x, t, m, r.b() - t), self.ink2);
                p.fill(Rect::new(q.x, su, m, (caldo - su).max(0)), if l > 0.0 { self.sigillo } else { self.ambra });
            }
        }
        let k = Rect::new(bin.cx() - w / 2, (y(vol) - h / 2).min(r.b() - h), w, h);
        let (a, b) = if self.notte { (0xC9CDD2, 0x9AA0A8) } else { (0xFFFFFF, 0xF4F5F7) };
        p.shadow(k, 5, 4, 1, crate::geom::rgba(0, 70));
        p.rrect_grad(k, 5, rgb(a), rgb(b));
        p.stroke(k, 5, 1, if self.notte { rgb(0x6F757D) } else { self.forte });
        p.fill(Rect::new(k.x, k.cy() - 1, k.w, 2), col.unwrap_or(rgb(0x17202B)));
        Rect::new(bin.cx() - w / 2 - 5, r.y, w + 12, r.h)
    }

    /// Un effetto nel vano di un canale: la piastra col punto che lo accende. Torna la zona del punto.
    pub fn piastra(&self, p: &mut Painter, r: Rect, nome: &str, acceso: bool, aperto: bool) -> Rect {
        let su = aperto || p.tocco(r) > 0;
        p.rrect(r, 5, if su { self.viva } else { self.carta });
        p.stroke(r, 5, 1, if aperto { self.accento } else { self.linea });
        let punto = Rect::new(r.x + 2, r.y, 13, r.h);
        let q = punto.centered(7, 7);
        if acceso { p.rrect(q, 3, self.accento) } else { p.stroke(q, 3, 1, self.ink3) }
        self.testo(p, Rect::new(r.x + 17, r.y, r.w - 19, r.h), 0, nome, if acceso { self.ink } else { self.ink3 }, false);
        punto
    }

    /// Una mandata: la parola, e il pieno dietro dice quanto manda (`v` da 0 a 1).
    pub fn mandata(&self, p: &mut Painter, r: Rect, nome: &str, v: f32, scritto: &str) {
        p.rrect(r, 5, self.incavo);
        let w = (r.w as f32 * v.clamp(0.0, 1.0)) as i32;
        if w > 0 {
            p.rrect(Rect::new(r.x, r.y, w.max(6), r.h), 5, self.linea);
        }
        self.testo(p, Rect::new(r.x + 7, r.y, r.w - 10, r.h), 0, nome, if v > 0.0 { self.ink } else { self.ink3 }, false);
        self.destra(p, Rect::new(r.x, r.y, r.w - 6, r.h), 0, scritto, self.ink2);
    }

    /// La scala dei dB di una fila di cursori, scritta una volta sola a sinistra.
    pub fn scala(&self, p: &mut Painter, r: Rect) {
        for (db, s) in [(0.0, "0"), (-12.0, "12"), (-24.0, "24"), (-99.0, "∞")] {
            let y = r.b() - (r.h as f32 * posto(db)) as i32;
            self.destra(p, Rect::new(r.x, y.min(r.b() - 6) - 8, r.w, 16), 0, s, self.ink3);
        }
    }

    /// Una manopola: `v` da -1 a 1, l'arco acceso dal centro a dov'è.
    pub fn pomello(&self, p: &mut Painter, cx: i32, cy: i32, rag: i32, v: f32) {
        self.manopola(p, cx, cy, rag, 0.0, v, self.accento);
    }
    /// Lo stesso con l'arco acceso da `da` a `v`, del colore `c`.
    #[allow(clippy::too_many_arguments)]
    pub fn manopola(&self, p: &mut Painter, cx: i32, cy: i32, rag: i32, da: f32, v: f32, c: Color) {
        let a = |v: f32| (v * 384.0) as i32 - 256;
        let pt = |g: i32, rag: i32| (cx * 16 + cos1024(g) * rag * 16 / 1024, cy * 16 + sin1024(g) * rag * 16 / 1024);
        let arco = |p: &mut Painter, g0: i32, g1: i32, w: i32, c: Color| {
            let n = ((g1 - g0).abs() / 48).max(1);
            for i in 0..n {
                let (q0, q1) = (pt(g0 + (g1 - g0) * i / n, rag), pt(g0 + (g1 - g0) * (i + 1) / n, rag));
                p.seg(q0.0, q0.1, q1.0, q1.1, w, c);
            }
        };
        let w = (rag * 16 / 6).max(24);
        arco(p, a(-1.0), a(1.0), w, self.forte);
        if (v - da).abs() > 0.01 {
            arco(p, a(da), a(v), w, c);
        }
        let (q0, q1) = (pt(a(v), rag / 5), pt(a(v), rag * 3 / 4));
        p.seg(q0.0, q0.1, q1.0, q1.1, w, self.ink);
    }

    /// La parola con la freccina di chi apre un menu, appoggiata a destra; torna la zona da premere.
    pub fn tendina(&self, p: &mut Painter, ic: &mut Icons, r: Rect, s: &str) -> Rect {
        let x = self.destra(p, Rect::new(r.x, r.y, r.w - 14, r.h), 1, s, self.ink);
        draw_sym(p, ic, Sym::ChevronDown, Rect::new(r.r() - 10, r.cy() - 5, 10, 10), self.ink3);
        Rect::new(x - 6, r.y, r.r() - x + 6, r.h)
    }
}

/// Dove sta un volume sulla sua corsa (0..1): lo zero all'84%, dodici decibel ogni 28%.
pub fn posto(db: f32) -> f32 {
    if db < -35.0 { 0.0 } else { (0.84 + db * 0.28 / 12.0).clamp(0.0, 1.0) }
}
/// E il contrario.
pub fn decibel(posto: f32) -> f32 {
    (posto - 0.84) * 12.0 / 0.28
}

/// Un volume scritto: «−7,6», «+3,0», «−∞».
pub fn in_db(db: f32) -> String {
    let d = (db.abs() * 10.0 + 0.5) as i32;
    match db {
        _ if db < -60.0 => "−∞".into(),
        _ if d == 0 => "0,0".into(),
        _ => format!("{}{},{}", if db < 0.0 { "−" } else { "+" }, d / 10, d % 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn il_volume_va_e_torna() {
        for db in [-24.0, -7.5, 0.0, 6.0] {
            assert!((decibel(posto(db)) - db).abs() < 0.01);
        }
        assert_eq!([posto(-90.0), posto(20.0)], [0.0, 1.0]);
        assert_eq!([in_db(-7.62), in_db(0.0), in_db(3.0), in_db(-120.0)], ["−7,6", "0,0", "+3,0", "−∞"].map(String::from));
    }
}
