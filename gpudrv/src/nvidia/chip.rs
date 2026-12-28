//! Come si accendono e si spengono la memoria, la fila delle code e il motore di calcolo di una scheda
//! Maxwell, Pascal, Turing o Ampere. Registri, valori e ordine da nouveau (Linux,
//! `drivers/gpu/drm/nouveau/nvkm`: `subdev/{mc,fb,bar,mmu,top}`, `engine/{fifo,gr}`; Copyright 2012-2022 Red Hat
//! Inc., licenza MIT), confrontati coi manuali di NVIDIA (`open-gpu-doc`, e le intestazioni di
//! `open-gpu-kernel-modules`) e col suo driver per le schede Tegra (`linux-nvgpu`), tutti MIT.
//!
//! La frequenza resta quella dell'avvio: la cambia solo un programma firmato che NVIDIA non ha mai
//! pubblicato.

use alloc::vec::Vec;

use haiku_gpu::hal::Error;
use haiku_gpu::host::Host;
use haiku_nvgr::ctx::{self, attrib_cb_size, Bufs, BUNDLE_SIZE, PAGEPOOL_SIZE};
use haiku_nvgr::init::{self, Bar};
use haiku_nvgr::topo::Gen::{self, *};
use haiku_nvgr::topo::Topo;

use super::falcon::{Desk, Files};
use super::pages::{seen, BIG, BLOCK, CHANNEL, CODE, DOOR, IMAGE, LIST, MB, OWN, POOLS, STACKS};
use super::Regs;
use crate::board::PAGE;

/// Quanto si aspetta una risposta.
pub const WAIT: u64 = 2_000_000;
const FIFO: u32 = 1 << 8;
/// Byte che il motore tiene per sé davanti allo stato di un programma.
const AHEAD: u64 = 0x8_0000;
/// Voci della fila degli invii.
pub const TURN: u64 = 512;

/// Dove la CPU dice quanti invii ha messo in fila, nella pagina della coda.
const PUT: u32 = 0x8c;

/// Registri da guardare quando la scheda si ferma: vedi `tell`.
const WATCH: [&str; 16] = [
    "PFIFO", "BIND", "CHSW", "ENGINE", "CHANNEL", "PBDMA", "HCE", "FAULT", "INST", "LO", "HI", "TYPE", "GR", "INTR", "TRAP", "FECS",
];

/// Un motore: i suoi registri (nelle Ampere non si leggono: sono fissi), il bit che lo accende, la fila di code che
/// lo serve (nelle Ampere, i registri di quella fila).
#[derive(Clone, Copy, Default)]
pub struct Unit {
    pub at: u32,
    pub bit: u32,
    list: u32,
    n: u32,
}

/// La scheda e chi la serve.
pub struct Hw<H, R> {
    pub host: H,
    pub io: R,
    pub gen: Gen,
    /// Byte di memoria.
    pub size: u64,
    /// Il motore di calcolo; il registro che ferma la sua coda, quelli di chi ne legge i comandi, e cosa si scrive
    /// al suo campanello.
    main: Unit,
    chan: u32,
    reader: u32,
    bell: u32,
    /// Dove la scheda vede la RAM dei programmi firmati.
    pub tray: u64,
    /// Quale MB di memoria si vede fra i registri.
    pub aim: u64,
}

impl<H: Host, R: Regs> Bar for Hw<H, R> {
    fn rd(&mut self, a: u32) -> u32 {
        self.io.r32(a)
    }
    fn wr(&mut self, a: u32, v: u32) {
        self.io.w32(a, v)
    }
    fn wait_idle(&mut self) -> bool {
        self.until(WAIT, |h| init::idle(h, h.gen))
    }
    fn poll(&mut self, a: u32, ok: fn(u32) -> bool) -> Option<u32> {
        let mut v = 0;
        self.until(WAIT, |h| {
            v = h.io.r32(a);
            ok(v)
        })
        .then_some(v)
    }
}

/// Le coppie (registro, valore) di un elenco di NVIDIA.
fn pairs(b: &[u8]) -> impl Iterator<Item = (u32, u32)> + '_ {
    b.chunks_exact(8).map(|c| (word(c, 0), word(c, 1)))
}

fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
}

impl<H: Host, R: Regs> Hw<H, R> {
    pub fn new(host: H, io: R, gen: Gen) -> Self {
        Hw { host, io, gen, size: 0, main: Unit::default(), chan: 0, reader: 0, bell: 0, tray: 0, aim: !0 }
    }

    pub fn until(&mut self, us: u64, mut ok: impl FnMut(&mut Self) -> bool) -> bool {
        let end = self.host.now_us() + us;
        while !ok(self) {
            if self.host.now_us() > end {
                return ok(self);
            }
            core::hint::spin_loop();
        }
        true
    }

    pub fn pause(&mut self, us: u64) {
        self.until(us, |_| false);
    }

    pub fn set(&mut self, at: u32, clear: u32, set: u32) {
        let v = self.io.r32(at) & !clear | set;
        self.io.w32(at, v);
    }

    /// Dove si vede fra i registri una parola della memoria.
    fn place(&mut self, at: u64) -> u32 {
        let mb = at / MB;
        if self.aim != mb {
            self.io.w32(0x1700, (mb << 4) as u32);
            self.io.r32(0x1700);
            self.aim = mb;
        }
        0x70_0000 + (at % MB) as u32
    }

    pub fn get(&mut self, at: u64) -> u32 {
        let r = self.place(at);
        self.io.r32(r)
    }

    pub fn put(&mut self, at: u64, v: u32) {
        let r = self.place(at);
        self.io.w32(r, v);
    }

    pub fn put64(&mut self, at: u64, v: u64) {
        self.put(at, v as u32);
        self.put(at + 4, (v >> 32) as u32);
    }

    pub fn clear(&mut self, at: u64, bytes: u64) {
        (0..bytes / 4).for_each(|i| self.put(at + 4 * i, 0));
    }

    /// Ciò che la CPU ha scritto nella memoria della scheda ci arriva.
    pub fn land(&mut self) -> bool {
        self.io.w32(0x7_0000, 1);
        self.until(WAIT, |h| h.io.r32(0x7_0000) & 2 == 0)
    }

    /// La scheda dimentica ciò che sa delle tabelle che cominciano a `top`.
    pub fn forget(&mut self, top: u64) -> Result<(), Error> {
        let new = self.gen >= Turing;
        let mut ok = self.land() && (new || self.until(WAIT, |h| h.io.r32(0x10_0c80) & 0xff << 16 != 0));
        let v = top >> 12 << 4;
        let (low, up, go) = if new { (0xb8_30a0, 0xb8_30a4, 0xb8_30b0) } else { (0x10_0cb8, 0x10_0cec, 0x10_0cbc) };
        self.io.w32(low, v as u32);
        if self.gen > Maxwell {
            self.io.w32(up, (v >> 32) as u32);
        }
        self.io.w32(go, 1 << 31 | 1);
        ok &= self.until(WAIT, |h| if new { h.io.r32(go) >> 31 == 0 } else { h.io.r32(0x10_0c80) & 1 << 15 != 0 });
        if !ok {
            self.io.note(format_args!("le tabelle delle pagine non rispondono"));
            return Err(Error::Lost);
        }
        Ok(())
    }

    /// Accende o spegne dei motori, un bit l'uno, e aspetta che l'ordine arrivi.
    pub fn motors(&mut self, bits: u32, on: bool) {
        let at = if self.gen >= Ampere { 0x600 } else { 0x200 };
        self.set(at, bits, if on { bits } else { 0 });
        for _ in 0..2 {
            self.io.r32(at);
        }
    }

    /// Un motore, dalla tabella che la scheda porta scritta.
    pub fn find(&self, kind: u32) -> Option<Unit> {
        let new = self.gen >= Ampere;
        let (from, n) = if new { (0x2_2800, self.io.r32(0x2_24fc) >> 20) } else { (0x2_2700, 64) };
        let (mut u, mut who, mut i) = (Unit::default(), !0, 0);
        for v in (0..n).map(|k| self.io.r32(from + 4 * k)) {
            if new {
                // Le parole di un motore sono sempre in quest'ordine.
                match i {
                    0 if v == 0 => continue,
                    0 => (who, u.n) = (v >> 24 & 0x3f, v >> 16 & 0xf),
                    1 => u.bit = 1 << (v & 0x1f),
                    2 => u.list = v & 0xff_fc00,
                    _ => {}
                }
                i += 1;
            } else {
                match v & 3 {
                    0 => continue,
                    1 => (u.n, u.at) = (v >> 26 & 0xf, v & 0xff_f000),
                    2 => {
                        if v >> 2 & 1 != 0 {
                            u.bit = 1 << (v >> 9 & 0x1f);
                        }
                        if v >> 4 & 1 != 0 {
                            u.list = v >> 21 & 0xf;
                        }
                    }
                    _ => who = v >> 2 & 0x1fff_ffff,
                }
            }
            if v >> 31 == 0 {
                if who == kind && u.n == 0 {
                    return Some(u);
                }
                (u, who, i) = (Unit::default(), !0, 0);
            }
        }
        None
    }

    /// Il motore di calcolo è `main`. Nelle Ampere la sua fila di code dice dove sta il resto.
    pub fn take(&mut self, main: Unit) {
        let r = |at| self.io.r32(main.list + at);
        (self.chan, self.reader, self.bell) = if self.gen >= Ampere {
            (r(4) & !0xf, r(0x10) & 0x3ff_fc00, r(8) >> 16 << 16)
        } else {
            (0x80_0004, 0x4_0000, main.list << 16)
        };
        self.main = main;
    }

    /// Byte di memoria.
    fn sum(&self) -> u64 {
        let r = |at| self.io.r32(at);
        if self.gen >= Ampere {
            return r(0x11_83a4) as u64 * MB;
        }
        if self.gen > Maxwell {
            let v = r(0x10_0ce0);
            let size = (v as u64 >> 4 & 0x3f) << (20 + (v & 0xf));
            return if v >> 30 & 1 != 0 { size / 16 * 15 } else { size };
        }
        // Un Maxwell lo dice a pezzi, con le cache che li servono. Conta ciò che ogni cache serve alla pari:
        // il resto (mezzo GB nella GTX 970) sta altrove, è lento, e non si usa.
        let [parts, caches, chips] = [(0x2_2438, 16), (0x2_2450, 8), (0x2_2458, 2)].map(|(at, max)| r(at).min(max));
        let (mut each, mut n) = (u32::MAX, 0);
        for f in (0..parts).filter(|f| r(0x2_1d38) >> f & 1 == 0) {
            let live = (!r(0x2_1d70 + 4 * f) & ((1 << caches) - 1)).count_ones();
            let mb: u32 = (f * chips..(f + 1) * chips).filter(|c| r(0x2_1c14) >> c & 1 == 0).map(|c| r(0x11_020c + 0x1000 * c)).sum();
            if mb > 0 && live > 0 {
                (each, n) = (each.min(mb / live), n + live);
            }
        }
        each as u64 * n as u64 * MB
    }

    /// Guarda la scheda senza cambiarla: quanta memoria ha, e il pezzo libero più grande. `screen` è ciò
    /// che si vede sullo schermo.
    pub fn look(&mut self, screen: (u64, u64)) -> Result<(u64, u64), Error> {
        // Dalle Turing una scheda finisce di accendersi da sé, con un programma suo, e poi lo dice.
        if self.gen >= Turing && !self.until(WAIT, |h| h.io.r32(0x11_8128) & 1 != 0 && h.io.r32(0x11_8234) & 0xff == 0xff) {
            self.io.note(format_args!("non ha finito di accendersi: {:#x}", self.io.r32(0x11_8234)));
            return Err(Error::Unsupported);
        }
        self.size = self.sum();
        // Il firmware tiene per sé l'inizio e la fine, e le uscite video ciò che dicono i loro registri: il
        // testo dell'avvio, il loro stato, i loro comandi. Ciò che le tabelle non mostrano non si usa.
        let mut used: Vec<_> = [(0, 256 << 10), (self.size.saturating_sub(MB).min(seen(self.gen)), u64::MAX), screen].into();
        if self.io.r32(if self.gen >= Ampere { 0x82_0c04 } else { 0x2_1c04 }) & 1 == 0 {
            let r = |at| self.io.r32(at) as u64;
            let mut told: Vec<(u64, u64, u64)> = if self.gen >= Turing {
                // I comandi: uno per il nucleo delle uscite, e due per ogni finestra che mescolano.
                let asks = (0..9).chain(33..41).map(|i| (r(0x61_0b24 + 16 * i), 1, PAGE));
                [(r(0x62_5f04), 9, MB), (r(0x61_0014) << 8 | r(0x61_0010) & 0xf, 9, 64 << 10)].into_iter().chain(asks).collect()
            } else {
                [(r(0x61_9f04), 9, MB), (r(0x61_0010), 9, 64 << 10), (r(if self.gen == Maxwell { 0x61_0494 } else { 0x61_1494 }), 1, PAGE)].into()
            };
            told.retain(|(v, on, _)| v & (on | 3) == *on);
            used.extend(told.into_iter().map(|(v, _, len)| ((v & !0xf) << 8, ((v & !0xf) << 8) + len)));
        }
        used.sort_unstable();
        let (mut at, mut best) = (0, (0, 0));
        for (from, to) in used {
            if from.saturating_sub(at) > best.1 - best.0 {
                best = (at, from);
            }
            at = at.max(to);
        }
        let (from, to) = (best.0.next_multiple_of(BIG), best.1 / BIG * BIG);
        let window = self.io.r32(self.glass().0);
        if to < from + 2 * BLOCK || window >> 31 != 0 {
            self.io.note(format_args!("memoria in un posto inatteso ({} MB, liberi da {} a {}, finestra {window:#x})", self.size / MB, from / MB, to / MB));
            return Err(Error::Unsupported);
        }
        Ok((from, to))
    }

    /// Prepara la scheda: niente interruzioni, tutto acceso, le tabelle nel formato di `pages`. `blank` è una
    /// pagina di RAM a perdere, `spare` due della sua memoria.
    pub fn open(&mut self, blank: u64, spare: u64) {
        // Le Ampere hanno le interruzioni solo più sotto, e i motori accesi in due posti.
        for at in [0x180, 0x184].into_iter().filter(|_| self.gen < Ampere).chain([0x200]) {
            self.io.w32(at, !0);
        }
        self.motors(!0, true);
        for (at, page) in [(0x10_0c10, blank), (0x10_0cc8, spare), (0x10_0ccc, spare + PAGE)] {
            self.io.w32(at, (page >> 8) as u32);
        }
        self.set(0x10_0cc4, 3 << 17, 0);
        if self.gen >= Turing {
            // Le interruzioni passano anche da un'altra parte, e quei registri hanno una copia.
            self.io.w32(0xb8_1610, 0xf);
            for at in [0xc80, 0xcc4, 0xcc8, 0xccc] {
                let v = self.io.r32(0x10_0000 + at);
                self.io.w32(0x1f_a000 + at, v);
            }
            return;
        }
        if self.gen == Pascal {
            self.set(0x10_0c14, 1 << 18, 0);
        }
        self.set(0x10_0c80, 0, 3 << 11);
    }

    /// I registri della finestra della CPU: chi ne dà le tabelle, e se è fatto.
    fn glass(&self) -> (u32, u32) {
        if self.gen >= Turing { (0xb8_0f40, 0xb8_0f50) } else { (0x1704, 0x1710) }
    }

    /// La finestra della CPU passa dalle tabelle di `who`; la pagina `door` è quella che si vede da lì.
    pub fn window(&mut self, who: u64, door: u64) -> Result<(), Error> {
        let (at, state) = self.glass();
        self.io.w32(at, 1 << 31 | (who >> 12) as u32);
        let bound = self.until(WAIT, |h| h.io.r32(state) & 3 == 0);
        self.io.poke(0, !0);
        self.land();
        self.put(door, 0);
        if !(bound && self.land() && self.io.peek(0) == 0) {
            self.io.note(format_args!("la finestra sulla memoria non risponde ({:#x})", self.io.r32(state)));
            return Err(Error::Lost);
        }
        Ok(())
    }

    /// Ferma la coda e il motore, qualunque cosa facciano, e li lascia spenti. `busy`: il motore lavora, e
    /// gli si dà il tempo di finire ciò che ha chiesto alla memoria.
    pub fn cut(&mut self, busy: bool) {
        let (list, new) = (self.main.list, self.gen >= Ampere);
        if new {
            // Qui la fila non si spegne col motore: chi legge i comandi lascia la coda, che poi torna nuova. Se
            // un lancio è fermo la lascia solo dopo, a motore spento.
            self.set(list + 0x94, 0, 1);
            self.io.w32(list + 0x98, 0);
            self.io.w32(self.chan, 3);
            self.left(100_000);
        } else {
            self.set(0x2630, 0, 1 << list);
            self.set(self.chan, 0, 1 << 11);
        }
        if busy {
            self.set(0x40_0500, 1, 0);
            for (at, v) in [(0x40_9804, !0), (0x40_9800, 0), (0x40_9500, !0), (0x40_9504, 4)] {
                self.io.w32(at, v);
            }
            self.until(100_000, |h| h.io.r32(0x40_9804) != !0);
        }
        self.power(false);
        if new {
            self.left(WAIT);
            self.io.w32(self.chan, !0);
            // La fila resta vuota, e libera di andare.
            self.io.w32(list + 0x88, 0);
            self.set(list + 0x94, 1, 0);
            self.until(WAIT, |h| h.io.r32(list + 0x8c) >> 15 & 1 == 0);
        }
    }

    /// Aspetta che chi legge i comandi di un'Ampere abbia lasciato la coda.
    fn left(&mut self, us: u64) {
        self.until(us, |h| h.io.r32(h.main.list + 0x98) & 3 << 20 == 0 && h.io.r32(h.reader + 0x15c) & 7 << 13 == 0);
    }

    /// La coda e il motore di calcolo, accesi o spenti.
    pub fn power(&mut self, on: bool) {
        let new = self.gen >= Ampere;
        self.motors(self.main.bit | if new { 0 } else { FIFO }, on);
        if new && !on {
            // I gruppi di unità ripartono a parte, mentre il motore è spento.
            self.io.w32(0x41_a610, 0);
            self.pause(1000);
            self.io.w32(0x41_a610, 1);
        }
        self.pause(20);
    }

    /// Prepara la fila delle code. La CPU dice fin dove ha scritto a `door`, nella sua finestra.
    pub fn queues(&mut self, door: u64) {
        if self.gen >= Ampere {
            // Senza interruzioni, e col campanello che suona.
            let list = self.main.list;
            for at in [0x100, 0x140, 0x148] {
                self.io.w32(list + at, !0);
            }
            self.set(list + 0x300, 0, 1 << 31);
            for q in [0x10, 0x14].map(|at| self.io.r32(list + at)).into_iter().filter(|q| q >> 31 != 0) {
                for at in [0x108, 0x148, 0x170, 0x180] {
                    self.io.w32((q & 0x3ff_fc00) + at, !0);
                }
            }
            return;
        }
        let n = (self.io.r32(0x2004) & 0xff).min(16);
        if self.gen >= Turing {
            self.set(0xb6_5000, 0, 1 << 31); // il campanello di `ring`
        } else {
            self.io.w32(0x204, (1 << n) - 1);
            self.set(0x2a04, 0, 0xbfff_ffff);
        }
        for q in (0..n).map(|q| 0x4_0000 + 0x2000 * q) {
            self.set(q + 0x13c, 1 << 28 | 1 << 8, 0);
            for (at, v) in [(0x108, !0), (0x10c, !0 - 0x100), (0x148, !0), (0x14c, !0), (0x12c, 1_000_000)] {
                self.io.w32(q + at, v);
            }
        }
        if self.gen < Turing {
            self.io.w32(0x2254, 1 << 28 | (door >> 12) as u32);
        }
        for (at, v) in [(0x2100, !0), (0x2140, !0 >> 1)] {
            self.io.w32(at, v);
        }
    }

    /// Mette in moto il motore di calcolo e prepara lo stato da cui parte un programma, nel blocco a `at`.
    /// `ram`: vedi `helpers`.
    pub fn engine(&mut self, desk: &mut Desk, files: &Files, ram: &mut [u8], topo: &Topo, at: u64) -> Result<(), Error> {
        self.start(desk, files, ram, topo, at).map_err(|e| {
            self.io.note(format_args!("il motore di calcolo non parte: {e}"));
            self.tell(at);
            Error::Lost
        })
    }

    fn start(&mut self, desk: &mut Desk, files: &Files, ram: &mut [u8], topo: &Topo, at: u64) -> Result<(), &'static str> {
        let [fixed, state, bundle, method, veid, wide] = files.lists;
        init::gr(self, topo, pairs(fixed))?;
        self.helpers(desk, files, ram)?;
        let size = init::ctxctl(self)?.image as u64;
        let (image, own) = (at + IMAGE + AHEAD, OWN + at);
        let pools = Bufs {
            pagepool: own + POOLS,
            bundle: own + POOLS + PAGEPOOL_SIZE as u64,
            attrib: own + POOLS + (PAGEPOOL_SIZE + BUNDLE_SIZE).next_multiple_of(PAGE as u32) as u64,
            extra: own + STACKS,
        };
        if AHEAD + size > POOLS - IMAGE || pools.attrib + attrib_cb_size(topo) as u64 > own + CODE {
            return Err("vuole più memoria del previsto");
        }
        // Acceso per forza, mentre chi dà gli stati riparte; poi di nuovo quando serve.
        self.awake(0x12);
        if self.gen >= Ampere {
            for (sys, gpc) in [(0x10, 0x20), (0x110, 0xa20)] {
                self.io.w32(0x40_9614, sys);
                self.io.w32(0x41_a614, gpc);
                self.pause(10);
            }
            self.io.r32(0x41_a614);
        } else {
            self.io.w32(0x40_9614, 0x70);
            self.pause(10);
            self.set(0x40_9614, 0, 0x700);
            self.pause(10);
        }
        self.io.r32(0x40_9614);
        self.awake(0x10);
        self.io.w32(0x40_802c, 1);
        self.clear(image - AHEAD, AHEAD + size);
        self.put64(at + CHANNEL + 0x210, OWN + image | 4);
        self.land();
        let who = 1 << 31 | ((at + CHANNEL) >> 12) as u32;
        ctx::bind(self, who)?;
        self.put(image - AHEAD + 0x1c, 1);
        self.land();
        let state = state.chunks_exact(12).map(|c| (word(c, 0), word(c, 2)));
        let wide = wide.chunks_exact(12).map(|c| (word(c, 0), (word(c, 1) as u64) << 32 | word(c, 2) as u64));
        ctx::main(self, topo, &pools, state, pairs(bundle), pairs(veid), wide, pairs(method))?;
        ctx::save(self, who)?;
        // Lo stato salvato è anche quello della coda: gli stessi buffer, nessun registro da ritoccare.
        for (i, v) in [(0x10, 0), (0x14, 0), (0x18, 0), (0x1c, 1), (0x20, 0), (0x28, 0), (0x2c, 0), (0xf4, 0), (0xf8, 0)] {
            self.put(image + i, v);
        }
        Ok(())
    }

    fn awake(&mut self, how: u32) {
        self.io.w32(0x40_4170, how);
        self.until(WAIT, |h| h.io.r32(0x40_4170) & 0x10 == 0);
    }

    /// Attacca la coda, che legge gli invii da `ring`.
    pub fn attach(&mut self, at: u64, ring: u64) -> Result<(), Error> {
        let (who, door, list) = (at + CHANNEL, at + DOOR, at + LIST);
        let head = [
            (0x10, 0xface),
            (0x48, ring as u32),
            (0x4c, (ring >> 32) as u32 | TURN.ilog2() << 16),
            (0x84, 0x2040_0000),
            (0x94, 0x3000_0001),
        ];
        // Dalle Turing: c'è lo stato del motore; fin dove è arrivata, la coda lo scrive da sé. Le Ampere sanno
        // da chi li mette in fila dove guardare, e vogliono chi avvisare quando finiscono.
        let user = [(0x08, door as u32), (0x0c, (door >> 32) as u32), (0xf8, 0x1000_3080)];
        let new = [(0x30, 0x7fff_f902), (0xac, 1 << 16), (0xf4, 1 << 12)];
        let own: Vec<(u64, u32)> = match self.gen {
            Ampere => new.into_iter().chain([(0xf8, 1 << 31 | self.io.r32(0x40_0160) & 0xfff)]).collect(),
            Turing => user.into_iter().chain(new).collect(),
            _ => user.into_iter().chain([(0x30, 0xffff_f902), (0x9c, 0x100), (0xac, 0x1f), (0xb8, 0xf800_0000), (0xfc, 0x1000_0010)]).collect(),
        };
        // Fermandosi la coda può averci scritto a che punto era.
        self.clear(who, 0x200);
        head.into_iter().chain(own).for_each(|(i, v)| self.put(who + i, v));
        // Un gruppo di una coda sola.
        let group = if self.gen >= Turing { [1 << 32 | 128 << 24 | 3 << 16 | 1, 0, door, who] } else { [1 << 26 | 128 << 18 | 3 << 14 | 1 << 13, who >> 12 << 32, 0, 0] };
        (0..).step_by(8).zip(group).for_each(|(i, v)| self.put64(list + i, v));
        self.clear(door, PAGE);
        self.land();
        // La coda parte; poi la fila, a pezzi da 16 byte. Dove si legge se l'ha presa, e in quale bit.
        let n = self.main.list;
        if self.gen >= Ampere {
            self.io.w32(self.chan, 2);
            self.io.w32(n + 0x90, 0);
        } else {
            self.io.w32(0x80_0000, 1 << 31 | (who >> 12) as u32);
            self.set(self.chan, 0, 1 << 10);
        }
        let (state, bit) = if self.gen >= Turing {
            let to = if self.gen >= Ampere { n + 0x80 } else { 0x2b00 + 16 * n };
            for (i, v) in [(0, list as u32), (4, (list >> 32) as u32), (8, 2)] {
                self.io.w32(to + i, v);
            }
            (to + 12, 15)
        } else {
            self.io.w32(0x2270, (list >> 12) as u32);
            self.io.w32(0x2274, n << 20 | 2);
            (0x2284 + 8 * n, 20)
        };
        if !self.until(WAIT, |h| h.io.r32(state) >> bit & 1 == 0) {
            self.io.note(format_args!("la fila delle code non risponde"));
            self.tell(at);
            return Err(Error::Lost);
        }
        Ok(())
    }

    /// La fila degli invii arriva a `put`: lo scrive dove la coda guarda; dalle Turing guarda solo dopo che è
    /// suonato il campanello, col numero della sua fila di code.
    pub fn ring(&mut self, put: u32) {
        self.io.poke(PUT, put);
        if self.gen >= Turing {
            self.io.w32(0xbb_0090, self.bell);
        }
    }

    /// Scrive nel registro di avvio in che stato è rimasta.
    pub fn tell(&mut self, at: u64) {
        let (n, c, q) = (self.main.list, self.chan, self.reader);
        let list = if self.gen >= Ampere { [0x100, 0x174, 0x224, 0x200].map(|at| n + at) } else { [0x2100, 0x252c, 0x256c, 0x2640] };
        let fault = if self.gen >= Turing { [0xb8_3094, 0xb8_3088, 0xb8_3080, 0xb8_3084, 0xb8_3090] } else { [0x259c, 0x2800, 0x2804, 0x2808, 0x280c] };
        let main = [0x40_0700, 0x40_0100, 0x40_0108, 0x40_9c18];
        let mut regs = list.into_iter().chain([c, q + 0x108, q + 0x148]).chain(fault).chain(main).map(|at| self.io.r32(at));
        for w in WATCH.chunks(4) {
            let [x, y, z, t] = core::array::from_fn(|_| regs.next().unwrap_or(0));
            self.io.note(format_args!("{} {x:#x}, {} {y:#x}, {} {z:#x}, {} {t:#x}", w[0], w[1], w[2], w[3]));
        }
        let (read, wrote) = (self.get(at + DOOR + 0x88), self.get(at + DOOR + 0x8c));
        self.io.note(format_args!("invii presi {read}, scritti {wrote}"));
    }
}
