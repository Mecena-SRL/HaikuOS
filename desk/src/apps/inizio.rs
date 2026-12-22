//! L'inizio di un'app che fa documenti (bibbia, «Inizio con modelli»): avviata senza un documento mostra pochi
//! modelli veri, il primo sempre vuoto, e gli ultimi. Chi scrive comincia subito dal foglio vuoto.
use crate::app::{app_for_file, App, AppKind, Chiede, Ctx};
use crate::desk::{quando, vicino, Desk};
use crate::fs::{Fs, Id};
use crate::geom::{rgba, Rect};
use crate::input::{Key, Mods};
use crate::lang::tr;
use crate::paint::Painter;
use crate::text::Weight;
use alloc::{boxed::Box, string::String, vec::Vec};

/// Quanti degli ultimi.
const ULTIMI: usize = 5;

/// Un foglio vero, che qui si vede in piccolo: un modello, o uno degli ultimi col suo file.
struct Foglio(Box<dyn App>, Option<Id>);

pub struct Inizio {
    k: AppKind,
    fogli: Vec<Foglio>,
    nomi: &'static [&'static str],
    pagina: (i32, i32),
    qui: usize,
    premuto: Option<usize>,
    posti: Vec<Rect>,
    area: Rect,
    /// Quanto è scorso e quanto è alto il tutto.
    giu: i32,
    alto: i32,
    /// Quello scelto: da qui in poi il foglio è suo (`Chiede::Diventa`).
    scelto: Option<Foglio>,
}

impl Inizio {
    /// `None` se l'app `k` non ha modelli.
    pub fn di(k: AppKind, fs: &Fs, ora: u32) -> Option<Inizio> {
        if !matches!(k, AppKind::Documents | AppKind::Griglia | AppKind::Scena | AppKind::Diapason) {
            return None;
        }
        let vuoto = Desk::make_app(k, None, fs);
        let (nomi, pagina) = vuoto.modelli();
        let mut fogli = alloc::vec![Foglio(vuoto, None)];
        for i in 1..nomi.len() {
            let mut a = Desk::make_app(k, None, fs);
            a.modello(i, ora);
            fogli.push(Foglio(a, None));
        }
        let suoi = fs.recents.iter().rev().filter(|&&f| fs.get(f).is_some_and(|n| !n.is_dir() && n.parent != fs.trash && app_for_file(&n.kind, &n.name) == k));
        fogli.extend(suoi.take(ULTIMI).map(|&f| Foglio(Desk::make_app(k, Some(f), fs), Some(f))));
        Some(Inizio { k, fogli, nomi, pagina, qui: 0, premuto: None, posti: Vec::new(), area: Rect::default(), giu: 0, alto: 0, scelto: None })
    }

    /// I posti dei fogli e dei titoli delle due parti, dall'alto; ritorna quanto è alto il tutto.
    fn disponi(&mut self, r: Rect, fs: i32) -> [i32; 2] {
        let (m, gap) = if r.w < 600 { (20, 16) } else { (32, 28) };
        let (n, largo) = (self.nomi.len(), r.w - 2 * m + gap);
        // Una pagina si stringe fino a un settimo, se così ne sta una in più per riga.
        let cols = (largo / (self.pagina.0 * 6 / 7 + gap)).clamp(1, n.max(self.fogli.len() - n) as i32);
        let w = self.pagina.0.min(largo / cols - gap);
        let h = self.pagina.1 * w / self.pagina.0;
        let x0 = r.x + (r.w - cols * (w + gap) + gap) / 2;
        let (testa, passo) = (fs * 5 / 4 + 14, h + fs * 5 / 2 + 24);
        let mut y = r.y + if r.h < 300 { 12 } else { 28 } - self.giu;
        let mut titoli = [y; 2];
        self.posti.clear();
        for (t, k) in [n, self.fogli.len() - n].into_iter().enumerate().filter(|v| v.1 > 0) {
            titoli[t] = y;
            y += testa;
            self.posti.extend((0..k as i32).map(|i| Rect::new(x0 + i % cols * (w + gap), y + i / cols * passo, w, h)));
            y += (k as i32 + cols - 1) / cols * passo + 6;
        }
        self.alto = y + self.giu - r.y;
        titoli
    }

    fn scegli(&mut self, fs: &Fs, i: usize) {
        self.scelto = match self.fogli[i].1 {
            // Riletto adesso: intanto può essere cambiato.
            Some(f) if fs.exists(f) => Some(Foglio(Desk::make_app(self.k, Some(f), fs), Some(f))),
            Some(_) => None,
            None => Some(self.fogli.swap_remove(i)),
        };
    }

    fn scorri(&mut self, d: i32) {
        self.giu = (self.giu + d).clamp(0, (self.alto - self.area.h).max(0));
    }
}

impl App for Inizio {
    fn kind(&self) -> AppKind {
        self.k
    }
    fn title(&self, fs: &Fs) -> String {
        self.scelto.as_ref().map_or_else(|| tr(self.k.name()).into(), |s| s.0.title(fs))
    }
    fn size(&self) -> (i32, i32) {
        self.fogli[0].0.size()
    }
    fn chiede(&mut self) -> Option<Chiede> {
        self.scelto.take().map(|s| Chiede::Diventa(s.0, s.1))
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        if let Some(s) = &mut self.scelto {
            return s.0.draw(cx, p, r, focus);
        }
        let th = *cx.th;
        p.fill(r, th.toolbar);
        self.area = r;
        self.scorri(0);
        let titoli = self.disponi(r, th.fs);
        let n = self.nomi.len();
        let x = self.posti[0].x;
        p.title_fit(x, titoli[0], th.fs, tr("Comincia da"), th.text2, r.r() - x);
        if self.fogli.len() > n {
            p.title_fit(x, titoli[1], th.fs, tr("Ultimi"), th.text2, r.r() - x);
        }
        for (i, &q) in self.posti.iter().enumerate() {
            if q.b() + th.fs * 3 < r.y || q.y > r.b() {
                continue;
            }
            let Foglio(a, f) = &self.fogli[i];
            let caldo = p.tocco(Rect::new(q.x, q.y, q.w, q.h + th.fs * 5 / 2 + 12)) > 0;
            p.shadow(q, 5, if caldo { 14 } else { 8 }, 2, rgba(th.shadow, if th.dark { 150 } else { 80 }));
            p.rrect(q, 5, th.window);
            if i == 0 {
                // Il foglio vuoto: un più di luce.
                p.fill(Rect::new(q.cx() - 9, q.cy() - 1, 18, 2), th.accent);
                p.fill(Rect::new(q.cx() - 1, q.cy() - 9, 2, 18), th.accent);
            } else {
                a.in_piccolo(p, q, &th);
            }
            if i == self.qui && focus {
                p.stroke(q.inset(-3), 8, 2, th.accent);
            } else {
                p.stroke(q, 5, 1, th.sep);
            }
            let nome = f.map_or_else(|| tr(self.nomi[i]).into(), |f| cx.fs.display_name(f));
            let fuori = if r.w < 600 { 6 } else { 12 };
            let riga = Rect::new(q.x - fuori, q.b() + 9, q.w + 2 * fuori, th.fs * 5 / 4);
            p.text_center(riga, th.fs, &nome, th.text, Weight::Regular);
            if let Some(f) = f {
                p.text_center(riga.offset(0, th.fs * 5 / 4), th.fs_small, &quando(cx.fs.visto(*f), cx.now_min), th.text3, Weight::Regular);
            }
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        if let Some(s) = &mut self.scelto {
            return s.0.down(cx, x, y, clicks, m);
        }
        // Anche il nome sotto la pagina è suo.
        self.premuto = self.posti.iter().position(|q| Rect::new(q.x, q.y, q.w, q.h + 40).contains(x, y));
        self.qui = self.premuto.unwrap_or(self.qui);
    }
    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        if let Some(i) = self.premuto.take().filter(|&i| self.scelto.is_none() && self.posti[i].inset(-40).contains(x, y)) {
            self.scegli(cx.fs, i);
        }
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.scorri(-d * 40);
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match k {
            _ if self.scelto.is_some() => {}
            Key::Enter | Key::Char(' ') => {
                self.scegli(cx.fs, self.qui);
                return true;
            }
            Key::Left | Key::Right | Key::Up | Key::Down if !m.cmd() => {
                self.qui = vicino(&self.posti, self.qui, k).unwrap_or(self.qui);
                if let Some(q) = self.posti.get(self.qui) {
                    // Resta in vista, col titolo sopra e il nome sotto.
                    let (su, giu) = (self.area.y + 40 - q.y, q.b() + 50 - self.area.b());
                    self.scorri(if su > 0 { -su } else { giu.max(0) });
                }
                return true;
            }
            Key::Esc => {
                self.scegli(cx.fs, 0);
                return true;
            }
            // Chi scrive, o incolla, vuole il foglio vuoto: quel che ha scritto c'è già.
            Key::Char(c) if !c.is_control() && !m.alt && (!m.cmd() || c == 'v') => self.scegli(cx.fs, 0),
            _ => return false,
        }
        self.scelto.as_mut().is_some_and(|s| s.0.key(cx, k, m))
    }
}
