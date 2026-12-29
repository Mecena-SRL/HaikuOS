//! Ciò che la scheda finta ha di diverso quando imita la 7ª generazione (Ivy Bridge e Haswell): l'anello
//! nei registri, la sola tabella globale, i comandi più corti e le loro regole. Da i915 e dai manuali.

use super::*;

pub const IVY: Kind = Kind { name: "Ivy Bridge GT2", device: 0, ver: 7, gmch: 2 << 8 | 9 << 3, fixed: &[(0xa180, 1 << 5), (0x145998, 7 << 16 | 23)], eus: 16, threads: 128, team: 64, power: 0, tick: 80000, speeds: [7 << 25, 23 << 25], apart: false, window: 0 };
pub const HAS: Kind = Kind { name: "Haswell GT3", fixed: &[(0x911c, 0), (0x145998, 4 << 16 | 22)], eus: 40, threads: 280, speeds: [4 << 24, 22 << 24], ..IVY };

/// Ciò che il firmware lascia nei registri che il driver corregge, e come devono stare quando si lancia:
/// chi li ha (1 = Ivy Bridge, 2 = Haswell), registro, prima, dopo.
const FIXED: &[(u32, u32, u32, u32)] = &[
    (1, 0x20a0, !0, 0xfff8_8f8f),
    (2, 0x20a0, !0, 0xffff_7fff),
    (2, 0x4090, 0x10, 0x50),
    (1, 0x900c, 0x0060_0001, 0x0020_0001),
    (3, 0x9030, 1, 0x801),
    (1, 0x9404, !0, 0x2000),
    (1, 0xb01c, 0, 0x3c47_ff8c),
    (1, 0xb030, !0, 0x2000_0000),
    (1, 0xb034, !0, 0xf7ff_ffff),
    (3, 0x229c, 0x200, 0x2800),
    (1, 0x7010, 0x400, 0),
    (1, 0xe4f4, 0, 1),
    (1, 0xf4f4, 0, 1),
    // Niente interruzioni né riposo.
    (3, 0x2098, 0, !0),
    (3, 0x20a8, 0, !0),
    (3, 0xa090, !0, 0),
    (3, 0xa094, !0, 0),
    (3, 0xa024, 0, 0xd92),
];

/// Ciò che la prima richiesta mette nei registri: la L3 divisa in quattro.
const LOADED: &[(u32, u32, u32)] = &[(1, 0xb010, 0x0073_0000), (2, 0xb010, 0x0061_0000), (3, 0xb020, 0x0204_00a1), (3, 0xb024, 0), (2, 0xb038, 0), (2, 0xe49c, 0), (3, 0x7000, 0), (3, 0x20c0, 0x80), (3, 0x209c, 0x4000)];

/// L'anello, gli errori e poco altro.
const FREE: &[u32] = &[0x2030, 0x2034, 0x2038, 0x203c, 0x2064, 0x2068, 0x206c, 0x2074, 0x20b8, 0x4080, 0x4094, 0x40a0, 0xa008];
pub const MASKED: &[u32] = &[0x209c, 0x20c0, 0x229c, 0x7000, 0x7010, 0xe49c, 0xe4f4, 0xf4f4];

pub fn ivy(k: &Kind) -> bool {
    k.name.starts_with("Ivy")
}

fn has(k: &Kind, who: u32, at: u32) -> bool {
    who >> !ivy(k) as u32 & 1 == 1 && (at != 0xf4f4 || k.name != "Ivy Bridge GT1")
}

/// I registri com'erano prima del driver.
pub fn regs(k: &Kind) -> HashMap<u32, u32> {
    let mut m: HashMap<u32, u32> = FREE.iter().chain(MASKED).map(|r| (*r, 0)).collect();
    m.extend(FIXED.iter().filter(|f| has(k, f.0, f.1)).map(|f| (f.1, f.2)));
    m.extend(k.fixed.iter().copied());
    m
}

/// Ivy Bridge GT1 è una di quelle con la richiesta vecchia.
pub fn wakes(k: &Kind) -> &'static [(u32, u32)] {
    match k.name {
        "Ivy Bridge GT1" => &[(0xa18c, 0x130090)],
        "Ivy Bridge GT2" => &[(0xa188, 0x130040)],
        _ => &[(0xa188, 0x130044)],
    }
}

pub fn known(k: &Kind, at: u32) -> bool {
    match at {
        0xa180 => ivy(k),
        0x911c => !ivy(k),
        0x20c0 | 0x209c | 0x7000 => true,
        _ => FREE.contains(&at) || FIXED.iter().any(|f| f.1 == at && has(k, f.0, at)) || LOADED.iter().any(|f| f.1 == at && has(k, f.0, at)),
    }
}

impl Dev {
    /// Registri che rispondono anche se la scheda dorme, o che servono a svegliarla.
    pub fn open7(&self, at: u32) -> bool {
        match at {
            0x13805c => true,
            0x130040 | 0x130090 | 0xa180 => ivy(self.k),
            _ => false,
        }
    }

    /// Una voce della tabella globale: l'indirizzo, e se passa dalla cache del processore.
    pub fn entry(&self, i: u32) -> (u64, bool) {
        assert!(self.flushed, "una voce che la scheda può non vedere ancora");
        assert!(i < self.top(), "oltre la fine della tabella globale");
        let (e, ivy) = (self.table[i as usize], ivy(self.k));
        // Su Haswell il bit 11 è del modo, non dell'indirizzo.
        let (high, how) = if ivy { (e >> 4 & 0xff, e & 0xf) } else { (e >> 4 & 0x7f, e & 0x80f) };
        let cached = match how {
            5 => true,
            3 if ivy => false,
            1 if !ivy => false,
            _ => panic!("voce {i:#x} della tabella globale: {e:#x}"),
        };
        ((e & !0xfff) as u64 | (high as u64) << 32, cached)
    }

    /// Cerca un indirizzo, e lo ricorda: con la cache tutto, tranne lo schermo.
    pub fn walk7(&mut self, va: u64) -> u64 {
        let (bus, cached) = self.entry((va / PAGE) as u32);
        let px = self.px.as_ptr() as usize;
        assert_eq!(self.block(bus).0.cpu == px, !cached, "cache sbagliata per {va:#x}");
        let e = bus | if cached { 0x83 } else { 0x1b };
        self.tlb.insert(va / PAGE, e);
        e
    }

    pub fn top(&self) -> u32 {
        (self.k.gmch >> 8 & 3) << 18
    }

    /// In fondo alla tabella c'è una pagina vuota, la stessa di dove non c'è niente.
    pub fn seen7(&self) -> usize {
        let top = self.top();
        let blank = self.table[top as usize - 1];
        self.table[(256 << 20) / 4096..top as usize].iter().filter(|e| **e != blank).count()
    }

    /// Una scrittura che qui ha un effetto suo; vero = già fatta.
    pub fn set7(&mut self, at: u32, v: u32) -> bool {
        let n = self.now;
        // Le due richieste di Ivy Bridge: quella vecchia si può spegnere anche senza maschera.
        if ivy(self.k) && matches!(at, 0xa188 | 0xa18c) {
            let (ask, ack) = self.wakes()[0];
            assert!(v >> 16 != 0 || (at, v) == (0xa18c, 0));
            assert!(at == 0xa18c || self.regs.get(&0xa18c) == Some(&0), "prima si spegne la richiesta vecchia");
            self.regs.insert(at, v);
            if at != ask {
                return true;
            }
            self.later.retain(|l| l.1 != ack);
            if !self.deaf {
                self.later.push(if v & 1 == 1 { (n + 5, ack, 0, 1) } else { (n + 3, ack, 1, 0) });
            }
        }
        if at == self.wakes()[0].0 && v & 1 == 1 {
            // Chi legge troppo presto trova zero.
            self.regs.insert(0x13805c, 7);
            self.later.push((n + 12, 0x13805c, 7, 0));
        }
        if ivy(self.k) && matches!(at, 0xa188 | 0xa18c) {
            return true;
        }
        let (on, stop) = (self.reg(0x203c) & 1 == 1, self.reg(0x209c) & 1 << 8 != 0);
        match at {
            0x2030 if on && !stop => {
                assert!(v < 4096 && v % 8 == 0 && v != self.tail, "TAIL {v:#x}");
                self.lite += (self.head != self.tail) as u32;
                (self.tail, self.calm) = (v, true);
            }
            0x2034 => {
                assert!(!on || stop, "HEAD con l'anello in moto");
                // Appena dato l'indirizzo dell'anello può non prenderla.
                if self.reg(0x2038) != 0 && self.dice.next() % 2 == 0 {
                    return true;
                }
            }
            0x4080 => {
                assert!(!on && v % 4096 == 0);
                // Finché non si svuota, ricorda quella di prima.
                self.event = 0;
            }
            0x2038 => {
                assert!(!on && v % 4096 == 0 && v > 0 && self.event == 1 && self.reg(0x20c0) & 1 << 5 == 0);
                // La testa può tornare dov'era.
                self.regs.insert(0x2034, self.dice.next() as u32 % 2 * 0x40);
            }
            0x203c if v == 0 => assert_eq!(self.reg(0x2034), self.reg(0x2030), "anello spento da pieno"),
            0x203c => {
                assert_eq!((v, self.reg(0x2030), self.reg(0x2034)), (1, 0, 0));
                assert!(self.reg(0x2038) != 0 && stop);
                (self.ring, self.head, self.tail) = (self.reg(0x2038), 0, 0);
                self.later.push((n + 9, at, 0, 1));
                return true;
            }
            0x20c0 if v & 1 << 5 != 0 => {
                assert!(!on && self.reg(0x209c) & 1 << 9 != 0 && v == 0x0220_0220, "svuotare la pagina di stato con l'anello in moto");
                self.event = 1;
                self.later.push((n + 6, at, 1 << 5 | 1 << 9, 0));
            }
            _ => {}
        }
        false
    }

    pub fn step7(&mut self) {
        let on = self.reg(0x203c) & 1 == 1 && self.reg(0x209c) & 1 << 8 == 0;
        if on && (self.batch.is_some() || self.head != self.tail) {
            self.command();
        }
    }

    pub fn vfe7(&self, w: &[u32]) -> u32 {
        let room = if ivy(self.k) { 384 } else { 70 };
        assert_eq!(*w, [0x7000_0006, 0, (self.k.threads - 1) << 16 | 0xc4, 0, room, 0, 0, 0]);
        room
    }

    /// Prima di un lancio: correzioni e L3 a posto.
    pub fn ready7(&self) {
        for f in FIXED.iter().filter(|f| has(self.k, f.0, f.1)) {
            assert_eq!(self.reg(f.1), f.3, "registro {:#x}", f.1);
        }
        for f in LOADED.iter().filter(|f| has(self.k, f.0, f.1)) {
            assert_eq!(self.st.regs.get(&f.1), Some(&f.2), "registro {:#x}", f.1);
        }
    }

    pub fn pipe7(&mut self, w: &[u32], last: u32) {
        let (f, at, v) = (w[1], w[2], w[3] as u64 | (w[4] as u64) << 32);
        let (stall, old) = (1 << 20, 1 << 2 | 1 << 3 | 1 << 10 | 1 << 11);
        let known = 1 | 1 << 1 | 1 << 4 | 1 << 5 | 1 << 7 | 1 << 12 | 3 << 14 | 1 << 18 | 1 << 24 | stall | old;
        assert!(f & !known == 0 && f & stall != 0 && f & (0xf023 | 1 << 24) != 0, "PIPE_CONTROL {f:#x}");
        assert!(f & 1 << 2 == 0 || last & stall != 0, "stati dimenticati senza prima aspettare");
        assert!(f & (old | 1 << 4) == 0 || ivy(self.k) || last & (stall | 1 << 5) == stall | 1 << 5, "cache dimenticate senza prima svuotare");
        self.last = f;
        self.dirty &= f & 1 << 5 == 0;
        if f & 1 << 18 != 0 {
            assert!(f >> 14 & 3 != 0, "tabelle dimenticate senza scrivere");
            self.tlb.clear();
        }
        if f & 1 << 4 != 0 {
            self.vf.clear();
        }
        self.clean |= f & (old | 1 << 4 | 1 << 18) == old | 1 << 4 | 1 << 18;
        self.st.stale &= f & old != old;
        if f >> 14 & 3 == 0 {
            return assert_eq!((f >> 24, at, v), (0, 0, 0));
        }
        assert!(f & 1 << 24 != 0 && at % 8 == 0, "si scrive solo nella tabella globale");
        let page = self.reg(0x4080);
        let (to, v) = match (f >> 14 & 3, at.wrapping_sub(page)) {
            (3, _) => {
                assert_eq!(f & (1 << 12 | 1 << 1), 0, "l'ora insieme al resto");
                (self.local(at as u64).0, self.now * 1_000_000 / self.k.tick as u64)
            }
            (1, 0xd0) => (self.global(at), v),
            (1, 0x100) => {
                // Il numero di un invio finito, scritto da chi svuota.
                assert!(f & 0x10a1 == 0x10a1 && !self.dirty);
                self.clean = false;
                self.count = (self.global(at), v);
                self.count
            }
            _ => panic!("PIPE_CONTROL {f:#x} scrive in {at:#x}"),
        };
        self.poke(to, v as u32);
        self.poke(to + 4, (v >> 32) as u32);
    }

    /// Una superficie, come `view`.
    pub fn view7(&mut self, at: u32) -> (u64, u64, bool) {
        let s: Vec<u32> = (0..8).map(|i| self.load((at + 4 * i) as u64)).collect();
        self.write("buffer", &s);
        if s[0] >> 29 == 7 {
            assert_eq!(s, [0xe35d_6000, 0, 0, 0, 0, 0, 0, 0]);
            return (0, 0, false);
        }
        assert_eq!((s[0], s[4], s[5], s[6], s[7]), (0x87fd_0000, 0, 1 << 16, 0, 0));
        assert!(s[2] & 0xc000_ff80 == 0 && s[3] & 0x1f_ffff == 0 && s[1] % 4 == 0);
        let n = s[2] & 0x7f | (s[2] >> 16) << 7 | (s[3] >> 21) << 21;
        (s[1] as u64, n as u64 + 1, self.local(s[1] as u64).1)
    }
}
