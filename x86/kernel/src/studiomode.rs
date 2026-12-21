//! Haiku Studio a schermo intero (`studio/`): editor di giochi e gioco, si apre e chiude con F6.
//! Parte con il gioco demo "Il Faro di Sale"; Ctrl+O passa all'altro demo ("Terre del Fiume",
//! strategia e città in vista isometrica). F5 gioca dal cursore, F9 dall'inizio; in gioco F4
//! torna all'editor. Il salvataggio va sulla seriale finché non c'è un file system utente.
//! Audio: a ogni fotogramma `synth::Audio` segue il gioco (o l'ascolto chiesto dal pannello
//! Suoni dell'editor) e riempie la scheda AC97, se c'è.

use crate::fb::Fb;
use crate::input::Input;
use crate::timer;
use alloc::boxed::Box;
use haiku_gui::Key as GKey;
use haiku_studio::art::Px;
use haiku_studio::editor::{EdKey, Editor, Request};
use haiku_studio::play::{Key, Play};
use haiku_studio::synth::Audio;
use haiku_studio::{check, format, presets, ui, view};

/// Giochi demo (Ctrl+O passa al seguente): RPG, creature, kart, strategia e città.
const DEMOS: [&str; 4] = [
    include_str!("../../../studio/games/faro.hgame"),
    include_str!("../../../studio/games/mostri.hgame"),
    include_str!("../../../studio/games/kart.hgame"),
    include_str!("../../../studio/games/citta.hgame"),
];

pub struct Studio {
    ed: Editor,
    play: Option<Play>,
    /// Mouse in pixel dello schermo e tasto sinistro.
    mx: i32,
    my: i32,
    left: bool,
    acc: (i32, i32),
    w: i32,
    h: i32,
    dirty: bool,
    last: u64,
    /// Prossimo disegno ammesso: dopo un fotogramma lento si lascia altrettanto tempo all'input.
    next_draw: u64,
    audio: Audio,
    card: Option<crate::ac97::MkAudio>,
    /// Gioco demo caricato (indice in `DEMOS`).
    demo: usize,
}

impl Studio {
    pub fn new(w: i32, h: i32) -> Box<Studio> {
        let (audio, card) = (Audio::new(crate::ac97::RATE), crate::ac97::probe().map(crate::ac97::MkAudio::new));
        let mut s = Box::new(Studio { ed: editor(0, w, h), play: None, mx: w / 2, my: h / 2, left: false, acc: (0, 0), w, h, dirty: true, last: timer::now_us(), next_draw: 0, demo: 0, audio, card });
        s.refresh_issues();
        s
    }

    fn refresh_issues(&mut self) {
        self.ed.issues = check::check(&self.ed.proj).iter().map(|i| alloc::format!("{i}")).collect();
    }

    /// Instrada un evento. Ritorna `true` se lo studio va chiuso (F6 o Esci).
    pub fn input(&mut self, ev: Input) -> bool {
        self.dirty = true;
        if let Input::Studio = ev {
            return true;
        }
        if let Some(g) = self.play.as_mut() {
            // Il decodificatore PS/2 non passa i rilasci: un tasto tenuto arriva come ripetizioni.
            // In corsa `race.rs` simula la tenuta con un timeout e accelera da solo (Ok/Su non
            // servono): frecce sterzano, Annulla frena/derapa, Menu usa l'oggetto.
            if let Input::Mouse { dx, dy, left } = ev {
                // Il mouse serve alla strategia (clic, riquadro, pulsanti, bordi).
                self.mx = (self.mx + dx).clamp(0, self.w - 1);
                self.my = (self.my - dy).clamp(0, self.h - 1);
                g.mouse(self.mx, self.my, self.w, self.h, left, false);
                return false;
            }
            let k = match ev {
                Input::Key { key: Some(GKey::B), .. } | Input::Cards => {
                    self.play = None;
                    self.audio.stop();
                    return false;
                }
                Input::Key { key: Some(GKey::Up), .. } | Input::Key { key: None, ch: b'w' } => Some(Key::Up),
                Input::Key { key: Some(GKey::Down), .. } | Input::Key { key: None, ch: b's' } => Some(Key::Down),
                Input::Key { key: Some(GKey::Left), .. } | Input::Key { key: None, ch: b'a' } => Some(Key::Left),
                Input::Key { key: Some(GKey::Right), .. } | Input::Key { key: None, ch: b'd' } => Some(Key::Right),
                Input::Key { key: None, ch: 0x0D | b' ' | b'z' } => Some(Key::Ok),
                Input::Key { key: None, ch: 0x08 | b'x' } => Some(Key::Cancel),
                Input::Key { key: None, ch: 0x1B | b'm' } | Input::Key { key: Some(GKey::Menu), .. } => Some(Key::Menu),
                _ => None,
            };
            if let Some(k) = k {
                g.key(k);
            }
            if g.quit {
                self.play = None;
                self.audio.stop();
            }
            return false;
        }
        if let Input::Key { key: None, ch: 0x0F } = ev {
            // Ctrl+O: l'altro gioco demo.
            self.demo = (self.demo + 1) % DEMOS.len();
            self.ed = editor(self.demo, self.w, self.h);
            self.refresh_issues();
            return false;
        }
        let k = match ev {
            Input::Cards => Some(EdKey::F(5)),
            // L e R (console) scorrono le schede come i pulsanti «‹ ›» degli schermi stretti.
            Input::Key { key: Some(k @ (GKey::L | GKey::R)), .. } => {
                self.ed.step_tab(if k == GKey::L { -1 } else { 1 });
                return false;
            }
            Input::Key { key: Some(k), .. } => match k {
                GKey::Select => Some(EdKey::Tab),
                GKey::Menu => Some(EdKey::F(10)),
                GKey::Up => Some(EdKey::Up),
                GKey::Down => Some(EdKey::Down),
                GKey::Left => Some(EdKey::Left),
                GKey::Right => Some(EdKey::Right),
                GKey::Home => Some(EdKey::Home),
                GKey::End => Some(EdKey::End),
                GKey::PgUp => Some(EdKey::PageUp),
                GKey::PgDn => Some(EdKey::PageDown),
                GKey::B => return true,
                _ => None,
            },
            Input::Key { key: None, ch } => Some(match ch {
                0x0D => EdKey::Enter,
                0x08 => EdKey::Backspace,
                0x09 => EdKey::Tab,
                0x1B => EdKey::Esc,
                0x7F => EdKey::Delete,
                0x01..=0x1A => EdKey::Ctrl((ch + 0x60) as char),
                c => EdKey::Char(c as char),
            }),
            Input::Mouse { dx, dy, left } => {
                self.acc.0 += dx;
                self.acc.1 -= dy;
                self.mx = (self.mx + self.acc.0).clamp(0, self.w - 1);
                self.my = (self.my + self.acc.1).clamp(0, self.h - 1);
                self.acc = (0, 0);
                // Anche senza tasto: l'editor segue il mouse (evidenzia e spiega ciò che sta sotto).
                let r = self.ed.mouse(self.mx, self.my, left);
                self.left = left;
                return self.request(r);
            }
            _ => None,
        };
        match k {
            Some(k) => {
                let r = self.ed.key(k);
                self.request(r)
            }
            None => false,
        }
    }

    fn request(&mut self, r: Option<Request>) -> bool {
        match r {
            Some(Request::Play(l)) => self.play = Some(Play::at(&self.ed.proj, l)),
            Some(Request::PlayStart) => self.play = Some(Play::new(&self.ed.proj)),
            Some(Request::Save) => {
                // Sul disco (Kintsugi, /documenti/NOME.hgame); senza disco resta la seriale.
                let text = format::write(&self.ed.proj);
                let path = save_path(self.demo);
                if crate::kfs::ready() && crate::kfs::write(&path, text.as_bytes()) {
                    self.ed.status = alloc::format!("Salvato in {path}");
                    crate::console::puts("[ok] studio: salvato ");
                    crate::console::puts(&path);
                    crate::console::puts("\n");
                } else {
                    crate::console::puts("[studio] nessun disco, gioco .hgame sulla seriale:\n");
                    crate::console::puts(&text);
                    self.ed.status = "Nessun disco: gioco scritto sulla seriale.".into();
                }
                self.ed.dirty = false;
                self.refresh_issues();
            }
            Some(Request::Quit) => return true,
            None => {}
        }
        false
    }

    /// Un fotogramma: il gioco avanza a 60 Hz e si ridisegna sempre; l'editor solo se è cambiato.
    pub fn frame(&mut self, f: &Fb) {
        self.sound();
        let now = timer::now_us();
        if now < self.next_draw {
            return;
        }
        let mut s = Px { px: f.back_px(), w: f.w, h: f.h };
        if let Some(g) = self.play.as_mut() {
            let ticks = ((now - self.last) / 16_667).clamp(1, 4);
            for _ in 0..ticks {
                g.tick();
            }
            self.last = now;
            view::draw(&mut s, g, f.w, f.h);
            if matches!(g.mode, haiku_studio::play::Mode::Sim(_)) {
                arrow(&mut s, self.mx, self.my);
            }
            f.flush();
            self.pace(now);
            return;
        }
        self.last = now;
        if !self.dirty {
            return;
        }
        ui::draw(&mut s, &self.ed, f.w, f.h);
        arrow(&mut s, self.mx, self.my);
        f.flush();
        self.dirty = false;
        self.pace(now);
    }

    /// Musica ed effetti: segue il gioco o l'ascolto dell'editor e riempie la scheda.
    fn sound(&mut self) {
        if let Some(g) = self.play.as_mut() {
            self.audio.follow(g);
        }
        if let Some(l) = self.ed.listen.take() {
            self.audio.listen(&l);
        }
        let a = &mut self.audio;
        if let Some(c) = self.card.as_mut() {
            c.pump(false, |b| a.synth.render_stereo(b));
        }
    }

    /// Metà del tempo al disegno, metà all'input: senza questo, su una macchina lenta, ogni
    /// fotogramma lascerebbe passare un solo byte della tastiera.
    fn pace(&mut self, start: u64) {
        let end = timer::now_us();
        self.next_draw = end + (end - start).min(200_000);
    }
}

/// Nomi dei file dei giochi demo in `/documenti` (stesso ordine di `DEMOS`).
const NAMES: [&str; 4] = ["faro", "mostri", "kart", "citta"];

fn save_path(i: usize) -> alloc::string::String {
    alloc::format!("{}/{}.hgame", crate::kfs::DOCS, NAMES[i % NAMES.len()])
}

/// Editor con il gioco demo `i`: la copia salvata su disco se c'è, altrimenti quella incorporata.
fn editor(i: usize, w: i32, h: i32) -> Editor {
    let saved = if crate::kfs::ready() { crate::kfs::read(&save_path(i)).and_then(|b| alloc::string::String::from_utf8(b).ok()) } else { None };
    let proj = saved
        .as_deref()
        .and_then(|t| format::parse(t).ok())
        .filter(|p| !p.maps.is_empty())
        .or_else(|| format::parse(DEMOS[i]).ok())
        .or_else(|| format::parse(&presets::starter("Nuovo gioco")).ok())
        .unwrap_or_default();
    let mut ed = Editor::new(proj);
    // Ogni passo di annulla è una copia del progetto: nel heap da 2 MB ne teniamo pochi.
    ed.undo_max = 6;
    ed.resize(w, h);
    ed.dirty = false;
    ed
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
