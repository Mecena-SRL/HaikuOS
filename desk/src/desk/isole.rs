//! I colori delle isole in alto e in basso, e il velo dietro il nome del foglio davanti
//! (docs/manuale-design.md, «L'Orizzonte a isole»): uno solo, che scorre da un nome all'altro.
use super::*;

const SCORRE: u32 = 200;

/// Con che cosa si scrive su un'isola: le voci, il loro contrario (dentro una pillola piena), il velo di
/// chi sta davanti e quello al passaggio.
#[derive(Clone, Copy, Default)]
pub(super) struct Tinta {
    pub(super) fg: Color,
    pub(super) inv: Color,
    pub(super) velo: Color,
    pub(super) passa: Color,
}

impl Tinta {
    pub(super) fn carta(th: &Theme) -> Tinta {
        Tinta { fg: th.text, inv: th.window, velo: fade(th.accent, if th.dark { 41 } else { 31 }), passa: th.hover }
    }

    /// Senza carta, su uno sfondo di luce media `l` (0..=255): voci scure o chiare. A mezzo tono il
    /// velo va dalla parte opposta alle voci, che così restano sopra 4,5:1.
    fn nuda(l: u32) -> Tinta {
        let (a, b) = (rgb(0x0D1B2E), rgb(0xFFFCF7));
        let (fg, inv) = if l > 124 { (a, b) } else { (b, a) };
        Tinta { fg, inv, velo: fade(if (84..=155).contains(&l) { inv } else { fg }, 51), passa: fade(fg, 26) }
    }

    fn verso(self, o: Tinta, t: i32) -> Tinta {
        let m = |a, b| mix(a, b, t as u32);
        Tinta { fg: m(self.fg, o.fg), inv: m(self.inv, o.inv), velo: m(self.velo, o.velo), passa: m(self.passa, o.passa) }
    }
}

/// La luce media sotto `r` (un pixel ogni 4), se lì si sta ridisegnando.
pub(super) fn luce_sotto(p: &Painter, r: Rect) -> Option<u32> {
    let d = p.dev(r).intersect(&p.clip_dev());
    let (mut s, mut n) = (0u32, 0u32);
    for y in (d.y..d.b()).step_by(4) {
        for x in (d.x..d.r()).step_by(4) {
            let c = p.buf[y as usize * p.stride + x as usize];
            s += ((c >> 16 & 255) * 54 + (c >> 8 & 255) * 183 + (c & 255) * 19) >> 8;
            n += 1;
        }
    }
    (n > 0).then(|| s / n)
}

/// Le tinte delle isole trasparenti (in alto, in basso), com'erano senza la pagina dell'Indice.
pub(super) type Nude = [[Tinta; 3]; 2];

/// Il velo: di che foglio, da dove parte, da quando, dov'è adesso.
#[derive(Default)]
pub(super) struct Velo {
    id: Option<u32>,
    da: Rect,
    t0: u32,
    ora: Rect,
}

impl Desk {
    /// Le tinte delle tre isole `r`; `su` è quanto ognuna sta già sulla pagina dell'Indice (0..=255).
    pub(super) fn tinte(&mut self, p: &Painter, r: [Rect; 3], su: [i32; 3], basso: bool) -> [Tinta; 3] {
        let carta = Tinta::carta(&self.th);
        if self.cfg.isole != 2 {
            return [carta; 3];
        }
        if !self.ia_vista() {
            for (t, r) in self.nude[basso as usize].iter_mut().zip(r) {
                *t = luce_sotto(p, r).map_or(*t, Tinta::nuda);
            }
        }
        let foglio = if self.ia_vetro() { Tinta { velo: fade(carta.fg, 31), ..carta } } else { carta };
        core::array::from_fn(|k| self.nude[basso as usize][k].verso(foglio, su[k]))
    }

    /// Dov'è il velo adesso, col foglio davanti `id` in `r`: se il foglio è cambiato parte da dov'era.
    pub(super) fn velo_ora(&mut self, davanti: Option<(u32, Rect)>) -> Option<Rect> {
        let v = &mut self.velo;
        let Some((id, r)) = davanti else {
            v.id = None;
            return None;
        };
        if v.id != Some(id) {
            // Da niente, o senza animazioni, compare al suo posto.
            let t0 = if v.id.is_none() || self.cfg.anim_ms == 0 { self.now.wrapping_sub(SCORRE) } else { self.now };
            (v.id, v.da, v.t0) = (Some(id), v.ora, t0);
        }
        let e = ease((self.now.wrapping_sub(v.t0).min(SCORRE) * 1024 / SCORRE) as i32, false);
        v.ora = v.da.lerp(&r, e);
        Some(v.ora)
    }

    /// Finché il velo scorre si ridisegna solo l'isola al centro.
    pub(super) fn velo_passo(&mut self) {
        if self.velo.id.is_some() && self.now.wrapping_sub(self.velo.t0) < SCORRE + 40 {
            self.damage(self.horizon_isole().1[1]);
        }
    }

    /// Una pillola di velo in `r`, visibile `k` su 255; col Contrasto alto anche il filo di luce.
    pub(super) fn paint_velo(&self, p: &mut Painter, r: Rect, c: Color, k: i32) {
        p.rrect(r, r.h / 2, fade(c, k as u32));
        if self.cfg.contrasto {
            p.stroke(r, r.h / 2, 1, fade(self.th.accent, k as u32));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn il_velo_scorre_da_un_nome_all_altro() {
        let mut d = Desk::new(1280, 800, 256);
        d.tick(1000);
        d.open(AppKind::Files, None);
        d.open(AppKind::Notes, None);
        let mut b = vec![0u32; 1280 * 800];
        let mut fino = |d: &mut Desk, t: u32| {
            let mut n = 0;
            while d.now < t {
                d.tick(d.now + 16);
                d.frame(&mut b, 1280);
                n += 1;
            }
            n
        };
        fino(&mut d, 3000);
        let nome = |d: &Desk, id| d.horizon_isole().0.into_iter().find(|e| e.0 == DockItem::Sheet(id)).unwrap().1;
        let (a, c) = (d.wins[0].id, d.wins[1].id);
        assert_eq!(d.velo.ora, nome(&d, c));
        let i = d.index(a).unwrap();
        d.raise(i);
        d.scene_ok = false;
        fino(&mut d, 3080);
        let (x, da, ad) = (d.velo.ora.x, nome(&d, c).x, nome(&d, a).x);
        assert!(x > ad && x < da, "a metà strada: {ad} {x} {da}");
        fino(&mut d, 3400);
        assert_eq!(d.velo.ora, nome(&d, a));
        assert!(!d.tick(d.now + 16), "arrivato: fermo");
    }

    #[test]
    fn a_mezzo_tono_il_velo_e_opposto_alle_voci() {
        let luma = |c: Color| ((c >> 16 & 255) * 54 + (c >> 8 & 255) * 183 + (c & 255) * 19) >> 8;
        for l in 0..=255 {
            let t = Tinta::nuda(l);
            assert_eq!(luma(t.fg) > 128, l <= 124);
            assert_eq!(luma(t.velo) > 128, if (84..=155).contains(&l) { l > 124 } else { l <= 124 }, "{l}");
        }
    }
}
