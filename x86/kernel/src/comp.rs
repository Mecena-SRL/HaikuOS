//! Compositore della scrivania nel kernel: sfondo e finestre in superfici fuori schermo gestite
//! da `haiku_vram`, schermo ricomposto con `haiku_gui::compose` (comandi Copy/Blend eseguiti
//! sulla CPU: con VBE non c'è una GPU da programmare). Il piano di ogni fotogramma viene da
//! `haiku_gui::damage`: puntatore e trascinamento ricompongono senza ridisegnare.
//! La "VRAM" qui è RAM riservata con l'allocatore di pagine: se non basta, il chiamante disegna
//! direttamente come prima (`frame` ritorna false).
use crate::fb::{Fb, THEMES};
use crate::mem;
use haiku_gui::compose::{self, Layer, Ops, Surface};
use haiku_gui::damage::Repaint;
use haiku_gui::layout::Rect;
use haiku_gui::render::{draw_desktop, draw_overlays, draw_window, pointer, STILL};
use haiku_gui::wm::MAX_WIN;
use haiku_gui::Shell;
use haiku_vram::{Handle, Tier, Vram};

/// Comandi di un fotogramma (statici: 512 KB non stanno sullo stack del kernel).
static mut OPS: Ops<16384> = Ops::new();

pub struct Comp {
    vm: Vram<16>,
    pool: (usize, usize),
    bg: Option<Handle>,
    shade: Option<Handle>,
    wins: [Option<(u8, Handle)>; MAX_WIN],
    theme: usize,
}

impl Comp {
    /// Memoria delle superfici: la zona libera sopra 128 MB (`mem::surface_pool`), se basta
    /// per almeno uno schermo e mezzo (sfondo più finestre).
    pub fn new(f: &Fb) -> Option<Comp> {
        let screen = f.w as usize * f.h as usize * 4;
        let (base, bytes) = mem::surface_pool()?;
        if bytes < screen + screen / 2 {
            return None;
        }
        let mut vm = Vram::new();
        vm.set_pool(Tier::Vram, base, bytes);
        Some(Comp { vm, pool: (base, base + bytes), bg: None, shade: None, wins: [None; MAX_WIN], theme: 0 })
    }

    /// Byte riservati.
    pub fn pool_bytes(&self) -> usize {
        self.pool.1 - self.pool.0
    }

    fn surf(&self, h: Option<Handle>) -> Option<haiku_vram::Surface> {
        h.and_then(|h| self.vm.get(h))
    }

    /// Esegue gli spostamenti decisi dal gestore (compattazione) in memoria fisica.
    fn apply_moves(&mut self) {
        for m in self.vm.moves() {
            // SAFETY: sorgente e destinazione dentro la memoria riservata; copia in avanti
            // corretta anche se si sovrappongono (dst < src, garantito da haiku_vram).
            unsafe { core::ptr::copy(m.src as *const u8, m.dst as *mut u8, m.len) };
        }
        self.vm.clear_moves();
    }

    fn alloc(&mut self, w: i32, h: i32) -> Option<Handle> {
        let r = self.vm.alloc(w as u32, h as u32, 4, false).ok();
        self.apply_moves();
        r
    }

    /// Superfici giuste per lo stato della scrivania: sfondo, riga d'ombra, una per finestra.
    fn ensure(&mut self, f: &Fb, s: &Shell) -> bool {
        if self.surf(self.bg).is_none() {
            self.bg = self.alloc(f.w, f.h);
        }
        if self.surf(self.shade).is_none() {
            self.shade = self.alloc(f.w, 1);
        }
        // Finestre chiuse: superficie liberata. Ridotte a icona: rigenerabili.
        for slot in self.wins.iter_mut() {
            if let Some((app, h)) = *slot {
                match s.wm.find_app(app).and_then(|i| s.wm.get(i)) {
                    None => {
                        let _ = self.vm.free(h);
                        *slot = None;
                    }
                    Some(w) => self.vm.set_purgeable(h, w.min),
                }
            }
        }
        for i in 0..s.wm.len() {
            let Some(w) = s.wm.get(i) else { continue };
            if w.min {
                continue;
            }
            let (pw, ph) = (w.frame.w * f.scale, w.frame.h * f.scale);
            let k = self.wins.iter().position(|x| x.is_some_and(|(a, _)| a == w.app));
            let fits = k.and_then(|k| self.wins[k]).and_then(|(_, h)| self.vm.get(h)).is_some_and(|sf| sf.w == pw as u32 && sf.h == ph as u32);
            if fits {
                continue;
            }
            if let Some(k) = k {
                if let Some((_, h)) = self.wins[k].take() {
                    let _ = self.vm.free(h);
                }
            }
            let Some(h) = self.alloc(pw, ph) else { return false };
            let Some(free) = self.wins.iter().position(|x| x.is_none()) else { return false };
            self.wins[free] = Some((w.app, h));
        }
        self.surf(self.bg).is_some() && self.surf(self.shade).is_some()
    }

    fn handle_of(&self, app: u8) -> Option<Handle> {
        self.wins.iter().flatten().find(|(a, _)| *a == app).map(|(_, h)| *h)
    }

    /// Ridisegna la superficie della finestra dell'app (se c'è e ha la misura giusta).
    fn paint_window(&mut self, f: &Fb, s: &Shell, app: u8) {
        let Some(i) = s.wm.find_app(app) else { return };
        let Some(w) = s.wm.get(i) else { return };
        let Some(sf) = self.handle_of(app).and_then(|h| self.vm.get(h)) else { return };
        if w.min {
            return;
        }
        let fr = w.frame;
        let off = f.offscreen(sf.addr, sf.w as i32, sf.h as i32);
        let mut c = off.canvas(self.theme);
        draw_window(&mut haiku_gui::anim::Shifted { inner: &mut c, dx: -fr.x, dy: -fr.y }, s, i, fr);
    }

    /// Superfici presenti e della misura giusta per tutte le finestre visibili.
    fn ready(&self, f: &Fb, s: &Shell) -> bool {
        self.surf(self.bg).is_some()
            && (0..s.wm.len()).filter_map(|i| s.wm.get(i)).filter(|w| !w.min).all(|w| {
                self.handle_of(w.app).and_then(|h| self.vm.get(h)).is_some_and(|sf| sf.w as i32 == w.frame.w * f.scale && sf.h as i32 == w.frame.h * f.scale)
            })
    }

    /// Ridisegna sfondo e finestre nelle loro superfici.
    fn paint(&mut self, f: &Fb, s: &Shell) {
        self.theme = s.theme as usize % THEMES.len();
        if let Some(bg) = self.surf(self.bg) {
            let off = f.offscreen(bg.addr, f.w, f.h);
            draw_desktop(&mut off.canvas(self.theme), s, &STILL);
        }
        if let Some(sh) = self.surf(self.shade) {
            let c = THEMES[self.theme][0];
            // SAFETY: riga d'ombra di `f.w` pixel nella memoria riservata.
            unsafe { core::slice::from_raw_parts_mut(sh.addr as *mut u32, f.w as usize) }.fill(c);
        }
        for i in 0..s.wm.len() {
            if let Some(w) = s.wm.get(i) {
                self.paint_window(f, s, w.app);
            }
        }
    }

    /// Fotogramma. False se il compositore non può (memoria): il chiamante disegna diretto.
    pub fn frame(&mut self, f: &Fb, s: &Shell, plan: Repaint, cursor: (i32, i32), prev_cursor: (i32, i32)) -> bool {
        let damage = match plan {
            Repaint::None => return true,
            Repaint::Full => {
                if !self.ensure(f, s) {
                    return false;
                }
                self.paint(f, s);
                Rect::new(0, 0, f.w / f.scale, f.h / f.scale)
            }
            Repaint::Compose(r) | Repaint::Window(_, r) => {
                // Superfici mancanti o di misura vecchia: serve un ridisegno completo.
                if !self.ready(f, s) {
                    return self.frame(f, s, Repaint::Full, cursor, prev_cursor);
                }
                if let Repaint::Window(app, _) = plan {
                    self.paint_window(f, s, app);
                }
                r
            }
        };
        let k = f.scale;
        let (Some(bg), Some(sh)) = (self.surf(self.bg), self.surf(self.shade)) else { return false };
        // Spazio di indirizzi comune: dal più basso fra buffer di lavoro e memoria riservata.
        let back = f.back_addr();
        let screen_bytes = f.w as usize * f.h as usize * 4;
        let origin = back.min(self.pool.0);
        let end = (back + screen_bytes).max(self.pool.1);
        let rel = |a: usize| a - origin;
        let surf_of = |app: u8| {
            self.handle_of(app).and_then(|h| self.vm.get(h)).map(|sf| Surface { base: rel(sf.addr), w: sf.w as i32, h: sf.h as i32 })
        };
        let mut layers = [Layer { surf: Surface { base: 0, w: 0, h: 0 }, x: 0, y: 0, alpha: 0, shadow: (0, 0), radius: 0 }; MAX_WIN];
        let n = compose::scene(s, k, surf_of, &mut layers);
        let screen = Surface { base: rel(back), w: f.w, h: f.h };
        let bgs = Surface { base: rel(bg.addr), w: f.w, h: f.h };
        let dmg = Rect::new(damage.x * k, damage.y * k, damage.w * k, damage.h * k);
        // SAFETY: OPS è usato solo qui, da un solo flusso (il ciclo del kernel).
        let ops = unsafe { &mut *core::ptr::addr_of_mut!(OPS) };
        if compose::compose(screen, bgs, rel(sh.addr), &layers[..n], dmg, ops).is_err() {
            return false;
        }
        // SAFETY: memoria fisica mappata a identità; i comandi toccano solo schermo e superfici.
        let mem = unsafe { core::slice::from_raw_parts_mut(origin as *mut u8, end - origin) };
        compose::run(ops.as_slice(), mem);
        for h in [self.bg, self.shade].into_iter().flatten() {
            self.vm.touch(h);
        }
        let hs: [Option<Handle>; MAX_WIN] = core::array::from_fn(|i| self.wins[i].map(|(_, h)| h));
        for h in hs.into_iter().flatten() {
            self.vm.touch(h);
        }
        self.vm.next_frame();
        // Livelli sopra le finestre e puntatore, direttamente sullo schermo.
        let mut c = f.canvas(self.theme);
        draw_overlays(&mut c, s, &STILL);
        pointer(&mut c, cursor.0, cursor.1);
        match plan {
            Repaint::Compose(_) | Repaint::Window(..) => {
                let r = haiku_gui::damage::union(damage, haiku_gui::damage::pointer_rect(prev_cursor.0, prev_cursor.1));
                let r = haiku_gui::damage::union(r, haiku_gui::damage::pointer_rect(cursor.0, cursor.1));
                f.flush_rect(r.x * k, r.y * k, r.w * k, r.h * k);
            }
            _ => f.flush(),
        }
        true
    }
}

/// Prova all'avvio: la VRAM di un'app segue il registro del monolite. Grant → limite nel gestore
/// VRAM; oltre il limite → `Quota`; uso basso → `tick` restringe → Revoke → superfici fuori.
/// Solo contabilità di indirizzi: non tocca la VRAM vera. Ritorna i KB concessi all'inizio.
pub fn quota_selftest(total: haiku_mk::ledger::Res) -> Option<u32> {
    use haiku_mk::ledger::{Ledger, Quota, Res, IDLE_TICKS};
    let mut l: Ledger<2> = Ledger::new(total, 10, Res::default());
    l.admit(1, Res::default()).ok()?;
    let got = l.request(1, Res { vram_kb: 1024, ..Res::default() }).ok()?.vram_kb;
    let mut v: Vram<4> = Vram::new();
    v.set_pool(Tier::Vram, 0, (total.vram_kb as usize) << 10);
    v.set_limit(1, (got as usize) << 10);
    let a = v.alloc_as(1, 512, 512, 4, true).ok()?; // 1 MB
    let over = v.alloc_as(1, 1, 1, 4, false) == Err(haiku_vram::Error::Quota);
    let _ = l.report(1, Res::default());
    let mut to = None;
    for _ in 0..IDLE_TICKS {
        l.tick(|_, r| to = Some(r.vram_kb));
    }
    let left = v.set_limit(1, (to? as usize) << 10);
    (got == 1024 && over && left == 0 && v.get(a).is_none()).then_some(got)
}
