//! Ciò che prima delle Vega si fa in un altro modo. Non c'è un processore di sicurezza: gli altri firmware li mette
//! al loro posto chi governa la corrente (SMU), e il driver deve prima avviare lui. A tradurre gli indirizzi è un
//! blocco solo, con due livelli di tabelle. Prima della terza GCN i firmware li scrive il driver. Registri, ordine e
//! forma degli elenchi da amdgpu (Linux, `drivers/gpu/drm/amd`: `amdgpu/{gfx_v{6,7}_0,gmc_v{6,7,8}_0,vi,amdgpu_cgs}.c`,
//! `pm/powerplay/inc/smu_ucode_xfer_vi.h`, `pm/powerplay/smumgr/{smu7,iceland,tonga,fiji,polaris10,vegam}_smumgr.c`;
//! Copyright © Advanced Micro Devices, Inc., licenza MIT).

use haiku_gpu::hal::Error;
use haiku_gpu::host::Host;

use super::chip::{Hw, BON, FIJ, KAV, P10, P11, P12, TNG, TPZ};
use super::pages::{BIG, DIR, END, LAST, RAM, ROOM, TALK};
use super::psp::{twos, Desk, Files};
use super::Regs;
use crate::board::PAGE;

/// Chi governa la corrente si guarda da una finestra: un indirizzo suo, ciò che c'è lì, e chi la fa avanzare.
const WHERE: u32 = 0x1ac;
const WHAT: u32 = 0x1ad;
const STEP: u32 = 0x92;
/// I suoi registri: fermo, senza orologio, legge avanti, a che istruzione è; com'è andato l'avvio, se vuole
/// firmware firmati e con quale chiave, se parte da sé; a che punto è il primo programma.
const RESET: u32 = 0x8000_0000;
const CLOCK: u32 = 0x8000_0004;
const AHEAD: u32 = 0x8000_0010;
const PC: u32 = 0x8000_0370;
const STATUS: u32 = 0xe000_3088;
const GUARD: u32 = 0xe000_30a4;
const INPUT: u32 = 0xe000_30b8;
const EVENTS: u32 = 0xc000_0004;
/// Dove comincia il suo programma, nella sua memoria.
const TEXT: u32 = 0x2_0000;

/// Le parole di un firmware.
fn words(b: &[u8]) -> impl Iterator<Item = u32> + '_ {
    b.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

impl<H: Host, R: Regs> Hw<H, R> {
    fn read(&mut self, at: u32) -> u32 {
        self.io.w32(WHERE, at);
        self.io.r32(WHAT)
    }

    fn write(&mut self, at: u32, v: u32) {
        self.io.w32(WHERE, at);
        self.io.w32(WHAT, v);
    }

    /// Cambia solo i bit di `ours`.
    fn turn(&mut self, at: u32, ours: u32, v: u32) {
        let v = self.read(at) & !ours | v;
        self.write(at, v);
    }

    /// Aspetta che quei bit siano accesi.
    fn wait(&mut self, at: u32, bits: u32) -> bool {
        self.io.w32(WHERE, at);
        self.until(1_000_000, |r| r.r32(WHAT) & bits == bits)
    }

    /// Gli chiede qualcosa. Non serve guardare cosa risponde: se è andata lo si vede dopo.
    fn order(&mut self, what: u32, v: u32) {
        self.io.w32(0xa4, v);
        self.io.w32(0x95, 0);
        self.io.w32(0x94, what);
        self.until(100_000, |r| r.r32(0x95) & 0xffff != 0);
    }

    fn mute(&self, what: &str) -> Error {
        self.io.note(format_args!("chi governa la corrente non risponde ({what})"));
        Error::Lost
    }

    /// Come finisce il nome del suo firmware: certe revisioni ne vogliono uno loro, e le prime Polaris uno firmato
    /// con un'altra chiave.
    pub fn kick(&mut self, device: u16, revision: u8) -> &'static str {
        match (self.model.fam, device, revision) {
            (P10 | P11, ..) if self.read(GUARD) >> 17 & 1 == 0 => "_sk",
            (TPZ, 0x6900, 0x81 | 0x83 | 0xd1 | 0xd3) | (TPZ, 0x6907, 0x87) | (TNG, 0x6938 | 0x6939, 0xf1) => "_k",
            (P10, 0x67df, 0xe3..=0xe5 | 0xe7 | 0xef) | (P10, 0x6fdf, 0xe7 | 0xef | 0xff) => "_k",
            (P11, 0x67ef, 0xe0 | 0xe5) | (P11, 0x67ff, 0xcf | 0xef | 0xff) => "_k",
            (P12, 0x6981, 0 | 1 | 0x10) | (P12, 0x6987, 0xc0 | 0xc1 | 0xc3 | 0xc7) => "_k",
            (P10, 0x67df, 0xe1 | 0xf7) | (P11, 0x67ef, 0xe2) => "_k2",
            _ => "",
        }
    }

    /// Picosecondi fra due battiti del suo orologio: ogni scheda ha il suo, e si misura per un centesimo di secondo.
    pub fn pace(&mut self) -> u32 {
        let at = self.model.keeper() + if self.model.first() { 0xe } else { 0x24 };
        let [(a, from), (b, to)] = [0, 10_000].map(|us| {
            self.pause(us);
            self.io.w32(at + 2, 1);
            (self.io.r32(at), self.host.now_us())
        });
        ((to - from) * 1_000_000).checked_div(b.wrapping_sub(a) as u64).unwrap_or(0) as u32
    }

    /// Prima della terza GCN i firmware entrano una parola dopo l'altra, col motore fermo: quello di chi gli bada, che
    /// è il primo e alla fine vuole sapere la sua versione, o quelli di chi legge i comandi.
    pub fn pour(&mut self, keeper: bool) {
        let first = self.model.first();
        if keeper {
            let (at, asked) = (self.model.keeper(), self.model.fam == BON);
            let zero: &[u32] = if first { &[1, 2, 3, 6, 0x11, 0x12] } else { &[3, 0x27, 0x1e][..2 + asked as usize] };
            zero.iter().for_each(|k| self.io.w32(at + k, 0));
            if first {
                // Tutte le unità lavorano alla pari.
                [(0x30c5, !0), (0x3107, !0), (0x24d5, 0xff)].iter().for_each(|&(at, v)| self.io.w32(at, v));
            }
        }
        for (what, b) in if keeper { &self.kept[..1] } else { &self.kept[1..] } {
            let at = what & 0xffff;
            self.io.w32(at, 0);
            for (i, w) in (0..).zip(words(b)) {
                // Il più vecchio non va avanti da sé.
                if keeper && first {
                    self.io.w32(at, i);
                }
                self.io.w32(at + 1, w);
            }
            self.io.w32(at, if keeper && !first { what >> 16 } else { 0 });
        }
    }

    /// Apre le strade fra CPU e scheda. La CPU vede la memoria com'è, senza riordinarla in piastrelle.
    pub fn unlock(&mut self) {
        for k in 0..32 * 6 {
            if k % 6 < 5 {
                self.io.w32(0xb05 + k, 0);
            }
        }
        self.io.w32(0x1528, 0);
        self.io.w32(0x1524, 3);
        if !self.model.first() {
            self.set(0xbd3, 1, 0);
        }
        self.set(0xb00, 0, 0);
        if !self.model.bare() {
            self.set(0x1501, 0, 1);
        }
    }

    /// Accende le tabelle delle pagine. Lo spazio 0 vede la memoria della scheda a `base` e, della RAM, solo la prima
    /// tabella, dove sta la coda. Gli altri passano da due livelli.
    pub fn chart(&mut self) {
        let (page, bare, first, r) = (|a: u64| (a / PAGE) as u32, self.model.bare(), self.model.first(), self.roots);
        // Nella prima GCN questi registri si scrivono interi, e chi sbaglia indirizzo non può finire in RAM.
        let whole = if first { !0 } else { 0 };
        let blank = page(if first { self.base + r.at } else { r.blank });
        let (own, last) = (self.base + r.at, self.base + self.size - 1);
        // Niente finestra AGP: comincia dopo dove finisce.
        for (at, v) in [(0x80d, page(self.base)), (0x80e, page(last)), (0x80f, page(own)), (0x80c, 0), (0x80a, 0), (0x80b, 0x3ff_ffff)] {
            self.io.w32(at, v);
        }
        self.set(0x819, whole | 1 << 5, 3 | 3 << 3 | 1 << 6 | if first { 10 << 7 } else { 0 });
        self.set(0x500, whole | 3 << 19, 3 | if first { 3 << 9 } else { 7 << 9 } | 7 << 15 | 1 << 19);
        self.set(0x501, if bare { !0 } else { 0 }, 3);
        self.set(0x502, whole | 0x3f | 0x1f << 15, 9 | 9 << 15 | 1 << 20);
        if !bare {
            self.set(0x578, 0x3_ffc0, 0);
        }
        if self.model.fam == KAV {
            self.set(0x619, 1, 0);
        }
        // Il primo indirizzo, l'ultimo, la tabella più alta; e la pagina di chi sbaglia.
        let spaces = [(0x557, page(RAM)), (0x55f, page(RAM + BIG) - 1), (0x54f, page(own + LAST)), (0x546, blank), (0x50c, 0)];
        let others = [(0x558, 0), (0x560, page(END) - 1), (0x547, blank), (0x50d, 4), (0x575, 0), (0x576, 0), (0x577, 0)];
        let tops = (1..16).map(|id| (if id < 8 { 0x54f } else { 0x506 } + id, page(own + DIR)));
        for (at, v) in spaces.into_iter().chain(others).chain(tops) {
            self.io.w32(at, v);
        }
        self.set(0x504, whole | 3 << 1, 1 | 1 << 4);
        // Ogni errore va sulla pagina a perdere e resta scritto.
        self.set(0x505, whole | 3 << 1 | 15 << 24, 1 | 1 << 1 | if bare { 0x9_2490 } else { 0x49_2490 });
    }

    /// Mette in moto chi governa la corrente, se non va già, e gli fa caricare gli altri firmware.
    pub fn rouse(&mut self, f: &Files, d: &mut Desk) -> Result<(), Error> {
        let fam = self.model.fam;
        // Dove il suo programma dice che è pronto.
        let ready = match fam {
            TPZ => 0x3_3000,
            TNG => 0x3_f800,
            _ => 0x3_f000,
        };
        if self.read(CLOCK) & 1 != 0 || self.read(PC) < TEXT + 0x100 {
            let guarded = fam != TPZ && self.read(GUARD) >> 16 & 1 == 1;
            if !guarded {
                self.wait(EVENTS, 1 << 7);
                if fam == TPZ {
                    self.turn(AHEAD, 0, 1);
                    self.turn(CLOCK, 0, 1);
                } else {
                    self.write(ready, 0);
                }
            }
            self.turn(RESET, 0, 1);
            self.io.w32(WHERE, TEXT);
            self.set(STEP, 0, 1 << 11);
            words(f.power.unwrap_or_default()).for_each(|v| self.io.w32(WHAT, if fam == TPZ { v.swap_bytes() } else { v }));
            self.set(STEP, 1 << 11, 0);
            // Parte da zero: lì trova un salto al programma, o chi prima ne controlla la firma.
            let (at, v) = if guarded { (STATUS, 0) } else { (0, 0xe000_8040) };
            self.write(at, v);
            self.turn(CLOCK, 1, 0);
            self.turn(RESET, 1, 0);
            if guarded {
                let alone = fam & (TNG | FIJ) != 0;
                if alone {
                    self.turn(INPUT, 0, 1 << 31);
                    self.write(ready, 0);
                }
                self.wait(EVENTS, 1 << 16);
                self.order(0x100, TEXT);
                if !self.wait(STATUS, 1) || self.read(STATUS) & 2 == 0 {
                    return Err(self.mute("firma"));
                }
                if !alone {
                    self.write(ready, 0);
                    self.turn(RESET, 0, 1);
                    self.turn(RESET, 1, 0);
                }
            }
            if !self.wait(ready, 1) {
                return Err(self.mute("avvio"));
            }
        }
        // Dove scrive ciò che ha caricato; e un posto suo nella memoria della scheda.
        let done = self.read(TEXT + 0x30) + if fam == TPZ { 0x68 } else { 0x6c };
        self.write(done, 0);
        let (list, room) = (self.base + d.talk, self.base + d.talk - TALK + ROOM);
        if fam != TPZ {
            self.order(0x252, (room >> 32) as u32);
            self.order(0x253, room as u32);
        }
        // I firmware restano dove sono: il processore dei comandi legge il suo da lì.
        let (mut words, mut all) = (alloc::vec![1, f.parts.len() as u32], 0);
        for &(what, b) in &f.parts {
            let at = self.base + d.load;
            self.bring(d, b, 0);
            d.load += (b.len() as u64).next_multiple_of(PAGE);
            let part = what & 0xffff;
            words.extend([what, (at >> 32) as u32, at as u32, 0, 0, b.len() as u32, matches!(part, 6 | 10) as u32]);
            // Delle due tabelle dei salti risponde solo il più vecchio.
            all |= ((fam == TPZ || !matches!(part, 7 | 8)) as u32) << part;
        }
        self.lay(d.talk, twos(&words));
        self.land();
        self.order(0x250, (list >> 32) as u32);
        self.order(0x251, list as u32);
        self.order(0x254, all);
        if self.wait(done, all) { Ok(()) } else { Err(self.mute("firmware")) }
    }
}
