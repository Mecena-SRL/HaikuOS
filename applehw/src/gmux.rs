//! gmux: nei MacBook Pro con due schede grafiche (e in alcuni iMac) lo schermo non è attaccato a una
//! scheda ma a questo controller, che sceglie quale mostrare e regola la luce.
use crate::{wait, Regs};

const VERSION: u32 = 4;
const DISPLAY: u32 = 0x10;
const MAX: u32 = 0x70;
const LIGHT: u32 = 0x74;
/// Tempo per un comando (microsecondi).
const WAIT: u64 = 20_000;

/// Come si raggiungono i registri: uno per porta (fino al 2011), con un indice (Retina), in memoria (T2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Ports,
    Index,
    Memory,
}

pub struct Gmux<R> {
    r: R,
    way: Way,
    /// Maggiore, minore, correzione.
    pub version: [u8; 3],
    max: u32,
}

impl<R: Regs> Gmux<R> {
    /// Porte (`memory` falso) o memoria. Niente se il controller non risponde: certe tabelle ACPI lo
    /// dichiarano anche dove non c'è.
    pub fn new(mut r: R, memory: bool) -> Option<Gmux<R>> {
        let way = if memory {
            // Un registro di comando a 0xFF: nessuno risponde.
            (r.r8(0xf) != 0xff).then_some(Way::Memory)?
        } else if [0, 1, 2].map(|i| r.r8(VERSION + i)) != [0xff; 3] {
            Way::Ports
        } else {
            for (at, v) in [(0xcc, 0xaa), (0xcd, 0x55), (0xce, 0)] {
                r.w8(at, v);
            }
            (r.r8(0xcc) == 0xaa && r.r8(0xcd) == 0x55).then_some(Way::Index)?
        };
        let mut g = Gmux { r, way, version: [0; 3], max: 0 };
        if way == Way::Memory {
            let [a, b, c, _] = g.read(VERSION)?.to_be_bytes();
            g.version = [a, b, c];
            // Alcuni iMac dichiarano un massimo sbagliato.
            g.max = 0xffff;
        } else {
            for i in 0..3 {
                g.version[i] = g.read8(VERSION + i as u32)?;
            }
            // Il massimo sta in tre byte. Tutti uno: lì non c'è nessuno, e alla versione ha risposto un vicino
            // (l'SMBus di QEMU sta alle stesse porte).
            g.max = g.read(MAX).filter(|m| *m != u32::MAX)? & 0xff_ffff;
        }
        (g.max != 0).then_some(g)
    }
    pub fn way(&self) -> Way {
        self.way
    }
    pub fn max(&self) -> u32 {
        self.max
    }

    /// La luce dello schermo, da 0 (spento) a `max`.
    pub fn light(&mut self) -> Option<u32> {
        Some((self.read(LIGHT)? & 0xff_ffff).min(self.max))
    }
    pub fn set_light(&mut self, v: u32) -> bool {
        self.write(LIGHT, v.min(self.max))
    }
    /// Lo schermo è pilotato dalla scheda aggiuntiva (se no, da quella nel processore).
    pub fn discrete(&mut self) -> Option<bool> {
        Some(self.read8(DISPLAY)? & 1 != 0)
    }

    /// Fine del comando di prima: da leggere, se c'è.
    fn ready(&mut self) -> bool {
        wait(&mut self.r, WAIT, |r| {
            let busy = r.r8(0xd4) & 1 != 0;
            if busy {
                r.r8(0xd0);
            }
            !busy
        })
    }
    /// Con l'indice: comando sulla porta `at`, partenza da `cmd`.
    fn index(&mut self, cmd: u32, at: u32) -> bool {
        if !self.ready() {
            return false;
        }
        self.r.w8(cmd, at as u8);
        let ok = wait(&mut self.r, WAIT, |r| r.r8(0xd4) & 1 != 0);
        if ok {
            self.r.r8(0xd0);
        }
        ok
    }
    /// In memoria: `n` byte della porta `at`, in lettura o (0x40) scrittura.
    fn command(&mut self, at: u32, n: u8) -> bool {
        self.r.w8(0xe, at as u8);
        self.r.w8(0xf, n);
        self.idle()
    }
    fn idle(&mut self) -> bool {
        wait(&mut self.r, WAIT, |r| r.r8(0xf) == 0)
    }

    fn read8(&mut self, at: u32) -> Option<u8> {
        match self.way {
            Way::Ports => Some(self.r.r8(at)),
            Way::Index => self.index(0xd0, at).then(|| self.r.r8(0xc2)),
            Way::Memory => (self.idle() && self.command(at, 1)).then(|| self.r.r8(0)),
        }
    }
    fn read(&mut self, at: u32) -> Option<u32> {
        match self.way {
            Way::Ports => Some(self.r.r32(at)),
            Way::Index => self.index(0xd0, at).then(|| self.r.r32(0xc2)),
            // In memoria i numeri hanno il byte alto per primo.
            Way::Memory => (self.idle() && self.command(at, 4)).then(|| self.r.r32(0).swap_bytes()),
        }
    }
    fn write(&mut self, at: u32, v: u32) -> bool {
        // Sulle porte, un byte alla volta: è l'ultimo che fa effetto.
        let bytes = |r: &mut R, at: u32| {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                r.w8(at + i as u32, b);
            }
        };
        match self.way {
            Way::Ports => {
                bytes(&mut self.r, at);
                true
            }
            Way::Index => {
                bytes(&mut self.r, 0xc2);
                self.index(0xd4, at)
            }
            Way::Memory => {
                let ok = self.idle();
                if ok {
                    self.r.w32(0, v.swap_bytes());
                }
                ok && self.command(at, 0x44)
            }
        }
    }
}
