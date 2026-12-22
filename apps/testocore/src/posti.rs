//! I posti accanto all'opera (bibbia §7, «Quattro posti»): barra laterale a sinistra, ispettore a destra.
//! L'app dice solo cosa ci va: larghezze, quando stanno a fianco, F9 e Ctrl+Alt+I, i tasti nel titolo
//! (record 14), la × e l'apertura sopra l'opera negli schermi stretti sono qui, uguali per tutte.
use super::*;
use draw::{isola, item, menu, rect, Lato, VELO};

/// Voci del ☰ dei due posti (`ID` e `ID + 1`).
const ID: u16 = 990;
const LARGO: [i32; 2] = [220, 280];
const OPERA_MIN: i32 = 320;
/// Quante sezioni piegate si ricordano, e quante se ne possono piegare.
pub(crate) const SEZIONI: usize = 12;
/// Fin dove il bordo si tira: barra laterale, ispettore.
pub const TIRA: [(i32, i32); 2] = [(160, 400), (220, 480)];

/// Larghezza dei due posti a fianco in un foglio largo `w`: quella voluta dalla persona (0 = `base`),
/// ma all'opera ne restano sempre 320. `su` = quali si vedono.
pub fn larghezze(w: i32, base: [i32; 2], voluti: [i32; 2], su: [bool; 2]) -> [i32; 2] {
    let v = |k: usize| if !su[k] { 0 } else if voluti[k] == 0 { base[k] } else { voluti[k].clamp(TIRA[k].0, TIRA[k].1) };
    let (l, r) = (v(0), v(1));
    let l = l.min((w - OPERA_MIN - r.min(base[1])).max(base[0]));
    [l, r.min((w - OPERA_MIN - l).max(base[1]))]
}

#[derive(Clone, Copy)]
pub struct Posti {
    /// Aperti quando stanno a fianco: barra laterale, ispettore.
    pub su: [bool; 2],
    /// Quali l'app ha.
    ha: [bool; 2],
    /// Larghezze scelte tirando il bordo (`SYS_LATI`), 0 = di partenza.
    voluti: [i32; 2],
    /// Da quale larghezza la barra laterale sta a fianco.
    da: i32,
    /// Aperto sopra l'opera, quando a fianco non ci sta (`k + 1`, 0 = nessuno).
    sopra: usize,
    /// Quanto è scorsa la barra laterale, e quanto può.
    giu: i32,
    fondo: i32,
    /// Le pagine della barra laterale (segno e nome) e quella aperta.
    pagine: &'static [(u8, &'static str)],
    pub pagina: usize,
    /// Le sezioni piegate, e i titoli dell'ultimo disegno: y, dove comincia il «+», sigla.
    chiuse: [u32; SEZIONI],
    teste: [(i32, i32, u32); SEZIONI],
    alta: i32,
    /// La riga delle pagine.
    cima: [i32; 4],
}

impl Default for Posti {
    fn default() -> Self {
        Posti { su: [true; 2], ha: [true; 2], voluti: [0; 2], da: 560, sopra: 0, giu: 0, fondo: 0, pagine: &[], pagina: 0, chiuse: [0; SEZIONI], teste: [(0, 0, 0); SEZIONI], alta: 0, cima: [0; 4] }
    }
}

impl Posti {
    /// Un'app con la sola barra laterale, a fianco da `da` punti in su.
    pub fn lato(da: i32) -> Posti {
        Posti { su: [true, false], ha: [true, false], da, ..Posti::default() }
    }

    /// Con più pagine nella stessa barra, scelte in cima (`pagina`). Chiusa finché non la si apre.
    pub fn con(self, pagine: &'static [(u8, &'static str)]) -> Posti {
        Posti { su: [false; 2], pagine, ..self }
    }

    /// Non ha nessun posto.
    pub fn nessuno() -> Posti {
        Posti { ha: [false; 2], ..Posti::default() }
    }

    /// La barra laterale si vede, a fianco o sopra.
    pub fn aperta(&self, m: &Metrics) -> bool {
        self.larghi(m)[0] > 0 || self.sopra(m).is_some_and(|s| s.0 == 0)
    }

    /// Gli stessi, con la barra laterale solo se `c`: una pagina intera (telefono, Focus) non ce l'ha.
    pub fn se(mut self, c: bool) -> Posti {
        self.ha[0] = c;
        self.sopra *= c as usize;
        self
    }

    fn stanno(&self, m: &Metrics) -> [bool; 2] {
        let l = m.w >= self.da;
        [l, m.w - if l && self.su[0] { Lato::largo(m.w) } else { 0 } >= LARGO[1] + OPERA_MIN]
    }

    /// Larghezza delle due colonne a fianco (0 = chiusa, o non ci sta).
    pub fn larghi(&self, m: &Metrics) -> [i32; 2] {
        let s = self.stanno(m);
        larghezze(m.w, [Lato::largo(m.w), LARGO[1]], self.voluti, [self.su[0] && s[0] && self.ha[0], self.su[1] && s[1]])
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

    /// La barra laterale in `col`: ci si mettono occhielli, righe e cose proprie, poi `fine`.
    pub fn barra(&mut self, o: &mut Vec<u8>, col: [i32; 4], m: &Metrics) -> Lato {
        self.bordo(o, 0, col, m);
        let h = if self.pagine.is_empty() { 0 } else { m.riga() };
        self.cima = [col[0] + 12, col[1] + 12, col[2] - 24, h];
        let l = Lato::new(o, col, m, self.giu, if h > 0 { h + 8 } else { 0 }, self.chiuse);
        self.cima[3] = h;
        l
    }

    /// L'ispettore in `col` (`draw::aspetto`): torna dove si scrive.
    pub fn aspetto(&self, o: &mut Vec<u8>, col: [i32; 4], m: &Metrics) -> [i32; 4] {
        self.bordo(o, 1, col, m);
        draw::aspetto(o, col)
    }

    /// A fianco, il bordo si trascina: lo fa il sistema.
    fn bordo(&self, o: &mut Vec<u8>, k: usize, col: [i32; 4], m: &Metrics) {
        if self.sopra(m).is_none_or(|s| s.0 != k) {
            draw::bordo(o, k as u8, col);
        }
    }

    /// Finita la barra: `hits` sono le zone messe lì dentro, che qui prendono il loro posto sul foglio.
    pub fn fine<H>(&mut self, o: &mut Vec<u8>, l: Lato, hits: &mut [([i32; 4], H)]) {
        let (alta, piega) = (l.y + 4 - l.r[1], l.titoli(o));
        self.teste = [(0, 0, 0); SEZIONI];
        for (v, t) in self.teste.iter_mut().zip(l.teste.iter().filter(|_| piega)) {
            let [x, y, w, h] = l.testa(t.y - l.giu);
            // Sotto la riga delle pagine un titolo scorso via non si tocca.
            if y + h > l.r[1] {
                (*v, self.alta) = ((y, x + w - if t.piu { draw::PIU } else { 0 }, t.sigla), h);
            }
        }
        self.fondo = (alta - l.r[3]).max(0);
        draw::scorsa(o, l.r, l.giu, alta, hits);
        if !self.pagine.is_empty() {
            draw::segmenti_segni(o, self.cima, self.pagina, self.pagine);
        }
    }

    /// Apre la barra laterale alla pagina `i`.
    pub fn apri(&mut self, i: usize, m: &Metrics) {
        (self.pagina, self.giu) = (i, 0);
        if !self.aperta(m) {
            self.key(K_F1 + 8, m);
        }
    }

    /// Un clic sul titolo di una sezione la piega, uno su una pagina la apre.
    fn premi(&mut self, x: i32, y: i32) -> bool {
        let [px, py, pw, ph] = self.cima;
        if (py..py + ph).contains(&y) && (px..px + pw).contains(&x) {
            let i = ((x - px) as usize * self.pagine.len() / pw as usize).min(self.pagine.len() - 1);
            if i != self.pagina {
                (self.pagina, self.giu) = (i, 0);
            }
            return true;
        }
        let Some(&(.., sigla)) = self.teste.iter().find(|t| t.2 != 0 && (t.0..t.0 + self.alta).contains(&y) && x < t.1) else { return false };
        match self.chiuse.iter().position(|&c| c == sigla) {
            Some(i) => self.chiuse[i] = 0,
            None => {
                let i = self.chiuse.iter().position(|&c| c == 0).unwrap_or(0);
                self.chiuse[i] = sigla;
            }
        }
        true
    }

    /// Il velo sotto il posto aperto sopra l'opera.
    pub fn velo(&self, o: &mut Vec<u8>, m: &Metrics) {
        rect(o, [0, 0, m.w, m.h], 0, VELO);
    }

    /// Tasti, voci e clic dei posti; vero se l'ha usato. Da chiamare prima di `Metrics::misura`.
    pub fn key(&mut self, k: u32, m: &Metrics) -> bool {
        if self.ha == [false; 2] {
            return false;
        }
        if k & K_SYS != 0 {
            if k & SYS_LATI == SYS_LATI {
                self.voluti = [(k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32];
                return true;
            }
            let x = (k >> 12 & 0xFFF) as i32;
            if k & SYS_WHEEL != 0 {
                // Sopra la barra laterale scorre lei, non l'opera.
                let sua = self.sopra(m).map_or(x < self.larghi(m)[0], |s| s.0 == 0);
                if sua {
                    self.giu = (self.giu - k as u8 as i8 as i32 * 40).clamp(0, self.fondo);
                }
                return sua;
            }
            // Foglio più largo o più stretto: niente resta aperto sopra.
            if k & (SYS_FONT | SYS_CERCA | SYS_RIGA) == 0 && (x != m.w || (k & 0xFFF) as i32 != m.h) {
                self.giu = 0;
                self.sopra *= (x == m.w) as usize;
            }
            return false;
        }
        let sopra = self.sopra(m);
        if let Some(i) = (k & !0xFFFF == K_MENU).then(|| (k as u16).wrapping_sub(ID + 2) as usize).filter(|&i| i < self.pagine.len()) {
            self.apri(i, m);
            return true;
        }
        let i = if k == K_F1 + 8 || k == K_MENU | ID as u32 {
            0
        } else if k == K_MENU | (ID as u32 + 1) || k == 'i' as u32 | K_CTRL | K_ALT {
            1
        } else if k & (K_CLICK | K_MENU) == K_CLICK {
            let (x, y) = ((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
            let [lato, largo] = self.larghi(m);
            if x < sopra.map_or(lato, |s| if s.0 == 0 { s.1[2] } else { 0 }) && self.premi(x, y) {
                return true;
            }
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

    /// Le due voci in un menu loro, «Vista», se in questa forma c'è un posto da aprire.
    pub fn vista(&self, o: &mut Vec<u8>, m: &Metrics) {
        if self.ha[0] || self.ha[1] {
            menu(o, "Vista");
            self.declare(o, m);
        }
    }

    /// Le due voci nel menu del ☰ aperto per ultimo e i tasti nel titolo.
    pub fn declare(&self, o: &mut Vec<u8>, m: &Metrics) {
        for (i, p) in self.pagine.iter().enumerate() {
            item(o, ID + 2 + i as u16, ((self.aperta(m) && self.pagina == i) as u8) << 1, "", p.1);
        }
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
        let mut l = Posti::lato(760);
        assert!(!l.key(K_MENU | 991, &largo) && l.larghi(&largo) == [220, 0] && l.se(false).larghi(&largo) == [0, 0]);
        let medio = Metrics { w: 700, h: 640, ..Metrics::default() };
        assert!(l.larghi(&medio) == [0, 0] && l.key(K_F1 + 8, &medio) && l.sopra(&medio).is_some() && l.se(false).se(true).sopra(&medio).is_none());
    }

    /// Il bordo tirato: ognuno la sua misura, all'opera restano 320 e la barra stretta non si schiaccia.
    #[test]
    fn il_bordo_si_tira() {
        let m = |w| Metrics { w, h: 700, ..Metrics::default() };
        let mut p = Posti::default();
        assert!(p.key(K_SYS | SYS_LATI | 300 << 12 | 400, &m(1180)) && p.larghi(&m(1180)) == [300, 400]);
        assert_eq!(p.larghi(&m(900)), [300, 280], "stringendo cede prima l'aspetto");
        assert_eq!(p.larghi(&m(560)), [240, 0]);
        assert!(p.key(K_SYS | SYS_LATI | 10 << 12, &m(1180)) && p.larghi(&m(1180)) == [160, 280]);
        assert!(p.key(K_SYS | SYS_LATI, &m(1180)) && p.larghi(&m(1180)) == [220, 280]);
    }

    /// Una barra più lunga dell'isola scorre con la rotella, e i clic seguono quel che si vede.
    #[test]
    fn la_barra_scorre() {
        let m = Metrics { w: 900, h: 200, fs: 13, lh: 20, ..Metrics::default() };
        let mut p = Posti::lato(560);
        let giro = |p: &mut Posti| {
            let (mut o, mut hits) = (Vec::new(), Vec::new());
            let mut l = p.barra(&mut o, [0, 0, 220, m.h], &m);
            for k in 0..20 {
                hits.push((l.voce(&mut o, (draw::S_NIENTE, 0), "riga", "", 0), k));
            }
            p.fine(&mut o, l, &mut hits);
            hits.into_iter().filter(|h| h.0[3] > 0).map(|h| h.1).collect::<Vec<_>>()
        };
        let prima = giro(&mut p);
        assert!(prima[0] == 0 && prima.len() < 9);
        let su = |x: u32, d: i8| K_SYS | SYS_WHEEL | x << 12 | d as u8 as u32;
        assert!(!p.key(su(500, -3), &m), "sull'opera scorre l'opera");
        assert!(p.key(su(50, -100), &m) && giro(&mut p).last() == Some(&19));
        assert!(p.key(su(50, 100), &m) && giro(&mut p) == prima);
    }
}
