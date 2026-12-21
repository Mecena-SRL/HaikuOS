//! Compositore di finestre a comandi GPU. Ogni finestra ha la sua superficie in VRAM; lo schermo
//! si ricompone con comandi `Fill`, `Copy` e `Blend` su VRAM lineare, gli stessi (stessi campi e
//! stessa semantica) di `sim/src/gpu.rs` (`Cmd`), così la lista si può passare alla GPU simulata o
//! decidere con `sim/src/offload.rs` (lavori `Job::Copy` e `Job::Blend`, byte da `Stats`).
//!
//! Regole:
//! - Ordine del pittore: sfondo, poi per ogni finestra dal fondo alla cima l'ombra (Blend da una
//!   riga di colore pieno) e la finestra (Copy se opaca, Blend se in dissolvenza).
//! - Occlusione: le parti coperte da una finestra opaca più in alto non generano comandi.
//! - Danno: si ricompone solo il rettangolo `damage` (es. vecchia più nuova posizione di una
//!   finestra trascinata).
//! - Copie contigue (righe intere dello sfondo) si fondono in un solo comando.
//!
//! Nessuna allocazione: la lista di comandi ha capacità fissa. Pixel di `BPP` byte.
use crate::layout::Rect;

pub const BPP: usize = 4;
/// Intervalli visibili per riga dopo la sottrazione delle finestre opache sopra.
const SPANS: usize = 12;
/// Elementi della scena: sfondo più ombra e finestra per ognuna delle `MAX_WIN` finestre.
const ITEMS: usize = 1 + 2 * crate::wm::MAX_WIN;

/// Comando su VRAM lineare (offset in byte). Uguale a `sim::gpu::Cmd`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Fill { offset: usize, len: usize, value: u8 },
    Copy { src: usize, dst: usize, len: usize },
    Blend { src: usize, dst: usize, len: usize, alpha: u8 },
}

/// Superficie in VRAM: `w`×`h` pixel da `base`, righe contigue (passo = `w`·`BPP`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Surface {
    pub base: usize,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn pitch(&self) -> usize {
        self.w as usize * BPP
    }

    /// Byte occupati.
    pub fn size(&self) -> usize {
        self.pitch() * self.h as usize
    }

    fn at(&self, x: i32, y: i32) -> usize {
        self.base + y as usize * self.pitch() + x as usize * BPP
    }
}

/// Finestra da comporre: superficie, posizione sullo schermo (la misura è quella della superficie),
/// trasparenza (255 = opaca), ombra (spostamento in px e opacità, 0 = nessuna), raggio degli
/// angoli in px (fuori dall'arco si vede ciò che sta sotto).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layer {
    pub surf: Surface,
    pub x: i32,
    pub y: i32,
    pub alpha: u8,
    pub shadow: (i32, u8),
    pub radius: i32,
}

/// Rientro della riga `ry` (0..h) di un rettangolo alto `h` con angoli di raggio `r`:
/// pixel da saltare a sinistra e a destra (centro del pixel dentro il cerchio).
pub fn corner_inset(ry: i32, h: i32, r: i32) -> i32 {
    let r = r.min(h / 2).max(0);
    let d = if ry < r { r - ry } else if ry >= h - r { ry - (h - r) + 1 } else { return 0 };
    // Distanza verticale dal centro dell'arco, in mezzi pixel: (2d − 1) / 2.
    let dy2 = (2 * d - 1) * (2 * d - 1);
    let mut k = 0;
    // Il più piccolo rientro k con (2(r − k) − 1)² + dy2 ≤ (2r)².
    while k < r && (2 * (r - k) - 1) * (2 * (r - k) - 1) + dy2 > 4 * r * r {
        k += 1;
    }
    k
}

impl Layer {
    fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.surf.w, self.surf.h)
    }
}

/// Lavoro emesso, per tipo (per il modello di costo di `offload.rs`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Stats {
    pub ops: usize,
    pub copy_bytes: usize,
    pub blend_bytes: usize,
    pub fill_bytes: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Full;

/// Lista di comandi a capacità fissa.
pub struct Ops<const N: usize> {
    ops: [Op; N],
    len: usize,
    pub stats: Stats,
}

impl<const N: usize> Default for Ops<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Ops<N> {
    pub const fn new() -> Self {
        Ops { ops: [Op::Fill { offset: 0, len: 0, value: 0 }; N], len: 0, stats: Stats { ops: 0, copy_bytes: 0, blend_bytes: 0, fill_bytes: 0 } }
    }

    pub fn clear(&mut self) {
        self.len = 0;
        self.stats = Stats::default();
    }

    pub fn as_slice(&self) -> &[Op] {
        &self.ops[..self.len]
    }

    /// Aggiunge un comando; una copia che continua la precedente la allunga invece.
    pub fn push(&mut self, op: Op) -> Result<(), Full> {
        match op {
            Op::Copy { len, .. } => self.stats.copy_bytes += len,
            Op::Blend { len, .. } => self.stats.blend_bytes += len,
            Op::Fill { len, .. } => self.stats.fill_bytes += len,
        }
        if let (Some(Op::Copy { src: ps, dst: pd, len: pl }), Op::Copy { src, dst, len }) = (self.ops[..self.len].last_mut(), op) {
            // Solo se le zone non si sovrappongono: la fusione non cambia il risultato.
            if *ps + *pl == src && *pd + *pl == dst && (dst + len <= *ps || *pd >= src + len) {
                *pl += len;
                return Ok(());
            }
        }
        if self.len == N {
            return Err(Full);
        }
        self.ops[self.len] = op;
        self.len += 1;
        self.stats.ops = self.len;
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Src {
    /// Superficie con l'origine sullo schermo in (x, y).
    Surf(Surface, i32, i32),
    /// Colore pieno: una riga in VRAM larga almeno lo schermo.
    Shade(usize),
}

#[derive(Clone, Copy)]
struct Item {
    r: Rect,
    src: Src,
    alpha: u8,
    radius: i32,
}

impl Item {
    /// Intervallo [a, b) coperto nella riga `y`, angoli esclusi.
    fn span(&self, y: i32) -> Option<(i32, i32)> {
        if y < self.r.y || y >= self.r.y + self.r.h {
            return None;
        }
        let k = corner_inset(y - self.r.y, self.r.h, self.radius);
        let (a, b) = (self.r.x + k, self.r.x + self.r.w - k);
        (a < b).then_some((a, b))
    }
}

/// Sottrae l'intervallo [a, b) dagli intervalli `s` (ordinati, disgiunti).
fn subtract(s: &mut [(i32, i32); SPANS], n: &mut usize, a: i32, b: i32) {
    let mut out = [(0, 0); SPANS];
    let mut k = 0;
    for &(x0, x1) in &s[..*n] {
        for (p, q) in [(x0, x1.min(a)), (x0.max(b), x1)] {
            if p < q && k < SPANS {
                out[k] = (p, q);
                k += 1;
            }
        }
    }
    *s = out;
    *n = k;
}

/// Ricompone `damage` sullo schermo `screen`: sfondo da `bg` (stessa misura dello schermo),
/// finestre `layers` dal fondo alla cima. `shade` è una riga di colore pieno per le ombre,
/// larga almeno lo schermo. I comandi vanno in `out` (svuotata prima).
pub fn compose<const N: usize>(screen: Surface, bg: Surface, shade: usize, layers: &[Layer], damage: Rect, out: &mut Ops<N>) -> Result<Stats, Full> {
    out.clear();
    let Some(dmg) = crate::gfx::clip(damage, screen.w, screen.h) else { return Ok(out.stats) };
    let mut items = [Item { r: Rect::new(0, 0, 0, 0), src: Src::Shade(0), alpha: 0, radius: 0 }; ITEMS];
    items[0] = Item { r: Rect::new(0, 0, screen.w, screen.h), src: Src::Surf(bg, 0, 0), alpha: 255, radius: 0 };
    let mut n = 1;
    for l in layers.iter().take(crate::wm::MAX_WIN) {
        let (d, a) = l.shadow;
        if a > 0 && d > 0 {
            let r = l.rect();
            items[n] = Item { r: Rect::new(r.x + d, r.y + d, r.w, r.h), src: Src::Shade(shade), alpha: a, radius: l.radius };
            n += 1;
        }
        items[n] = Item { r: l.rect(), src: Src::Surf(l.surf, l.x, l.y), alpha: l.alpha, radius: l.radius };
        n += 1;
    }
    let items = &items[..n];
    for y in dmg.y..dmg.y + dmg.h {
        for (i, it) in items.iter().enumerate() {
            if it.alpha == 0 {
                continue;
            }
            let Some((a, b)) = it.span(y) else { continue };
            let (a, b) = (a.max(dmg.x), b.min(dmg.x + dmg.w));
            if a >= b {
                continue;
            }
            let mut spans = [(0, 0); SPANS];
            spans[0] = (a, b);
            let mut k = 1;
            for above in &items[i + 1..] {
                if above.alpha != 255 || !matches!(above.src, Src::Surf(..)) {
                    continue;
                }
                if let Some((p, q)) = above.span(y) {
                    subtract(&mut spans, &mut k, p, q);
                    if k == 0 {
                        break;
                    }
                }
            }
            for &(x0, x1) in &spans[..k] {
                let dst = screen.at(x0, y);
                let len = (x1 - x0) as usize * BPP;
                let src = match it.src {
                    Src::Surf(s, ox, oy) => s.at(x0 - ox, y - oy),
                    Src::Shade(base) => base,
                };
                out.push(if it.alpha == 255 { Op::Copy { src, dst, len } } else { Op::Blend { src, dst, len, alpha: it.alpha } })?;
            }
        }
    }
    Ok(out.stats)
}

/// Esegue i comandi sulla CPU, con la semantica di `sim::gpu` (Copy come memmove, Blend con
/// arrotondamento `(s·α + d·(255−α) + 127) / 255` e sorgente letta prima di scrivere).
/// False se un comando esce da `vram` (nessun effetto per quel comando).
pub fn run(ops: &[Op], vram: &mut [u8]) -> bool {
    let size = vram.len();
    let fits = |at: usize, len: usize| at.checked_add(len).is_some_and(|e| e <= size);
    let mut ok = true;
    for &op in ops {
        match op {
            Op::Fill { offset, len, value } if fits(offset, len) => vram[offset..offset + len].fill(value),
            Op::Copy { src, dst, len } if fits(src, len) && fits(dst, len) => vram.copy_within(src..src + len, dst),
            Op::Blend { src, dst, len, alpha } if fits(src, len) && fits(dst, len) => {
                let a = alpha as u32;
                // Sorgente letta prima di scrivere: a blocchi, se le zone si sovrappongono si
                // procede nel verso che non rilegge byte già scritti.
                let blend = |s: u8, d: u8| ((s as u32 * a + d as u32 * (255 - a) + 127) / 255) as u8;
                if dst + len <= src || src + len <= dst {
                    // Zone separate (il caso comune): senza controlli per byte, vettorizzabile.
                    let (lo, hi) = vram.split_at_mut(dst.max(src));
                    let (s, d) = if src < dst { (&lo[src..src + len], &mut hi[..len]) } else { (&hi[..len], &mut lo[dst..dst + len]) };
                    for (d, &s) in d.iter_mut().zip(s) {
                        *d = blend(s, *d);
                    }
                } else if dst <= src {
                    for k in 0..len {
                        vram[dst + k] = blend(vram[src + k], vram[dst + k]);
                    }
                } else {
                    for k in (0..len).rev() {
                        vram[dst + k] = blend(vram[src + k], vram[dst + k]);
                    }
                }
            }
            _ => ok = false,
        }
    }
    ok
}

/// Finestre della scrivania come livelli, dal fondo alla cima, in pixel fisici (`scale` px per
/// punto logico). `surf(app)` dà la superficie della finestra dell'app (misura = cornice × scala);
/// le finestre senza superficie o ridotte a icona si saltano. Ombra di 2 punti, angoli di 4 punti,
/// spostamenti dell'apertura animata da `Shell::motion`. Ritorna quanti livelli ha scritto.
pub fn scene(s: &crate::Shell, scale: i32, surf: impl Fn(u8) -> Option<Surface>, out: &mut [Layer; crate::wm::MAX_WIN]) -> usize {
    let mut dy = [0; crate::wm::MAX_WIN];
    s.motion(&mut dy);
    let mut n = 0;
    for i in 0..s.wm.len() {
        let Some(w) = s.wm.get(i) else { continue };
        if w.min {
            continue;
        }
        let Some(sf) = surf(w.app) else { continue };
        if sf.w != w.frame.w * scale || sf.h != w.frame.h * scale {
            continue; // superficie vecchia (finestra appena ridimensionata): la ridisegna il chiamante
        }
        out[n] = Layer { surf: sf, x: w.frame.x * scale, y: (w.frame.y + dy[i]) * scale, alpha: 255, shadow: (2 * scale, SHADOW_ALPHA), radius: 4 * scale };
        n += 1;
    }
    n
}

/// Opacità dell'ombra delle finestre (T0 al 40% circa).
pub const SHADOW_ALPHA: u8 = 100;
