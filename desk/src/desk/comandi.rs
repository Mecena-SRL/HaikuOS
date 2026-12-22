//! Comandi nella casella di Cerca del titolo (bibbia §7, Ivan 22/12/2026): si scrive che cosa si vuole
//! fare, sotto la casella compaiono i comandi dell'app col loro tasto e Invio li esegue. Le voci sono
//! quelle di `App::menus`: l'app non fa nulla.
use super::*;

/// Al più tante voci: è un suggerimento, non il menu.
const VOCI: usize = 4;

#[derive(Default)]
pub(super) struct Comandi {
    /// Le parole per cui la persona ha scelto, e che cosa: una voce, `None` la casella, oltre l'ultima
    /// il foglietto è chiuso. Cambiate le parole si ricomincia.
    scelta: (String, Option<usize>),
    /// Com'è stato disegnato (vuoto: non c'è).
    r: Rect,
    righe: Vec<(Rect, MenuItem)>,
}

impl Desk {
    /// Il foglio con la casella accesa, i comandi per le sue parole e quello scelto. Se l'app non ha
    /// trovato niente il primo è già scelto; se no Invio resta suo, e ai comandi si scende con ↓.
    fn comandi_ora(&self) -> Option<(usize, String, Vec<MenuItem>, Option<usize>)> {
        let i = self.top_index().filter(|&i| self.wins[i].cerca && self.overlay == Overlay::None)?;
        let (campo, stato) = self.wins[i].app.cerca()?;
        let q = crate::fs::lower(campo.text.trim());
        if q.chars().count() < 3 {
            return None;
        }
        // Prima chi comincia così, poi chi ha la parola in mezzo, poi i sinonimi.
        let mut v: Vec<(u8, MenuItem)> = Vec::new();
        for it in self.wins[i].app.menus(&self.fs).into_iter().flat_map(|m| m.1).filter(|it| it.enabled && it.id != 0 && !it.is_sep()) {
            let l = crate::fs::lower(&it.label);
            let grado = if l.starts_with(&q) {
                0
            } else if l.split_inclusive(' ').scan(0, |a, w| { *a += w.len(); Some(*a) }).any(|a| l[a..].starts_with(&q)) {
                1
            } else if it.also().split(' ').any(|w| w.starts_with(&q)) {
                2
            } else {
                continue;
            };
            if !v.iter().any(|o| o.1.id == it.id || o.1.label == it.label) {
                v.push((grado, it));
            }
        }
        v.sort_by_key(|e| e.0);
        v.truncate(VOCI);
        let s = match &self.comandi.scelta {
            (t, s) if *t == q => *s,
            _ => (stato == crate::lang::say("Nessun risultato", "No results")).then_some(0),
        };
        (!v.is_empty() && s.is_none_or(|s| s < v.len())).then(|| (i, q, v.into_iter().map(|e| e.1).collect(), s))
    }

    /// Frecce e Invio nella casella, se c'è un comando da scegliere: vero se il tasto è suo.
    pub(super) fn comandi_key(&mut self, k: Key, m: Mods) -> bool {
        if m != Mods::NONE || !matches!(k, Key::Up | Key::Down | Key::Enter) {
            self.comandi.scelta = Default::default();
            return false;
        }
        let Some((i, q, mut v, s)) = self.comandi_ora() else { return false };
        let s = match (k, s) {
            (Key::Enter, Some(s)) => {
                self.comando_fai(i, v.swap_remove(s));
                return true;
            }
            (Key::Down, s) => Some(s.map_or(0, |s| s + 1)),
            (Key::Up, Some(s)) => s.checked_sub(1),
            _ => return false,
        };
        self.comandi.scelta = (q, s);
        // Oltre l'ultimo il foglietto si chiude e la freccia va all'app.
        s.is_none_or(|s| s < v.len())
    }

    /// La casella si chiude come con Esc, poi il comando parte.
    fn comando_fai(&mut self, i: usize, it: MenuItem) {
        let id = self.wins[i].id;
        let mut cx = ctx!(self);
        self.wins[i].app.cerca_key(&mut cx, Key::Esc, Mods::NONE);
        self.cerca_su(i, false);
        self.process_reqs();
        self.menu_owner = Some(id);
        self.run(it);
    }

    /// Il puntatore è sul foglietto: la voce sotto si sceglie da sola.
    pub(super) fn comandi_passa(&mut self, x: i32, y: i32) {
        if let Some(k) = self.comandi.righe.iter().position(|r| r.0.contains(x, y)) {
            if let Some((_, q, ..)) = self.comandi_ora() {
                self.comandi.scelta = (q, Some(k));
            }
        }
    }

    pub(super) fn comandi_in(&self, x: i32, y: i32) -> bool {
        self.comandi.r.contains(x, y)
    }

    /// Clic: vero se era sul foglietto.
    pub(super) fn comandi_premi(&mut self, x: i32, y: i32) -> bool {
        if self.overlay != Overlay::None || !self.comandi_in(x, y) {
            return false;
        }
        let it = self.comandi.righe.iter().find(|r| r.0.contains(x, y)).map(|r| r.1.clone());
        if let (Some(it), Some(i)) = (it, self.top_index()) {
            self.comando_fai(i, it);
        }
        true
    }

    /// Il comando scelto detto dal lettore di schermo: nome e tasto.
    pub(super) fn comando_detto(&self) -> Option<String> {
        let (.., v, s) = self.comandi_ora()?;
        let it = &v[s?];
        Some(format!("{}: {}, {}", crate::lang::tr("Comandi"), it.label, crate::lang::tr(it.key)))
    }

    /// I comandi proposti e quello scelto, per le prove: nome, tasto e dove sono.
    pub fn comandi_view(&self) -> Vec<(Rect, String, bool)> {
        let s = self.comandi_ora().and_then(|c| c.3);
        self.comandi.righe.iter().enumerate().map(|(k, (r, it))| (*r, it.label.clone(), s == Some(k))).collect()
    }

    pub(super) fn paint_comandi(&mut self, p: &mut Painter) {
        (self.comandi.r, self.comandi.righe) = Default::default();
        let Some((i, q, v, s)) = self.comandi_ora() else { return };
        let Some(c) = self.head_rect(i, |h| matches!(h, fogli::Head::Cerca(false))) else { return };
        let (th, (riga, _)) = (self.th, self.menu_passo());
        let w = c.w.max(th.fs * 24).min(self.w - 16);
        let testa = th.fs_small * 5 / 4 + 10;
        // Il posto del segno c'è solo se qualcuno lo ha.
        let n = if v.iter().any(|it| it.sym.is_some() || it.checked) { th.fs + 3 } else { 0 };
        let r = Rect::new(c.x.min(self.w - 8 - w).max(8), c.b() + 6, w, testa + v.len() as i32 * riga + 6);
        self.paper(p, r, th.radius);
        p.text_ex(r.x + 16, r.y + 7, th.fs_small, crate::lang::tr("Comandi"), th.text3, crate::text::Face::Ui, Weight::Bold);
        for (k, it) in v.into_iter().enumerate() {
            let rr = Rect::new(r.x + 6, r.y + testa + k as i32 * riga, w - 12, riga);
            let su = s == Some(k);
            if su {
                p.rrect(rr, rr.h / 2, th.accent);
            }
            let (fg, fk) = if su { (rgb(0xFFFFFF), rgb(0xFFFFFF)) } else { (th.text, th.text3) };
            let y = rr.y + (rr.h - th.fs * 5 / 4) / 2;
            if let Some(sym) = it.sym.or(it.checked.then_some(Sym::Check)) {
                draw_sym(p, &mut self.icons, sym, Rect::new(rr.x + 10, rr.cy() - n / 2, n, n), fg);
            }
            let tasto = if self.pollice() { "" } else { crate::lang::tr(it.key) };
            let kw = if tasto.is_empty() { 0 } else { p.text_w(th.fs, tasto) + 12 };
            let x = rr.x + 10 + if n > 0 { n + 10 } else { 0 };
            ui::trovato(p, x, y, th.fs, &it.label, &q, fg, rr.r() - 12 - kw - x);
            p.text(rr.r() - kw, y, th.fs, tasto, fk);
            self.comandi.righe.push((rr, it));
        }
        self.comandi.r = r;
    }
}
