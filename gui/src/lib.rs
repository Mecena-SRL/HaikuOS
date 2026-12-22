//! Sistema grafico comune (bibbia grafica: docs/graphic-bible.md).
//! Logica pura, no_std, senza allocazione. Il disegno passa dal trait `Canvas`:
//! GBA e x86 implementano solo `fill` e `text`; regole, layout e input sono qui.
#![no_std]

pub mod anim;
pub mod display;
pub mod gfx;
pub mod apps;
pub mod compose;
pub mod damage;
pub mod appmenu;
pub mod console;
pub mod files;
pub mod settings;
#[path = "../../gba/src/chess.rs"]
pub mod chess;
/// Città-impero: logica di gioco (la vista è nel crate del gioco).
#[path = "../../games/citybuilder/src/logica.rs"]
pub mod citybuilder;
pub mod genicon;
pub mod icons;
mod icon_vec_data;
pub mod input;
pub mod layout;
pub mod palette;
pub mod render;
pub mod vfont;
pub mod fonts;
pub mod ttf;
pub mod engine_canvas;
pub mod shell;
pub mod wm;

pub use apps::{Calc, FileView, Term};
pub use input::Key;
pub use palette::Tok;
pub use shell::{Event, Icon, Shell};

/// Solo test: accesso al font di sistema incorporato.
#[doc(hidden)]
pub mod fonts_test {
    pub fn ui_font() -> Option<crate::ttf::Font<'static>> {
        crate::fonts::ui()
    }
}
