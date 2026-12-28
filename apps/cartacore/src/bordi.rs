//! Ciò che si scrive fuori dal testo: intestazione, piè di pagina, note a piè di pagina e l'indirizzo
//! di un collegamento. Si scrive dove sta; Invio, Esc o un clic altrove finiscono.
use super::*;
use haiku_testo::draw::*;

/// Che cosa si sta scrivendo (`Carta::scrive`): da `PIEDINO` in su, la nota.
pub(crate) const TESTA: u16 = 0;
pub(crate) const PIEDE: u16 = 1;
pub(crate) const LINK: u16 = 2;
pub(crate) const PIEDINO: u16 = 10;

impl Carta {
    pub(crate) fn scrivi_bordo(&mut self, cosa: u16) {
        self.scrive = Some(cosa);
        self.popup = false;
        if cosa == LINK {
            return;
        }
        if cosa < LINK {
            self.pages = Some(true);
        }
        self.key.0 = u32::MAX;
        self.layout();
        // In vista il posto dove si scrive.
        let p = self.lay.get(self.vis_of(self.t.cur)).map_or(0, |v| v.page as usize);
        let y = match cosa {
            TESTA | PIEDE => self.bordo_y(p, cosa == PIEDE),
            _ => self.piedi.iter().find(|x| x.1 == (cosa - PIEDINO) as usize).map_or(self.scroll, |x| x.0),
        };
        if y < self.scroll || y + self.body() * 2 > self.scroll + self.view()[3] {
            self.scroll = y - self.view()[3] / 2;
            self.clamp_scroll();
        }
    }

    /// Il collegamento sulla scelta, sulla parola, o da scrivere nel cursore.
    pub(crate) fn chiedi_link(&mut self) {
        let k = self.attr() & RUN_K;
        self.indirizzo.0 = (k >> 25).checked_sub(1).and_then(|i| self.t.side.link.get(i as usize)).cloned().unwrap_or_default();
        let c = self.t.cur;
        // Dentro un collegamento, tutto lui.
        let tutto = (k != 0).then(|| {
            let r = &self.t.side.runs[c.row];
            let col = c.col.min(r.len().saturating_sub(1));
            let a = col - r[..col].iter().rev().take_while(|&&x| x & RUN_K == k).count();
            (at(c.row, a), at(c.row, col + r[col..].iter().take_while(|&&x| x & RUN_K == k).count()))
        });
        // Senza scelta, tutto ciò che sta fra due spazi (un indirizzo ha i punti), senza la punteggiatura in fondo.
        let l: Vec<char> = self.t.lines[c.row].chars().collect();
        let dentro = |x: &char| !x.is_whitespace() && !matches!(x, '\u{F000}'..='\u{F2FF}');
        let a = c.col - l[..c.col].iter().rev().take_while(|x| dentro(x)).count();
        let mut b = c.col + l[c.col..].iter().take_while(|x| dentro(x)).count();
        while b > a && ".,;:!?)".contains(l[b - 1]) {
            b -= 1;
        }
        let parola = (b > a).then(|| (at(c.row, a), at(c.row, b)));
        // Se è già un indirizzo, è lui quello proposto.
        if let Some((a, b)) = parola.filter(|_| k == 0 && self.t.sel().is_none()) {
            let s = &l[a.col..b.col];
            if s.windows(2).any(|w| w[0] == '.' && w[1].is_alphabetic()) {
                self.indirizzo.0 = s.iter().collect();
            }
        }
        (self.indirizzo.1, self.indirizzo.2) = self.t.sel().or(tutto).or(parola).unwrap_or((c, c));
        self.scrivi_bordo(LINK);
    }

    fn metti_link(&mut self) {
        let (u, mut a, mut b) = core::mem::take(&mut self.indirizzo);
        if a == b {
            if u.is_empty() {
                return;
            }
            self.t.go(a, false);
            self.t.type_str(&u);
            b = self.t.cur;
            a = at(b.row, b.col - chars(&u));
        }
        let k = self.t.side.collega(&u);
        self.t.restyle(a, b, |p| p.runs.iter_mut().for_each(|x| *x = *x & !RUN_K | k));
        self.t.go(b, false);
    }

    /// L'indirizzo del collegamento dove sta il cursore.
    pub fn link_qui(&self) -> Option<&str> {
        let i = ((self.attr() & RUN_K) >> 25).checked_sub(1)?;
        self.t.side.link.get(i as usize).map(|s| s.as_str())
    }

    /// y nel documento della riga d'intestazione o di piè della pagina `p`.
    pub(crate) fn bordo_y(&self, p: usize, piede: bool) -> i32 {
        let (_, ph, mg) = self.page();
        self.page_top(p) + if piede { ph - mg / 2 - self.body() / 2 } else { mg / 2 - self.body() / 2 }
    }

    /// Il piè di pagina `p` come si legge: il testo, col numero se c'è.
    pub(crate) fn piede_di(&self, p: usize) -> String {
        let q = &self.t.side;
        match (q.piede.is_empty(), q.numeri) {
            (_, false) => q.piede.clone(),
            (true, true) => format!("{}", p + 1),
            (false, true) => format!("{} · {}", q.piede, p + 1),
        }
    }

    pub(crate) fn paint_bordi(&mut self, o: &mut Vec<u8>, v: [i32; 4]) {
        let (pw, _, mg) = self.page();
        let size = self.body().clamp(6, 255) as u8;
        let visto = |y: i32| y >= v[1] && y + size as i32 * 2 <= v[1] + v[3];
        let x = self.page_x() + mg;
        for p in 0..if self.paged() { self.npages } else { 0 } {
            for piede in [false, true] {
                let y = v[1] + self.bordo_y(p, piede) - self.scroll;
                if !visto(y) {
                    continue;
                }
                let qui = self.scrive == Some(piede as u16);
                let testo = if qui && piede { self.t.side.piede.clone() } else if piede { self.piede_di(p) } else { self.t.side.testa.clone() };
                line(o, x, y, size, TEXT3, 0, if qui { testo.chars().count() as u16 } else { u16::MAX }, &testo);
            }
        }
        // Le note: un filo sopra la prima di ogni pagina.
        let piccolo = self.corpo_nota().clamp(6, 255);
        let alta = piccolo * 7 / 5;
        let mut prima = i32::MIN;
        for (y, n, righe) in &self.piedi {
            let y = v[1] + y - self.scroll;
            if y != prima && y - 6 >= v[1] && y < v[1] + v[3] {
                rect(o, [x, y - 4, (pw - 2 * mg) / 4, 1], 0, SEP);
            }
            prima = y + alta * righe.len() as i32;
            for (i, r) in righe.iter().enumerate() {
                let y = y + i as i32 * alta;
                if visto(y) {
                    let fine = self.scrive == Some(PIEDINO + *n as u16) && i + 1 == righe.len();
                    line(o, x, y, piccolo as u8, TEXT2, 0, if fine { r.chars().count() as u16 } else { u16::MAX }, r);
                }
            }
        }
    }

    /// La casella dell'indirizzo, sotto il cursore.
    pub(crate) fn paint_indirizzo(&self, o: &mut Vec<u8>) {
        if self.scrive != Some(LINK) {
            return;
        }
        let (m, v) = (self.t.m, self.view());
        let w = (m.fs * 24).min(v[2] - 8);
        let [x, y, _, h] = self.colora_qui;
        let r = [x.min(v[0] + v[2] - w - 4).max(v[0] + 4), y + h + 4, w, m.lh * 2 + 12];
        rect(o, [r[0] - 1, r[1] - 1, r[2] + 2, r[3] + 2], 7, SEP);
        rect(o, r, 6, WINDOW);
        label(o, r[0] + 8, r[1] + 4, 0, m.fs as u8, TEXT2, 0, "Indirizzo del collegamento");
        let u = &self.indirizzo.0;
        let salta = chars(u).saturating_sub((w / (m.fs / 2).max(1)) as usize);
        let coda: String = u.chars().skip(salta).collect();
        line(o, r[0] + 8, r[1] + m.lh + 8, m.fs as u8, TEXT, 0, chars(&coda) as u16, &coda);
    }

    /// Clic nel margine alto o basso di una pagina, o su una nota: si scrive lì.
    pub(crate) fn clic_bordo(&mut self, y: i32) -> bool {
        let y = y - self.view()[1] + self.scroll;
        let size = self.body();
        let alta = self.corpo_nota() * 7 / 5;
        let nota = self.piedi.iter().find(|x| (x.0..x.0 + alta * x.2.len() as i32).contains(&y)).map(|x| PIEDINO + x.1 as u16);
        // Solo sulla riga di ciò che c'è già: un clic nel margine vuoto resta del testo.
        let q = &self.t.side;
        let ci = [!q.testa.is_empty(), !q.piede.is_empty() || q.numeri];
        self.scrive = nota.or_else(|| {
            let n = if self.paged() { self.npages } else { 0 };
            (0..n).flat_map(|p| [(p, false), (p, true)]).find(|&(p, piede)| ci[piede as usize] && (0..size * 3 / 2).contains(&(y - self.bordo_y(p, piede)))).map(|x| x.1 as u16)
        });
        self.scrive.is_some()
    }

    /// I tasti mentre si scrive fuori dal testo: vero se è fatto.
    pub(crate) fn tasto_bordo(&mut self, k: u32) -> bool {
        let Some(cosa) = self.scrive else { return false };
        let t = match cosa {
            TESTA => &mut self.t.side.testa,
            PIEDE => &mut self.t.side.piede,
            LINK => &mut self.indirizzo.0,
            n => match self.t.side.piedini.get_mut((n - PIEDINO) as usize) {
                Some(t) => t,
                None => return false,
            },
        };
        match k & !K_SHIFT {
            13 => {
                self.scrive = None;
                if cosa == LINK {
                    self.metti_link();
                }
            }
            27 => self.scrive = None,
            8 => _ = t.pop(),
            // Incolla nell'indirizzo.
            k if k == K_CTRL | 'v' as u32 => t.extend(self.t.clip.chars().filter(|c| !c.is_control())),
            b => match char::from_u32(b).filter(|c| !c.is_control() && k & (K_CTRL | K_ALT) == 0 && t.chars().count() < 2000) {
                Some(c) => t.push(c),
                None => return false,
            },
        }
        if cosa != LINK {
            self.t.ver += 1;
        }
        true
    }
}
