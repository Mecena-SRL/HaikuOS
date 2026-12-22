//! Cartellino grande (bibbia §7, Ivan 22/12/2026): fermandosi un secondo di più sul comando il nome diventa
//! spiegazione, con una figura, una frase e il tasto. Le frasi sono quelle di `verbs.rs`.
use super::*;

/// Da quando il puntatore è fermo, prima che il nome si apra.
const SOSTA: u32 = 1500;

/// Il comando sotto il puntatore.
pub(super) struct Spiega {
    foglio: u32,
    r: Rect,
    nome: String,
    tasto: String,
    /// Che cosa se ne sa (niente: resta il cartellino col nome).
    voce: Option<MenuItem>,
    da: u32,
    /// 0 si aspetta, 1 aperto, 2 si è fatto clic: non torna finché non si va altrove.
    fase: u8,
}

impl Desk {
    /// Il cartellino appena disegnato sul foglio `i`: se è un altro, la sosta ricomincia. Vero se quello
    /// piccolo va ancora mostrato.
    pub(super) fn sosta(&mut self, i: usize, tip: Option<&(Rect, String)>) -> bool {
        let foglio = self.wins[i].id;
        let Some((r, s)) = tip else {
            if self.spiega.as_ref().is_some_and(|s| s.foglio == foglio) {
                self.spiega = None;
            }
            return false;
        };
        if let Some(v) = self.spiega.as_ref().filter(|v| v.foglio == foglio && v.r == *r) {
            return v.fase != 1;
        }
        let (nome, tasto) = s.split_once(" · ").unwrap_or((s, ""));
        let voce = match self.head_at(i, r.cx(), r.cy()) {
            Some(fogli::Head::Verb(v)) => Some(v),
            _ => self.wins[i].app.menus(&self.fs).into_iter().flat_map(|m| m.1).find(|v| v.label.trim_end_matches('…') == nome),
        };
        let voce = Some(voce.unwrap_or_else(|| MenuItem::new(nome, "", 0))).filter(|v| !v.hint().is_empty());
        self.spiega = Some(Spiega { foglio, r: *r, nome: nome.into(), tasto: tasto.into(), voce, da: self.now, fase: 0 });
        true
    }

    /// Vero finché si aspetta.
    pub(super) fn spiega_tick(&mut self) -> bool {
        let Some(s) = self.spiega.as_mut().filter(|s| s.fase == 0 && s.voce.is_some()) else { return false };
        if self.now.wrapping_sub(s.da) >= SOSTA {
            (s.fase, self.scene_ok) = (1, false);
        }
        true
    }

    /// Un clic o un tasto: chi sa già che cosa fare non ha bisogno della spiegazione.
    pub(super) fn spiega_via(&mut self) {
        if let Some(s) = &mut self.spiega {
            (s.fase, self.scene_ok) = (2, false);
        }
    }

    /// La spiegazione aperta: nome, tasto e dov'è, per le prove.
    pub fn spiegato(&self) -> Option<(String, String)> {
        self.spiega.as_ref().filter(|s| s.fase == 1).map(|s| (s.nome.clone(), s.tasto.clone()))
    }

    pub(super) fn paint_spiega(&mut self, p: &mut Painter) {
        let Some(s) = self.spiega.as_ref().filter(|s| s.fase == 1 && self.overlay == Overlay::None) else { return };
        let (Some(v), true) = (&s.voce, self.index(s.foglio).is_some()) else { return };
        let th = self.th;
        let k = |n: i32| n * th.fs / 13;
        let (fs, lh, m) = (th.fs_small, th.fs_small * 3 / 2, k(12));
        // Dov'è basso o stretto la figura non ci sta: restano le parole.
        let grande = self.h >= 400 && self.w >= k(320);
        let (fw, fh) = if grande { (k(104), k(96)) } else { (0, 0) };
        let nome = crate::verbs::nome(v.verb);
        let tw = k(170);
        let righe = ui::a_capo(p, fs, crate::lang::tr(v.hint()), tw);
        // Il tasto sta accanto al nome; se non ci stanno tutti e due, va sotto la frase.
        let kw = if s.tasto.is_empty() { 0 } else { p.text_w(fs, &s.tasto) + 12 };
        let sotto = kw > 0 && p.text_w_ex(th.fs, &s.nome, crate::text::Face::Ui, Weight::Bold) + kw + 8 > tw;
        let h = (th.fs * 3 / 2 + k(4) + righe.len() as i32 * lh + if sotto { fs + 14 } else { 0 }).max(fh) + 2 * m;
        let x0 = if grande { fw + 2 * m } else { m };
        let w = x0 + tw + m;
        let y = if s.r.b() + 8 + h <= self.h - 8 { s.r.b() + 8 } else { s.r.y - 8 - h };
        let r = Rect::new((s.r.x - m).min(self.w - w - 8).max(8), y, w, h);
        self.paper(p, r, 14);
        if grande {
            let q = Rect::new(r.x + m, r.y + (h - fh) / 2, fw, fh);
            p.rrect(q, 8, ui::incavo(&th));
            crate::figure::figura(p, &mut self.icons, q, nome, v.sym, &th);
        }
        let (tx, mut ty) = (r.x + x0, r.y + m);
        p.text_fit(tx, ty, th.fs, &s.nome, th.text, tw - if sotto { 0 } else { kw }, Weight::Bold);
        let chiave = if sotto { Rect::new(tx, r.b() - m - fs - 8, kw, fs + 8) } else { Rect::new(r.r() - m - kw, ty - 1, kw, fs + 8) };
        if kw > 0 {
            p.rrect(chiave, 4, mix(th.window, th.text, 24));
            p.text_center(chiave, fs, &s.tasto, th.text2, Weight::Regular);
        }
        ty += th.fs * 3 / 2 + k(4);
        for l in &righe {
            p.text(tx, ty, fs, l, th.text2);
            ty += lh;
        }
    }
}
