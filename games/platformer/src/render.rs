//! Rendering vettoriale su framebuffer ARGB. Ogni oggetto è un insieme di poligoni, archi ed ellissi
//! espressi in unità di 1/16 px logico (vista VIEW_W×VIEW_H). La rasterizzazione avviene alla
//! risoluzione di uscita, con antialiasing a 4 sotto-righe. Legge lo stato, non lo modifica.
use crate::levels::LEVELS;
use crate::*;
use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;
use haiku_gui::vfont;

/// Larghezza massima del buffer (px fisici).
const MAXW: usize = 1920;
/// Coseno e seno a 16 passi (×256), da 0°, in senso orario sullo schermo.
const COS: [i32; 16] = [256, 236, 181, 98, 0, -98, -181, -236, -256, -236, -181, -98, 0, 98, 181, 236];
const SIN: [i32; 16] = [0, 98, 181, 236, 256, 236, 181, 98, 0, -98, -181, -236, -256, -236, -181, -98];

const DUST: u32 = 0xFFE8E0D0;

/// Colori di un'ambientazione: cielo, sole, piani lontani, terreno, mattoni.
pub struct Pal {
    pub id: u32,
    pub sky_top: u32,
    pub sky_bot: u32,
    pub sun: u32,
    pub sun_halo: u32,
    pub mount_far: u32,
    pub cloud_far: u32,
    pub hill_far: u32,
    pub hill: u32,
    pub bush: u32,
    pub cloud: u32,
    pub grass: u32,
    pub dirt: u32,
    pub seam: u32,
    pub brick: u32,
    pub mortar: u32,
}

/// Ambientazioni (indice come in `levels::ENV`): prato, grotta, deserto, neve, cielo.
pub const PALS: [Pal; 5] = [
    Pal { id: 0, sky_top: 0xFF2E4A5C, sky_bot: 0xFFF2C47E, sun: 0xFFFFE070, sun_halo: 0xFFFFF4B8,
        mount_far: 0xFF6F7F8C, cloud_far: 0xFFB8D4EA, hill_far: 0xFF3E5450, hill: 0xFF4F6B3A,
        bush: 0xFF2F7A2C, cloud: 0xFFF8FCFF, grass: 0xFF7FA34A, dirt: 0xFF6B4A2E, seam: 0xFF6E4420,
        brick: 0xFFB5523B, mortar: 0xFF7A3322 },
    Pal { id: 1, sky_top: 0xFF161A26, sky_bot: 0xFF3A4A5E, sun: 0xFF8FD8E8, sun_halo: 0xFF2E4E5C,
        mount_far: 0xFF2B3340, cloud_far: 0xFF4A5A70, hill_far: 0xFF232A36, hill: 0xFF2F3A44,
        bush: 0xFF3D5A4A, cloud: 0xFF55657A, grass: 0xFF6E8A5A, dirt: 0xFF4A4650, seam: 0xFF383442,
        brick: 0xFF7A6F66, mortar: 0xFF4E4842 },
    Pal { id: 2, sky_top: 0xFF3D8FD0, sky_bot: 0xFFFFD58A, sun: 0xFFFFF0A0, sun_halo: 0xFFFFF6CC,
        mount_far: 0xFFC9A36B, cloud_far: 0xFFFFF6E0, hill_far: 0xFFD9B77E, hill: 0xFFB8925A,
        bush: 0xFF6E9A3C, cloud: 0xFFFFF6E0, grass: 0xFFE3C17A, dirt: 0xFFC79A5B, seam: 0xFFA67C45,
        brick: 0xFFD08A4A, mortar: 0xFF9C6230 },
    Pal { id: 3, sky_top: 0xFF6FA8D8, sky_bot: 0xFFE8F4FF, sun: 0xFFFFFFFF, sun_halo: 0xFFF0F8FF,
        mount_far: 0xFFAFC6DA, cloud_far: 0xFFEAF4FF, hill_far: 0xFFD6E6F2, hill: 0xFFEAF3FA,
        bush: 0xFFCFE3F0, cloud: 0xFFFFFFFF, grass: 0xFFF4FAFF, dirt: 0xFF5E7A90, seam: 0xFF4A6278,
        brick: 0xFF8FB4CF, mortar: 0xFF6A8AA2 },
    Pal { id: 4, sky_top: 0xFF2A1F5C, sky_bot: 0xFFE07A5F, sun: 0xFFEEEFFF, sun_halo: 0xFF8E86B8,
        mount_far: 0xFF4B3B73, cloud_far: 0xFF8E6AA8, hill_far: 0xFF5E4E8A, hill: 0xFF6D5BA0,
        bush: 0xFF3F7F7F, cloud: 0xFFFFD6E8, grass: 0xFFA78BFA, dirt: 0xFF5A4A7A, seam: 0xFF463A66,
        brick: 0xFFC9A0DC, mortar: 0xFF8A6FB0 },
];
const QUEST: u32 = 0xFFF2B233;
const QUEST_IN: u32 = 0xFFFFD76A;
const INK: u32 = 0xFF2A1A0A;
const USED: u32 = 0xFF6E5A4A;
const COIN: u32 = 0xFFC9A227;
const COIN_IN: u32 = 0xFFF0D27A;
const LANTERN: u32 = 0xFFFFE08A;
const FLAG: u32 = 0xFF2E8B57;
const POLE: u32 = 0xFFEEEEEE;
const FUNGO_CAP: u32 = 0xFF5B7A2A;
const FUNGO_BODY: u32 = 0xFFD9B77A;
const MUSH_CAP: u32 = 0xFFE03C31;
const MUSH_STEM: u32 = 0xFFF5E6C8;
const STAR_C: u32 = 0xFFFFE94D;
const WHITE: u32 = 0xFFFFFFFF;
const BLACK: u32 = 0xFF111111;
const CAP: u32 = 0xFF2F8F86;
const SHIRT: u32 = 0xFF2F8F86;
const OVERALL: u32 = 0xFF3B4A5A;
const SKIN: u32 = 0xFFF2C29B;
const SHOE: u32 = 0xFF5A2D0C;
const MOUSTACHE: u32 = 0xFF4A2A10;
const HUD_BG: u32 = 0xFF101820;
const PATH: u32 = 0xFF7A5B3A;
const NODE_ON: u32 = 0xFF4CAF50;
const NODE_OFF: u32 = 0xFF5B6470;
const TEXT_SZ: i32 = 10;

/// Logico intero → unità di 1/16 px.
pub const fn p(v: i32) -> i32 {
    v * 16
}

fn argb(t: Tok) -> u32 {
    0xFF00_0000 | t.rgb()
}

/// Mescola il colore `c` sul pixel `d` con copertura `a` (0..=255), canale per canale.
fn mix_px(d: u32, c: u32, a: u32) -> u32 {
    let mix = |sh: u32| (((c >> sh) & 255) * a + ((d >> sh) & 255) * (255 - a)) / 255 << sh;
    0xFF00_0000 | mix(16) | mix(8) | mix(0)
}

fn isqrt(n: i64) -> i64 {
    if n < 2 {
        return n;
    }
    let (mut x, mut y) = (n, (n + 1) / 2);
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// Framebuffer con mappa logico→device: la vista logica è centrata e adattata, bordi neri.
pub struct Fb<'a> {
    buf: &'a mut [u32],
    w: i32,
    h: i32,
    /// Px device per px logico, in unità 1/65536.
    sc: i64,
    ox: i32,
    oy: i32,
    /// Copertura di bordo e differenza interna della riga corrente (si azzerano a fine riga).
    cov: [u16; MAXW + 2],
    diff: [i32; MAXW + 2],
    /// Area di vista in device px, unità 1/16: il resto viene tagliato da `bars`.
    vx0: i32,
    vx1: i32,
    vy0: i32,
    vy1: i32,
    /// Sottorighe campionate per riga device nei poligoni (default 4; 1 per i piani lontani).
    nsub: i32,
}

impl<'a> Fb<'a> {
    pub fn new(buf: &'a mut [u32], w: usize, h: usize) -> Fb<'a> {
        assert!(w <= MAXW && buf.len() == w * h);
        let (wi, hi) = (w as i64, h as i64);
        let sc = (wi * 65536 / VIEW_W as i64).min(hi * 65536 / VIEW_H as i64);
        let ox = (wi - VIEW_W as i64 * sc / 65536) / 2;
        let oy = (hi - VIEW_H as i64 * sc / 65536) / 2;
        Fb { buf, w: w as i32, h: h as i32, sc, ox: ox as i32, oy: oy as i32, cov: [0; MAXW + 2], diff: [0; MAXW + 2],
            vx0: ox as i32 * 16,
            vx1: (ox as i64 + VIEW_W as i64 * sc / 65536) as i32 * 16,
            vy0: oy as i32,
            vy1: (oy as i64 + VIEW_H as i64 * sc / 65536) as i32,
            nsub: 4,
        }
    }

    /// Imposta il numero di sottorighe per i poligoni (divisore di 16: 1, 2, 4, 8, 16).
    pub fn with_subrows(mut self, n: i32) -> Self {
        assert!(n >= 1 && n <= 16 && 16 % n == 0);
        self.nsub = n;
        self
    }

    pub fn clear(&mut self, c: u32) {
        self.buf.iter_mut().for_each(|p| *p = c);
    }

    /// Pulisce i bordi fuori dalla vista logica (sfondo e colline non escono).
    pub fn bars(&mut self) {
        let x1 = self.ox + (VIEW_W as i64 * self.sc / 65536) as i32;
        let y1 = self.oy + (VIEW_H as i64 * self.sc / 65536) as i32;
        let (w, h) = (self.w, self.h);
        self.fill_dev(0, 0, self.ox, h, 0xFF000000);
        self.fill_dev(x1, 0, w, h, 0xFF000000);
        self.fill_dev(0, 0, w, self.oy, 0xFF000000);
        self.fill_dev(0, y1, w, h, 0xFF000000);
    }

    /// Attenua tutto il fotogramma (sfondo dei menu): metà luminosità.
    pub fn darken(&mut self) {
        self.buf.iter_mut().for_each(|p| *p = 0xFF00_0000 | ((*p >> 1) & 0x007F_7F7F));
    }

    /// Logico in unità 1/16 px → device in unità 1/16 px.
    fn q(&self, x: i32, y: i32) -> (i32, i32) {
        (
            (self.ox as i64 * 16 + x as i64 * self.sc / 65536) as i32,
            (self.oy as i64 * 16 + y as i64 * self.sc / 65536) as i32,
        )
    }

    /// Logico intero → device intero (per difetto: i bordi di tile e rettangoli combaciano).
    fn d(&self, x: i32, y: i32) -> (i32, i32) {
        let (a, b) = self.q(x * 16, y * 16);
        (a >> 4, b >> 4)
    }

    fn fill_dev(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u32) {
        for y in y0.max(0)..y1.min(self.h) {
            let row = (y * self.w) as usize;
            for x in x0.max(0)..x1.min(self.w) {
                self.buf[row + x as usize] = c;
            }
        }
    }

    /// Mescola il colore `c` sul pixel device (x, y) con copertura `a` (0..=255).
    fn px(&mut self, x: i32, y: i32, a: u32, c: u32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a == 0 {
            return;
        }
        let i = (y * self.w + x) as usize;
        if a >= 255 {
            self.buf[i] = c;
            return;
        }
        self.buf[i] = mix_px(self.buf[i], c, a);
    }

    /// Rettangolo logico intero pieno.
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let (x0, y0) = self.d(x, y);
        let (x1, y1) = self.d(x + w, y + h);
        self.fill_dev(x0, y0, x1, y1, c);
    }

    /// Poligono pieno (regola pari) con antialiasing; vertici in unità 1/16 logiche.
    pub fn poly(&mut self, pts: &[(i32, i32)], c: u32) {
        let mut v = [(0i32, 0i32); 40];
        let n = pts.len().min(v.len());
        for i in 0..n {
            v[i] = self.q(pts[i].0, pts[i].1);
        }
        self.poly_dev(&v[..n], c);
    }

    fn poly_dev(&mut self, v: &[(i32, i32)], c: u32) {
        let n = v.len();
        if n < 3 {
            return;
        }
        let ymin = v.iter().map(|q| q.1).min().unwrap_or(0);
        let ymax = v.iter().map(|q| q.1).max().unwrap_or(0);
        let xmin = v.iter().map(|q| q.0).min().unwrap_or(0);
        let xmax = v.iter().map(|q| q.0).max().unwrap_or(0);
        let wd = self.w;
        let (cx0, cx1) = (self.vx0, self.vx1.min(wd * 16));
        // Scarto per bounding box: le intersezioni stanno tra xmin e xmax, quindi uno
        // poligono fuori a sinistra o a destra non produce span visibili.
        if xmax <= cx0 || xmin >= cx1 {
            return;
        }
        let step = 16 / self.nsub;
        let wsub = (256 / self.nsub) as i32;
        for row in (ymin >> 4).max(self.vy0)..((ymax + 15) >> 4).min(self.vy1) {
            let (mut lo, mut hi) = (wd, -1);
            for k in 0..self.nsub {
                let sy = row * 16 + step / 2 + k * step;
                let mut xs = [0i32; 32];
                let mut m = 0;
                for i in 0..n {
                    let (a, b) = (v[i], v[(i + 1) % n]);
                    if (a.1 <= sy) != (b.1 <= sy) {
                        let x = a.0 as i64 + (sy - a.1) as i64 * (b.0 - a.0) as i64 / (b.1 - a.1) as i64;
                        if m < xs.len() {
                            xs[m] = x as i32;
                            m += 1;
                        }
                    }
                }
                xs[..m].sort_unstable();
                for j in (0..m & !1).step_by(2) {
                    let (xl, xr) = (xs[j].max(cx0), xs[j + 1].min(cx1));
                    if xr <= xl {
                        continue;
                    }
                    // Copertura in quarti di pixel per sottoriga: pixel parziali agli estremi,
                    // pieni nel mezzo (differenza prefissa, O(1) per span).
                    let (pl, pr) = (xl >> 4, xr >> 4);
                    let (fl, fr) = (xl & 15, xr & 15);
                    lo = lo.min(pl);
                    hi = hi.max(pr);
                    if pl == pr {
                        self.cov[pl as usize] += ((fr - fl) * step) as u16;
                    } else {
                        self.cov[pl as usize] += ((16 - fl) * step) as u16;
                        self.diff[pl as usize + 1] += wsub;
                        self.diff[pr as usize] -= wsub;
                        if fr > 0 {
                            self.cov[pr as usize] += (fr * step) as u16;
                        }
                    }
                }
            }
            let mut run = 0i32;
            for px in lo..=hi {
                let i = px as usize;
                run += self.diff[i];
                self.diff[i] = 0;
                let a = (self.cov[i] as i32 + run).min(255) as u32;
                self.cov[i] = 0;
                self.px(px, row, a, c);
            }
        }
    }

    /// Ellisse con centro (cx, cy) e raggi (rx, ry); archi da indice `a0` ad `a1` (0..16, un passo = 22.5°).
    pub fn arc(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, a0: i32, a1: i32, c: u32) {
        let mut v = [(0i32, 0i32); 17];
        let mut n = 0;
        for i in a0..=a1 {
            let k = (i & 15) as usize;
            v[n] = (cx + rx * COS[k] / 256, cy + ry * SIN[k] / 256);
            n += 1;
        }
        self.poly(&v[..n], c);
    }

    pub fn disc(&mut self, cx: i32, cy: i32, r: i32, c: u32) {
        self.arc(cx, cy, r, r, 0, 15, c);
    }

    pub fn ell(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, c: u32) {
        self.arc(cx, cy, rx, ry, 0, 15, c);
    }

    /// Settore d'anello fra raggi `ro` (esterno) e `ri` (interno), archi `a0..=a1`.
    pub fn ring(&mut self, cx: i32, cy: i32, ro: i32, ri: i32, a0: i32, a1: i32, c: u32) {
        let mut v = [(0i32, 0i32); 34];
        let mut n = 0;
        for i in a0..=a1 {
            let k = (i & 15) as usize;
            v[n] = (cx + ro * COS[k] / 256, cy + ro * SIN[k] / 256);
            n += 1;
        }
        for i in (a0..=a1).rev() {
            let k = (i & 15) as usize;
            v[n] = (cx + ri * COS[k] / 256, cy + ri * SIN[k] / 256);
            n += 1;
        }
        self.poly(&v[..n], c);
    }

    /// Rettangolo con angoli arrotondati di raggio `r` (unità 1/16).
    pub fn rrect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
        let mut v = [(0i32, 0i32); 20];
        let mut n = 0;
        for (cx, cy, a0) in [(x + r, y + r, 8), (x + w - r, y + r, 12), (x + w - r, y + h - r, 0), (x + r, y + h - r, 4)] {
            for k in 0..=4 {
                let i = ((a0 + k) & 15) as usize;
                v[n] = (cx + r * COS[i] / 256, cy + r * SIN[i] / 256);
                n += 1;
            }
        }
        self.poly(&v, c);
    }

    /// Segmento di spessore `w` (unità 1/16) come quadrilatero.
    pub fn seg(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, w: i32, c: u32) {
        let (dx, dy) = ((x2 - x1) as i64, (y2 - y1) as i64);
        let len = isqrt(dx * dx + dy * dy).max(1);
        let (nx, ny) = ((-dy * w as i64 / 2 / len) as i32, (dx * w as i64 / 2 / len) as i32);
        self.poly(&[(x1 + nx, y1 + ny), (x2 + nx, y2 + ny), (x2 - nx, y2 - ny), (x1 - nx, y1 - ny)], c);
    }
}

/// Adattatore: `vfont` scrive i pixel direttamente alle coordinate device.
struct Dev<'a, 'b>(&'a mut Fb<'b>);

impl Canvas for Dev<'_, '_> {
    fn fill(&mut self, r: Rect, t: Tok) {
        self.0.fill_dev(r.x, r.y, r.x + r.w, r.y + r.h, argb(t));
    }
    fn text(&mut self, _x: i32, _y: i32, _s: &str, _t: Tok) {}
    fn blend(&mut self, x: i32, y: i32, a: u8, t: Tok) {
        self.0.px(x, y, a as u32, argb(t));
    }
}

impl Canvas for Fb<'_> {
    fn fill(&mut self, r: Rect, t: Tok) {
        self.rect(r.x, r.y, r.w, r.h, argb(t));
    }
    fn text(&mut self, x: i32, y: i32, s: &str, t: Tok) {
        self.vtext(x, y, TEXT_SZ, s, t);
    }
    fn smooth(&self) -> bool {
        true
    }
    fn rect_rounded(&mut self, r: Rect, rad: i32, t: Tok) {
        self.rrect(p(r.x), p(r.y), p(r.w), p(r.h), p(rad), argb(t));
    }
    fn poly(&mut self, pts: &[(i32, i32)], t: Tok) {
        let mut v = [(0i32, 0i32); 40];
        let n = pts.len().min(v.len());
        for i in 0..n {
            v[i] = (p(pts[i].0), p(pts[i].1));
        }
        Fb::poly(self, &v[..n], argb(t));
    }
    /// Testo vettoriale a `size` px logici: i contorni sono rasterizzati alla risoluzione di uscita.
    fn vtext(&mut self, x: i32, y: i32, size: i32, s: &str, t: Tok) -> i32
    where
        Self: Sized,
    {
        let (dx, dy) = self.d(x, y);
        let ds = (size as i64 * self.sc / 65536) as i32;
        let w = vfont::draw_text(&mut Dev(&mut *self), dx, dy, ds, s, t);
        (w as i64 * 65536 / self.sc) as i32
    }
}

/// Periodi (px logici) delle montagne e delle colline lontane.
const MOUNT_P: i32 = 140;
const HILL_P: i32 = 120;
const MOUNT_LEN: usize = MOUNT_P as usize * VIEW_H as usize;
const HILL_LEN: usize = HILL_P as usize * VIEW_H as usize;
/// Coda dello scratch: marcatore di cache pronta, striscia montagne (cielo incluso), striscia colline.
const CACHE_LEN: usize = 1 + MOUNT_LEN + HILL_LEN;
const CACHE_READY: u32 = 0x4641_5243;

/// Pixel del buffer di appoggio a metà risoluzione per i piani lontani, cache inclusa in coda.
pub fn scratch_len(w: usize, h: usize) -> usize {
    ((w + 1) / 2) * ((h + 1) / 2) + CACHE_LEN
}

/// Disegna lo stato corrente di `g` nel buffer `w`×`h` (ARGB).
/// `scratch` deve avere almeno `scratch_len(w, h)` pixel: vi vengono disegnati
/// i piani lontani a metà risoluzione, poi ingranditi nel buffer di uscita.
pub fn draw(g: &Game, buf: &mut [u32], scratch: &mut [u32], w: usize, h: usize) {
    if g.state == State::Map {
        let mut c = Fb::new(buf, w, h);
        c.clear(0xFF000000);
        draw_map(g, &mut c, &PALS[0]);
        c.bars();
        return;
    }
    let pal = &PALS[crate::levels::ENV.get(g.world).copied().unwrap_or(0) as usize];
    let (hw, hh) = ((w + 1) / 2, (h + 1) / 2);
    let (far_buf, rest) = scratch.split_at_mut(hw * hh);
    {
        let mut far = Fb::new(far_buf, hw, hh).with_subrows(1);
        backdrop_far_cached(&mut far, &mut rest[..CACHE_LEN], g.cam_x, pal);
    }
    upscale2(buf, w, h, far_buf, hw);
    let mut c = Fb::new(buf, w, h);
    world(g, &mut c, pal);
    c.bars();
    hud(g, &mut c);
    match g.state {
        State::Clear => banner(&mut c, FLAG, "LIVELLO SUPERATO"),
        State::Over => banner(&mut c, MUSH_CAP, "GAME OVER"),
        State::Won => banner(&mut c, STAR_C, "VITTORIA"),
        _ => {}
    }
}

fn lerp(a: u32, b: u32, t: u32) -> u32 {
    let ch = |s: u32| ((a >> s & 255) * (255 - t) + (b >> s & 255) * t) / 255 << s;
    0xFF00_0000 | ch(16) | ch(8) | ch(0)
}

fn sky(c: &mut Fb, pal: &Pal) {
    for i in 0..48 {
        c.rect(0, i * 5, VIEW_W, 5, lerp(pal.sky_top, pal.sky_bot, i as u32 * 255 / 47));
    }
}

/// Nuvola a tre sfere su base ellittica.
fn cloud(c: &mut Fb, x: i32, y: i32, col: u32) {
    c.ell(p(x), p(y + 2), p(20), p(5), col);
    c.disc(p(x + 9), p(y - 3), p(9), col);
    c.disc(p(x + 22), p(y), p(7), col);
}

/// Copia `src` (larghezza `sw`, metà risoluzione) nel buffer `w`×`h` raddoppiando i pixel.
fn upscale2(dst: &mut [u32], w: usize, h: usize, src: &[u32], sw: usize) {
    for y in 0..h {
        let srow = &src[(y / 2) * sw..(y / 2) * sw + sw];
        let drow = &mut dst[y * w..y * w + w];
        for (x, d) in drow.iter_mut().enumerate() {
            *d = srow[x / 2];
        }
    }
}

/// Piani lontani (a metà risoluzione): cielo, sole, montagne, nuvole lontane, colline lontane.
fn backdrop_far(c: &mut Fb, cam: i32, pal: &Pal) {
    sky(c, pal);
    c.disc(p(206), p(48), p(30), pal.sun_halo);
    c.disc(p(206), p(48), p(18), pal.sun);
    for k in -1..5 {
        let x = k * 140 + 70 - (cam / 6).rem_euclid(140);
        c.ell(p(x), p(190), p(90), p(60), pal.mount_far);
    }
    for k in 0..6 {
        let x = (k * 75 - cam / 5).rem_euclid(VIEW_W + 140) - 70;
        cloud(c, x, 26 + (k % 2) * 14, pal.cloud_far);
    }
    for k in -1..6 {
        let x = k * 120 + 60 - (cam / 4).rem_euclid(120);
        c.ell(p(x), p(200), p(70), p(48), pal.hill_far);
    }
}

/// Fb su una striscia `w`×VIEW_H con mappa identità (logico = colonna/riga della striscia).
fn strip_fb(buf: &mut [u32], w: usize) -> Fb<'_> {
    Fb {
        buf,
        w: w as i32,
        h: VIEW_H,
        sc: 65536,
        ox: 0,
        oy: 0,
        cov: [0; MAXW + 2],
        diff: [0; MAXW + 2],
        vx0: 0,
        vx1: w as i32 * 16,
        vy0: 0,
        vy1: VIEW_H,
        nsub: 4,
    }
}

/// Costruisce una volta le strisce periodiche (sul cielo) di montagne e colline lontane.
/// Si disegnano le ellissi vicine al periodo (k = -1..=1): la striscia è esattamente periodica,
/// senza bisogno di copie ai bordi.
fn far_cache_ready(cache: &mut [u32], pal: &Pal) {
    if cache[0] == CACHE_READY ^ pal.id {
        return;
    }
    let (mount, hill) = cache[1..].split_at_mut(MOUNT_LEN);
    {
        let mut m = strip_fb(mount, MOUNT_P as usize);
        sky(&mut m, pal);
        for k in -1..2 {
            m.ell(p(70 + MOUNT_P * k), p(190), p(90), p(60), pal.mount_far);
        }
    }
    {
        // Copertura delle colline in bianco su nero: il valore R (= G = B) è l'alfa del pixel.
        hill.fill(0);
        let mut hf = strip_fb(hill, HILL_P as usize);
        for k in -1..2 {
            hf.ell(p(60 + HILL_P * k), p(200), p(70), p(48), 0xFFFF_FFFF);
        }
    }
    cache[0] = CACHE_READY ^ pal.id;
}

/// Passa su `dst` (lunghezza qualsiasi) dalla striscia periodica `src` a partire dalla fase `start`:
/// `f(offset_dst, offset_src, n)` per ogni tratto contiguo, senza cuciture.
fn for_segments(dst_len: usize, period: usize, start: usize, mut f: impl FnMut(usize, usize, usize)) {
    let (mut i, mut s) = (0, start);
    while i < dst_len {
        let n = (period - s).min(dst_len - i);
        f(i, s, n);
        i += n;
        s = 0;
    }
}

/// Come `backdrop_far`, ma montagne (cielo incluso) e colline si prendono dalla cache periodica.
/// Le colline sono una copertura antialias: si mescolano sul pixel sottostante come `Fb::px`, quindi
/// i bordi restano corretti sopra le montagne. Con scala non intera del buffer si ricade su `backdrop_far`.
fn backdrop_far_cached(c: &mut Fb, cache: &mut [u32], cam: i32, pal: &Pal) {
    if c.sc != 65536 {
        return backdrop_far(c, cam, pal);
    }
    far_cache_ready(cache, pal);
    let (mount, hill) = cache[1..].split_at(MOUNT_LEN);
    let om = (cam / 6).rem_euclid(MOUNT_P) as usize;
    let oh = (cam / 4).rem_euclid(HILL_P) as usize;
    let (ox, oy, w) = (c.ox as usize, c.oy as usize, c.w as usize);
    let (vw, mp, hp) = (VIEW_W as usize, MOUNT_P as usize, HILL_P as usize);
    for y in 0..VIEW_H as usize {
        let r = (oy + y) * w + ox;
        let src = &mount[y * mp..(y + 1) * mp];
        for_segments(vw, mp, om, |i, s, n| c.buf[r + i..r + i + n].copy_from_slice(&src[s..s + n]));
    }
    c.disc(p(206), p(48), p(30), pal.sun_halo);
    c.disc(p(206), p(48), p(18), pal.sun);
    for k in 0..6 {
        let x = (k * 75 - cam / 5).rem_euclid(VIEW_W + 140) - 70;
        cloud(c, x, 26 + (k % 2) * 14, pal.cloud_far);
    }
    for y in 0..VIEW_H as usize {
        let r = (oy + y) * w + ox;
        let src = &hill[y * hp..(y + 1) * hp];
        for_segments(vw, hp, oh, |i, s, n| {
            for (dp, &v) in c.buf[r + i..r + i + n].iter_mut().zip(&src[s..s + n]) {
                let a = v & 255;
                if a >= 255 {
                    *dp = pal.hill_far;
                } else if a != 0 {
                    *dp = mix_px(*dp, pal.hill_far, a);
                }
            }
        });
    }
}

/// Piani vicini (a piena risoluzione): colline, cespugli, nuvole.
fn backdrop_near(c: &mut Fb, cam: i32, pal: &Pal) {
    for k in -1..5 {
        let x = k * 100 + 30 - (cam / 3).rem_euclid(100);
        c.ell(p(x), p(206), p(50), p(36), pal.hill);
    }
    for k in -1..10 {
        let x = k * 56 + 20 - (cam * 4 / 5).rem_euclid(56);
        c.ell(p(x), p(186), p(18), p(12), pal.bush);
    }
    for k in 0..5 {
        let x = (k * 90 - cam * 3 / 10).rem_euclid(VIEW_W + 120) - 60;
        cloud(c, x, 28 + (k % 3) * 18, pal.cloud);
    }
}

fn world(g: &Game, c: &mut Fb, pal: &Pal) {
    let cam = g.cam_x;
    backdrop_near(c, cam, pal);
    tiles(g, c, pal);
    for m in g.mobs.iter().filter(|m| m.alive) {
        let (x, y) = (m.b.x / SUB - cam, m.b.y / SUB);
        match m.kind {
            MobKind::Fungo => fungo(c, x, y, (g.frame / 8 % 2) as i32),
            MobKind::Mushroom => mushroom(c, x, y),
            MobKind::Star => star(c, p(x + 7), p(y + 7), p(7), (g.frame / 3 % 16) as i32),
        }
    }
    player(g, c);
}

fn tiles(g: &Game, c: &mut Fb, pal: &Pal) {
    let cam = g.cam_x;
    let lvl = &g.lvl;
    let tx0 = cam / TILE;
    let tx1 = ((cam + VIEW_W) / TILE + 1).min(lvl.w as i32);
    for ty in 0..lvl.h as i32 {
        for tx in tx0..tx1 {
            let (x, y) = (tx * TILE - cam, ty * TILE);
            match lvl.tile(tx, ty) {
                Tile::Ground => {
                    c.rect(x, y, TILE, TILE, pal.dirt);
                    if !lvl.solid(tx, ty - 1) {
                        c.rect(x, y, TILE, 3, pal.grass);
                    }
                    c.rect(x, y + 9, TILE, 1, pal.seam);
                    c.rect(x + 8, y + 10, 1, 6, pal.seam);
                }
                Tile::Brick => {
                    c.rect(x, y, TILE, TILE, pal.brick);
                    c.rect(x, y + 7, TILE, 1, pal.mortar);
                    c.rect(x + 7, y, 1, 7, pal.mortar);
                    c.rect(x + 3, y + 8, 1, 8, pal.mortar);
                    c.rect(x + 11, y + 8, 1, 8, pal.mortar);
                }
                Tile::Question(_) => {
                    c.rrect(p(x), p(y), p(16), p(16), p(2), QUEST);
                    c.rrect(p(x + 2), p(y + 2), p(12), p(12), p(1), QUEST_IN);
                    c.ring(p(x + 8), p(y + 6), p(3) + 8, p(2), 8, 16, INK);
                    c.seg(p(x + 8), p(y + 3), p(x + 8), p(y + 10), p(2), INK);
                    c.disc(p(x + 8), p(y + 12) + 4, p(1) + 4, INK);
                }
                Tile::Used => {
                    c.rrect(p(x), p(y), p(16), p(16), p(2), USED);
                    for (dx, dy) in [(3, 3), (12, 3), (3, 12), (12, 12)] {
                        c.disc(p(x + dx), p(y + dy), p(1), INK);
                    }
                }
                Tile::Coin => coin(c, p(x + 8), p(y + 8), g.frame),
                Tile::Flag => {
                    c.rect(x + 7, y, 2, TILE, POLE);
                    c.poly(&[(p(x + 9), p(y + 1)), (p(x + 16), p(y + 4)), (p(x + 9), p(y + 7))], FLAG);
                    c.disc(p(x + 8), p(y), p(1), POLE);
                }
                Tile::Air => {}
            }
        }
    }
}

/// Ingranaggio d'ottone che gira: anello, foro e quattro raggi.
fn coin(c: &mut Fb, cx: i32, cy: i32, frame: u32) {
    c.disc(cx, cy, p(5), COIN);
    c.disc(cx, cy, p(2), INK);
    for i in 0..4 {
        let k = ((frame / 2) as usize + i * 4) & 15;
        c.seg(cx, cy, cx + p(4) * COS[k] / 256, cy + p(4) * SIN[k] / 256, p(1) / 2, COIN_IN);
    }
}

fn fungo(c: &mut Fb, x: i32, y: i32, f: i32) {
    let (x, y) = (p(x), p(y));
    c.arc(x + p(7), y + p(7), p(7), p(7), 8, 16, FUNGO_CAP);
    c.rrect(x + p(1), y + p(7), p(12), p(6), p(2), FUNGO_BODY);
    c.disc(x + p(4), y + p(9), p(2) + 8, WHITE);
    c.disc(x + p(10), y + p(9), p(2) + 8, WHITE);
    c.disc(x + p(4) + p(1) / 2, y + p(9), p(1), BLACK);
    c.disc(x + p(10) + p(1) / 2, y + p(9), p(1), BLACK);
    c.rrect(x + p(1 + f * 2), y + p(12), p(4), p(2), p(1), INK);
    c.rrect(x + p(9 - f * 2), y + p(12), p(4), p(2), p(1), INK);
}

fn mushroom(c: &mut Fb, x: i32, y: i32) {
    let (x, y) = (p(x), p(y));
    c.rrect(x + p(3), y + p(7), p(8), p(7), p(2), MUSH_STEM);
    c.arc(x + p(7), y + p(7), p(7), p(7), 8, 16, MUSH_CAP);
    c.disc(x + p(4), y + p(4), p(1) + 8, WHITE);
    c.disc(x + p(10), y + p(4), p(1) + 8, WHITE);
    c.disc(x + p(7), y + p(1) + 8, p(1), WHITE);
}

/// Stella a 8 punte che ruota; `off` (0..16) è la fase.
fn star(c: &mut Fb, cx: i32, cy: i32, r: i32, off: i32) {
    let mut v = [(0i32, 0i32); 16];
    for k in 0..16 {
        let i = ((off + k) & 15) as usize;
        let rr = if k % 2 == 0 { r } else { r * 45 / 100 };
        v[k as usize] = (cx + rr * COS[i] / 256, cy + rr * SIN[i] / 256);
    }
    c.poly(&v, STAR_C);
    c.disc(cx, cy, r / 4, WHITE);
}

/// Personaggio: sagoma composta da forme; si allunga in salto, cammina a passi.
fn player(g: &Game, c: &mut Fb) {
    let pl = &g.p;
    if pl.hurt > 0 && (g.frame / 4) % 2 == 0 {
        return;
    }
    let bx = pl.b.x / SUB - g.cam_x;
    let (by, bh) = (pl.b.y / SUB, pl.b.h);
    let moving = pl.b.vx.abs() > 4;
    let s = if !pl.on_ground {
        -1
    } else if moving {
        (g.frame / 4 % 2) as i32
    } else {
        0
    };
    let (cap, shirt, overall) = if pl.star > 0 {
        let k = [CAP, STAR_C, OVERALL][(g.frame / 3 % 3) as usize];
        (k, k, k)
    } else {
        (CAP, SHIRT, OVERALL)
    };
    let f = pl.facing;
    if moving && pl.on_ground {
        for i in 0..3 {
            let age = ((g.frame + i * 4) % 12) as i32;
            let r = p(1) / 2 + age * p(1) / 24;
            c.disc(p(bx) + p(6) - f * (age * 3), p(by) + p(bh) - p(1), r, DUST);
        }
    }
    // v: unità 1/16 nella sagoma base alta 14 px; la verticale scala con bh (14 o 24).
    let x = |v: i32| p(bx) + v;
    let y = |v: i32| p(by) + v * bh / 14;
    let h = |v: i32| v * bh / 14;
    // Gambe e scarpe.
    c.rrect(x(p(1) + p(s)), y(p(12)), p(4), h(p(2)), p(1), SHOE);
    c.rrect(x(p(7) - p(s)), y(p(12)), p(4), h(p(2)), p(1), SHOE);
    // Salopette e maglia.
    c.rrect(x(p(2)), y(p(7)), p(8), h(p(6)), p(2), overall);
    c.rrect(x(p(2)), y(p(5)), p(8), h(p(3)), p(2), shirt);
    // Testa, berretto e visiera sul lato dello sguardo.
    c.disc(x(p(6)), y(p(4)), p(3) + 8, SKIN);
    c.arc(x(p(6)), y(p(4)), p(4), p(4), 8, 16, cap);
    let vis = if f > 0 { p(6) } else { p(2) };
    c.rrect(x(vis), y(p(4)), p(5), p(1), p(1) / 2, cap);
    let ex = if f > 0 { p(8) } else { p(4) };
    c.disc(x(ex), y(p(5)), p(1) + 8, WHITE);
    c.disc(x(if f > 0 { p(12) } else { p(0) }), y(p(8)), p(2), LANTERN);
    c.disc(x(ex + p(f) / 2), y(p(5)), p(1) / 2 + 2, BLACK);
    c.rrect(x(p(4)), y(p(6)), p(4), h(p(1)), p(1) / 2, MOUSTACHE);
}

/// HUD: barra superiore con punteggio, monete e vite.
fn hud(g: &Game, c: &mut Fb) {
    let mut b = [0u8; 10];
    c.rect(0, 0, VIEW_W, 14, HUD_BG);
    c.text(4, 2, num_str(g.score, &mut b), Tok::T1);
    c.disc(p(114), p(7), p(3) + 8, COIN);
    c.text(122, 2, num_str(g.coins, &mut b), Tok::T1);
    c.disc(p(185), p(7), p(4), CAP);
    c.text(194, 2, num_str(g.lives as u32, &mut b), Tok::T1);
}

fn banner(c: &mut Fb, accent: u32, msg: &str) {
    c.rrect(p(40), p(96), p(176), p(48), p(6), HUD_BG);
    c.rrect(p(40), p(96), p(176), p(4), p(2), accent);
    c.vtext(52, 110, 12, msg, Tok::T1);
}

/// Cifre decimali in `buf`, senza allocare: restituisce la parte usata.
pub fn num_str(mut n: u32, buf: &mut [u8; 10]) -> &str {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    core::str::from_utf8(&buf[i..]).unwrap_or("")
}

fn draw_map(g: &Game, c: &mut Fb, pal: &Pal) {
    let prev = c.nsub;
    c.nsub = 1;
    backdrop_far(c, 0, pal);
    c.nsub = prev;
    backdrop_near(c, 0, pal);
    let mut b = [0u8; 10];
    for i in 0..LEVELS.len() {
        let (cx, cy) = (52 + i as i32 * 80, 112);
        if i + 1 < LEVELS.len() {
            c.seg(p(cx), p(cy), p(cx + 80), p(cy), p(4), PATH);
        }
        if i == g.cursor {
            c.disc(p(cx), p(cy), p(15), WHITE);
        }
        let col = if i < g.unlocked { NODE_ON } else { NODE_OFF };
        c.disc(p(cx), p(cy), p(12), col);
        c.text(cx - 3, cy + 18, num_str(i as u32 + 1, &mut b), Tok::T1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vista_centrata_con_bordi_neri() {
        let mut buf = vec![0u32; 64 * 48];
        let mut c = Fb::new(&mut buf, 64, 48);
        c.rect(0, 0, VIEW_W, VIEW_H, 0xFFFFFFFF);
        assert_eq!(buf[32 + 24 * 64], 0xFFFFFFFF);
        assert_eq!(buf[0], 0);
    }

    /// La cache dei piani lontani confrontata pixel per pixel con `backdrop_far` (riferimento),
    /// su camere negative e multipli dei periodi (140, 120): deve coincidere esattamente.
    #[test]
    fn cache_piani_lontani_come_riferimento() {
        let (hw, hh) = (400usize, 240usize);
        let cams = [0, 1, 5, 6, 7, 17, 139, 140, 141, 419, 420, 839, 840, 1000, 4096, 9999, -1, -4, -6, -7, -119, -120, -121, -840, -4321];
        let mut sc = vec![0u32; scratch_len(800, 480)];
        let mut old = vec![0u32; hw * hh];
        let (far, cache) = sc.split_at_mut(hw * hh);
        for &cam in &cams {
            {
                let mut c = Fb::new(&mut old, hw, hh);
                backdrop_far(&mut c, cam, &PALS[0]);
            }
            {
                let mut c = Fb::new(far, hw, hh);
                backdrop_far_cached(&mut c, &mut cache[..CACHE_LEN], cam, &PALS[0]);
            }
            for y in 0..VIEW_H as usize {
                for x in 72..72 + VIEW_W as usize {
                    assert_eq!(far[y * hw + x], old[y * hw + x], "cam {} pixel ({}, {})", cam, x, y);
                }
            }
        }
    }

    #[test]
    fn disco_al_centro_della_vista() {
        let mut buf = vec![0u32; 256 * 240];
        let mut c = Fb::new(&mut buf, 256, 240);
        c.disc(p(128), p(120), p(40), 0xFFFFFFFF);
        assert_eq!(buf[120 * 256 + 128], 0xFFFFFFFF);
        assert_eq!(buf[0], 0);
    }
}
