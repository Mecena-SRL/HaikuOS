//! Disegno vettoriale su buffer ARGB. Coordinate logiche 1920x1080, scalate sul buffer.
use crate::{font, Card, NEW};

pub const W: i32 = 1920;
pub const H: i32 = 1080;
pub const CW: i32 = 130;
pub const CH: i32 = 190;
pub const GREEN: u32 = 0xFF1B5E3B;
pub const DARK: u32 = 0xFF0F3D26;
pub const WHITE: u32 = 0xFFF8F8F0;
pub const INK: u32 = 0xFF222222;
pub const RED: u32 = 0xFFC62828;
pub const GOLD: u32 = 0xFFD4A017;
pub const YEL: u32 = 0xFFFFD60A;
pub const BLUE: u32 = 0xFF1F3A93;
pub const GRN: u32 = 0xFF2E7D32;
pub const BACK: u32 = 0xFF1E3A8A;
pub const GREY: u32 = 0xFF555555;
pub const BTN: u32 = 0xFF2D6A4F;

pub struct Pic<'a> {
    pub px: &'a mut [u32],
    pub w: i32,
    pub h: i32,
}

/// Larghezza stimata di una riga di testo di altezza `h`.
pub fn text_w(s: &str, h: i32) -> i32 {
    s.len() as i32 * 6 * (h / 6).max(1)
}

/// Converte un intero in testo senza allocazione.
pub fn itoa(mut n: i32, b: &mut [u8; 12]) -> &str {
    let neg = n < 0;
    if neg {
        n = -n;
    }
    let mut i = b.len();
    loop {
        i -= 1;
        b[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 || i == 0 {
            break;
        }
    }
    if neg && i > 0 {
        i -= 1;
        b[i] = b'-';
    }
    core::str::from_utf8(&b[i..]).unwrap_or("")
}

pub fn rank_str(r: u8, napoli: bool) -> &'static str {
    const F: [&str; 14] = ["", "A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K"];
    const N: [&str; 11] = ["", "A", "2", "3", "4", "5", "6", "7", "F", "C", "R"];
    if napoli { N[r as usize] } else { F[r as usize] }
}

pub fn suit_color(napoli: bool, s: u8) -> u32 {
    if napoli {
        [RED, 0xFFB8860B, BLUE, GRN][s as usize & 3]
    } else {
        [INK, RED, RED, INK][s as usize & 3]
    }
}

impl Pic<'_> {
    fn dx(&self, x: i32) -> i32 {
        x * self.w / W
    }
    fn dy(&self, y: i32) -> i32 {
        y * self.h / H
    }
    fn put(&mut self, x: i32, y: i32, c: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize] = c;
        }
    }

    /// Sfondo a gradiente verticale: da `c` al colore scuro (feltro con vignetta).
    pub fn clear(&mut self, c: u32) {
        let dark = mix(c, 0xFF000000, 120);
        for y in 0..self.h {
            let row = mix(c, dark, (y * 255 / self.h.max(1)) as u32);
            let base = (y * self.w) as usize;
            self.px[base..base + self.w as usize].iter_mut().for_each(|p| *p = row);
        }
    }

    /// Rettangolo semitrasparente (alpha 0..255), mescolato con il buffer.
    pub fn rect_a(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32, a: u32) {
        for yy in self.dy(y)..self.dy(y + h) {
            for xx in self.dx(x)..self.dx(x + w) {
                if xx >= 0 && yy >= 0 && xx < self.w && yy < self.h {
                    let i = (yy * self.w + xx) as usize;
                    self.px[i] = mix(self.px[i], c, a);
                }
            }
        }
    }

    /// Ombra morbida sotto una carta (strati sfumati).
    pub fn shadow(&mut self, x: i32, y: i32, w: i32, h: i32) {
        for k in 0..6 {
            let e = k * 3;
            self.rect_a(x - e + 6, y - e + 10, w + 2 * e, h + 2 * e, 0xFF000000, 26);
        }
    }

    /// Alone luminoso attorno a un riquadro (selezione).
    pub fn glow(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        for k in 1..=5 {
            let e = k * 4;
            self.rect_a(x - e, y - e, w + 2 * e, h + 2 * e, c, 40);
        }
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        for yy in self.dy(y)..self.dy(y + h) {
            for xx in self.dx(x)..self.dx(x + w) {
                self.put(xx, yy, c);
            }
        }
    }

    pub fn frame(&mut self, x: i32, y: i32, w: i32, h: i32, t: i32, c: u32) {
        self.rect(x, y, w, t, c);
        self.rect(x, y + h - t, w, t, c);
        self.rect(x, y, t, h, c);
        self.rect(x + w - t, y, t, h, c);
    }

    pub fn circle(&mut self, cx: i32, cy: i32, r: i32, c: u32) {
        let (dcx, dcy) = (self.dx(cx) as i64, self.dy(cy) as i64);
        let rx = self.dx(r).max(1) as i64;
        let ry = self.dy(r).max(1) as i64;
        for yy in (dcy - ry)..=(dcy + ry) {
            for xx in (dcx - rx)..=(dcx + rx) {
                let (u, v) = (xx - dcx, yy - dcy);
                if u * u * ry * ry + v * v * rx * rx <= rx * rx * ry * ry {
                    self.put(xx as i32, yy as i32, c);
                }
            }
        }
    }

    /// Poligono convesso (fino a 8 vertici, ordine orario o antiorario).
    pub fn poly(&mut self, pts: &[(i32, i32)], c: u32) {
        let n = pts.len().min(8);
        let mut d = [(0i64, 0i64); 8];
        for i in 0..n {
            d[i] = (self.dx(pts[i].0) as i64, self.dy(pts[i].1) as i64);
        }
        let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for p in &d[..n] {
            x0 = x0.min(p.0);
            y0 = y0.min(p.1);
            x1 = x1.max(p.0);
            y1 = y1.max(p.1);
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (mut pos, mut neg) = (false, false);
                for i in 0..n {
                    let a = d[i];
                    let b = d[(i + 1) % n];
                    let cr = (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
                    if cr > 0 {
                        pos = true;
                    } else if cr < 0 {
                        neg = true;
                    }
                }
                if !(pos && neg) {
                    self.put(x as i32, y as i32, c);
                }
            }
        }
    }

    /// Segmento di spessore `t` (coordinate logiche).
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, t: i32, c: u32) {
        let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for i in 0..=n {
            let x = x0 + (x1 - x0) * i / n;
            let y = y0 + (y1 - y0) * i / n;
            self.rect(x - t / 2, y - t / 2, t, t, c);
        }
    }

    /// Testo vettoriale a tratti. `h` = altezza del carattere.
    pub fn text(&mut self, x: i32, y: i32, s: &str, h: i32, c: u32) {
        let u = (h / 6).max(1);
        let t = (h / 9).max(2);
        let mut cx = x;
        for b in s.bytes() {
            for stroke in font::glyph(b.to_ascii_uppercase()).split('|') {
                let mut prev: Option<(i32, i32)> = None;
                for pt in stroke.split(' ') {
                    let p = pt.as_bytes();
                    if p.len() < 3 {
                        continue;
                    }
                    let q = (cx + (p[0] - b'0') as i32 * u, y + (p[2] - b'0') as i32 * u);
                    if let Some(a) = prev {
                        self.line(a.0, a.1, q.0, q.1, t, c);
                    }
                    prev = Some(q);
                }
            }
            cx += 6 * u;
        }
    }

    /// Testo centrato in un riquadro.
    pub fn ctext(&mut self, x: i32, y: i32, w: i32, h: i32, s: &str, sz: i32, c: u32) {
        let tw = text_w(s, sz);
        self.text(x + (w - tw) / 2, y + (h - sz) / 2, s, sz, c);
    }

    /// Seme vettoriale centrato in (cx, cy), raggio `r`.
    pub fn suit(&mut self, cx: i32, cy: i32, r: i32, napoli: bool, s: u8) {
        let c = suit_color(napoli, s);
        if napoli {
            self.suit_napoli(cx, cy, r, s & 3);
        } else {
            match s & 3 {
                0 => {
                    // picche
                    self.circle(cx - r / 2, cy + r / 5, r / 2, c);
                    self.circle(cx + r / 2, cy + r / 5, r / 2, c);
                    self.poly(&[(cx, cy - r), (cx + r, cy + r / 5), (cx - r, cy + r / 5)], c);
                    self.poly(&[(cx - r / 6, cy + r / 5), (cx + r / 6, cy + r / 5), (cx + r / 3, cy + r), (cx - r / 3, cy + r)], c);
                }
                1 => {
                    // cuori
                    self.circle(cx - r / 2, cy - r / 5, r / 2, c);
                    self.circle(cx + r / 2, cy - r / 5, r / 2, c);
                    self.poly(&[(cx - r, cy - r / 5), (cx + r, cy - r / 5), (cx, cy + r)], c);
                }
                2 => {
                    // quadri
                    self.poly(&[(cx, cy - r), (cx + r * 7 / 10, cy), (cx, cy + r), (cx - r * 7 / 10, cy)], c);
                }
                _ => {
                    // fiori
                    self.circle(cx, cy - r / 2, r * 2 / 5, c);
                    self.circle(cx - r / 2, cy + r / 5, r * 2 / 5, c);
                    self.circle(cx + r / 2, cy + r / 5, r * 2 / 5, c);
                    self.poly(&[(cx - r / 6, cy + r / 4), (cx + r / 6, cy + r / 4), (cx + r / 3, cy + r), (cx - r / 3, cy + r)], c);
                }
            }
        }
    }

    /// Semi napoletani vettoriali: coppa, denaro, spade incrociate, bastone con foglie.
    pub fn suit_napoli(&mut self, cx: i32, cy: i32, r: i32, s: u8) {
        let ink = 0xFF2B1A0A;
        match s {
            0 => {
                // coppa: calice con coppa tonda, due anse ad anello, stelo e base
                let oro = 0xFFF2B705;
                let rosso = 0xFFC62828;
                // anse a ghiera ai lati, stelo scuro e piede
                for sx in [-1, 1] {
                    self.circle(cx + sx * r * 5 / 6, cy - r / 4, r / 3, ink);
                    self.circle(cx + sx * r * 5 / 6, cy - r / 4, r / 5, oro);
                }
                self.rect(cx - r / 8, cy + r / 3, r / 4, r / 2, ink);
                self.rect(cx - r / 2, cy + r * 5 / 6, r, r / 5, ink);
                // corpo rosso con fascia dorata e bordo scuro
                self.poly(&[(cx - r * 3 / 4, cy - r), (cx + r * 3 / 4, cy - r), (cx + r * 4 / 5, cy - r / 8), (cx + r / 2, cy + r / 2), (cx - r / 2, cy + r / 2), (cx - r * 4 / 5, cy - r / 8)], rosso);
                self.rect(cx - r * 4 / 5, cy - r / 3, r * 8 / 5, r / 8, oro);
                self.rect(cx - r, cy - r - r / 10, r * 2, r / 8, ink);
            }
            1 => {
                // denaro: moneta a due anelli con raggi e viso al centro
                let oro = 0xFFD4A017;
                // bordo scuro, disco d'oro con raggi a 8 punte, anello e stemma centrale
                self.circle(cx, cy, r + 3, ink);
                self.circle(cx, cy, r, oro);
                for k in 0..8 {
                    let (dx, dy) = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)][k];
                    self.line(cx + dx * r * 3 / 5, cy + dy * r * 3 / 5, cx + dx * r * 9 / 10, cy + dy * r * 9 / 10, 4, ink);
                }
                self.circle(cx, cy, r * 3 / 5, ink);
                self.circle(cx, cy, r / 2, 0xFFFFE57F);
                self.circle(cx, cy, r / 4, oro);
                self.circle(cx, cy, r / 9, ink);
            }
            2 => {
                // due spade incrociate con crocera e pomo
                let acciaio = 0xFF2A3F8F;
                let lucido = 0xFFB8C4D0;
                for sg in [-1, 1] {
                    let (x0, y0) = (cx - sg * r * 2 / 3, cy - r);
                    let (x1, y1) = (cx + sg * r * 2 / 3, cy + r);
                    self.line(x0, y0, x1, y1, r / 4, acciaio);
                    self.line(x0, y0, x1, y1, 2, lucido);
                    // crocera dorata a metà lama
                    let (gx, gy) = (cx - sg * r / 6, cy + r / 6);
                    let (px, py) = (r / 3, -2 * sg * r / 9);
                    self.line(gx - px, gy - py, gx + px, gy + py, 4, 0xFFD4A017);
                    self.circle(cx + sg * r * 2 / 3 * 3 / 4, cy + r * 3 / 4, r / 6, 0xFFD4A017);
                    self.circle(x1 - sg * r / 6, y1 + r / 8, r / 6, 0xFFD4A017);
                }
            }
            _ => {
                // bastone: asta di legno con due nodi, rami con foglie
                let verde = 0xFF2E7D32;
                let giallo = 0xFFF2B705;
                let rosso = 0xFFC62828;
                // mazza verde, leggermente affusolata, con puntale e fascia rossa
                self.poly(&[(cx - r / 8, cy - r / 2), (cx + r / 8, cy - r / 2), (cx + r / 5, cy + r), (cx - r / 5, cy + r)], verde);
                self.rect(cx - r / 4, cy + r - r / 10, r / 2, r / 8, giallo);
                self.rect(cx - r / 5, cy + r / 8, 2 * r / 5, r / 5, rosso);
                // nodo sul fusto e ciuffo di rami con foglie gialle in cima
                self.circle(cx, cy - r / 6, r / 9, verde);
                let base = (cx, cy - r / 2);
                for (tx, ty) in [(cx - r * 2 / 3, cy - r), (cx + r * 2 / 3, cy - r), (cx - r / 3, cy - r * 5 / 4), (cx + r / 3, cy - r * 5 / 4), (cx, cy - r * 3 / 2)] {
                    let (vx, vy) = (tx - base.0, ty - base.1);
                    let (px, py) = (-vy / 8, vx / 8);
                    let mid = ((base.0 + tx) / 2, (base.1 + ty) / 2);
                    self.line(base.0, base.1, tx, ty, 3, verde);
                    self.poly(&[base, (mid.0 + px, mid.1 + py), (tx, ty), (mid.0 - px, mid.1 - py)], giallo);
                }
            }
        }
    }

    /// Polsino di merletto e mano con dita accennate (raggio `k`).
    fn mano_cuff(&mut self, x: i32, y: i32, k: i32, pizzo: u32, pelle: u32) {
        // orlo festonato del merletto
        for i in 0..5 {
            self.circle(x - k + i * k / 2, y - k - 1, (k / 4).max(1) + 1, pizzo);
        }
        self.circle(x, y - k, k + 2, pizzo);
        // palmo, pollice e dita separate
        self.circle(x, y, k, pelle);
        self.circle(x - k * 2 / 3, y - k / 4, (k / 3).max(1), pelle);
        for f in [-1, 0, 1] {
            self.circle(x + f * k / 2, y + k - 1, (k / 3).max(1), pelle);
            self.line(x + f * k / 2, y + k - 1, x + f * k / 2, y + k + k / 2, 1, 0xFFC9946A);
        }
    }

    /// Volto: occhi con iride, sopracciglia, naso e bocca. `k` è il raggio della testa.
    fn volto(&mut self, cx: i32, cy: i32, k: i32, occhio: u32, ombra: u32) {
        let bianco = 0xFFF8F8F0;
        let bruno = 0xFF4A2E12;
        for sx in [-1, 1] {
            let (ex, ey) = (cx + sx * k / 3, cy - k / 6);
            self.circle(ex, ey, (k / 5).max(2), bianco);
            self.circle(ex, ey, (k / 9).max(1), occhio);
            self.line(ex - sx * k / 4, ey - k / 3, ex + sx * k / 5, ey - k / 3 - 1, 2, bruno);
        }
        self.line(cx, cy - k / 8, cx - 1, cy + k / 4, 2, ombra);
        self.line(cx - k / 4, cy + k / 2, cx + k / 4, cy + k / 2, 2, 0xFFA33B3B);
    }

    /// Figure napoletane vettoriali (8 fante, 9 cavallo, 10 re): sagome con ombre, volto, costume e dettagli.
    pub fn figura(&mut self, cx: i32, cy: i32, r: u8, s: u8) {
        let u = 12;
        let veste = suit_color(true, s);
        let ombra = dark(veste);
        let pelle = 0xFFE8B98A;
        let pelle_ombra = 0xFFC9946A;
        let oro = GOLD;
        let scuro = 0xFF2B2B2B;
        let pizzo = 0xFFF8F8F0;
        let cuoio = 0xFF6B4A1E;
        let cavallo = 0xFFB07A3B;
        let cavallo_ombra = 0xFF7A4E22;
        let crine = 0xFF4A2E12;
        let occhio = 0xFF2B1A0A;
        // terreno con striscia d'ombra
        self.rect(cx - 4 * u, cy + 6 * u, 8 * u, u / 2, cuoio);
        self.rect(cx - 4 * u, cy + 6 * u + u / 2, 8 * u, 2, 0xFF4A3010);
        match r {
            8 => {
                // fante: calzamaglia, scarpe con punta, giubba con ombra, colletto, cappello con piuma, coppa alzata
                self.rect(cx - u, cy + 2 * u, u * 2 / 3, 4 * u, scuro);
                self.rect(cx + u / 3, cy + 2 * u, u * 2 / 3, 4 * u, scuro);
                self.poly(&[(cx - u - 3, cy + 6 * u - 2), (cx, cy + 6 * u - 2), (cx, cy + 6 * u + 2), (cx - u - 3, cy + 6 * u + 2)], 0xFF111111);
                self.poly(&[(cx + u / 3, cy + 6 * u - 2), (cx + u + 3, cy + 6 * u - 2), (cx + u + 3, cy + 6 * u + 2), (cx + u / 3, cy + 6 * u + 2)], 0xFF111111);
                self.poly(&[(cx - 2 * u, cy - u), (cx + 2 * u, cy - u), (cx + 2 * u - 2, cy + 2 * u), (cx - 2 * u + 2, cy + 2 * u)], veste);
                self.poly(&[(cx + u / 2, cy - u), (cx + 2 * u, cy - u), (cx + 2 * u - 2, cy + 2 * u), (cx + u / 2, cy + 2 * u)], ombra);
                self.rect(cx - 2 * u + 2, cy + u, 4 * u - 4, u / 3, oro);
                for k in 0..3 {
                    self.circle(cx - u / 2, cy - u / 2 + k * u, 2, oro);
                }
                for x in (-2 * u..=2 * u).step_by(4) {
                    self.circle(cx + x, cy + 2 * u - 3, 1, oro);
                }
                for y in (cy - u + 3..cy + u).step_by(5) {
                    for x in [cx - u / 2, cx + u / 2] {
                        self.circle(x, y, 1, oro);
                    }
                }
                // colletto di pizzo a gorgiera
                self.poly(&[(cx - u, cy - u), (cx + u, cy - u), (cx, cy - u / 3)], pizzo);
                self.line(cx - u, cy - u, cx, cy - u / 3, 1, 0xFFB0B0B0);
                for x in (cx - u..=cx + u).step_by(4) {
                    self.circle(x, cy - u + 1, 2, pizzo);
                }
                // braccio sinistro lungo il fianco, mano con guanto
                self.line(cx - 2 * u + 2, cy - u, cx - 3 * u, cy + u, u / 2, veste);
                self.mano_cuff(cx - 3 * u, cy + u + 2, u / 3, pizzo, pelle);
                // braccio destro alzato con coppa dorata
                self.line(cx + 2 * u - 2, cy - u, cx + 3 * u, cy - 4 * u, u / 2, veste);
                self.mano_cuff(cx + 3 * u, cy - 4 * u, u / 3, pizzo, pelle);
                self.poly(&[(cx + 2 * u, cy - 7 * u), (cx + 4 * u, cy - 7 * u), (cx + 7 * u / 2, cy - 5 * u), (cx + 5 * u / 2, cy - 5 * u)], oro);
                self.line(cx + 2 * u, cy - 7 * u, cx + 4 * u, cy - 7 * u, 2, 0xFF8A6A00);
                // capelli ricci ai lati, testa, volto
                self.circle(cx - u, cy - 3 * u, 4, crine);
                self.circle(cx + u, cy - 3 * u, 4, crine);
                self.circle(cx, cy - 3 * u, u, pelle);
                self.circle(cx + u - 2, cy - 3 * u + 2, u / 2, pelle_ombra);
                self.volto(cx, cy - 3 * u, u, occhio, pelle_ombra);
                // berretto con piuma
                self.poly(&[(cx - u - 2, cy - 3 * u), (cx - u, cy - 4 * u), (cx + u, cy - 4 * u), (cx + u + 2, cy - 3 * u)], veste);
                self.line(cx + u, cy - 4 * u, cx + 2 * u, cy - 7 * u, 3, RED);
            }
            9 => {
                // cavallo: gambe con ombra sul lato lontano, corpo sfumato, collo con criniera, testa, sella
                for x in [-3, -1, 1, 3] {
                    let c = if x < 0 { cavallo_ombra } else { cavallo };
                    self.rect(cx + x * u - u / 4, cy + 2 * u, u / 2, 4 * u, c);
                    self.rect(cx + x * u - u / 4 - 2, cy + 6 * u - 3, u / 2 + 4, 4, scuro);
                }
                self.line(cx - 4 * u, cy - u, cx - 6 * u, cy + u, 4, crine);
                self.line(cx - 6 * u, cy + u, cx - 6 * u + 2, cy + 3 * u, 3, crine);
                self.poly(&[(cx - 4 * u, cy - u), (cx - 2 * u, cy - 2 * u), (cx + 2 * u, cy - 2 * u), (cx + 3 * u, cy), (cx + 2 * u, cy + 2 * u), (cx - 3 * u, cy + 2 * u)], cavallo);
                self.poly(&[(cx - 3 * u, cy + u), (cx + 2 * u, cy + u), (cx + 2 * u, cy + 2 * u), (cx - 3 * u, cy + 2 * u)], cavallo_ombra);
                self.poly(&[(cx - 2 * u, cy - 2 * u), (cx + u, cy - 2 * u), (cx + u, cy - u), (cx - 2 * u, cy - u)], oro);
                for x in (-2 * u..=u).step_by(4) {
                    self.circle(cx + x, cy - 3 * u / 2, 1, RED);
                }
                // redini dal cavaliere alla testa del cavallo
                self.line(cx + 3 * u, cy - 3 * u, cx + 5 * u, cy - 2 * u, 2, crine);
                self.poly(&[(cx + u, cy - 2 * u), (cx + 3 * u, cy - 2 * u), (cx + 4 * u, cy - 5 * u), (cx + 2 * u, cy - 6 * u), (cx, cy - 4 * u)], cavallo);
                self.line(cx + 3 * u, cy - 6 * u, cx + u, cy - 2 * u, 4, crine);
                self.poly(&[(cx + 2 * u, cy - 6 * u), (cx + 4 * u, cy - 5 * u), (cx + 6 * u, cy - 3 * u), (cx + 5 * u, cy - 2 * u), (cx + 3 * u, cy - 3 * u)], cavallo);
                self.poly(&[(cx + 3 * u, cy - 3 * u), (cx + 5 * u, cy - 2 * u), (cx + 4 * u, cy - u), (cx + 2 * u, cy - 2 * u)], cavallo_ombra);
                self.circle(cx + 4 * u, cy - 4 * u, 2, occhio);
                self.poly(&[(cx + 2 * u, cy - 6 * u), (cx + 2 * u + 2, cy - 7 * u), (cx + 3 * u, cy - 6 * u)], cavallo);
                // cavaliere ingrandito: busto con ombra, cintura, braccio con redini, testa, cappello con piuma
                self.poly(&[(cx - 3 * u / 2, cy - 5 * u), (cx + 3 * u / 2, cy - 5 * u), (cx + 3 * u / 2, cy - u), (cx - 3 * u / 2, cy - u)], veste);
                self.poly(&[(cx + u / 2, cy - 5 * u), (cx + 3 * u / 2, cy - 5 * u), (cx + 3 * u / 2, cy - u), (cx + u / 2, cy - u)], ombra);
                self.rect(cx - 3 * u / 2, cy - u, 3 * u, u / 2, oro);
                self.line(cx + 3 * u / 2, cy - 4 * u, cx + 3 * u, cy - 3 * u, u / 2 + 2, veste);
                self.mano_cuff(cx + 3 * u, cy - 3 * u, u / 2, pizzo, pelle);
                self.circle(cx - u, cy - 7 * u, u, crine);
                self.circle(cx + u, cy - 7 * u, u, crine);
                self.circle(cx, cy - 7 * u, u * 5 / 4, pelle);
                self.circle(cx + u / 2, cy - 6 * u, u / 2, pelle_ombra);
                self.volto(cx, cy - 7 * u, u * 5 / 4, occhio, pelle_ombra);
                self.poly(&[(cx - 3 * u / 2, cy - 8 * u), (cx + 3 * u / 2, cy - 8 * u), (cx + 3 * u / 2, cy - 9 * u), (cx - 3 * u / 2, cy - 9 * u)], RED);
                self.line(cx, cy - 9 * u, cx - u, cy - 11 * u, 4, veste);
            }
            _ => {
                // re: mantello azzurro con pieghe, veste rossa con ombra, ermellino, scettro, barba, corona
                self.poly(&[(cx - 3 * u, cy + 5 * u), (cx + 3 * u, cy + 5 * u), (cx + 2 * u, cy - 2 * u), (cx - 2 * u, cy - 2 * u)], BLUE);
                self.poly(&[(cx + u, cy + 5 * u), (cx + 3 * u, cy + 5 * u), (cx + 2 * u, cy - 2 * u), (cx + u, cy - 2 * u)], 0xFF0E1F5B);
                self.line(cx - 2 * u, cy - u, cx - 3 * u, cy + 5 * u, 2, 0xFF0E1F5B);
                self.line(cx + 2 * u, cy - u, cx + 3 * u, cy + 5 * u, 2, 0xFF0E1F5B);
                // pieghe del mantello
                self.line(cx - u, cy + u, cx - 2 * u, cy + 4 * u, 1, 0xFF0E1F5B);
                self.line(cx + u, cy + u, cx + 2 * u, cy + 4 * u, 1, 0xFF0E1F5B);
                self.poly(&[(cx - u, cy - 2 * u), (cx + u, cy - 2 * u), (cx + 2 * u, cy + 4 * u), (cx - 2 * u, cy + 4 * u)], RED);
                self.poly(&[(cx + u / 2, cy - 2 * u), (cx + u, cy - 2 * u), (cx + 2 * u, cy + 4 * u), (cx + u, cy + 4 * u)], ombra);
                self.rect(cx - u, cy - 2 * u, 2 * u, u / 2, oro);
                for k in 0..3 {
                    self.circle(cx, cy - u + k * u, 2, oro);
                }
                for y in (cy - u..cy + 4 * u).step_by(6) {
                    for x in [cx - u + 3, cx + u - 3] {
                        self.circle(x, y, 1, oro);
                    }
                }
                // ermellino: fascia bianca con piccole code nere
                self.rect(cx - 2 * u, cy + 4 * u - 2, 4 * u, u / 3, pizzo);
                for k in 0..5 {
                    self.circle(cx - 2 * u + k * u, cy + 4 * u + 2, 1, scuro);
                }
                // scettro in mano destra, mano sinistra al fianco
                self.line(cx + 2 * u, cy - u, cx + 3 * u, cy + 3 * u, 3, oro);
                self.mano_cuff(cx + 3 * u, cy + 3 * u, u / 3, pizzo, pelle);
                self.circle(cx + 3 * u, cy - u, 3, oro);
                self.line(cx - 2 * u, cy - u, cx - 3 * u, cy + u, u / 2, RED);
                self.mano_cuff(cx - 3 * u, cy + u + 2, u / 3, pizzo, pelle);
                // testa con barba e baffi, occhi, corona
                self.circle(cx, cy - 4 * u, u, pelle);
                self.circle(cx + u / 2, cy - 3 * u, u / 2, pelle_ombra);
                self.poly(&[(cx - u, cy - 4 * u), (cx + u, cy - 4 * u), (cx + u / 2, cy - 2 * u), (cx - u / 2, cy - 2 * u)], crine);
                self.line(cx - u / 2, cy - 3 * u + 3, cx + u / 2, cy - 3 * u + 3, 2, crine);
                self.volto(cx, cy - 4 * u, u, occhio, pelle_ombra);
                self.poly(&[(cx - u, cy - 6 * u), (cx - u, cy - 8 * u), (cx - u / 2, cy - 7 * u), (cx, cy - 8 * u), (cx + u / 2, cy - 7 * u), (cx + u, cy - 8 * u), (cx + u, cy - 6 * u)], oro);
                self.circle(cx, cy - 7 * u, 2, RED);
                // spada al fianco con elsa
                self.line(cx + 2 * u + 4, cy + u, cx + 4 * u, cy + 5 * u, 3, 0xFFE0E0E0);
                self.rect(cx + 2 * u - 2, cy + u - 4, u + 4, 4, oro);
            }
        }
        // medaglione del seme in alto a destra
        self.suit(cx + 3 * u, cy - 5 * u, u / 2 + 2, true, s);
    }

    /// Carta CW x CH. `up` = faccia in su, `sel` = bordo evidenziato.
    pub fn card(&mut self, x: i32, y: i32, c: Card, napoli: bool, up: bool, sel: bool) {
        if sel {
            self.glow(x, y, CW, CH, YEL);
        }
        self.shadow(x, y, CW, CH);
        if !up {
            self.rect(x, y, CW, CH, BACK);
            self.frame(x + 8, y + 8, CW - 16, CH - 16, 3, 0xFF8AA4E0);
            self.rect_a(x + 14, y + 14, CW - 28, CH - 28, 0xFFFFFFFF, 40);
            return;
        }
        self.rect(x, y, CW, CH, WHITE);
        self.frame(x, y, CW, CH, 2, INK);
        let col = suit_color(napoli, c.s);
        self.text(x + 10, y + 10, rank_str(c.r, napoli), 30, col);
        if napoli && c.r >= 8 {
            self.figura(x + CW / 2, y + CH / 2 + 14, c.r, c.s);
        } else {
            self.suit(x + CW / 2, y + CH / 2, 36, napoli, c.s);
        }
        self.suit(x + 20, y + 58, 10, napoli, c.s);
    }
}

/// Mescola due colori ARGB: `a` = peso di `s` (0..255).
/// Versione più scura del colore (metà di ogni canale), per le ombre.
pub fn dark(c: u32) -> u32 {
    0xFF00_0000 | ((c & 0x00FF_FFFF) >> 1 & 0x007F_7F7F)
}

pub fn mix(d: u32, s: u32, a: u32) -> u32 {
    let ch = |sh: u32| {
        let (x, y) = ((d >> sh) & 255, (s >> sh) & 255);
        ((x * (255 - a) + y * a) / 255) << sh
    };
    0xFF00_0000 | ch(16) | ch(8) | ch(0)
}

/// Numero con eventuale ".5" (usato dal Sette e mezzo, valori in metà punti).
pub fn sum_text(p: &mut Pic, x: i32, y: i32, half: u32, h: i32, c: u32) {
    let mut b = [0u8; 12];
    let s = itoa((half / 2) as i32, &mut b);
    p.text(x, y, s, h, c);
    if half % 2 == 1 {
        let w = text_w(s, h);
        p.text(x + w, y, ".5", h, c);
    }
}

#[derive(Clone, Copy)]
pub struct Hit {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    a: u32,
    k: bool,
}

/// Punti cliccabili del frame corrente. Si ricostruisce a ogni `draw`.
/// Tastiera: `next`/`prev` cambiano il fuoco, `fire` dà l'azione del fuoco.
pub struct Ui {
    hits: [Hit; 128],
    n: usize,
    focus: usize,
}

impl Ui {
    pub const fn new() -> Self {
        Self { hits: [Hit { x: 0, y: 0, w: 0, h: 0, a: 0, k: true }; 128], n: 0, focus: 0 }
    }
    pub fn reset(&mut self) {
        self.n = 0;
    }
    pub fn hit(&mut self, x: i32, y: i32, w: i32, h: i32, a: u32) {
        if self.n < self.hits.len() {
            self.hits[self.n] = Hit { x, y, w, h, a, k: true };
            self.n += 1;
        }
    }
    pub fn button(&mut self, p: &mut Pic, x: i32, y: i32, w: i32, h: i32, a: u32, label: &str, on: bool) {
        p.rect(x, y, w, h, if on { BTN } else { GREY });
        p.frame(x, y, w, h, 3, WHITE);
        let n = label.len().max(1) as i32;
        let sz = (h / 2).min(40).min((w - 16) / n).max(8);
        p.ctext(x, y, w, h, label, sz, WHITE);
        if on {
            self.hit(x, y, w, h, a);
        }
    }
    /// Pulsante solo mouse (es. nuova partita): non prende il fuoco da tastiera.
    pub fn mouse_button(&mut self, p: &mut Pic, x: i32, y: i32, w: i32, h: i32, a: u32, label: &str) {
        let n = self.n;
        self.button(p, x, y, w, h, a, label, true);
        if self.n > n {
            self.hits[n].k = false;
        }
    }
    /// Azione sotto il punto (coordinate logiche); vince il punto disegnato per ultimo.
    pub fn click(&self, x: i32, y: i32) -> Option<u32> {
        (0..self.n).rev().map(|i| self.hits[i]).find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h).map(|h| h.a)
    }
    pub fn next(&mut self) {
        for _ in 0..self.n {
            self.focus = (self.focus + 1) % self.n;
            if self.hits[self.focus].k { break; }
        }
    }
    pub fn prev(&mut self) {
        for _ in 0..self.n {
            self.focus = (self.focus + self.n - 1) % self.n;
            if self.hits[self.focus].k { break; }
        }
    }
    pub fn fire(&self) -> Option<u32> {
        if self.focus < self.n && self.hits[self.focus].k { Some(self.hits[self.focus].a) } else { None }
    }
    pub fn focus_frame(&self, p: &mut Pic) {
        if self.focus < self.n && self.hits[self.focus].k {
            let h = self.hits[self.focus];
            p.frame(h.x - 4, h.y - 4, h.w + 8, h.h + 8, 4, YEL);
        }
    }
}

/// Barra superiore: titolo, stato e pulsante nuova partita.
pub fn topbar(p: &mut Pic, ui: &mut Ui, title: &str, status: &str) {
    p.rect(0, 0, W, 64, DARK);
    p.text(30, 16, title, 32, WHITE);
    p.text(420, 20, status, 26, YEL);
    ui.mouse_button(p, W - 300, 12, 260, 44, NEW, "NUOVA PARTITA");
}
