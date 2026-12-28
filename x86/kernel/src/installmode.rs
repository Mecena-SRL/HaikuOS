//! «Installa HaikuOS» a schermo intero (`apps/disks/src/wizard.rs`). Solo dalla chiavetta live:
//! i file da scrivere arrivano col modulo GRUB "inst" (`mem::inst_module`). Si apre all'avvio
//! e con F8; «Prova HaikuOS» o Esc tornano alla scrivania.
use crate::fb::Fb;
use crate::input::Input;
use crate::{console, mem, timer};
use alloc::{boxed::Box, format};
use haiku_disks::layout::Screen;
use haiku_disks::wizard::{self, Act, Cmd, Step, Wizard};
use haiku_gui::Key;

pub struct Installer {
    w: Wizard,
    s: Screen,
    mx: i32,
    my: i32,
    left: bool,
    dirty: bool,
    cmd: Option<Cmd>,
    /// Ultimo `kfs::changes` visto.
    seen: u32,
}

/// Dischi su cui si può installare.
fn choices() -> alloc::vec::Vec<haiku_disks::app::Disk> {
    crate::diskmode::disk_list().into_iter().filter(|d| !d.boot).collect()
}

impl Installer {
    pub fn new(w: i32, h: i32) -> Box<Installer> {
        Box::new(Installer { w: Wizard::new(choices()), s: Screen { w, h }, mx: w / 2, my: h / 2, left: false, dirty: true, cmd: None, seen: crate::kfs::changes() })
    }

    fn act(&mut self, a: Act) {
        self.cmd = self.w.handle(a);
    }

    /// Instrada un evento; le richieste (installa, esci, riavvia) le esegue `frame`.
    pub fn input(&mut self, ev: Input) -> bool {
        self.dirty = true;
        match ev {
            Input::Key { key, ch } => match (ch, key) {
                (0x0D, _) => self.act(Act::Next),
                (0x09, _) => self.act(Act::Tab),
                (0x08 | 0x7F, _) => self.act(Act::Erase),
                (c, _) if c >= 0x20 && self.w.step == Step::User => self.act(Act::Char(c as u8 as char)),
                (0x1B, _) => self.act(Act::Back),
                (_, Some(Key::Up | Key::Down)) if self.w.step == Step::Disk => {
                    // Prossimo disco utilizzabile, in giro.
                    let n = self.w.disks.len();
                    let up = key == Some(Key::Up);
                    let start = self.w.sel.unwrap_or(if up { 0 } else { n.wrapping_sub(1) });
                    if let Some(i) = (1..=n).map(|k| if up { (start + n - k) % n } else { (start + k) % n }).find(|&i| wizard::refuse(&self.w.disks[i]).is_none()) {
                        self.act(Act::Pick(i));
                    }
                }
                (_, Some(Key::Up | Key::Down)) if self.w.step == Step::Layout => {
                    let n = wizard::MODES.len();
                    let i = self.w.lay.unwrap_or(0);
                    self.act(Act::Layout(if key == Some(Key::Up) { (i + n - 1) % n } else { (i + 1) % n }));
                }
                (_, Some(Key::Left | Key::Right)) if self.w.step == Step::Confirm => self.act(Act::Take(if key == Some(Key::Left) { -1 } else { 1 })),
                _ => {}
            },
            Input::Mouse { dx, dy, left } => {
                self.mx = (self.mx + dx).clamp(0, self.s.w - 1);
                self.my = (self.my - dy).clamp(0, self.s.h - 1);
                if left && !self.left {
                    if let Some(a) = wizard::hit(&self.w, self.s, self.mx, self.my) {
                        self.act(a);
                    }
                }
                self.left = left;
            }
            _ => {}
        }
        false
    }

    fn paint(&self, f: &Fb) {
        let mut c = f.canvas_px(0);
        wizard::draw(&mut c, &self.w, self.s);
        haiku_gui::render::pointer(&mut c, self.mx, self.my);
        f.flush();
    }

    /// Disegna ed esegue le richieste. Ritorna `true` quando si torna alla scrivania.
    pub fn frame(&mut self, f: &Fb) -> bool {
        // Un disco collegato o staccato: elenco nuovo e si sceglie di nuovo. Durante l'installazione no.
        let now = crate::kfs::changes();
        if now != self.seen && !matches!(self.w.step, Step::Work(_) | Step::Done | Step::Failed(_)) {
            self.seen = now;
            self.w.disks = choices();
            self.w.sel = None;
            self.cmd = None;
            if self.w.step != Step::Welcome {
                self.w.step = Step::Disk;
            }
            self.dirty = true;
        }
        match self.cmd.take() {
            Some(Cmd::Quit) => return true,
            Some(Cmd::Reboot) => crate::acpi::reboot(),
            Some(Cmd::Install(i, mode, user, take)) => {
                self.paint(f);
                // Compresso: intero non starebbe nella zona che il loader gli riserva.
                let tar = mem::inst_module().and_then(|z| web::inflate::gzip_decompress(z, 128 << 20).ok()).unwrap_or_default();
                let mut files = haiku_disks::install::untar(&tar);
                // Il pacco dei file non c'è due volte: in coda al kernel torna quello con cui è partita.
                let mut kernel = alloc::vec::Vec::new();
                if let Some(f) = files.iter_mut().find(|f| f.0 == "boot/kernel.bin") {
                    kernel = [f.1, &crate::pacco::coda()].concat();
                    f.1 = &kernel;
                }
                // Firmware e microcodice non ci sono due volte: sono quelli con cui è partita la chiavetta.
                files.extend(mem::fw_module().map(|m| ("boot/nvfw.tar", m)));
                files.extend(mem::ucode_module().map(|m| ("boot/ucode.tar", m)));
                let dev = self.w.disks[i].dev.clone();
                let seed = timer::now_us().to_le_bytes();
                let mut step = |k: u8| {
                    self.w.step = Step::Work(k);
                    self.paint(f);
                };
                let r = haiku_disks::install::install(&dev, &files, &seed, mode, &user, take, &mut step);
                if r.is_ok() {
                    crate::grandi::copia(&dev);
                }
                match &r {
                    Ok(()) => console::puts("[ok] installazione: fatto\n"),
                    Err(e) => console::puts(&format!("[ERRORE] installazione non riuscita: {e}\n")),
                }
                self.w.step = r.map_or_else(Step::Failed, |_| Step::Done);
                self.dirty = true;
            }
            None => {}
        }
        if self.dirty {
            self.paint(f);
            self.dirty = false;
        }
        false
    }
}
