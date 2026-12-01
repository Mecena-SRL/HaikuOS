//! Geometria del tavolo in pixel, calcolata dalla dimensione dello schermo. Serve sia al disegno
//! (`view`) sia al tocco/mouse (`App::click`): stessa fonte, nessuna incoerenza.

/// Rettangolo in pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct R {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl R {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> R {
        R { x, y, w, h }
    }
    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub const fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
    /// Stesso centro, dimensioni scalate di `num/den`.
    pub const fn scaled(&self, num: i32, den: i32) -> R {
        let (cx, cy) = self.center();
        let (w, h) = (self.w * num / den, self.h * num / den);
        R { x: cx - w / 2, y: cy - h / 2, w, h }
    }
    pub const fn at(&self, x: i32, y: i32) -> R {
        R { x, y, w: self.w, h: self.h }
    }
}

/// Interpolazione lineare fra due rettangoli, `t` in permille.
pub fn lerp(a: R, b: R, t: i32) -> R {
    let t = t.clamp(0, 1000);
    let f = |p: i32, q: i32| p + (q - p) * t / 1000;
    R::new(f(a.x, b.x), f(a.y, b.y), f(a.w, b.w), f(a.h, b.h))
}

/// Posizione di un giocatore attorno al tavolo, vista da chi tiene il dispositivo (sempre in basso).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Bottom,
    Right,
    Top,
    Left,
}

/// Posto relativo `r` (0 = in basso, poi nell'ordine di gioco) con `n` giocatori.
pub const fn place(n: usize, r: usize) -> Place {
    match (n, r) {
        (_, 0) => Place::Bottom,
        (2, _) => Place::Top,
        (3, 1) => Place::Right,
        (3, _) => Place::Left,
        (_, 1) => Place::Right,
        (_, 2) => Place::Top,
        _ => Place::Left,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub w: i32,
    pub h: i32,
    /// Barra in alto (titolo e punteggi).
    pub bar: R,
    /// Carta a grandezza piena.
    pub cw: i32,
    pub ch: i32,
    /// Zona centrale del tavolo.
    pub table: R,
    /// Mazzo.
    pub deck: R,
    /// Riga dei messaggi.
    pub status: R,
}

impl Layout {
    pub fn new(w: i32, h: i32) -> Layout {
        let bar_h = (h / 14).max(12);
        let ch = h * 22 / 100;
        let cw = ch * 62 / 100;
        let gap = (h / 60).max(2);
        let small_h = ch * 55 / 100;
        let table = R::new(w * 18 / 100, bar_h + small_h + gap * 3, w * 64 / 100, h - bar_h - small_h - ch - gap * 12);
        // Mazzo in basso a sinistra, accanto alla mano (i giochi col mazzo hanno al massimo 3 carte in mano).
        let deck = R::new(gap * 3, h - ch - gap * 2, cw, ch);
        let status = R::new(0, table.y + table.h + gap, w, gap * 3);
        Layout { w, h, bar: R::new(0, 0, w, bar_h), cw, ch, table, deck, status }
    }

    pub fn gap(&self) -> i32 {
        (self.h / 60).max(2)
    }

    /// Carta piccola (mani avversarie, mucchi).
    pub fn small(&self) -> (i32, i32) {
        (self.cw * 55 / 100, self.ch * 55 / 100)
    }

    /// Carta `i` di `k` nella mano del giocatore in `p` (in basso a grandezza piena, altrove piccola).
    pub fn hand_card(&self, p: Place, i: usize, k: usize) -> R {
        let g = self.gap();
        let k = k.max(1) as i32;
        let i = i as i32;
        match p {
            Place::Bottom => {
                let step = (self.cw + g).min((self.w * 80 / 100 - self.cw) / (k - 1).max(1));
                let tot = step * (k - 1) + self.cw;
                R::new(self.w / 2 - tot / 2 + i * step, self.h - self.ch - g, self.cw, self.ch)
            }
            Place::Top => {
                let (sw, sh) = self.small();
                let step = (sw * 60 / 100).min(self.w * 40 / 100 / k);
                let tot = step * (k - 1) + sw;
                R::new(self.w / 2 - tot / 2 + i * step, self.bar.h + g, sw, sh)
            }
            Place::Left | Place::Right => {
                let (sw, sh) = self.small();
                let step = (sh * 35 / 100).min(self.table.h / k);
                let tot = step * (k - 1) + sh;
                let x = if p == Place::Left { g * 2 } else { self.w - sw - g * 2 };
                let y0 = self.table.y + self.table.h / 2 - tot / 2;
                R::new(x, y0 + i * step, sw, sh)
            }
        }
    }

    /// Mucchio delle prese di chi siede in `p`.
    pub fn pile(&self, p: Place) -> R {
        let g = self.gap();
        let (sw, sh) = self.small();
        match p {
            Place::Bottom => R::new(self.w - sw - g * 3, self.h - sh - g * 2, sw, sh),
            Place::Top => R::new(self.w - sw - g * 3, self.bar.h + g, sw, sh),
            Place::Right => R::new(self.w - sw - g * 2, self.table.y + self.table.h - sh / 2, sw, sh),
            Place::Left => R::new(g * 2 + sw + g, self.table.y + self.table.h - sh / 2, sw, sh),
        }
    }

    /// Posto `i` di `k` carte sul tavolo (righe da 6 al massimo, rimpicciolite se servono più righe).
    pub fn table_card(&self, i: usize, k: usize) -> R {
        let per_row = if k <= 6 { k.max(1) } else { k.div_ceil(2).min(8) };
        let rows = k.div_ceil(per_row).max(1) as i32;
        let g = self.gap();
        let (mut cw, mut ch) = (self.cw * 90 / 100, self.ch * 90 / 100);
        while (rows * (ch + g) > self.table.h || per_row as i32 * (cw + g) > self.table.w) && ch > 8 {
            cw = cw * 9 / 10;
            ch = ch * 9 / 10;
        }
        let row = (i / per_row) as i32;
        let col = (i % per_row) as i32;
        let in_row = if (row as usize + 1) * per_row <= k { per_row } else { k - row as usize * per_row } as i32;
        let tot_w = in_row * (cw + g) - g;
        let tot_h = rows * (ch + g) - g;
        let (cx, cy) = self.table.center();
        R::new(cx - tot_w / 2 + col * (cw + g), cy - tot_h / 2 + row * (ch + g), cw, ch)
    }

    /// Carta giocata nella presa (Briscola), davanti a chi l'ha giocata.
    pub fn trick_card(&self, p: Place) -> R {
        let (cx, cy) = self.table.center();
        let (cw, ch) = (self.cw * 90 / 100, self.ch * 90 / 100);
        let base = R::new(cx - cw / 2, cy - ch / 2, cw, ch);
        let dx = cw * 70 / 100;
        let dy = ch * 35 / 100;
        match p {
            Place::Bottom => base.at(base.x, base.y + dy),
            Place::Top => base.at(base.x, base.y - dy),
            Place::Left => base.at(base.x - dx, base.y),
            Place::Right => base.at(base.x + dx, base.y),
        }
    }

    /// Carta di briscola scoperta, sporgente da sotto il mazzo.
    pub fn trump(&self) -> R {
        R::new(self.deck.x + self.cw + self.gap(), self.deck.y, self.cw, self.ch)
    }

    /// Riquadro centrale per menu, regole e riepiloghi.
    /// Più largo sugli schermi piccoli (riferimento minimo: 480×272).
    pub fn panel(&self) -> R {
        let m = if self.w < 800 { 4 } else { 15 };
        R::new(self.w * m / 100, self.bar.h + self.h / 20, self.w * (100 - 2 * m) / 100, self.h - self.bar.h - self.h / 10)
    }

    /// Testo minore (nomi, contatori, stato): proporzionale, ma mai sotto 9 px.
    pub fn small_text(&self) -> i32 {
        (self.h / 30).max(9)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_cards_fit_and_do_not_overlap_too_much() {
        for (w, h) in [(1920, 1080), (1280, 800), (800, 480), (480, 272)] {
            let l = Layout::new(w, h);
            for k in 1..=10 {
                let first = l.hand_card(Place::Bottom, 0, k);
                let last = l.hand_card(Place::Bottom, k - 1, k);
                assert!(first.x >= 0 && last.x + last.w <= w, "{w}x{h} k={k}");
                assert!(last.y + last.h <= h);
                for p in [Place::Top, Place::Left, Place::Right] {
                    let r = l.hand_card(p, k - 1, k);
                    assert!(r.x >= 0 && r.x + r.w <= w && r.y >= 0 && r.y + r.h <= h, "{p:?} {w}x{h}");
                }
            }
            for k in 1..=16 {
                for i in 0..k {
                    let r = l.table_card(i, k);
                    assert!(r.x >= l.table.x - 1 && r.x + r.w <= l.table.x + l.table.w + 1, "tavolo {w}x{h} {i}/{k}");
                }
            }
        }
    }

    #[test]
    fn places_by_player_count() {
        assert_eq!(place(2, 1), Place::Top);
        assert_eq!(place(3, 2), Place::Left);
        assert_eq!(place(4, 3), Place::Left);
        assert_eq!(lerp(R::new(0, 0, 10, 10), R::new(100, 50, 20, 10), 500), R::new(50, 25, 15, 10));
    }
}
