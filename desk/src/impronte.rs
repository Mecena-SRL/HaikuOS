//! Che cosa è cambiato, senza che nessuno lo dica. Si dipinge due volte: la prima non tocca i pixel,
//! ogni primitiva lascia un numero nelle tessere da 64 pixel che coprirebbe (`Painter::nota`). Una
//! tessera col numero di prima ha i pixel di prima; si dipingono davvero solo le altre.
//!
//! Così le app e la scrivania disegnano sempre tutto, da capo, e si paga solo la differenza. Il
//! foglio di ogni finestra ha le sue tessere (`Strato`): spostarlo non lo ridipinge.
use crate::geom::Rect;
use alloc::vec;
use alloc::vec::Vec;

/// Lato di una tessera, in potenza di due.
const LATO: i32 = 6;

#[derive(Clone, Debug, Default)]
pub struct Impronte {
    /// Tessere in larghezza e in altezza.
    w: i32,
    h: i32,
    t: Vec<u64>,
    /// Zone che guardano i pixel già disegnati sotto di sé (vetro, tinte delle isole): intere o niente.
    vetri: Vec<Rect>,
}

/// Aggiunge numeri a un'impronta.
#[inline]
pub fn trita(h: u64, v: &[i32]) -> u64 {
    v.iter().fold(h, |h, &x| (h.rotate_left(23) ^ x as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

/// L'impronta di un'immagine: quattro file di pixel insieme, un prodotto per ogni coppia.
pub fn trita_px(px: &[u32]) -> u64 {
    let mut s = [1u64, 2, 3, 4];
    let c = px.chunks_exact(8);
    let mut h = trita(px.len() as u64, &[0; 0]);
    for &x in c.remainder() {
        h = trita(h, &[x as i32]);
    }
    for b in c {
        for (k, s) in s.iter_mut().enumerate() {
            *s = (s.rotate_left(23) ^ (b[2 * k] as u64 | (b[2 * k + 1] as u64) << 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }
    s.iter().fold(h, |h, s| trita(h, &[*s as i32, (*s >> 32) as i32]))
}

impl Impronte {
    /// Per un disegno largo `w` e alto `h` pixel.
    pub fn new(w: i32, h: i32) -> Impronte {
        let (w, h) = ((w + 63) >> LATO, (h + 63) >> LATO);
        Impronte { w, h, t: vec![0; (w * h) as usize], vetri: Vec::new() }
    }

    fn tessere(&self, r: Rect) -> impl Iterator<Item = (usize, Rect)> {
        let r = r.intersect(&Rect::new(0, 0, self.w << LATO, self.h << LATO));
        let (w, vuoto) = (self.w, r.is_empty() as i32);
        let (x, y) = (r.x >> LATO..((r.r() - 1) >> LATO) + 1 - vuoto, r.y >> LATO..((r.b() - 1) >> LATO) + 1 - vuoto);
        y.flat_map(move |j| x.clone().map(move |i| ((j * w + i) as usize, Rect::new(i << LATO, j << LATO, 1 << LATO, 1 << LATO))))
    }

    /// Qualcosa con impronta `h` copre `r`: in ogni tessera conta anche quale parte ne copre.
    pub fn nota(&mut self, r: Rect, h: u64) {
        for (i, q) in self.tessere(r) {
            let c = r.intersect(&q);
            self.t[i] = trita(self.t[i] ^ h, &[c.x - q.x | (c.y - q.y) << 8 | c.w << 16 | c.h << 24]);
        }
    }

    /// Qualcosa in `r` dipende da ciò che c'è già sotto: se cambia una tessera cambiano tutte.
    pub fn guarda(&mut self, r: Rect) {
        let h = self.tessere(r).fold(1, |h, (i, _)| trita(h ^ self.t[i], &[i as i32]));
        self.nota(r, h);
        self.vetri.push(r);
    }

    /// Le altre impronte, spostate di (`x`, `y`): un foglio posato sulla scena.
    pub fn posa(&mut self, o: &Impronte, x: i32, y: i32, dentro: Rect) {
        for (i, q) in o.tessere(Rect::new(0, 0, o.w << LATO, o.h << LATO)) {
            self.nota(q.offset(x, y).intersect(&dentro), trita(o.t[i], &[q.x + x, q.y + y]));
        }
    }

    /// I rettangoli da ridipingere perché i pixel di `prima` diventino questi, al massimo quattro.
    pub fn diverse(&self, prima: &Impronte) -> Vec<Rect> {
        let mut v: Vec<Rect> = Vec::new();
        let cambiata = |i: usize| prima.t.len() != self.t.len() || prima.w != self.w || prima.t[i] != self.t[i];
        // Chi si tocca diventa un rettangolo solo.
        let unisci = |v: &mut Vec<Rect>, mut r: Rect| {
            while let Some(k) = v.iter().position(|q| !q.inset(-1).intersect(&r).is_empty()) {
                r = r.union(&v.swap_remove(k));
            }
            v.push(r);
        };
        for (i, q) in self.tessere(Rect::new(0, 0, self.w << LATO, self.h << LATO)) {
            if cambiata(i) {
                unisci(&mut v, q);
            }
        }
        while v.len() > 4 {
            let r = v.pop().unwrap_or_default();
            let cresce = |q: &Rect| (q.union(&r).w * q.union(&r).h) - q.w * q.h;
            if let Some(k) = (0..v.len()).min_by_key(|&k| cresce(&v[k])) {
                let r = r.union(&v.swap_remove(k));
                unisci(&mut v, r);
            }
        }
        // Un vetro toccato anche solo in parte si ridipinge intero, con tutto ciò che ha sotto.
        while let Some(z) = self.vetri.iter().chain(&prima.vetri).find(|z| v.iter().any(|r| !r.intersect(z).is_empty() && r.union(z) != *r)) {
            unisci(&mut v, *z);
        }
        v
    }
}

/// Il foglio di una finestra, dipinto a parte: contenuto rettangolare, gli angoli si tagliano posandolo.
pub struct Strato {
    pub id: u32,
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    pub impronte: Impronte,
    /// Posato in questo fotogramma: gli altri si buttano.
    pub usato: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_la_differenza() {
        let base = |x: i32| {
            let mut g = Impronte::new(640, 400);
            g.nota(Rect::new(0, 0, 640, 400), 7);
            g.nota(Rect::new(x, 70, 10, 10), 9);
            g
        };
        assert_eq!(base(70).diverse(&base(70)), []);
        // Nella stessa tessera, poi in due vicine, poi in due lontane.
        assert_eq!(base(70).diverse(&base(80)), [Rect::new(64, 64, 64, 64)]);
        assert_eq!(base(70).diverse(&base(130)), [Rect::new(64, 64, 128, 64)]);
        assert_eq!(base(70).diverse(&base(500)).len(), 2);
        // Un'altra misura: tutto.
        assert_eq!(base(70).diverse(&Impronte::new(64, 64)), [Rect::new(0, 0, 640, 448)]);
    }

    #[test]
    fn il_vetro_si_rifa_intero() {
        let v = Rect::new(100, 100, 200, 100);
        let con = |x: i32| {
            let mut g = Impronte::new(640, 400);
            g.nota(Rect::new(x, 110, 5, 5), 9);
            g.guarda(v);
            g
        };
        let r = con(120).diverse(&con(130));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].intersect(&v), v);
        // Fuori dal vetro non lo tocca.
        assert!(con(500).diverse(&con(510)).iter().all(|r| r.intersect(&v).is_empty()));
    }

    #[test]
    fn un_foglio_posato_altrove_cambia_solo_la_scena() {
        let mut f = Impronte::new(200, 200);
        f.nota(Rect::new(10, 10, 50, 50), 3);
        let su = |x: i32| {
            let mut g = Impronte::new(640, 400);
            g.posa(&f, x, 0, Rect::new(x, 0, 200, 200));
            g
        };
        assert_eq!(su(5).diverse(&su(5)), []);
        assert!(!su(5).diverse(&su(6)).is_empty());
    }
}
