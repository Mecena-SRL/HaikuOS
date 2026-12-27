//! Il testo da cantare, a finestra intera: le parole grandi sotto ciò che si registra e piccole su ogni prova, dove prendono
//! i colori dell'evidenziatore. Si incolla tutto insieme o si scrive una frase per volta.
use super::canta::Cosa;
use super::*;
use crate::banco::Banco;
use crate::geom::fade;
use crate::text::{Face, Weight};
use crate::ui::TextField;
use suite::diapason::{parole::Verso, segni::ROSSO};

pub(super) const CAMBIA: u16 = 4850;
pub(super) const VIA_FRASE: u16 = 4851;
pub(super) const VIA_TESTO: u16 = 4852;

/// Una parola al suo posto: da dove, quanto è larga, quando si canta.
type Posto<'a> = (i32, i32, u32, u32, &'a str);

/// Le parole di una frase dentro `q`: ognuna dove si canta, e se non ci stanno un poco più piccole.
fn posa<'a>(d: &Diapason, p: &mut Painter, v: &'a Verso, q: Rect, grande: i32) -> (i32, Vec<Posto<'a>>) {
    let mut fs = grande;
    loop {
        let mut x = q.x + 6;
        let posti = v.parole().into_iter().map(|(da, a, w)| {
            let l = p.width_raw(fs, w, Face::Ui, Weight::Regular);
            let qui = x.max(d.x_di(da) + 6);
            x = qui + l + fs / 3;
            (qui, l, da, a, w)
        }).collect();
        if x - fs / 3 <= q.r() || fs <= 9 {
            return (fs, posti);
        }
        fs -= (fs / 8).max(1);
    }
}

impl Diapason {
    fn posto_verso(&self, v: &Verso, r: Rect) -> Rect {
        Rect::new(self.x_di(v.at), r.y, self.x_di(v.end()) - self.x_di(v.at) - 4, r.h)
    }
    /// C'è una riga di parole: la voce che non ne ha chiede di metterle.
    pub(super) fn con_testo(&self, t: usize) -> bool {
        !self.song.versi.is_empty() || self.can.scrive.is_some() || self.e_voce(t)
    }
    pub(super) fn e_voce(&self, t: usize) -> bool {
        self.song.tracks.get(t).is_some_and(|k| vista::aspetto(k).0 == crate::icons::Sym::Voce)
    }
    /// Fin dove arriva una passata: la parola intera, e la prima e l'ultima prendono anche il silenzio accanto.
    pub(super) fn parola_a(&self, t: u32) -> Option<(u32, u32)> {
        let v = self.song.versi.iter().find(|v| (v.at..v.end()).contains(&t))?;
        let w = v.parole();
        let k = w.iter().rposition(|w| w.0 <= t).unwrap_or(0);
        Some((if k == 0 { v.at } else { w.get(k)?.0 }, w.get(k + 1).map_or(v.end(), |w| w.0)))
    }

    // ------------------------------------------------------------ scrivere e incollare

    /// Dagli appunti, dalla sezione che si vede; se non c'è niente si scrive a mano.
    pub(super) fn incolla_parole(&mut self, cx: &Ctx, da: u32) {
        self.can.scrive = None;
        if cx.clip.trim().is_empty() {
            return self.scrivi_frase(da, 2 * self.song.bar());
        }
        let testo = cx.clip.clone();
        self.cambia(|s| _ = s.incolla_testo(da, &testo));
    }
    pub(super) fn scrivi_frase(&mut self, at: u32, len: u32) {
        let era = self.song.versi.iter().find(|v| v.at == at);
        let mut f = TextField::new(era.map_or("", |v| &v.testo));
        // Chi incolla qui un testo intero lo mette tutto, una riga per frase.
        f.righe = true;
        self.can.scrive = Some((at, era.map_or(len, |v| v.len), f));
    }
    pub(super) fn frase_scritta(&mut self) {
        let Some((at, len, f)) = self.can.scrive.take() else { return };
        let testo = f.text;
        let era = self.song.versi.iter().find(|v| v.at == at).map_or("", |v| &v.testo);
        if testo.contains('\n') {
            self.cambia(|s| _ = s.incolla_testo(at, &testo));
        } else if testo.trim() != era {
            self.cambia(|s| s.scrivi_verso(at, len, &testo));
        }
    }
    /// Un tasto mentre si scrive una frase: Invio passa a quella dopo, se è vuota.
    pub(super) fn tasto_testo(&mut self, k: Key, m: Mods) -> bool {
        let Some((at, len, f)) = &mut self.can.scrive else { return false };
        let (dopo, len) = (*at + *len, *len);
        match k {
            Key::Esc => self.can.scrive = None,
            Key::Enter | Key::Tab => {
                let avanti = !f.text.trim().is_empty();
                self.frase_scritta();
                if avanti && dopo < self.pagina().1 && !self.song.versi.iter().any(|v| v.at < dopo + len && dopo < v.end()) {
                    self.scrivi_frase(dopo, len);
                }
            }
            _ => {
                f.key(k, m);
                if f.text.contains('\n') {
                    self.frase_scritta();
                }
            }
        }
        true
    }
    pub(super) fn giu_verso(&mut self, i: usize, x: i32) {
        let Some(v) = self.song.versi.get(i) else { return };
        let (at, fine) = (v.at, v.end());
        if self.presa.su {
            // Mentre si registra, il colore va alla prova che nasce.
            self.colora(self.presa.t, (0, at.max(self.presa.da), fine), self.can.voto);
            return;
        }
        self.gesto = Gesto::Verso { i, x, at, vivo: false };
    }
    /// Tirando si sposta, a mezzi movimenti.
    pub(super) fn tira_verso(&mut self, x: i32) {
        let Gesto::Verso { i, x: x0, at, vivo } = &mut self.gesto else { return };
        if !*vivo && (x - *x0).abs() < 5 {
            return;
        }
        let (i, x0, at, prima) = (*i, *x0, *at, !core::mem::replace(vivo, true));
        if prima {
            self.ricorda();
        }
        let g = self.song.beat() as i64 / 2;
        let a = at as i64 + self.tick_di(x) - self.tick_di(x0);
        self.song.sposta_verso(i, ((a + g / 2).max(0) / g * g) as u32);
    }
    pub(super) fn voci_verso(&mut self, i: usize) -> Vec<MenuItem> {
        self.can.verso = i;
        vec![MenuItem::new("Cambia le parole", "", CAMBIA), MenuItem::new("Incolla il testo da cantare", "Ctrl+V", INCOLLA), MenuItem::sep(), MenuItem::new("Elimina questa frase", "", VIA_FRASE), MenuItem::new("Togli tutto il testo", "", VIA_TESTO)]
    }
    pub(super) fn menu_verso(&mut self, id: u16) {
        let Some(v) = self.song.versi.get(self.can.verso).cloned() else { return };
        match id {
            CAMBIA => self.scrivi_frase(v.at, v.len),
            VIA_FRASE => self.cambia(|s| s.scrivi_verso(v.at, v.len, "")),
            _ => self.cambia(|s| s.versi.clear()),
        }
    }

    // ------------------------------------------------------------ il disegno

    /// Le parole grandi: quella che si canta adesso è forte, quelle che vengono sono grigie.
    pub(super) fn parole_grandi(&mut self, cx: &Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        let (da, a) = self.pagina();
        let due = 2 * self.song.bar();
        if self.song.versi.is_empty() && self.can.scrive.is_none() {
            let s = "Incolla il testo da cantare";
            let q = Rect::new(r.x + 8, r.cy() - 16, p.text_w(b.t[2], s) + 32, 32);
            b.bottone(p, q, s, false);
            b.testo(p, Rect::new(q.r() + 14, r.y, r.r() - q.r() - 14, r.h), 1, "Una riga per frase", b.ink3, false);
            self.zone.push((q, Zona::Canta(Cosa::Incolla)));
            return;
        }
        // Dove manca una frase se ne scrive una.
        for n in 0..(a - da) / due {
            let at = da + n * due;
            let q = Rect::new(self.x_di(at), r.y + 4, self.x_di(at + due) - self.x_di(at) - 4, r.h - 8);
            if self.presa.su || self.song.versi.iter().any(|v| v.at < at + due && at < v.end()) || self.can.scrive.as_ref().is_some_and(|s| s.0 < at + due && at < s.0 + s.1) {
                continue;
            }
            if p.tocco(q) > 0 {
                p.rrect(q, 6, b.riga);
                b.testo(p, Rect::new(q.x + 10, q.y, q.w - 12, q.h), 1, "Scrivi una frase", b.ink3, false);
            }
            self.zone.push((q, Zona::Canta(Cosa::Frase(at))));
        }
        let gira = self.presa.su || self.motore.suona();
        for (i, v) in self.song.versi.iter().enumerate().filter(|(_, v)| v.at < a && da < v.end()) {
            let q = self.posto_verso(v, r);
            if self.can.scrive.as_ref().is_some_and(|s| s.0 == v.at) {
                continue;
            }
            let (fs, posti) = posa(self, p, v, q, (r.h * 9 / 16).min(30));
            let alta = Rect::new(q.x, r.cy() - fs * 3 / 4, q.w, fs * 3 / 2);
            if self.presa.su {
                for &(x, y, voto) in &self.presa.voti {
                    self.sulle_parole(p, b, &posti, (x, y), alta, voto);
                }
            } else if p.tocco(q) > 0 {
                p.rrect(alta.inset(-2), 6, b.riga);
            }
            for (k, &(x, _, da, _, w)) in posti.iter().enumerate() {
                let dopo = posti.get(k + 1).map_or(v.end(), |w| w.2);
                let ora = gira && (da..dopo).contains(&self.testina);
                let c = if gira && self.testina < da { b.ink3 } else { b.ink };
                p.text_raw(x, r.cy() - fs * 5 / 8, fs, w, c, Face::Ui, if ora { Weight::Bold } else { Weight::Regular });
            }
            self.zone.push((q, Zona::Canta(Cosa::Verso(i))));
        }
        if let Some((at, len, f)) = &self.can.scrive {
            let q = Rect::new(self.x_di(*at), r.cy() - 18, self.x_di(at + len) - self.x_di(*at) - 4, 36);
            f.riquadro(p, q, "Una frase, poi Invio", true, cx.th);
        }
    }
    /// Il colore `voto` da `x` a `y` sotto le parole che copre; vero se ce n'è almeno una.
    fn sulle_parole(&self, p: &mut Painter, b: &Banco, posti: &[Posto], (x, y): (u32, u32), r: Rect, voto: u8) -> bool {
        let mut dentro = posti.iter().filter(|w| (x..y).contains(&((w.2 + w.3) / 2)));
        let Some(primo) = dentro.next() else { return false };
        let ultimo = dentro.last().unwrap_or(primo);
        segna::banda(p, b, Rect::new(primo.0 - 5, r.y, ultimo.0 + ultimo.1 + 10 - primo.0, r.h), voto, true);
        true
    }
    /// In fondo a una prova, fra `a` ed `e`: i colori, e sopra le parole. Senza parole i colori seguono il tempo.
    pub(super) fn banda_parole(&self, p: &mut Painter, b: &Banco, (a, e): (u32, u32), z: Rect, colori: &[(u32, u32, u8)]) {
        let r = Rect::new(z.x, z.y + 1, z.w, z.h - 4);
        let versi: Vec<_> = self.song.versi.iter().filter(|v| v.at < e && a < v.end()).map(|v| posa(self, p, v, self.posto_verso(v, z), b.t[1])).collect();
        for &(x, y, voto) in colori {
            let mut parole = false;
            for (_, posti) in &versi {
                parole |= self.sulle_parole(p, b, posti, (x, y), r, voto);
            }
            if !parole {
                let (x, y) = (self.x_di(x.max(a)).max(z.x) + 2, self.x_di(y.min(e)).min(z.r()) - 2);
                segna::banda(p, b, Rect::new(x, r.y, (y - x).max(2), r.h), voto, false);
            }
        }
        for (fs, posti) in &versi {
            for &(x, _, da, fine, w) in posti.iter().filter(|w| (a..e).contains(&w.2)) {
                let m = (da + fine) / 2;
                let voto = colori.iter().rev().find(|c| (c.0..c.1).contains(&m)).map_or(0, |c| c.2);
                let c = match voto {
                    0 => b.ink2,
                    ROSSO => fade(b.ink, 130),
                    _ => b.ink,
                };
                p.text_raw(x, r.cy() - fs * 5 / 8, *fs, w, c, Face::Ui, Weight::Regular);
            }
        }
    }
}
