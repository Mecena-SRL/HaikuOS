//! Haiku Studio a schermo intero (`studio/`): editor di giochi e gioco, si apre e chiude con F6.
//! La sessione (editor, gioco, ritmo, musica) è `haiku_studio::shell::Shell`; qui solo ciò che è
//! del kernel: tastiera e mouse PS/2, schermo, scheda audio AC97 e file system Kintsugi.
//! Parte con il gioco demo "Il Faro di Sale"; Ctrl+O passa all'altro demo ("Terre del Fiume",
//! strategia e città in vista isometrica). F5 gioca dal cursore, F9 dall'inizio; in gioco F5 o F4
//! tornano all'editor. Il salvataggio va in `/documenti` (senza disco, sulla seriale).
//! Tab, F10 (Suoni) e L e R (schede) arrivano all'editor; F1-F8 e Ctrl+cifra no (il kernel non le
//! passa): le schede si cambiano col mouse o con L e R.

use crate::fb::Fb;
use crate::input::Input;
use crate::timer;
use alloc::boxed::Box;
use haiku_gui::Key as GKey;
use haiku_studio::art::Px;
use haiku_studio::editor::EdKey;
use haiku_studio::model::Project;
use haiku_studio::shell::{Out, Shell};
use haiku_studio::{format, presets};

/// Giochi demo (Ctrl+O passa al seguente): RPG, creature, kart, strategia e città.
const DEMOS: [&str; 4] = [
    include_str!("../../../studio/games/faro.hgame"),
    include_str!("../../../studio/games/mostri.hgame"),
    include_str!("../../../studio/games/kart.hgame"),
    include_str!("../../../studio/games/citta.hgame"),
];

pub struct Studio {
    sh: Shell,
    /// Mouse in pixel dello schermo.
    mx: i32,
    my: i32,
    w: i32,
    h: i32,
    card: Option<crate::ac97::MkAudio>,
    /// Gioco demo caricato (indice in `DEMOS`).
    demo: usize,
}

impl Studio {
    pub fn new(w: i32, h: i32) -> Box<Studio> {
        let card = crate::ac97::probe().map(crate::ac97::MkAudio::new);
        let mut sh = Shell::new(project(0), w, h, crate::ac97::RATE, timer::now_us());
        // Ogni passo di annulla è una copia del progetto: nel heap da 2 MB ne teniamo pochi.
        sh.set_undo(6);
        sh.cursor = true;
        Box::new(Studio { sh, mx: w / 2, my: h / 2, w, h, card, demo: 0 })
    }

    /// Instrada un evento. Ritorna `true` se lo studio va chiuso (F6 o Esci).
    pub fn input(&mut self, ev: Input) -> bool {
        let out = match ev {
            Input::Studio => return true,
            Input::Cards => self.sh.key(EdKey::F(5)),
            Input::Mouse { dx, dy, left } => {
                self.mx = (self.mx + dx).clamp(0, self.w - 1);
                self.my = (self.my - dy).clamp(0, self.h - 1);
                self.sh.mouse(self.mx, self.my, left)
            }
            Input::Key { key: Some(k), .. } => match k {
                GKey::B => self.sh.back(),
                GKey::L => self.tab(-1),
                GKey::R => self.tab(1),
                GKey::Up => self.sh.key(EdKey::Up),
                GKey::Down => self.sh.key(EdKey::Down),
                GKey::Left => self.sh.key(EdKey::Left),
                GKey::Right => self.sh.key(EdKey::Right),
                GKey::Home => self.sh.key(EdKey::Home),
                GKey::End => self.sh.key(EdKey::End),
                GKey::PgUp => self.sh.key(EdKey::PageUp),
                GKey::PgDn => self.sh.key(EdKey::PageDown),
                GKey::Select => self.sh.key(EdKey::Tab),
                GKey::Menu => self.sh.key(EdKey::F(10)),
                _ => Out::None,
            },
            // Ctrl+O: l'altro gioco demo.
            Input::Key { key: None, ch: 0x0F } if !self.sh.playing() => {
                self.demo = (self.demo + 1) % DEMOS.len();
                self.sh.load(project(self.demo));
                Out::None
            }
            Input::Key { key: None, ch } => self.sh.key(match ch {
                0x0D => EdKey::Enter,
                0x08 => EdKey::Backspace,
                0x09 => EdKey::Tab,
                0x1B => EdKey::Esc,
                0x7F => EdKey::Delete,
                0x01..=0x1A => EdKey::Ctrl((ch + 0x60) as char),
                c => EdKey::Char(c as char),
            }),
            _ => Out::None,
        };
        self.done(out)
    }

    fn tab(&mut self, d: i32) -> Out {
        self.sh.step_tab(d);
        Out::None
    }

    /// Ritorna `true` se lo studio va chiuso.
    fn done(&mut self, out: Out) -> bool {
        match out {
            Out::None => false,
            Out::Quit => true,
            Out::Save(text) => {
                // Sul disco (Kintsugi, /documenti/NOME.hgame); senza disco resta la seriale.
                let path = save_path(self.demo);
                let status = if crate::kfs::ready() && crate::kfs::write(&path, text.as_bytes()) {
                    crate::console::puts("[ok] studio: salvato ");
                    crate::console::puts(&path);
                    crate::console::puts("\n");
                    alloc::format!("Salvato in {path}")
                } else {
                    crate::console::puts("[studio] nessun disco, gioco .hgame sulla seriale:\n");
                    crate::console::puts(&text);
                    "Nessun disco: gioco scritto sulla seriale.".into()
                };
                self.sh.saved(status);
                false
            }
        }
    }

    /// Un fotogramma: la musica prima (riempie la scheda), poi il disegno: il gioco avanza a 60 Hz
    /// e si ridisegna sempre, l'editor solo se è cambiato.
    pub fn frame(&mut self, f: &Fb) {
        self.sh.sound();
        let sh = &mut self.sh;
        if let Some(c) = self.card.as_mut() {
            c.pump(false, |b| sh.render(b));
        }
        let now = timer::now_us();
        let mut s = Px { px: f.back_px(), w: f.w, h: f.h };
        if self.sh.frame(now, &mut s) {
            f.flush();
            self.sh.pace(now, timer::now_us());
        }
    }
}

/// Nomi dei file dei giochi demo in `/documenti` (stesso ordine di `DEMOS`).
const NAMES: [&str; 4] = ["faro", "mostri", "kart", "citta"];

fn save_path(i: usize) -> alloc::string::String {
    alloc::format!("{}/{}.hgame", crate::kfs::DOCS, NAMES[i % NAMES.len()])
}

/// Progetto del gioco demo `i`: la copia salvata su disco se c'è, altrimenti quella incorporata.
fn project(i: usize) -> Project {
    let saved = if crate::kfs::ready() { crate::kfs::read(&save_path(i)).and_then(|b| alloc::string::String::from_utf8(b).ok()) } else { None };
    saved
        .as_deref()
        .and_then(|t| format::parse(t).ok())
        .filter(|p| !p.maps.is_empty())
        .or_else(|| format::parse(DEMOS[i]).ok())
        .or_else(|| format::parse(&presets::starter("Nuovo gioco")).ok())
        .unwrap_or_default()
}
