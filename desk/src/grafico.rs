//! I grafici di `haiku-grafici` sul pittore della scrivania (Griglia, e domani Carta e Scena).
use crate::geom::{rgb, Rect};
use crate::paint::Painter;
use crate::raster::Seg;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use alloc::{string::String, vec::Vec};
pub use haiku_grafici::{Dati, Tipo, NOMI, TIPI};
use haiku_grafici::{Stile, Tela};

struct Su<'a, 'b>(&'a mut Painter<'b>, i32);

impl Tela for Su<'_, '_> {
    fn rett(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        self.0.fill(Rect::new(x, y, w, h), rgb(c));
    }
    fn linea(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, spesso: i32, c: u32) {
        self.0.line(x0, y0, x1, y1, spesso * 16, rgb(c));
    }
    fn forma(&mut self, punti: &[(f32, f32)], c: u32) {
        let mut segs: Vec<Seg> = punti.iter().enumerate().map(|(i, &(x, y))| if i == 0 { Seg::M(x, y) } else { Seg::L(x, y) }).collect();
        segs.push(Seg::Z);
        self.0.path(Rect::new(0, 0, 1024, 1024), 1024.0, &segs, rgb(c));
    }
    fn testo(&mut self, x: i32, y: i32, dove: i8, largo: i32, s: &str, c: u32) {
        let w = self.misura(s).min(largo.max(0));
        let x = match dove { -1 => x, 0 => x - w / 2, _ => x - w };
        self.0.fit_raw(x, y, self.1, s, rgb(c), largo, Face::Ui, Weight::Regular);
    }
    fn misura(&mut self, s: &str) -> i32 {
        self.0.width_raw(self.1, s, Face::Ui, Weight::Regular)
    }
}

/// Il grafico di un documento, sulla carta chiara: `testo` è il titolo, poi «etichetta numero»; corpo `corpo`.
pub fn su_carta(p: &mut Painter, r: Rect, tipo: u32, testo: &str, corpo: i32) {
    let mut d = Dati { categorie: Vec::new(), serie: alloc::vec![(String::new(), Vec::new())] };
    for (nome, _, v) in testo.lines().filter_map(haiku_office::slides::voce).take(24) {
        d.categorie.push(nome.into());
        d.serie[0].1.push(v);
    }
    let titolo = testo.lines().next().filter(|l| haiku_office::slides::voce(l).is_none()).unwrap_or("");
    let st = Stile { testo: 0x102139, muto: 0x8F9299, filo: 0xE2E0DA, tinte: [0x2A5BD7, 0xE07A2F, 0x2E9E5B, 0x6A45D0, 0xC8414B, 0xB8860B], corpo };
    let old = p.clip_to(r);
    let numero = |v: f64| alloc::format!("{}", (v * 100.0) as i64 as f64 / 100.0).replace('.', ",");
    haiku_grafici::disegna(&mut Su(p, corpo), (r.x, r.y, r.w, r.h), titolo, TIPI[(tipo as usize).min(3)], &d, &st, &numero);
    p.restore(old);
}

/// Il grafico nel suo riquadro, coi colori del momento.
pub fn disegna(p: &mut Painter, r: Rect, titolo: &str, tipo: Tipo, d: &Dati, th: &Theme, numero: &dyn Fn(f64) -> String) {
    let c = |v: crate::geom::Color| v & 0xFF_FFFF;
    let tinte = if th.dark { [0x4CC9F0, 0xF4A261, 0x7BD88F, 0xB68CFF, 0xF2777A, 0xE9C46A] } else { [0x2A5BD7, 0xE07A2F, 0x2E9E5B, 0x6A45D0, 0xC8414B, 0xB8860B] };
    let st = Stile { testo: c(th.text), muto: c(th.text2), filo: if th.dark { 0x3A404C } else { 0xE2E0DA }, tinte, corpo: th.fs_small };
    let old = p.clip_to(r);
    haiku_grafici::disegna(&mut Su(p, th.fs_small), (r.x, r.y, r.w, r.h), titolo, tipo, d, &st, numero);
    p.restore(old);
}
