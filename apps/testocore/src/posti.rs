//! I posti accanto all'opera (bibbia §7, «Quattro posti»): barra laterale a sinistra, ispettore a destra.
//! L'app dice solo cosa ci va: larghezze, quando stanno a fianco, F9 e Ctrl+Alt+I, i tasti nel titolo
//! (record 14), la × e l'apertura sopra l'opera negli schermi stretti sono qui, uguali per tutte.
use super::*;
use draw::{isola, item, rect, Lato, VELO};

/// Voci del ☰ dei due posti (`ID` e `ID + 1`).
const ID: u16 = 990;
const LARGO: [i32; 2] = [220, 280];
const OPERA_MIN: i32 = 320;

#[derive(Clone, Copy)]
pub struct Posti {
    /// Aperti quando stanno a fianco: barra laterale, ispettore.
    pub su: [bool; 2],
    /// Quali l'app ha.
    ha: [bool; 2],
    /// Aperto sopra l'opera, quando a fianco non ci sta (`k + 1`, 0 = nessuno).
    sopra: usize,
}

impl Default for Posti {
    fn default() -> Self {
        Posti { su: [true; 2], ha: [true; 2], sopra: 0 }
    }
}

impl Posti {
    /// Un'app con la sola barra laterale.
    pub fn lato() -> Posti {
        Posti { su: [true, false], ha: [true, false], sopra: 0 }
    }

    fn stanno(&self, m: &Metrics) -> [bool; 2] {
        let l = m.w >= 560;
        [l, m.w - if l && self.su[0] { Lato::largo(m.w) } else { 0 } >= LARGO[1] + OPERA_MIN]
    }

    /// Larghezza delle due colonne a fianco (0 = chiusa, o non ci sta).
    pub fn larghi(&self, m: &Metrics) -> [i32; 2] {
        let s = self.stanno(m);
        [if self.su[0] && s[0] { Lato::largo(m.w) } else { 0 }, if self.su[1] && s[1] { LARGO[1] } else { 0 }]
    }

    /// Il posto aperto sopra l'opera: quale e la sua colonna.
    pub fn sopra(&self, m: &Metrics) -> Option<(usize, [i32; 4])> {
        let k = self.sopra.checked_sub(1).filter(|&k| !self.stanno(m)[k])?;
        let w = LARGO[k].min(m.w * 4 / 5);
        Some((k, [k as i32 * (m.w - w), 0, w, m.h]))
    }

    /// L'opera fra i due posti: un'isola con lo stesso spazio attorno. Torna il suo rettangolo.
    pub fn opera(&self, o: &mut Vec<u8>, m: &Metrics) -> [i32; 4] {
        let [l, r] = self.larghi(m).map(|w| (w - 6).max(0));
        isola(o, [l, 0, m.w - l - r, m.h])
    }

    /// Il velo sotto il posto aperto sopra l'opera.
    pub fn velo(&self, o: &mut Vec<u8>, m: &Metrics) {
        rect(o, [0, 0, m.w, m.h], 0, VELO);
    }

    /// Tasti, voci e clic dei posti; vero se l'ha usato. Da chiamare prima di `Metrics::misura`.
    pub fn key(&mut self, k: u32, m: &Metrics) -> bool {
        if k & K_SYS != 0 {
            // Foglio più largo o più stretto: niente resta aperto sopra.
            if k & (SYS_FONT | SYS_WHEEL) == 0 && (k >> 12 & 0xFFF) as i32 != m.w {
                self.sopra = 0;
            }
            return false;
        }
        let sopra = self.sopra(m);
        let i = if k == K_F1 + 8 || k == K_MENU | ID as u32 {
            0
        } else if k == K_MENU | (ID as u32 + 1) || k == 'i' as u32 | K_CTRL | K_ALT {
            1
        } else if k & (K_CLICK | K_MENU) == K_CLICK {
            let (x, y) = ((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
            let largo = self.larghi(m)[1];
            let col = sopra.map(|s| s.1).unwrap_or([m.w - largo, 0, largo, m.h]);
            // La × dell'ispettore (`ui::chiudi`), con un po' d'aria.
            let croce = (sopra.is_some_and(|s| s.0 == 1) || sopra.is_none() && largo > 0) && (col[0] + col[2] - 44..col[0] + col[2] - 6).contains(&x) && (8..44).contains(&y);
            if croce {
                1
            } else if sopra.is_some() && !(col[0]..col[0] + col[2]).contains(&x) {
                self.sopra = 0;
                return true;
            } else {
                return false;
            }
        } else if k == 27 && sopra.is_some() {
            self.sopra = 0;
            return true;
        } else {
            return false;
        };
        if !self.ha[i] {
            return false;
        }
        if self.stanno(m)[i] {
            self.su[i] = !self.su[i];
        } else {
            self.sopra = if self.sopra == i + 1 { 0 } else { i + 1 };
        }
        true
    }

    /// Chiude il posto aperto sopra l'opera (dopo una scelta fatta lì).
    pub fn scelto(&mut self) {
        self.sopra = 0;
    }

    /// Le due voci nel menu del ☰ aperto per ultimo e i tasti nel titolo.
    pub fn declare(&self, o: &mut Vec<u8>, m: &Metrics) {
        let (l, s) = (self.larghi(m), self.sopra(m).map(|s| s.0));
        for (k, (t, tasto)) in [("Barra laterale", "F9"), ("Ispettore", "Ctrl Alt I")].into_iter().enumerate() {
            if !self.ha[k] {
                continue;
            }
            let on = l[k] > 0 || s == Some(k);
            item(o, ID + k as u16, (on as u8) << 1, tasto, t);
            o.extend([14, k as u8]);
            o.extend((ID + k as u16).to_le_bytes());
            o.push(on as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fianco_o_sopra() {
        let clic = |x: u32, y: u32| K_CLICK | x << 12 | y;
        let mut p = Posti::default();
        let largo = Metrics { w: 1180, h: 700, ..Metrics::default() };
        assert_eq!(p.larghi(&largo), [220, 280]);
        assert!(p.key(K_F1 + 8, &largo) && p.larghi(&largo) == [0, 280]);
        assert!(p.key(clic(1180 - 25, 20), &largo) && p.larghi(&largo) == [0, 0], "la × chiude l'ispettore");
        assert!(p.key('i' as u32 | K_CTRL | K_ALT, &largo) && p.larghi(&largo)[1] == 280);
        // Telefono: niente a fianco, uno alla volta sopra; fuori o Esc chiudono, dentro no.
        let tel = Metrics { w: 360, h: 640, ..Metrics::default() };
        assert_eq!((p.larghi(&tel), p.sopra(&tel)), ([0, 0], None));
        assert!(p.key(K_F1 + 8, &tel) && p.sopra(&tel) == Some((0, [0, 0, 220, 640])));
        assert!(!p.key(clic(100, 100), &tel) && p.key(clic(300, 100), &tel) && p.sopra(&tel).is_none());
        assert!(p.key(K_MENU | 991, &tel) && p.sopra(&tel) == Some((1, [80, 0, 280, 640])));
        assert!(p.key(27, &tel) && p.sopra(&tel).is_none() && !p.key(27, &tel));
        assert!(!Posti::lato().key(K_MENU | 991, &largo) && Posti::lato().larghi(&largo) == [220, 0]);
    }
}
