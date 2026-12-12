//! Informazioni su HaikuOS: logo, versione e schermo.
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::icons::draw_logo;
use crate::paint::Painter;
use crate::text::Weight;
use alloc::format;
use alloc::string::String;

pub struct About;

impl App for About {
    fn kind(&self) -> AppKind {
        AppKind::About
    }
    fn title(&self, _fs: &Fs) -> String {
        String::new()
    }
    fn size(&self) -> (i32, i32) {
        (300, 380)
    }
    fn min_size(&self) -> (i32, i32) {
        (260, 320)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        let k = (r.w / 3).min(110);
        let lr = Rect::new(r.cx() - k / 2, r.y + 10, k, k);
        p.shadow(lr, k * 23 / 100, 12, 4, rgba(0, 80));
        draw_logo(p, lr, true);
        let mut y = lr.b() + 16;
        p.center_ex(Rect::new(r.x, y, r.w, th.fs_title * 2), th.fs_title * 3 / 2, "HaikuOS", th.text, crate::text::Face::Title, Weight::Regular);
        y += th.fs_title * 2;
        p.text_center(Rect::new(r.x, y, r.w, th.fs + 6), th.fs_small, "Versione 0.4 — «Cinque sette cinque»", th.text2, Weight::Regular);
        y += th.fs + 18;
        let rows = [
            ("Kernel", "x86-64, monolite orizzontale".into()),
            ("Schermo", format!("{} × {} punti", cx.screen.0, cx.screen.1)),
            ("Grafica", "Compositore software".into()),
            ("Ambiente", "Configuratore, 104 scelte".into()),
        ];
        for (a, b) in rows {
            let aw = p.text_w(th.fs_small, a);
            p.text(r.cx() - 6 - aw, y, th.fs_small, a, th.text2);
            p.text_fit(r.cx() + 6, y, th.fs_small, &b, th.text, r.w / 2 - 12, Weight::Regular);
            y += th.fs + 4;
        }
    }
}
