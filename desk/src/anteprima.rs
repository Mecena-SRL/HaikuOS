//! Chi e un assaggio (bibbia, «Elenchi e menu»): il ritratto di una persona e la riga con anteprima, uguali in
//! Posta, Messaggi, Telefono e Contatti. Col dito la riga scorre di lato e fa la cosa più comune.
use crate::geom::*;
use crate::icons::{draw_sym, Icons, Sym};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_testo::draw::{R_ALLARME, R_NUOVA, R_PRESA, R_RITRATTO, R_SCELTA, R_STELLA};

/// Le iniziali di `nome` (o `volto`) in un tondo del suo colore, sempre lo stesso.
pub fn ritratto(p: &mut Painter, ic: Option<&mut Icons>, q: Rect, nome: &str, volto: Option<Sym>, th: &Theme) {
    let ini: String = nome.split_whitespace().filter_map(|w| w.chars().next().filter(|c| c.is_alphanumeric())).take(2).flat_map(char::to_uppercase).collect();
    if let Some(s) = volto.or(ini.is_empty().then_some(Sym::User)) {
        p.circle(q.cx(), q.cy(), q.w / 2, th.sel_soft);
        if let Some(ic) = ic {
            draw_sym(p, ic, s, q.centered(q.w / 2, q.w / 2), th.text2);
        }
        return;
    }
    // FNV-1a, bit alti: colori ben sparsi anche fra nomi simili. Terracotta, sabbia, luce e verde.
    let h = nome.bytes().fold(0x811c_9dc5u32, |a, b| (a ^ b as u32).wrapping_mul(0x0100_0193));
    let ink = rgb(0x0D1B2E);
    let (fondo, ink) = [(th.accent, th.on(th.accent)), (rgb(0xDE7B63), ink), (rgb(0xEFCE8C), ink), (th.green, th.on(th.green))][(h >> 16) as usize % 4];
    p.circle(q.cx(), q.cy(), q.w / 2, fondo);
    let s = (q.w * 2 / 5).max(8);
    let w = p.width_raw(s, &ini, Face::Ui, Weight::Bold);
    p.text_raw(q.cx() - w / 2, q.cy() - s * 5 / 8, s, &ini, ink, Face::Ui, Weight::Bold);
}

/// Testata di una persona o di una cosa (bibbia, «Elenchi e menu»): il ritratto (lo disegna `volto`), il nome, una
/// riga sola e i comandi più usati in tondi con la parola sotto. Le misure sono di `haiku_testo::draw::posa`.
pub fn testata(p: &mut Painter, mut ic: Option<&mut Icons>, posa: &haiku_testo::draw::Posa, bassa: bool, nome: &str, nota: &str, comandi: &[(Sym, &str, bool)], th: &Theme) {
    let q = |r: [i32; 4]| Rect::new(r[0], r[1], r[2], r[3]);
    let scrivi = |p: &mut Painter, r: Rect, s: i32, t: &str, c: Color, wt: Weight| {
        let w = if bassa { r.w } else { p.width_raw(s, t, Face::Ui, wt).min(r.w) };
        p.fit_raw(r.x + (r.w - w) / 2, r.y, s, t, c, w + 1, Face::Ui, wt);
    };
    scrivi(p, q(posa.nome), if bassa { th.fs } else { th.fs * 3 / 2 }, nome, th.text, Weight::Bold);
    scrivi(p, q(posa.nota), th.fs_small, nota, th.text2, Weight::Regular);
    for (r, &(s, parola, acceso)) in posa.comandi.iter().map(|r| q(*r)).zip(comandi) {
        let d = r.h - 3 - th.fs * 85 / 100 * 5 / 4;
        let t = Rect::new(r.cx() - d / 2, r.y, d, d);
        let tocco = p.tocco(r);
        let (fondo, ink) = if acceso { (fade(th.accent, 40), th.accent) } else { (crate::ui::incavo(th), th.text) };
        p.circle(t.cx(), t.cy(), d / 2, fondo);
        if tocco > 0 {
            p.circle(t.cx(), t.cy(), d / 2, th.hover);
        }
        if let Some(ic) = ic.as_deref_mut() {
            draw_sym(p, ic, s, t.centered(d / 2, d / 2), ink);
        }
        p.text_center(Rect::new(r.x, t.b() + 3, r.w, r.b() - t.b() - 3), th.fs_small, parola, if acceso { th.accent } else { th.text2 }, Weight::Regular);
    }
}

/// Una riga: chi e quando, che cosa (può mancare), un assaggio. `st` sono gli `R_…` di `haiku_testo::draw`.
#[derive(Default)]
pub struct Anteprima<'a> {
    pub chi: &'a str,
    pub quando: &'a str,
    pub oggetto: &'a str,
    pub assaggio: &'a str,
    pub st: u8,
    /// Quante cose nuove (0 = basta il punto).
    pub conto: u8,
    /// Al posto delle iniziali, e davanti all'assaggio.
    pub volto: Option<Sym>,
    pub segno: Option<Sym>,
}

impl Anteprima<'_> {
    pub fn disegna(&self, p: &mut Painter, mut ic: Option<&mut Icons>, r: Rect, th: &Theme) {
        let ha = |b: u8| self.st & b != 0;
        let (fs, sm, davanti, sopra) = (th.fs, th.fs_small, !p.dietro, p.tocco(r) > 0);
        crate::ui::scelta(p, r, th, ha(R_SCELTA | R_PRESA), davanti, sopra);
        let (tre, lh) = (!self.oggetto.is_empty(), fs * 4 / 3);
        let mut y = r.cy() - (lh * (1 + tre as i32) + sm * 4 / 3) / 2;
        let d = (r.h - 14).clamp(20, if th.row_h >= 44 { 40 } else { 32 });
        let q = Rect::new(r.x + 16, if tre { y + 2 } else { r.cy() - d / 2 }, d, d);
        let su = ha(R_RITRATTO) && p.tocco(q) > 0;
        if ha(R_PRESA) || su {
            // Il ritratto è anche la casella: premuto, la riga entra nella scelta.
            let (fondo, ink) = if ha(R_PRESA) { (th.accent, th.on(th.accent)) } else { (th.control, th.text3) };
            p.circle(q.cx(), q.cy(), d / 2, fondo);
            if let Some(ic) = ic.as_deref_mut() {
                draw_sym(p, ic, Sym::Check, q.centered(d / 2, d / 2), ink);
            }
        } else {
            ritratto(p, ic.as_deref_mut(), q, self.chi, self.volto, th);
        }
        // Il numero, se c'è, dice già che è nuova.
        if ha(R_NUOVA) && self.conto == 0 {
            p.circle(r.x + 8, q.cy(), 3, th.accent);
        }
        let (x, fine) = (q.r() + 10, r.r() - 10);
        let peso = if ha(R_NUOVA) { Weight::Bold } else { Weight::Regular };
        let scrivi = |p: &mut Painter, x: i32, y: i32, s: i32, t: &str, c: Color, w: i32, wt| _ = p.fit_raw(x, y, s, t, c, w.max(1), Face::Ui, wt);
        let w = p.width_raw(sm, self.quando, Face::Ui, Weight::Regular);
        p.text_raw(fine - w, y + (fs - sm) * 5 / 8, sm, self.quando, th.text3, Face::Ui, Weight::Regular);
        scrivi(p, x, y, fs, self.chi, if ha(R_ALLARME) { th.red } else { th.text }, fine - w - 8 - x, peso);
        y += lh;
        // A destra sotto l'ora: la stella, o quante sono.
        let mut dx = fine;
        if self.conto > 0 {
            let n = alloc::format!("{}", self.conto.min(99));
            let nw = p.width_raw(sm, &n, Face::Ui, Weight::Bold);
            let b = Rect::new(dx - (nw + 10).max(sm + 6), y, (nw + 10).max(sm + 6), sm + 6);
            p.rrect(b, b.h / 2, th.accent);
            p.text_raw(b.cx() - nw / 2, b.cy() - sm * 5 / 8, sm, &n, th.on(th.accent), Face::Ui, Weight::Bold);
            dx = b.x - 8;
        } else if let Some(ic) = ic.as_deref_mut().filter(|_| ha(R_STELLA)) {
            draw_sym(p, ic, Sym::Star, Rect::new(dx - fs, y + 1, fs, fs), th.yellow);
            dx -= fs + 8;
        }
        if tre {
            scrivi(p, x, y, fs, self.oggetto, th.text, dx - x, peso);
            (y, dx) = (y + lh, fine);
        }
        let mut tx = x;
        if let (Some(s), Some(ic)) = (self.segno, ic) {
            draw_sym(p, ic, s, Rect::new(tx, y + sm / 8, sm, sm), if ha(R_ALLARME) { th.red } else { th.text2 });
            tx += sm + 5;
        }
        scrivi(p, tx, y, sm, self.assaggio, th.text2, dx - tx, Weight::Regular);
    }
}

/// Le righe che scorrono di lato, com'erano nell'ultimo disegno, e quella sotto il dito.
#[derive(Default)]
pub struct Righe {
    v: Vec<Rect>,
    /// Verso destra (riordina, accanto all'accento) e verso sinistra (toglie, nel sigillo).
    pub azioni: [Option<(Sym, String)>; 2],
    /// La riga tirata e di quanto.
    pub presa: Option<(Rect, i32)>,
}

impl Righe {
    pub fn inizio(&mut self) {
        self.v.clear();
        self.azioni = [None, None];
    }
    pub fn tutte(&self) -> &[Rect] {
        &self.v
    }
    pub fn sotto(&self, x: i32, y: i32) -> Option<Rect> {
        self.v.iter().rev().find(|r| r.contains(x, y)).copied()
    }
    /// Oltre questo punto, lasciandola, la cosa si fa.
    pub fn soglia(r: Rect) -> i32 {
        (r.w / 3).clamp(60, 140)
    }
    /// Mette in elenco la riga `r` e la disegna con `riga`; se è quella tirata, spostata, e sotto quel che farà.
    pub fn posa(&mut self, p: &mut Painter, mut ic: Option<&mut Icons>, r: Rect, th: &Theme, riga: impl FnOnce(&mut Painter, Option<&mut Icons>, Rect)) {
        self.v.push(r);
        let dx = self.presa.filter(|e| e.0 == r).map_or(0, |e| e.1);
        let Some((s, nome)) = self.azioni[(dx < 0) as usize].as_ref().filter(|_| dx != 0) else { return riga(p, ic, r) };
        let (rad, pieno, prima) = (crate::stile::CURVA_RIQUADRO, dx.abs() >= Self::soglia(r), p.clip_to(r));
        // Oltre la soglia il colore si fa pieno: è il segno che lasciandola succede.
        let tinta = if dx < 0 { rgb(if th.dark { 0xFF6A4D } else { 0xC03A20 }) } else { th.accent };
        p.rrect(r, rad, if pieno { tinta } else { fade(tinta, 56) });
        let (ink, k) = (if pieno { th.on(tinta) } else { tinta }, th.fs * 5 / 4);
        let w = p.width_raw(th.fs, crate::lang::tr(nome), Face::Ui, Weight::Bold);
        // Il segno sta sul bordo che si scopre per primo, la parola accanto.
        let (x, tx) = if dx > 0 { (r.x + 16, r.x + 24 + k) } else { (r.r() - 16 - k, r.r() - 24 - k - w) };
        if let Some(ic) = ic.as_deref_mut() {
            draw_sym(p, ic, *s, Rect::new(x, r.cy() - k / 2, k, k), ink);
        }
        p.text_b(tx, r.cy() - th.fs * 5 / 8, th.fs, nome, ink);
        let q = Rect::new(r.x + dx, r.y, r.w, r.h);
        p.rrect(q, rad, th.window);
        riga(p, ic, q);
        p.restore(prima);
    }
}
