//! Utsushi: montaggio video. La logica sta in `suite::utsushi`; qui solo il disegno.
//! Per ora una finestra vuota con il file aperto (i byte veri: `Fs::bytes`).
use crate::app::*;
use crate::fs::{Fs, Id};
use crate::geom::*;
use crate::paint::Painter;
use crate::text::Weight;
use alloc::string::String;

pub struct Utsushi {
    pub file: Option<Id>,
    pub doc: suite::utsushi::Project,
}

impl Utsushi {
    pub fn new(_fs: &Fs, file: Option<Id>) -> Utsushi {
        Utsushi { file, doc: Default::default() }
    }
}

impl App for Utsushi {
    fn kind(&self) -> AppKind {
        AppKind::Utsushi
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Utsushi".into(), |f| fs.node(f).name.clone())
    }
    fn size(&self) -> (i32, i32) {
        (960, 640)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        p.fill(r, th.window);
        p.text_center(r, th.fs_title, "Utsushi", th.text3, Weight::Bold);
    }
}
