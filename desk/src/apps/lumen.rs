//! Lumen: sviluppo fotografico professionale (alla Aperture/Lightroom). La ricetta è
//! `suite::lumen::Recipe`: l'originale non si tocca. Per ora una bozza: la foto al centro e
//! il pannello delle regolazioni, ancora fermo. Ci si arriva da «Modifica» di Kairos.
use crate::app::*;
use crate::fs::{Fs, Id};
use crate::geom::*;
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui;
use alloc::string::String;
use suite::lumen::{Recipe, KEYS};

/// Larghezza del pannello delle regolazioni.
const PANEL: i32 = 260;

pub struct Lumen {
    pub file: Option<Id>,
    pub doc: Recipe,
}

impl Lumen {
    pub fn new(fs: &Fs, file: Option<Id>) -> Lumen {
        Lumen { file, doc: Recipe { path: file.map_or(String::new(), |f| fs.path(f)), ..Default::default() } }
    }
}

impl App for Lumen {
    fn kind(&self) -> AppKind {
        AppKind::Lumen
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Lumen".into(), |f| fs.node(f).name.clone())
    }
    fn size(&self) -> (i32, i32) {
        (1040, 680)
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let (side, main) = r.split_right(PANEL.min(r.w / 2));
        p.fill(main, rgb(0x1A1B1E));
        p.fill(side, if th.dark { rgb(0x242528) } else { rgb(0xECECEF) });
        match self.file.filter(|&f| cx.fs.exists(f)) {
            Some(f) => {
                let (aw, ah) = aspect(cx.fs, f);
                let area = main.inset(24);
                let k = (area.w * 1024 / aw.max(1)).min(area.h * 1024 / ah.max(1));
                let ir = area.centered(aw * k / 1024, ah * k / 1024);
                let d = p.dev(ir);
                p.image(cx.thumbs.get(cx.fs, f, d.w.max(1), d.h.max(1)), ir, 0);
            }
            None => p.text_center(main, th.fs, "Apri una foto da Kairos con «Modifica»", rgb(0x8E8E93), Weight::Regular),
        }
        let mut y = side.y + 18;
        p.text_fit(side.x + 16, y, th.fs, "Sviluppo", th.text, side.w - 32, Weight::Bold);
        y += th.fs * 2;
        for (k, v) in KEYS.iter().zip(self.doc.adj) {
            p.text_fit(side.x + 16, y, th.fs * 7 / 8, k, th.text2, side.w - 32, Weight::Regular);
            ui::slider_bipolar(p, Rect::new(side.x + 24, y + th.fs + 4, side.w - 48, 16), v, &th);
            y += th.fs * 2 + 22;
        }
        p.text_fit(side.x + 16, y, th.fs * 7 / 8, "In arrivo: curve, ritaglio, maschere", th.text3, side.w - 32, Weight::Regular);
    }
}
