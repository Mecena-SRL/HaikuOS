//! «File cancellati»: ciò che non è più nemmeno nel Cestino ma che le copie automatiche hanno ancora. Si cerca una
//! copia per volta, a ogni giro della scrivania; «Rimetti» lo riporta dov'era.
use super::*;
use crate::apps::server::Cancellato;
use crate::gruppo::{self, Fine, Riga};
use crate::lato::Segno;

/// Quanti se ne tengono: per gli altri si scrive una parte del nome.
const TANTI: usize = 200;

#[derive(Default)]
pub(super) struct Copie {
    /// Ciò che si cerca, e il numero della ricerca finché non è finita.
    testo: Option<String>,
    ricerca: Option<u64>,
    v: Vec<Cancellato>,
    /// Le righe dell'ultimo disegno, e il loro tasto.
    righe: Vec<(usize, Rect)>,
    tasti: Vec<(usize, Rect)>,
    scelta: Option<usize>,
}

fn buttato(c: &Cancellato) -> bool {
    c.nome.starts_with(".Trash/")
}

/// Aggiunge i trovati di una copia. Di un file passato dal Cestino vale il posto di prima, se è rimasto uguale.
fn unisci(v: &mut Vec<Cancellato>, nuovi: Vec<Cancellato>) {
    for c in nuovi {
        let pieno = v.len() > TANTI;
        match v.iter_mut().find(|x| x.file == c.file) {
            Some(x) if buttato(x) && !buttato(&c) && (x.byte, x.quando) == (c.byte, c.quando) => *x = c,
            Some(_) => {}
            None if pieno => {}
            None => v.push(c),
        }
    }
}

/// Il nome della cartella dov'era, come lo dice la scrivania.
fn dove(fs: &Fs, c: &Cancellato) -> String {
    let Some((dir, _)) = c.nome.rsplit_once('/') else { return Files::dir_name(fs, fs.home) };
    let (prima, resto) = dir.split_once('/').map_or((dir, None), |(a, b)| (a, Some(b)));
    let radice = match prima {
        ".Trash" => Some(fs.trash),
        ".Shared" => fs.resolve(ROOT, "Users/Shared"),
        _ => fs.lookup(fs.home, prima),
    };
    let nome = radice.map_or_else(|| prima.into(), |d| Files::dir_name(fs, d));
    resto.map_or(nome.clone(), |r| format!("{nome}/{r}"))
}

impl Files {
    /// Un passo della ricerca. Vero se c'è da ridisegnare.
    pub(super) fn passo_copie(&mut self, cx: &mut Ctx) -> bool {
        if !self.tab.panes.iter().any(|p| p.dir == COPIE) {
            if self.copie.testo.is_some() {
                self.copie = Copie::default();
            }
            return false;
        }
        let t = self.search.text.trim();
        if self.copie.testo.as_deref() != Some(t) {
            let ricerca = cx.fs.cerca_cancellati(t);
            self.copie = Copie { testo: Some(t.into()), ricerca, ..Copie::default() };
            return true;
        }
        let Some(n) = self.copie.ricerca else { return false };
        match cx.fs.cancellati(n) {
            Some(l) => unisci(&mut self.copie.v, l),
            None => {
                self.copie.ricerca = None;
                self.copie.v.sort_by_key(|c| core::cmp::Reverse(c.quando));
            }
        }
        true
    }

    /// Quanti se ne sono trovati, per lo stato e la casella di ricerca.
    pub(super) fn conta_copie(&self) -> usize {
        self.copie.v.len().min(TANTI)
    }

    pub(super) fn stato_copie(&self) -> String {
        if self.copie.ricerca.is_some() { return crate::lang::tr("Cerco nelle copie automatiche…").into() }
        let n = self.conta_copie();
        format!("{n} {}", say(if n == 1 { "file cancellato" } else { "file cancellati" }, if n == 1 { "deleted file" } else { "deleted files" }))
    }

    /// L'elenco, al posto dei file del riquadro.
    pub(super) fn draw_copie(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, pi: usize) {
        let th = *cx.th;
        let old = p.clip_to(r);
        self.copie.righe.clear();
        self.copie.tasti.clear();
        let scroll = self.tab.panes[pi].scroll;
        let mut alto = r.h;
        if self.copie.v.is_empty() {
            let (t, f) = match () {
                _ if self.copie.ricerca.is_some() || self.copie.testo.is_none() => ("Cerco nelle copie automatiche…", ""),
                _ if self.copie.testo.as_deref() != Some("") => ("Nessun risultato", "Prova con una parte più corta del nome."),
                _ => ("Nessun file cancellato", "Le copie automatiche non hanno niente che non ci sia già."),
            };
            ui::vuoto(p, cx.icons, r, Sym::Clock, t, f, None, &th);
        } else {
            let tw = p.text_w_ex(th.fs, crate::lang::tr("Rimetti"), crate::text::Face::Ui, Weight::Bold) + 28;
            let v: Vec<Riga> = self.copie.v.iter().take(TANTI).enumerate().map(|(k, c)| {
                let nome = c.nome.rsplit('/').next().unwrap_or(&c.nome);
                let mut nota = date_str(c.quando, cx.now_min);
                if !c.cartella {
                    nota = format!("{nota} · {}", human_size(c.byte));
                }
                let nota = format!("{nota} · {}", dove(cx.fs, c));
                let (s, t) = if c.cartella { (Sym::Folder, rgb(0x3F5FA8)) } else { (Sym::Clock, rgb(0x7A7F8C)) };
                let riga = Riga::new(nome, nota).vera().segno(Segno::Tessera(s, t)).fine(Fine::Posto(tw));
                if self.copie.scelta == Some(k) { riga.scelta(true) } else { riga }
            }).collect();
            let m = 12;
            let (zone, mut fondo) = gruppo::righe(p, cx.icons, (r.x + m, r.y + m - scroll, r.w - 2 * m), &v, &th);
            for (k, z) in zone.iter().enumerate() {
                let b = Rect::new(z.1.r() - tw, z.1.cy() - 14, tw, 28);
                if b.b() > r.y && b.y < r.b() {
                    ui::tasto(p, b, "Rimetti", ui::Peso::Normale, false, &th);
                }
                self.copie.righe.push((k, z.0));
                self.copie.tasti.push((k, b));
            }
            if self.copie.v.len() > TANTI {
                p.text_fit(r.x + m + 4, fondo, th.fs_small, crate::lang::tr("Ce ne sono altri: scrivi una parte del nome."), th.text2, r.w - 2 * m - 8, Weight::Regular);
                fondo += th.fs * 2;
            }
            alto = fondo + scroll - r.y;
        }
        ui::scrollbar(p, r.inset(2), alto, r.h, scroll, &th);
        p.restore(old);
        let pn = &mut self.tab.panes[pi];
        pn.cells.clear();
        pn.content_h = alto;
        self.dirty |= core::mem::replace(&mut pn.rect, r).x != r.x;
    }

    /// Un clic nell'elenco: vero se era qui.
    pub(super) fn giu_copie(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8) -> bool {
        if self.pane().dir != COPIE || !self.pane().rect.contains(x, y) {
            return false;
        }
        let sotto = |v: &[(usize, Rect)]| v.iter().find(|z| z.1.contains(x, y)).map(|z| z.0);
        self.copie.scelta = sotto(&self.copie.righe);
        if let Some(k) = sotto(&self.copie.tasti).or(self.copie.scelta.filter(|_| clicks == 2)) {
            self.rimetti_copia(cx, k);
        }
        true
    }

    /// Frecce e Invio nell'elenco.
    pub(super) fn tasto_copie(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.pane().dir != COPIE || m.ctrl || m.alt || m.sup || !matches!(k, Key::Up | Key::Down | Key::Enter) {
            return false;
        }
        let (vista, alto, mut scroll) = (self.pane().rect, self.pane().content_h, self.pane().scroll);
        let r = ui::focus(&mut self.copie.scelta, &self.copie.righe, k, &mut scroll, vista, alto);
        self.pane_mut().scroll = scroll;
        if let Some(Some(i)) = r {
            self.rimetti_copia(cx, i);
        }
        true
    }

    /// Per le prove: il tasto «Cerca nelle copie» del Cestino vuoto, e i «Rimetti» dell'elenco.
    pub fn copie_r(&self) -> (Rect, Vec<Rect>) {
        (self.copie_r, self.copie.tasti.iter().map(|t| t.1).collect())
    }

    fn rimetti_copia(&mut self, cx: &mut Ctx, i: usize) {
        let Some(c) = self.copie.v.get(i).cloned() else { return };
        match cx.fs.rimetti_cancellato(&c) {
            Ok(id) => {
                self.copie.v.remove(i);
                self.copie.scelta = None;
                self.record(Op::Made(vec![id]));
                self.toast = Some((format!("{} «{}»", say("Rimesso in", "Put back in"), dove(cx.fs, &c)), cx.now_ms));
            }
            Err(e) => self.err = Some((e.into(), cx.now_ms)),
        }
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn di_un_file_buttato_vale_il_posto_di_prima() {
        let c = |nome: &str, quando, n, copia| Cancellato { nome: nome.into(), cartella: false, quando, byte: 3, copia, file: (n, 0) };
        let mut v = Vec::new();
        unisci(&mut v, vec![c(".Trash/a.txt", 5, 1, 9), c(".Trash/b.txt", 6, 2, 9), c("c.txt", 7, 3, 9)]);
        // «b» è cambiato dopo quella copia: si tiene l'ultimo.
        unisci(&mut v, vec![c("Documents/a.txt", 5, 1, 8), c("Documents/b.txt", 4, 2, 8), c("d/c.txt", 7, 3, 8)]);
        assert_eq!(v.iter().map(|c| (c.nome.as_str(), c.copia)).collect::<Vec<_>>(), [("Documents/a.txt", 8), (".Trash/b.txt", 9), ("c.txt", 9)]);
    }
}
