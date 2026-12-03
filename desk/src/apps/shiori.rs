//! Shiori: libri e documenti. La logica sta in `suite::shiori`; qui solo il disegno.
//! Per ora una finestra vuota con il file aperto (i byte veri: `Fs::bytes`).
use crate::app::*;
use crate::fs::{Fs, Id};
use crate::geom::*;
use crate::paint::Painter;
use crate::text::Weight;
use alloc::string::String;

pub struct Shiori {
    pub file: Option<Id>,
    pub doc: suite::shiori::Shelf,
}

impl Shiori {
    pub fn new(_fs: &Fs, file: Option<Id>) -> Shiori {
        Shiori { file, doc: Default::default() }
    }
}

impl App for Shiori {
    fn kind(&self) -> AppKind {
        AppKind::Shiori
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Shiori".into(), |f| fs.node(f).name.clone())
    }
    fn size(&self) -> (i32, i32) {
        (960, 640)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        p.fill(r, th.window);
        p.text_center(r, th.fs_title, "Shiori", th.text3, Weight::Bold);
    }
}
