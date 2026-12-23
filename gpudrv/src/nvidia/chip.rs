//! Come si accendono e si spengono la memoria, la fila delle code e il motore di calcolo di una scheda
//! Pascal o Maxwell. Registri, valori e ordine da nouveau (Linux, `drivers/gpu/drm/nouveau/nvkm`: `subdev/{mc,fb,bar,
//! mmu,top}`, `engine/{fifo,gr}`; Copyright 2012-2022 Red Hat Inc., licenza MIT), confrontati coi manuali di
//! NVIDIA (`open-gpu-doc`) e col suo driver per le schede Tegra (`linux-nvgpu`), tutti e due MIT.
//!
//! La frequenza resta quella dell'avvio: la cambia solo un programma firmato che NVIDIA non ha mai
//! pubblicato.

use alloc::vec::Vec;

use haiku_gpu::hal::Error;
use haiku_gpu::host::Host;
use haiku_nvgr::ctx::{self, attrib_cb_size, Bufs, BUNDLE_SIZE, PAGEPOOL_SIZE};
use haiku_nvgr::init::{self, Bar};
use haiku_nvgr::topo::Topo;

use super::falcon::{Desk, Files};
use super::pages::{seen, BIG, BLOCK, CHANNEL, CODE, DOOR, IMAGE, LIST, MB, OWN, POOLS};
use super::Regs;
use crate::board::PAGE;

/// Quanto si aspetta una risposta.
pub const WAIT: u64 = 2_000_000;
/// Chi accende i motori, un bit l'uno.
pub const POWER: u32 = 0x200;
const FIFO: u32 = 1 << 8;
/// Byte che il motore tiene per sé davanti allo stato di un programma.
const AHEAD: u64 = 0x8_0000;
/// Voci della fila degli invii.
pub const TURN: u64 = 512;

/// Registri da guardare quando la scheda si ferma.
const WATCH: [(&str, u32); 16] = [
    ("PFIFO", 0x2100),
    ("BIND", 0x252c),
    ("CHSW", 0x256c),
    ("ENGINE", 0x2640),
    ("CHANNEL", 0x80_0004),
    ("PBDMA", 0x4_0108),
    ("HCE", 0x4_0148),
    ("FAULT", 0x259c),
    ("INST", 0x2800),
    ("LO", 0x2804),
    ("HI", 0x2808),
    ("TYPE", 0x280c),
    ("GR", 0x40_0700),
    ("INTR", 0x40_0100),
    ("TRAP", 0x40_0108),
    ("FECS", 0x40_9c18),
];

/// Un motore: i suoi registri, il bit che lo accende, la fila di code che lo serve.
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
    /// È un Maxwell.
    pub old: bool,
    /// Byte di memoria.
    pub size: u64,
    /// Il motore di calcolo.
    pub main: Unit,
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
        self.until(WAIT, init::idle)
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
        let mut ok = self.land() && self.until(WAIT, |h| h.io.r32(0x10_0c80) & 0xff << 16 != 0);
        let v = top >> 12 << 4;
        self.io.w32(0x10_0cb8, v as u32);
        if !self.old {
            self.io.w32(0x10_0cec, (v >> 32) as u32);
        }
        self.io.w32(0x10_0cbc, 1 << 31 | 1);
        ok &= self.until(WAIT, |h| h.io.r32(0x10_0c80) & 1 << 15 != 0);
        if !ok {
            self.io.note(format_args!("le tabelle delle pagine non rispondono"));
            return Err(Error::Lost);
        }
        Ok(())
    }

    /// Un motore, dalla tabella che la scheda porta scritta.
    pub fn find(&self, kind: u32) -> Option<Unit> {
        let (mut u, mut who) = (Unit::default(), !0);
        for v in (0..64).map(|i| self.io.r32(0x2_2700 + 4 * i)) {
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
            if v >> 31 == 0 {
                if who == kind && u.n == 0 {
                    return Some(u);
                }
                (u, who) = (Unit::default(), !0);
            }
        }
        None
    }

    /// Byte di memoria.
    fn sum(&self) -> u64 {
        let r = |at| self.io.r32(at);
        if !self.old {
            let v = r(0x10_0ce0);
            let size = (v as u64 >> 4 & 0x3f) << (20 + (v & 0xf));
            return if v >> 30 & 1 != 0 { size / 16 * 15 } else { size };
        }
        // Un Maxwell lo dice a pezzi, con le cache che li servono. Conta ciò che ogni cache serve alla pari:
        // il resto (mezzo GB nella GTX 970) sta altrove, è lento, e non si usa.
        let (caches, chips, off) = (r(0x2_2450).min(8), r(0x2_2458).min(2), r(0x2_1c14));
        let (mut each, mut n) = (u32::MAX, 0);
        for f in (0..r(0x2_2438).min(16)).filter(|f| r(0x2_1d38) >> f & 1 == 0) {
            let live = (!r(0x2_1d70 + 4 * f) & ((1 << caches) - 1)).count_ones();
            let mb: u32 = (f * chips..(f + 1) * chips).filter(|c| off >> c & 1 == 0).map(|c| r(0x11_020c + 0x1000 * c)).filter(|mb| mb >> 16 == 0).sum();
            if mb > 0 && live > 0 {
                (each, n) = (each.min(mb / live), n + live);
            }
        }
        each as u64 * n as u64 * MB
    }

    /// Guarda la scheda senza cambiarla: quanta memoria ha, e il pezzo libero più grande. `screen` è ciò
    /// che si vede sullo schermo.
    pub fn look(&mut self, screen: (u64, u64)) -> Result<(u64, u64), Error> {
        self.size = self.sum();
        // Il firmware tiene per sé l'inizio e la fine, e le uscite video ciò che dicono i loro registri: il
        // testo dell'avvio, il loro stato, i loro comandi. Ciò che le tabelle non mostrano non si usa.
        let mut used: Vec<_> = [(0, 256 << 10), (self.size.saturating_sub(MB).min(seen(self.old)), self.size), screen].into();
        if self.io.r32(0x2_1c04) & 1 == 0 {
            for (at, on, len) in [(0x61_9f04, 9, MB), (0x61_0010, 9, 64 << 10), (if self.old { 0x61_0494 } else { 0x61_1494 }, 1, PAGE)] {
                let v = self.io.r32(at);
                if v & (on | 3) == on {
                    let from = (v as u64 & !0xf) << 8;
                    used.push((from, from + len));
                }
            }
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
        let window = self.io.r32(0x1704);
        if to < from + 2 * BLOCK || window >> 31 != 0 {
            self.io.note(format_args!("memoria in un posto inatteso ({} MB, liberi da {} a {}, finestra {window:#x})", self.size / MB, from / MB, to / MB));
            return Err(Error::Unsupported);
        }
        Ok((from, to))
    }

    /// Prepara la scheda: niente interruzioni, tutto acceso, le tabelle nel formato di `pages`. `blank` è una
    /// pagina di RAM a perdere, `spare` due della sua memoria.
    pub fn open(&mut self, blank: u64, spare: u64) {
        for at in [0x180, 0x184, POWER] {
            self.io.w32(at, !0);
        }
        self.io.r32(POWER);
        for (at, page) in [(0x10_0c10, blank), (0x10_0cc8, spare), (0x10_0ccc, spare + PAGE)] {
            self.io.w32(at, (page >> 8) as u32);
        }
        self.set(0x10_0cc4, 3 << 17, 0);
        if !self.old {
            self.set(0x10_0c14, 1 << 18, 0);
        }
        self.set(0x10_0c80, 0, 3 << 11);
    }

    /// La finestra della CPU passa dalle tabelle di `who`; la pagina `door` è quella che si vede da lì.
    pub fn window(&mut self, who: u64, door: u64) -> Result<(), Error> {
        self.io.w32(0x1704, 1 << 31 | (who >> 12) as u32);
        let bound = self.until(WAIT, |h| h.io.r32(0x1710) & 3 == 0);
        self.io.poke(0, !0);
        self.land();
        self.put(door, 0);
        if !(bound && self.land() && self.io.peek(0) == 0) {
            self.io.note(format_args!("la finestra sulla memoria non risponde ({:#x})", self.io.r32(0x1710)));
            return Err(Error::Lost);
        }
        Ok(())
    }

    /// Ferma la coda e il motore, qualunque cosa facciano, e li lascia spenti. `busy`: il motore lavora, e
    /// gli si dà il tempo di finire ciò che ha chiesto alla memoria.
    pub fn cut(&mut self, busy: bool) {
        self.set(0x2630, 0, 1 << self.main.list);
        self.set(0x80_0004, 0, 1 << 11);
        if busy {
            self.set(0x40_0500, 1, 0);
            for (at, v) in [(0x40_9804, !0), (0x40_9800, 0), (0x40_9500, !0), (0x40_9504, 4)] {
                self.io.w32(at, v);
            }
            self.until(100_000, |h| h.io.r32(0x40_9804) != !0);
        }
        self.power(false);
    }

    /// La coda e il motore di calcolo, accesi o spenti.
    pub fn power(&mut self, on: bool) {
        let bits = FIFO | self.main.bit;
        self.set(POWER, bits, if on { bits } else { 0 });
        self.io.r32(POWER);
        self.pause(20);
    }

    /// Prepara la fila delle code. La CPU dice fin dove ha scritto a `door`, nella sua finestra.
    pub fn queues(&mut self, door: u64) {
        let n = (self.io.r32(0x2004) & 0xff).min(16);
        self.io.w32(0x204, (1 << n) - 1);
        self.set(0x2a04, 0, 0xbfff_ffff);
        for q in (0..n).map(|q| 0x4_0000 + 0x2000 * q) {
            self.set(q + 0x13c, 1 << 28 | 1 << 8, 0);
            for (at, v) in [(0x108, !0), (0x10c, !0 - 0x100), (0x148, !0), (0x14c, !0), (0x12c, 1_000_000)] {
                self.io.w32(q + at, v);
            }
        }
        for (at, v) in [(0x2254, 1 << 28 | (door >> 12) as u32), (0x2100, !0), (0x2140, !0 >> 1)] {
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
        let [fixed, state, bundle, method] = files.lists;
        init::gr(self, topo, pairs(fixed))?;
        self.helpers(desk, files, ram)?;
        let size = init::ctxctl(self)?.image as u64;
        let (image, own) = (at + IMAGE + AHEAD, OWN + at);
        let pools = Bufs {
            pagepool: own + POOLS,
            bundle: own + POOLS + PAGEPOOL_SIZE as u64,
            attrib: own + POOLS + (PAGEPOOL_SIZE + BUNDLE_SIZE).next_multiple_of(PAGE as u32) as u64,
        };
        if AHEAD + size > POOLS - IMAGE || pools.attrib + attrib_cb_size(topo) as u64 > own + CODE {
            return Err("vuole più memoria del previsto");
        }
        // Acceso per forza, mentre chi dà gli stati riparte; poi di nuovo quando serve.
        self.awake(0x12);
        self.io.w32(0x40_9614, 0x70);
        self.pause(10);
        self.set(0x40_9614, 0, 0x700);
        self.pause(10);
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
        ctx::main(self, topo, &pools, state, pairs(bundle), pairs(method))?;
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
            (0x08, door as u32),
            (0x0c, (door >> 32) as u32),
            (0x10, 0xface),
            (0x30, 0xffff_f902),
            (0x48, ring as u32),
            (0x4c, (ring >> 32) as u32 | TURN.ilog2() << 16),
            (0x84, 0x2040_0000),
            (0x94, 0x3000_0001),
            (0x9c, 0x100),
            (0xac, 0x1f),
            (0xb8, 0xf800_0000),
            (0xf8, 0x1000_3080),
            (0xfc, 0x1000_0010),
        ];
        // Fermandosi la coda può averci scritto a che punto era.
        self.clear(who, 0x200);
        head.into_iter().for_each(|(i, v)| self.put(who + i, v));
        // Un gruppo di una coda sola.
        self.put64(list, 1 << 26 | 128 << 18 | 3 << 14 | 1 << 13);
        self.put64(list + 8, who >> 12 << 32);
        self.clear(door, PAGE);
        self.land();
        self.io.w32(0x80_0000, 1 << 31 | (who >> 12) as u32);
        self.set(0x80_0004, 0, 1 << 10);
        let n = self.main.list;
        self.io.w32(0x2270, (list >> 12) as u32);
        self.io.w32(0x2274, n << 20 | 2);
        if !self.until(WAIT, |h| h.io.r32(0x2284 + 8 * n) >> 20 & 1 == 0) {
            self.io.note(format_args!("la fila delle code non risponde"));
            self.tell(at);
            return Err(Error::Lost);
        }
        Ok(())
    }

    /// Scrive nel registro di avvio in che stato è rimasta.
    pub fn tell(&mut self, at: u64) {
        for w in WATCH.chunks(4) {
            let v = |i: usize| (w[i].0, self.io.r32(w[i].1));
            let ((a, x), (b, y), (c, z), (d, t)) = (v(0), v(1), v(2), v(3));
            self.io.note(format_args!("{a} {x:#x}, {b} {y:#x}, {c} {z:#x}, {d} {t:#x}"));
        }
        let (read, wrote) = (self.get(at + DOOR + 0x88), self.get(at + DOOR + 0x8c));
        self.io.note(format_args!("invii presi {read}, scritti {wrote}"));
    }
}
