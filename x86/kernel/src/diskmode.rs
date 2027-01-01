//! App Dischi (`apps/disks`) a schermo intero: si apre e chiude con F7 (o Esc).
//! I dischi arrivano da `kfs`: gli stessi dispositivi del file system di sistema, con le
//! partizioni del pool di sistema protette (niente eliminazione, formattazione, resize).

use crate::fb::Fb;
use crate::input::Input;
use crate::{kfs, timer};
use alloc::boxed::Box;
use alloc::collections::BTreeSet;
use alloc::format;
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
    /// Ultimo `kfs::changes` visto.
    seen: u32,
}

impl Disks {
    pub fn new(w: i32, h: i32) -> Box<Disks> {
        let disks = disk_list();
        let seed = crate::rng::bytes32();
        let mut app = App::new(disks, &seed);
        app.pool = kfs::pool_info().unwrap_or_default();
        Box::new(Disks { app, mx: w / 2, my: h / 2, left: false, w, h, dirty: true, seen: kfs::changes() })
    }

    /// Un disco è arrivato o andato via: elenco nuovo. La finestra aperta si chiude, perché la sua
    /// conferma varrebbe per il disco ora in quella posizione.
    fn sync(&mut self) {
        let now = kfs::changes();
        if now != self.seen {
            self.seen = now;
            self.app.dialog = haiku_disks::app::Dialog::None;
            self.app.reload(disk_list(), kfs::pool_info().unwrap_or_default());
            self.app.status = Some(("I dischi collegati sono cambiati".into(), false));
            self.dirty = true;
        }
    }

    /// Instrada un evento. Ritorna `true` se l'app va chiusa (F7, o Esc senza finestre aperte).
    pub fn input(&mut self, ev: Input) -> bool {
        self.sync();
        let quit = self.input_inner(ev);
        // Richieste per il pool vero: la schermata ha già controllato nome e protezione.
        for r in core::mem::take(&mut self.app.pool_reqs) {
            match r {
                haiku_disks::pool::PoolReq::NewVolume { name, protection, passphrase } => {
                    let (copies, parity) = protection.props();
                    if !kfs::create_volume(&name, copies, parity, passphrase.as_deref()) {
                        self.app.pool.vols.retain(|v| v.name != name);
                        self.app.status = Some((format!("Non riesco a creare il volume «{name}»"), true));
                    }
                }
                haiku_disks::pool::PoolReq::Unlock { name, passphrase } => {
                    if !kfs::unlock_volume(&name, &passphrase) {
                        if let Some(v) = self.app.pool.vols.iter_mut().find(|v| v.name == name) {
                            v.locked = true;
                        }
                        self.app.status = Some(("Passphrase errata: il volume resta bloccato".into(), true));
                    }
                }
                haiku_disks::pool::PoolReq::AddDisk { disk, guid } => {
                    let r = kfs::add_disk(disk, guid);
                    self.app.reload(disk_list(), kfs::pool_info().unwrap_or_default());
                    self.app.status = Some(match r {
                        Ok(()) => (format!("Disco aggiunto al pool: ora {} dischi", self.app.pool.working()), false),
                        Err(e) => (format!("Non aggiunto al pool: {e}"), true),
                    });
                }
                haiku_disks::pool::PoolReq::AddSpare { disk, guid } => {
                    let r = kfs::add_spare(disk, guid);
                    self.app.reload(disk_list(), kfs::pool_info().unwrap_or_default());
                    self.app.status = Some(match r {
                        Ok(()) => ("Disco di scorta pronto".into(), false),
                        Err(e) => (format!("Non aggiunto al pool: {e}"), true),
                    });
                }
                haiku_disks::pool::PoolReq::AddFast { disk, guid } => {
                    let r = kfs::add_fast(disk, guid);
                    self.app.reload(disk_list(), kfs::pool_info().unwrap_or_default());
                    self.app.status = Some(match r {
                        Ok(()) => ("Memoria veloce pronta".into(), false),
                        Err(e) => (format!("Non aggiunto al pool: {e}"), true),
                    });
                }
                haiku_disks::pool::PoolReq::ReplaceDisk { n, disk, guid } => {
                    let r = kfs::replace_disk(n, disk, guid);
                    self.app.reload(disk_list(), kfs::pool_info().unwrap_or_default());
                    self.app.status = Some(match r {
                        Ok(m) => (format!("Disco sostituito: {m}"), false),
                        Err(e) => (format!("Disco non sostituito: {e}"), true),
                    });
                }
                haiku_disks::pool::PoolReq::Protect { name, protection } => {
                    let (copies, parity) = protection.props();
                    let r = kfs::protect(&name, copies, parity);
                    self.app.reload(disk_list(), kfs::pool_info().unwrap_or_default());
                    self.app.status = Some(match r {
                        Ok(()) => (format!("«{name}» cambia in sottofondo: {}", protection.name()), false),
                        Err(e) => (format!("Protezione non cambiata: {e}"), true),
                    });
                }
                haiku_disks::pool::PoolReq::Limits { name, quota, reserve } => {
                    let r = kfs::limits(&name, quota, reserve);
                    self.app.pool = kfs::pool_info().unwrap_or_default();
                    self.app.status = Some(match r {
                        Ok(()) => (format!("Spazio di «{name}» cambiato"), false),
                        Err(e) => (format!("Spazio non cambiato: {e}"), true),
                    });
                }
                haiku_disks::pool::PoolReq::Names { name, nocase } => {
                    let r = kfs::names(&name, nocase);
                    self.app.pool = kfs::pool_info().unwrap_or_default();
                    self.app.status = Some(match r {
                        Ok(()) => (format!("«{name}» ora {} le maiuscole", if nocase { "ignora" } else { "distingue" }), false),
                        Err(e) => (format!("Nomi non cambiati: {e}"), true),
                    });
                }
                haiku_disks::pool::PoolReq::Copies { name, every, hold } => {
                    let r = kfs::copies(&name, every, hold);
                    self.app.pool = kfs::pool_info().unwrap_or_default();
                    self.app.status = Some(match r {
                        Ok(()) => (format!("Copie automatiche di «{name}»: {}", every.name()), false),
                        Err(e) => (format!("Copie non cambiate: {e}"), true),
                    });
                }
                haiku_disks::pool::PoolReq::KeepDisk => {
                    let r = kfs::keep_disk();
                    self.app.pool = kfs::pool_info().unwrap_or_default();
                    self.app.status = Some(match r {
                        Ok(()) => ("Il disco resta nel pool".into(), false),
                        Err(e) => (e, true),
                    });
                }
                haiku_disks::pool::PoolReq::RemoveDisk(n) => {
                    let r = kfs::remove_disk(n);
                    self.app.reload(disk_list(), kfs::pool_info().unwrap_or_default());
                    self.app.status = Some(match r {
                        Ok(()) if self.app.pool.leaving() => ("Il disco sta uscendo dal pool, puoi continuare a lavorare".into(), false),
                        Ok(()) => (format!("Disco tolto dal pool: ora {}", if self.app.pool.working() == 1 { "1 disco".into() } else { format!("{} dischi", self.app.pool.working()) }), false),
                        Err(e) => (format!("Non tolto dal pool: {e}"), true),
                    });
                }
                haiku_disks::pool::PoolReq::Cover { act, now, new } => {
                    let r = kfs::cover(act, &now, &new);
                    self.app.pool = kfs::pool_info().unwrap_or_default();
                    match r {
                        Ok(Some(k)) => self.app.dialog = haiku_disks::app::Dialog::Secret(k),
                        Ok(None) => self.app.status = Some((format!("{}: fatto", act.name()), false)),
                        Err(e) => self.app.status = Some((format!("{}: {e}", act.name()), true)),
                    }
                }
                haiku_disks::pool::PoolReq::Check => {
                    self.app.dialog = haiku_disks::app::Dialog::Report(alloc::vec![match kfs::check() {
                        Ok(m) => format!("Pool di sistema: {m}"),
                        Err(e) => format!("Verifica non riuscita: {e}"),
                    }]);
                }
            }
        }
        quit
    }

    fn input_inner(&mut self, ev: Input) -> bool {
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
                        let n = self.app.disks.len().max(1);
                        self.app.handle(Action::SelectDisk((self.app.disk + 1) % n));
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
        self.sync();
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

/// Dischi del sistema per le app (Dischi, Installa HaikuOS), con le partizioni del pool protette.
pub fn disk_list() -> Vec<Disk> {
    kfs::disks()
        .iter()
        .map(|e| {
            let bus = match e.bus {
                kfs::Bus::Nvme => Bus::Nvme,
                kfs::Bus::Ahci => Bus::Sata,
                kfs::Bus::Ide => Bus::Ide,
                kfs::Bus::Sd => Bus::Sd,
                kfs::Bus::Emmc => Bus::Emmc,
            };
            let info = DiskInfo { model: e.model.clone(), bus };
            if e.dead {
                return Disk::dead(info, e.dev.borrow().blocks());
            }
            let protected: BTreeSet<Guid> = e.protected.iter().map(|g| Guid(*g)).collect();
            let mut d = Disk::new(info, e.dev.clone(), protected);
            d.smart = e.smart;
            if e.boot {
                d.boot()
            } else if e.busy {
                d.busy()
            } else {
                d
            }
        })
        .collect()
}
