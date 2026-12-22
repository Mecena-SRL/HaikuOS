//! Le tessere fissate in basso fanno posto (bibbia §7, Ivan 22/12/2026): mentre se ne trascina una le
//! altre scivolano di lato e resta il vuoto dove cadrebbe; fuori dalla barra il vuoto si chiude. Il
//! nuovo ordine è già quello vero, e Esc rimette quello di prima.
use super::*;

/// Quanto ci mette una tessera a spostarsi.
const SCIVOLA: u32 = 150;

#[derive(Default)]
pub(super) struct Posto {
    /// L'ordine di quando si è presa la tessera.
    prima: Option<Vec<AppKind>>,
    /// Da dove scivola ogni tessera, quanto era larga la loro isola, da quando.
    da: Vec<(AppKind, i32)>,
    largo: i32,
    t0: u32,
}

impl Desk {
    fn di_lato(&self) -> bool {
        matches!(self.cfg.dock, DockPos::Left | DockPos::Right)
    }

    /// Quanto è avanti lo scivolare, 0..=1024 (1024: fermo).
    fn posto_e(&self) -> i32 {
        if self.posto.da.is_empty() || self.cfg.anim_ms == 0 { 1024 } else { ease((self.now.wrapping_sub(self.posto.t0).min(SCIVOLA) * 1024 / SCIVOLA) as i32, false) }
    }

    /// La tessera `a`, col posto vero `r`, dov'è adesso.
    fn posto_di(&self, a: AppKind, r: Rect) -> Rect {
        let Some(&(_, da)) = self.posto.da.iter().find(|d| d.0 == a) else { return r };
        let v = self.di_lato();
        let k = (da - if v { r.y } else { r.x }) * (1024 - self.posto_e()) / 1024;
        if v { r.offset(0, k) } else { r.offset(k, 0) }
    }

    /// Mette l'ordine `o`: ognuna parte da dov'è adesso, `k` da dov'è il puntatore se la si lascia.
    fn posto_ordina(&mut self, o: Vec<AppKind>, lasciata: Option<AppKind>) {
        let v = self.di_lato();
        let da = self.dock_layout_raw(false).0.into_iter().filter_map(|(d, r)| match d {
            DockItem::App(a) if Some(a) == lasciata => Some((a, if v { self.my - r.h / 2 } else { self.mx - r.w / 2 })),
            DockItem::App(a) => { let r = self.posto_di(a, r); Some((a, if v { r.y } else { r.x })) }
            _ => None,
        });
        self.posto.da = da.collect();
        self.posto.largo = self.isola_fisse(self.horizon_isole().1[0].w);
        (self.posto.t0, self.pinned, self.scene_ok) = (self.now, o, false);
    }

    /// La tessera `k` segue il puntatore: il posto più vicino si libera, fuori dalla barra si chiude.
    pub(super) fn posto_segui(&mut self, k: AppKind) {
        let prima = self.pinned.clone();
        self.posto.prima.get_or_insert_with(|| prima.clone());
        let mut o: Vec<AppKind> = prima.iter().copied().filter(|&a| a != k).collect();
        if !self.posto_via() {
            // I posti sono gli stessi qualunque sia l'ordine: così la scelta non balla.
            if !prima.contains(&k) {
                self.pinned.push(k);
            }
            let (v, qui) = (self.di_lato(), if self.di_lato() { self.my } else { self.mx });
            let posti = self.dock_layout_raw(false).0.into_iter().filter(|(d, _)| matches!(d, DockItem::App(a) if self.pinned.contains(a)));
            let i = posti.map(|(_, r)| (if v { r.cy() } else { r.cx() } - qui).abs()).enumerate().min_by_key(|e| e.1).map_or(0, |e| e.0);
            self.pinned = prima.clone();
            o.insert(i.min(o.len()), k);
        }
        if o != prima {
            self.posto_ordina(o, None);
        }
    }

    /// Il puntatore è fuori dalla barra: lasciando qui la tessera si toglie (resta se l'app è aperta).
    pub(super) fn posto_via(&self) -> bool {
        !self.dock_layout_raw(false).1.inset(-50).contains(self.mx, self.my)
    }

    pub(super) fn posto_lascia(&mut self, k: AppKind) {
        self.posto_ordina(self.pinned.clone(), Some(k));
        self.posto.prima = None;
    }

    /// Esc: torna tutto com'era. Vero se si trascinava una tessera.
    pub(super) fn posto_rinuncia(&mut self) -> bool {
        let Drag::Dock { k, moving: true, .. } = self.drag else { return false };
        let o = self.posto.prima.take().unwrap_or_else(|| self.pinned.clone());
        self.posto_ordina(o, Some(k));
        self.drag = Drag::None;
        true
    }

    pub(super) fn posto_tick(&mut self) -> bool {
        if self.posto.da.is_empty() {
            return false;
        }
        if self.now.wrapping_sub(self.posto.t0) >= SCIVOLA {
            self.posto.da.clear();
        }
        self.scene_ok = false;
        true
    }

    /// Larghezza dell'isola delle fissate mentre fa posto.
    pub(super) fn isola_fisse(&self, w: i32) -> i32 {
        if self.posto.da.is_empty() { w } else { w + (self.posto.largo - w) * (1024 - self.posto_e()) / 1024 }
    }

    /// Le voci da disegnare: le fissate dove sono adesso, e al posto di quella che si porta il suo vuoto.
    pub(super) fn con_posto(&self, p: &mut Painter, voci: Vec<(DockItem, Rect)>) -> Vec<(DockItem, Rect)> {
        let presa = if let Drag::Dock { k, moving: true, .. } = self.drag { Some(k) } else { None };
        if presa.is_none() && self.posto.da.is_empty() {
            return voci;
        }
        let f = |(d, r): (DockItem, Rect)| match d {
            DockItem::App(a) if Some(a) == presa => {
                if self.pinned.contains(&a) {
                    let q = r.centered(r.w * 7 / 9, r.w * 7 / 9);
                    p.rrect(q, q.w / 2, fade(self.th.text, 24));
                }
                None
            }
            DockItem::App(a) => Some((d, self.posto_di(a, r))),
            _ => Some((d, r)),
        };
        voci.into_iter().filter_map(f).collect()
    }
}
