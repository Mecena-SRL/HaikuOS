//! Il fotogramma di un filmato com'è uscito dal decoder: luminanza, e i colori a metà misura. Pesa meno della metà dei suoi pixel;
//! misura e colori li fa chi dipinge, il processore (`hvideo::color`) o la scheda video (`programmi::film`), con gli stessi bit.
use crate::geom::Rect;
use crate::px::Px;
use alloc::{sync::Arc, vec::Vec};
use hvideo::color::{Pieghe, Yuv};

#[derive(Clone)]
pub struct Film {
    pub w: i32,
    pub h: i32,
    /// Byte da una riga di luminanza alla prossima, multiplo di otto: quelle dei colori ne hanno la metà.
    pub passo: i32,
    pub bt709: bool,
    /// Livelli da 0 a 255 invece che da 16 a 235.
    pub pieni: bool,
    /// I tre piani uno dietro l'altro, quattro campioni per parola.
    pub px: Px,
    /// Come va nel suo rettangolo: lo mette l'elenco.
    pub(crate) pieghe: Option<Arc<Piega>>,
}

/// [`Pieghe`] di una misura, e le stesse per la scheda video.
pub(crate) struct Piega {
    pub k: Pieghe,
    pub parole: Px,
    /// Quanti pesi hanno colonne e righe, di luminanza e di colore.
    pub pesi: [u32; 4],
}

impl Film {
    /// `None` se le misure non vanno insieme.
    pub fn nuovo((w, h): (i32, i32), passo: i32, bt709: bool, pieni: bool, px: Px) -> Option<Film> {
        let f = Film { w, h, passo, bt709, pieni, px, pieghe: None };
        f.intero().then_some(f)
    }

    /// Le parole che occupa un fotogramma alto `h`.
    pub fn parole(passo: i32, h: i32) -> usize {
        passo.max(0) as usize / 4 * (h.max(0) as usize + (h.max(0) as usize).div_ceil(2))
    }

    pub(crate) fn intero(&self) -> bool {
        // Più grande, due coordinate non starebbero in una parola del comando.
        (1..1 << 15).contains(&self.w) && (1..1 << 15).contains(&self.h) && self.passo >= self.w && self.passo % 8 == 0 && self.passo < 1 << 16 && self.px.len() == Film::parole(self.passo, self.h)
    }

    /// Dopo quanti byte cominciano i due piani dei colori.
    pub(crate) fn piani(&self) -> [usize; 2] {
        let (y, c) = ((self.passo * self.h) as usize, (self.passo / 2 * ((self.h + 1) / 2)) as usize);
        [y, y + c]
    }

    pub(crate) fn yuv(&self) -> Yuv<'_> {
        // SAFETY: ogni parola sono quattro byte.
        let b = unsafe { core::slice::from_raw_parts(self.px.as_ptr().cast::<u8>(), 4 * self.px.len()) };
        let [u, v] = self.piani();
        Yuv { w: self.w as usize, h: self.h as usize, p: [&b[..u], &b[u..v], &b[v..]], s: [self.passo as usize, self.passo as usize / 2], bt709: self.bt709, full: self.pieni }
    }
}

/// Le pieghe degli ultimi fotogrammi: un film ne usa una sola finché la finestra non cambia misura.
#[derive(Default)]
pub struct Piegati(Vec<([i32; 5], Arc<Piega>)>);

impl Piegati {
    pub(crate) fn mette(&mut self, f: &mut Film, r: &Rect) {
        let k = [f.w, f.h, r.w, r.h, f.bt709 as i32 * 2 + f.pieni as i32];
        let v = &mut self.0;
        if let Some(i) = v.iter().position(|p| p.0 == k) {
            v[i..].rotate_left(1);
        } else {
            let [w, h, rw, rh] = [f.w, f.h, r.w, r.h].map(|v| v.max(0) as usize);
            let Some(p) = Pieghe::new((w, h), (rw, rh), [0, 0, rw, rh]) else { return };
            let (parole, pesi) = p.words(f.bt709, f.pieni);
            if v.len() == 4 {
                v.remove(0);
            }
            v.push((k, Arc::new(Piega { k: p, parole: parole.into(), pesi })));
        }
        f.pieghe = v.last().map(|p| p.1.clone());
    }
}
