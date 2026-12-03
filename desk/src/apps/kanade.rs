//! Kanade: componi e registra musica. La logica sta in `suite::kanade`; qui solo il disegno.
//! Per ora una finestra vuota con il file aperto (i byte veri: `Fs::bytes`).
use crate::app::*;
use crate::fs::{Fs, Id};
use crate::geom::*;
use crate::paint::Painter;
use crate::text::Weight;
use alloc::string::String;

pub struct Kanade {
    pub file: Option<Id>,
    pub doc: suite::kanade::Song,
}

impl Kanade {
    pub fn new(_fs: &Fs, file: Option<Id>) -> Kanade {
        Kanade { file, doc: Default::default() }
    }
}

impl App for Kanade {
    fn kind(&self) -> AppKind {
        AppKind::Kanade
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Kanade".into(), |f| fs.node(f).name.clone())
    }
    fn size(&self) -> (i32, i32) {
        (960, 640)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        p.fill(r, th.window);
        p.text_center(r, th.fs_title, "Kanade", th.text3, Weight::Bold);
    }
}
