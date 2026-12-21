//! Sessione di Studio indipendente dall'ospite (kernel a schermo intero, app isolata, finestra):
//! l'editor e il gioco, il passaggio dall'uno all'altro, il ritmo dei fotogrammi e la musica.
//! L'ospite traduce i suoi eventi in `key`, `mouse`, `back` e `step_tab`, dà il tempo a `frame` e
//! i pixel a `Px`, prende i campioni da `render` e scrive lui il file (`Out::Save` poi `saved`).

use crate::art::Px;
use crate::editor::{EdKey, Editor, Request};
use crate::model::Project;
use crate::play::{Key, Mode, Play};
use crate::synth::Audio;
use crate::{check, ui, view};
use alloc::string::String;

/// Cosa l'ospite deve fare dopo un evento.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Out {
    None,
    /// Chiudere Studio.
    Quit,
    /// Scrivere il progetto (testo `.hgame`) e dire com'è andata con `Shell::saved`.
    Save(String),
}

/// Microsecondi di un tick del gioco (60 Hz).
const TICK_US: u64 = 16_667;

pub struct Shell {
    pub ed: Editor,
    pub play: Option<Play>,
    pub audio: Audio,
    /// Passi di annulla dell'editor (ogni passo è una copia del progetto: dipende dal heap dell'ospite).
    pub undo_max: usize,
    /// Disegna la freccia del mouse nella strategia (a schermo intero il sistema non ne mette una).
    pub cursor: bool,
    w: i32,
    h: i32,
    mx: i32,
    my: i32,
    dirty: bool,
    last: u64,
    /// Prossimo disegno ammesso: dopo un fotogramma lento si lascia altrettanto tempo all'input.
    next_draw: u64,
}

impl Shell {
    pub fn new(proj: Project, w: i32, h: i32, rate: u32, now_us: u64) -> Shell {
        let mut s = Shell { ed: Editor::new(proj), play: None, audio: Audio::new(rate), undo_max: 32, cursor: false, w, h, mx: w / 2, my: h / 2, dirty: true, last: now_us, next_draw: 0 };
        s.setup();
        s
    }

    /// Un altro progetto nell'editor (ferma il gioco e la musica).
    pub fn load(&mut self, proj: Project) {
        self.play = None;
        self.audio.stop();
        self.ed = Editor::new(proj);
        self.setup();
        self.dirty = true;
    }

    fn setup(&mut self) {
        self.ed.undo_max = self.undo_max;
        self.ed.resize(self.w, self.h);
        self.ed.dirty = false;
        self.refresh();
    }

    /// Passi di annulla (ogni passo è una copia del progetto): da cambiare anche nell'editor di ora.
    pub fn set_undo(&mut self, n: usize) {
        self.undo_max = n;
        self.ed.undo_max = n;
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        (self.w, self.h) = (w, h);
        self.ed.resize(w, h);
        self.dirty = true;
    }

    fn refresh(&mut self) {
        self.ed.issues = check::check(&self.ed.proj).iter().map(|i| alloc::format!("{i}")).collect();
    }

    fn leave_game(&mut self) {
        self.play = None;
        self.audio.stop();
    }

    /// Tasto: nell'editor è suo; nel gioco Su, Giù, Sinistra, Destra (o w, s, a, d), Invio, spazio
    /// e z (Ok), Backspace e x (Annulla), Esc, m e F10 (Menu); F5 torna all'editor.
    pub fn key(&mut self, k: EdKey) -> Out {
        self.dirty = true;
        if let Some(g) = self.play.as_mut() {
            if k == EdKey::F(5) {
                self.leave_game();
                return Out::None;
            }
            let pad = match k {
                EdKey::Up | EdKey::Char('w') => Some(Key::Up),
                EdKey::Down | EdKey::Char('s') => Some(Key::Down),
                EdKey::Left | EdKey::Char('a') => Some(Key::Left),
                EdKey::Right | EdKey::Char('d') => Some(Key::Right),
                EdKey::Enter | EdKey::Char(' ' | 'z') => Some(Key::Ok),
                EdKey::Backspace | EdKey::Char('x') => Some(Key::Cancel),
                EdKey::Esc | EdKey::Char('m') | EdKey::F(10) => Some(Key::Menu),
                _ => None,
            };
            if let Some(p) = pad {
                g.key(p);
            }
            if g.quit {
                self.leave_game();
            }
            return Out::None;
        }
        let r = self.ed.key(k);
        self.request(r)
    }

    /// Puntatore in pixel dello schermo e tasto sinistro (anche senza tasto: l'editor segue il mouse).
    pub fn mouse(&mut self, x: i32, y: i32, left: bool) -> Out {
        self.dirty = true;
        (self.mx, self.my) = (x.clamp(0, self.w - 1), y.clamp(0, self.h - 1));
        if let Some(g) = self.play.as_mut() {
            g.mouse(self.mx, self.my, self.w, self.h, left, false);
            return Out::None;
        }
        let r = self.ed.mouse(self.mx, self.my, left);
        self.request(r)
    }

    /// Indietro (F4, B delle console): dal gioco all'editor, dall'editor fuori da Studio.
    pub fn back(&mut self) -> Out {
        self.dirty = true;
        if self.play.is_some() {
            self.leave_game();
            Out::None
        } else {
            Out::Quit
        }
    }

    /// Scheda dopo (`d` = 1) o prima (`d` = -1): L e R delle console.
    pub fn step_tab(&mut self, d: i32) {
        if self.play.is_none() {
            self.dirty = true;
            self.ed.step_tab(d);
        }
    }

    fn request(&mut self, r: Option<Request>) -> Out {
        match r {
            Some(Request::Play(l)) => self.play = Some(Play::at(&self.ed.proj, l)),
            Some(Request::PlayStart) => self.play = Some(Play::new(&self.ed.proj)),
            Some(Request::Save) => return Out::Save(crate::format::write(&self.ed.proj)),
            Some(Request::Quit) => return Out::Quit,
            None => {}
        }
        Out::None
    }

    /// L'ospite ha scritto il file (o no): `status` va nella barra di stato.
    pub fn saved(&mut self, status: String) {
        self.ed.status = status;
        self.ed.dirty = false;
        self.refresh();
        self.dirty = true;
    }

    /// Siamo in gioco: l'ospite può chiedere fotogrammi più fitti.
    pub fn playing(&self) -> bool {
        self.play.is_some()
    }

    /// Un fotogramma al tempo `now_us`: il gioco avanza a 60 Hz e si ridisegna sempre, l'editor solo
    /// se è cambiato. Dice se ha disegnato; poi l'ospite mostra i pixel e chiama `pace`.
    pub fn frame(&mut self, now_us: u64, s: &mut Px) -> bool {
        if now_us < self.next_draw {
            return false;
        }
        if let Some(g) = self.play.as_mut() {
            let ticks = ((now_us.saturating_sub(self.last)) / TICK_US).clamp(1, 4);
            for _ in 0..ticks {
                g.tick();
            }
            self.last = now_us;
            view::draw(s, g, self.w, self.h);
            if self.cursor && matches!(g.mode, Mode::Sim(_)) {
                arrow(s, self.mx, self.my);
            }
            return true;
        }
        self.last = now_us;
        if !self.dirty {
            return false;
        }
        ui::draw(s, &self.ed, self.w, self.h);
        if self.cursor {
            arrow(s, self.mx, self.my);
        }
        self.dirty = false;
        true
    }

    /// Dopo un fotogramma mostrato: metà del tempo al disegno, metà all'input. Senza questo, su una
    /// macchina lenta, ogni fotogramma lascerebbe passare un solo byte della tastiera.
    pub fn pace(&mut self, start_us: u64, end_us: u64) {
        self.next_draw = end_us + end_us.saturating_sub(start_us).min(200_000);
    }

    /// Musica ed effetti: segue il gioco o l'ascolto chiesto dall'editor. Ogni giro dell'ospite:
    /// `sound`, poi i campioni con `render`, poi `frame` (il disegno può essere lento, l'audio no).
    pub fn sound(&mut self) {
        if let Some(g) = self.play.as_mut() {
            self.audio.follow(g);
        }
        if let Some(l) = self.ed.listen.take() {
            self.audio.listen(&l);
        }
    }

    /// Campioni stereo (i16 intercalati) del sintetizzatore.
    pub fn render(&mut self, out: &mut [i16]) {
        self.audio.synth.render_stereo(out);
    }
}

/// Freccia del mouse vettoriale.
fn arrow(s: &mut Px, x: i32, y: i32) {
    let k = (s.h / 50).max(10) as f32;
    let (x, y) = (x as f32, y as f32);
    let pts = [(x, y), (x, y + k * 1.4), (x + k * 0.38, y + k * 1.05), (x + k * 0.62, y + k * 1.55), (x + k * 0.82, y + k * 1.45), (x + k * 0.58, y + k * 0.97), (x + k * 1.05, y + k * 0.95)];
    let mut p = haiku_engine::raster::Path::new();
    p.polygon(&pts, false);
    let mut o = haiku_engine::raster::Path::new();
    p.stroke_into(&mut o, 2.0);
    o.fill(s, 0x101828, 255);
    p.fill(s, 0xFFFFFF, 255);
}
