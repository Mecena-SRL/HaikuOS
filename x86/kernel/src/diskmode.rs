//! App Dischi (`apps/disks`) a schermo intero: si apre e chiude con F7 (o Esc).
//! I dischi arrivano da `kfs`: gli stessi dispositivi del file system di sistema, con le
//! partizioni del pool di sistema protette (niente eliminazione, formattazione, resize).

use crate::fb::Fb;
use crate::input::Input;
use crate::{kfs, timer};
use alloc::boxed::Box;
use alloc::collections::BTreeSet;
use alloc::vec::Vec;
use haiku_disks::app::{Action, App, Bus, Disk, DiskInfo};
use haiku_disks::gpt::Guid;
use haiku_disks::layout::Screen;
use haiku_gui::Key;

pub struct Disks {
    app: App,
    mx: i32,
    my: i32,
    left: bool,
    w: i32,
    h: i32,
    dirty: bool,
}

impl Disks {
    pub fn new(w: i32, h: i32) -> Box<Disks> {
        let disks: Vec<Disk> = kfs::disks()
            .iter()
            .map(|e| {
                let bus = match e.bus {
                    kfs::Bus::Nvme => Bus::Nvme,
                    kfs::Bus::Ahci => Bus::Sata,
                    kfs::Bus::Ide => Bus::Ide,
                };
                let protected: BTreeSet<Guid> = e.protected.iter().map(|g| Guid(*g)).collect();
                let d = Disk::new(DiskInfo { model: e.model.clone(), bus, boot: e.boot }, e.dev.clone(), protected);
                if e.busy { d.busy() } else { d }
            })
            .collect();
        let seed = timer::now_us().to_le_bytes();
        let app = App::new(disks, &seed);
        let app = if kfs::ready() { app.with_pool(Box::new(kfs::Host)) } else { app };
        Box::new(Disks { app, mx: w / 2, my: h / 2, left: false, w, h, dirty: true })
    }

    /// Instrada un evento. Ritorna `true` se l'app va chiusa (F7, o Esc senza finestre aperte).
    pub fn input(&mut self, ev: Input) -> bool {
        self.dirty = true;
        let dialog = self.app.dialog != haiku_disks::app::Dialog::None;
        match ev {
            Input::Disks => return true,
            Input::Key { key, ch } => {
                match ch {
                    0x1B if !dialog => return true,
                    0x1B => self.app.handle(Action::Cancel),
                    0x0D => self.app.handle(Action::Ok),
                    0x08 => self.app.handle(Action::Backspace),
                    0x20..=0x7E => self.app.handle(Action::Key(ch as char)),
                    _ => {}
                }
                match key {
                    Some(Key::Up) => self.app.handle(Action::SelectRow(self.app.row.saturating_sub(1))),
                    Some(Key::Down) => self.app.handle(Action::SelectRow(self.app.row + 1)),
                    Some(Key::Left) if dialog => self.app.handle(Action::Size(-1)),
                    Some(Key::Right) if dialog => self.app.handle(Action::Size(1)),
                    Some(Key::Select) => {
                        let n = self.app.views().max(1);
                        self.app.handle(Action::SelectDisk((self.app.view_index() + 1) % n));
                    }
                    _ => {}
                }
            }
            Input::Mouse { dx, dy, left } => {
                self.mx = (self.mx + dx).clamp(0, self.w - 1);
                self.my = (self.my - dy).clamp(0, self.h - 1);
                if left && !self.left {
                    let s = Screen { w: self.w, h: self.h };
                    if let Some(a) = haiku_disks::layout::hit(&self.app, s, self.mx, self.my) {
                        self.app.handle(a);
                    }
                }
                self.left = left;
            }
            _ => {}
        }
        false
    }

    /// Disegna solo se qualcosa è cambiato, a piena risoluzione fisica.
    pub fn frame(&mut self, f: &Fb, theme: usize) {
        if !self.dirty {
            return;
        }
        let mut c = f.canvas_px(theme);
        haiku_disks::draw::draw(&mut c, &self.app, Screen { w: self.w, h: self.h });
        haiku_gui::render::pointer(&mut c, self.mx, self.my);
        f.flush();
        self.dirty = false;
    }
}
