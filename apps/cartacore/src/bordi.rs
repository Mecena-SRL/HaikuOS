//! Intestazione, piè di pagina e numeri di pagina: gli stessi su ogni pagina, nei margini. Si scrivono
//! dove stanno (clic nel margine, o dalle voci di Inserisci); Invio, Esc o un clic altrove finiscono.
use super::*;
use haiku_testo::draw::*;

impl Carta {
    pub(crate) fn scrivi_bordo(&mut self, piede: Option<bool>) {
        self.bordo = piede;
        if piede.is_some() {
            (self.pages, self.popup) = (Some(true), false);
            self.layout();
            // In vista il margine della prima pagina toccato.
            let p = self.lay.get(self.vis_of(self.t.cur)).map_or(0, |v| v.page as usize);
            let y = self.bordo_y(p, piede == Some(true));
            if y < self.scroll || y + self.body() * 2 > self.scroll + self.view()[3] {
                self.scroll = y - self.view()[3] / 2;
                self.clamp_scroll();
            }
        }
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
        let (_, _, mg) = self.page();
        let size = self.body().clamp(6, 255) as u8;
        for p in 0..self.npages {
            for piede in [false, true] {
                let y = v[1] + self.bordo_y(p, piede) - self.scroll;
                if y < v[1] || y + size as i32 * 2 > v[1] + v[3] {
                    continue;
                }
                let qui = self.bordo == Some(piede);
                let testo = if qui && piede { self.t.side.piede.clone() } else if piede { self.piede_di(p) } else { self.t.side.testa.clone() };
                let x = self.page_x() + mg;
                line(o, x, y, size, TEXT3, 0, if qui { testo.chars().count() as u16 } else { u16::MAX }, &testo);
            }
        }
    }

    /// Clic nel margine alto o basso di una pagina: si scrive lì.
    pub(crate) fn clic_bordo(&mut self, y: i32) -> bool {
        if !self.paged() {
            return false;
        }
        let y = y - self.view()[1] + self.scroll;
        // Solo sulla riga di ciò che c'è già: un clic nel margine vuoto resta del testo.
        let q = &self.t.side;
        let ci = [!q.testa.is_empty(), !q.piede.is_empty() || q.numeri];
        let size = self.body();
        let dove = (0..self.npages).flat_map(|p| [(p, false), (p, true)]).find(|&(p, piede)| {
            let d = y - self.bordo_y(p, piede);
            ci[piede as usize] && (0..size * 3 / 2).contains(&d)
        }).map(|x| x.1);
        self.bordo = dove;
        dove.is_some()
    }

    /// I tasti mentre si scrive nel margine: vero se è fatto.
    pub(crate) fn tasto_bordo(&mut self, k: u32) -> bool {
        let Some(piede) = self.bordo else { return false };
        let t = if piede { &mut self.t.side.piede } else { &mut self.t.side.testa };
        match k & !K_SHIFT {
            13 | 27 => self.bordo = None,
            8 => _ = t.pop(),
            b => match char::from_u32(b).filter(|c| !c.is_control() && k & (K_CTRL | K_ALT) == 0 && t.chars().count() < 120) {
                Some(c) => t.push(c),
                None => return false,
            },
        }
        self.t.ver += 1;
        true
    }
}
