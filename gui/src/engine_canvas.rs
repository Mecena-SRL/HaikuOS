//! Adattatore: disegna il `Canvas` della shell su un frame del motore (`haiku-engine`).
//! Il motore resta indipendente; è questo modulo a dipendere da lui.
use crate::layout::Rect;
use crate::palette::{Tok, THEMES};
use crate::render::Canvas;
use haiku_engine::Frame;

pub struct EngineCanvas<'a> {
    pub frame: Frame<'a>,
}

impl Canvas for EngineCanvas<'_> {
    fn fill(&mut self, r: Rect, t: Tok) {
        self.frame.fill_rect(r.x, r.y, r.w, r.h, 0xFF00_0000 | t.tema(&THEMES[0]));
    }

    fn text(&mut self, x: i32, y: i32, s: &str, t: Tok) {
        self.frame.text(s.as_bytes(), x, y, 1, 0xFF00_0000 | t.tema(&THEMES[0]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_and_text_reach_the_frame() {
        let mut buf = [0u32; 16 * 16];
        let mut c = EngineCanvas { frame: Frame { w: 16, h: 16, px: &mut buf } };
        c.fill(Rect { x: 0, y: 0, w: 4, h: 4 }, Tok::T0);
        c.text(8, 8, "A", Tok::T1);
        assert!(c.frame.px[0] != 0);
        assert!(c.frame.px.iter().filter(|&&p| p != 0).count() > 16);
    }
}
