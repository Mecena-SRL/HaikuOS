//! Ciò che la prima GCN fa in un altro modo. Non c'è un processore per i comandi di calcolo: passa tutto da quello
//! della grafica, che ha tre code, e il driver usa la prima. Nessuno sa fermare un lancio senza fine: riparte da capo
//! tutto il motore. Registri, valori e ordine da amdgpu e da radeon (Linux, `drivers/gpu/drm`:
//! `amd/amdgpu/gfx_v6_0.c`, `radeon/si.c`; Copyright © Advanced Micro Devices, Inc., licenza MIT).

use haiku_gpu::hal::Error;
use haiku_gpu::host::Host;

use super::chip::{Hw, Queue, Watch, HNN, PIT, THT};
use super::{cmd, Regs};

/// Il processore dei comandi, che sono tre, e ciò che li ferma; dove si dice fin dove è scritta la coda.
pub const ENGINE: u32 = 0x21b6;
pub const STILL: u32 = 1 << 28 | 1 << 26 | 1 << 24;
pub const WPTR: u32 = 0x3045;
/// Un comando vuoto di una parola: quello delle generazioni dopo qui non c'è.
pub const NOP: u32 = 2 << 30;

/// I primi comandi: chi è (ME_INITIALIZE), dove si dividono la memoria i due che preparano (SET_BASE), e che non deve
/// rileggere da sé lo stato di prima (CONTEXT_CONTROL).
#[rustfmt::skip]
pub const START: [u32; 16] = [
    cmd(0x44, 6), 1, 0, 7, 1 << 16, 0, 0,
    cmd(0x11, 3), 3, 0xc000, 0xe000,
    cmd(0x28, 2), 1 << 31, 1 << 31,
    NOP, NOP,
];

pub const WATCH: Watch = [
    [("GRBM", 0x2004), ("CP", 0x21a0), ("CP_BUSY", 0x219f), ("CP_STALL", 0x219d)],
    [("ME", ENGINE), ("HEADER", 0x21a1), ("RLC", 0x30d3), ("RPTR", 0x21c0)],
    [("WPTR", WPTR), ("IB", 0x21cc), ("IB_LEFT", 0x21ce), ("FAULT", 0x537)],
    [("FAULT_LO", 0x53f), ("MM_FAULT", 0x536), ("MM_FAULT_LO", 0x53e), ("RESET", 0x2008)],
];

impl<H: Host, R: Regs> Hw<H, R> {
    /// Il risparmio delle unità ferme, che per ora è spento: cinque registri ognuna, coi passi in fila per quattro
    /// unità alla volta.
    pub fn shares(&mut self) {
        let two = |k: u32| (k + 1) << 16 | k;
        let (groups, own) = self.model.units();
        for n in (0..groups.min(2)).flat_map(|g| (8 * g)..(8 * g + own)) {
            let (four, k) = (n / 4 * 4, n % 4);
            let from = four + 5 + k.saturating_sub(1);
            let shared = if k == 0 { (four + 4) << 16 } else { 0 } | (from + 2);
            for (i, v) in (0..).zip([two(n), two(n + 2), shared, two(from), two(from + 3)]) {
                self.io.w32(0x2458 + 5 * n + i, v);
            }
        }
    }

    /// Le fette della cache di memoria spente in fabbrica (Radeon HD 7870 XT, FirePro D500) si saltano, senza cambiare
    /// l'ordine delle altre.
    pub fn slices(&mut self) {
        let all = match self.model.fam {
            THT => 12,
            PIT => 8,
            HNN => 2,
            _ => 4,
        };
        let off = (self.io.r32(0x2452) | self.io.r32(0x2453)) >> 16 & ((1 << all) - 1);
        if off != 0 {
            let order = self.io.r32(0x2b03) as u64 | (self.io.r32(0x2b04) as u64) << 32;
            let on = (0..all).map(|i| order >> (4 * i) & 15).filter(|k| off >> k & 1 == 0);
            let (n, order) = on.fold((0, 0), |(n, w), k| (n + 1, w | k << (4 * n)));
            self.set(0x2b05, 15, n - 1);
            self.pair(0x2b03, order);
        }
    }

    /// Le tre code, vuote, e poi via: nella prima ci sono già i primi comandi. Nessuna attesa a tempo, nessuna copia
    /// di servizio, e le cache si svuotano per conto del driver.
    pub fn queues(&mut self, q: &Queue) {
        for at in [0x216f, 0x2172, 0x21c1, 0x307f, 0x2151, 0x2150, 0x217a] {
            self.io.w32(at, 0);
        }
        // 1024 parole, e ogni 128 la scheda dice in RAM dove è arrivata.
        let how = 6 << 8 | 9;
        for (at, own, read) in [(0x3040, 0x3043, 0x21c0), (0x3060, 0x3062, 0x21bf), (0x3065, 0x3067, 0x21be)] {
            self.io.w32(at + 1, 1 << 31 | how);
            self.io.w32(own + 2, 0);
            self.io.w32(read, 0);
            self.pair(own, q.read);
            self.pause(1000);
            self.io.w32(at + 1, how);
            self.io.w32(at, (q.ring >> 8) as u32);
        }
        self.io.w32(WPTR, START.len() as u32);
        self.io.w32(ENGINE, 0);
        self.pause(50);
    }

    /// Butta via i lanci in corso, se ce ne possono essere, e lascia il motore fermo e pronto.
    pub fn restart(&mut self) -> Result<(), Error> {
        if self.io.r32(ENGINE) & STILL == STILL {
            return Ok(());
        }
        self.halt();
        self.set(self.model.keeper(), 1, 0);
        // Intanto chi traduce gli indirizzi non lo ascolta.
        self.set(0xd5f, 0, 3);
        self.pause(100);
        for (at, all) in [(0x2008, 0xddff), (0x398, 0x8100)] {
            for v in [all, 0] {
                self.set(at, all, v);
                self.io.r32(at);
                self.pause(100);
            }
        }
        self.set(0xd5f, 3, 0);
        self.pause(100);
        self.engine().map(|_| ())
    }
}
