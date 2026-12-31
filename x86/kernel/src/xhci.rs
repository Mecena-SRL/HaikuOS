//! Controller USB xHCI: anelli, eventi, comandi, indirizzo e richieste di controllo di un
//! dispositivo. Polling senza interrupt. I controller li tiene tutti `usbhid.rs`; chi muove dati per conto
//! suo (audio, rete, Wi-Fi, Bluetooth) ha il proprio anello di eventi (`Hc::lane`). È anche del kernel ARM64
//! (`arm64/src/usbin.rs`).
use core::cell::UnsafeCell;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU64, Ordering};

use alloc::collections::VecDeque;
use alloc::sync::Arc;

use haiku_usb::hub::Path;

use crate::blkdev::{wait_until, window, Dma, Mem};
use crate::pci;

// Memoria del controller (32 KB).
const DCBAA: usize = 0x0000;
const ERST: usize = 0x0800;
const CMD_RING: usize = 0x1000;
const EVT_RING: usize = 0x2000;
const IN_CTX: usize = 0x3000;
const CTRL_BUF: usize = 0x4000;
// Memoria di un dispositivo (16 KB): contesto d'uscita, buffer, EP0 e due anelli di endpoint.
pub const DEV_BUF: usize = 0x0800;
const EP0_RING: usize = 0x1000;
pub const EP_RING: [usize; 2] = [0x2000, 0x3000];

/// 255 TRB utili per anello (l'ultimo è il collegamento).
pub const RING: usize = 256;

pub const TRB_NORMAL: u32 = 1;
/// Trasferimento isocrono (webcam, `uvc.rs`): con `SIA` parte al primo intervallo libero.
pub const TRB_ISOCH: u32 = 5;
pub const SIA: u32 = 1 << 31;
const TRB_SETUP: u32 = 2;
const TRB_DATA: u32 = 3;
const TRB_STATUS: u32 = 4;
const TRB_LINK: u32 = 6;
const TRB_ENABLE_SLOT: u32 = 9;
const TRB_DISABLE_SLOT: u32 = 10;
const TRB_ADDRESS: u32 = 11;
const TRB_CONFIGURE: u32 = 12;
const TRB_EVALUATE: u32 = 13;
const TRB_RESET_EP: u32 = 14;
const TRB_STOP_EP: u32 = 15;
const TRB_SET_DEQUEUE: u32 = 16;
pub const EVT_TRANSFER: u32 = 32;
const EVT_COMMAND: u32 = 33;
/// Una porta è cambiata: il suo numero è nei bit 24-31 di `param`.
pub const EVT_PORT: u32 = 34;

pub const IOC: u32 = 1 << 5;
const IDT: u32 = 1 << 6;
pub const ISP: u32 = 1 << 2;
/// Porte: bit che dicono cosa è cambiato, e bit che si azzerano scrivendo 1 (PED compreso): non
/// riscriverli per sbaglio.
const CHANGES: u32 = 0x00FE_0000;
const RW1C: u32 = CHANGES | 2;
/// Il TRB dopo fa parte dello stesso trasferimento.
pub const CHAIN: u32 = 1 << 4;

/// Il controller vede le scritture in RAM e i registri nell'ordine del programma.
fn barrier() {
    #[cfg(target_arch = "aarch64")]
    // SAFETY: solo una barriera. `fence` ordina fra i core; un dispositivo sta fuori da quel dominio.
    unsafe {
        core::arch::asm!("dmb osh", options(nostack, preserves_flags))
    };
    #[cfg(not(target_arch = "aarch64"))]
    core::sync::atomic::fence(Ordering::SeqCst);
}

/// Un anello di TRB scritto dal driver (comandi o trasferimenti), con il bit di ciclo.
pub struct Ring {
    base: usize,
    next: usize,
    cycle: u32,
}

impl Ring {
    pub fn new(base: usize) -> Ring {
        // Collegamento in fondo che torna all'inizio e inverte il ciclo.
        let link = base + (RING - 1) * 16;
        unsafe {
            write_volatile(link as *mut u64, base as u64);
            write_volatile((link + 8) as *mut u32, 0);
            write_volatile((link + 12) as *mut u32, TRB_LINK << 10 | 1 << 1);
        }
        Ring { base, next: 0, cycle: 1 }
    }

    /// Accoda un TRB; ritorna il suo indirizzo fisico.
    pub fn push(&mut self, param: u64, status: u32, control: u32) -> u64 {
        let at = self.base + self.next * 16;
        unsafe {
            write_volatile(at as *mut u64, param);
            write_volatile((at + 8) as *mut u32, status);
            barrier();
            write_volatile((at + 12) as *mut u32, control | self.cycle);
        }
        self.next += 1;
        if self.next == RING - 1 {
            let link = self.base + (RING - 1) * 16;
            unsafe {
                // Un trasferimento in più pezzi può passare di qui: il collegamento ne porta il segno.
                let c = read_volatile((link + 12) as *const u32);
                write_volatile((link + 12) as *mut u32, (c & !(1 | CHAIN)) | self.cycle | control & CHAIN);
            }
            self.next = 0;
            self.cycle ^= 1;
        }
        at as u64
    }

    pub fn base(&self) -> usize {
        self.base
    }

    /// Posto nell'anello di un TRB dato da `push`.
    pub fn index(&self, trb: u64) -> Option<usize> {
        (trb as usize).checked_sub(self.base).map(|o| o / 16).filter(|&i| i < RING - 1)
    }

    /// Prossimo TRB da scrivere con il bit di ciclo: il punto da cui riparte il controller dopo
    /// uno stallo (Set TR Dequeue Pointer).
    pub fn enqueue(&self) -> u64 {
        (self.base + self.next * 16) as u64 | self.cycle as u64
    }
}

#[derive(Clone, Copy)]
pub struct Event {
    pub param: u64,
    pub status: u32,
    pub control: u32,
}

impl Event {
    pub fn kind(&self) -> u32 {
        (self.control >> 10) & 0x3F
    }
    pub fn code(&self) -> u32 {
        self.status >> 24
    }
    pub fn slot(&self) -> u8 {
        (self.control >> 24) as u8
    }
    pub fn ep(&self) -> u32 {
        (self.control >> 16) & 0x1F
    }
}

/// Un anello di eventi col suo «interrupter». Il numero 0 è del ciclo principale; gli altri si danno a
/// chi legge i suoi eventi per conto proprio, anche da un interrupt (audio, `usbsnd.rs`).
pub struct Events {
    base: usize,
    len: usize,
    next: usize,
    cycle: u32,
    /// Registro ERDP.
    erdp: usize,
}

impl Events {
    /// `ir`: registri dell'interrupter; `erst` 16 byte; `base` `len` TRB azzerati.
    fn new(ir: usize, erst: usize, base: usize, len: usize) -> Events {
        // SAFETY: registri del controller e memoria data da chi chiama.
        unsafe {
            write_volatile(erst as *mut u64, base as u64);
            write_volatile((erst + 8) as *mut u32, len as u32);
            write_volatile((ir + 0x08) as *mut u32, 1);
            write_volatile((ir + 0x18) as *mut u32, base as u32);
            write_volatile((ir + 0x1C) as *mut u32, (base as u64 >> 32) as u32);
            write_volatile((ir + 0x10) as *mut u32, erst as u32);
            write_volatile((ir + 0x14) as *mut u32, (erst as u64 >> 32) as u32);
            write_volatile(ir as *mut u32, 0);
        }
        Events { base, len, next: 0, cycle: 1, erdp: ir + 0x18 }
    }

    /// Prossimo evento, se c'è.
    pub fn next(&mut self) -> Option<Event> {
        let at = self.base + self.next * 16;
        let control = unsafe { read_volatile((at + 12) as *const u32) };
        if control & 1 != self.cycle {
            return None;
        }
        barrier();
        let e = unsafe { Event { param: read_volatile(at as *const u64), status: read_volatile((at + 8) as *const u32), control } };
        self.next += 1;
        if self.next == self.len {
            self.next = 0;
            self.cycle ^= 1;
        }
        let erdp = (self.base + self.next * 16) as u64 | 1 << 3;
        unsafe {
            write_volatile(self.erdp as *mut u32, erdp as u32);
            write_volatile((self.erdp + 4) as *mut u32, (erdp >> 32) as u32);
        }
        Some(e)
    }
}

/// Un dispositivo con indirizzo: slot, memoria propria, EP0.
pub struct Dev {
    pub slot: u8,
    /// Posto: porta del controller da 1, o `slot << 8 | porta` dell'hub a cui è attaccato.
    pub port: usize,
    pub path: Path,
    /// È un hub: porte e tempo del traduttore, per il contesto di slot.
    pub hub: Option<(u8, u8)>,
    pub mem: Dma,
    ep0: UnsafeCell<Ring>,
    /// Le richieste sono ferme su una rifiutata: da dove si riparte (`revive`). Zero = non sono ferme.
    pub broken: AtomicU64,
}

// SAFETY: cambia solo l'anello delle richieste, e lo tocca uno alla volta (`request`).
unsafe impl Sync for Dev {}

impl Dev {
    pub fn at(&self, off: usize) -> usize {
        self.mem.phys as usize + off
    }

    /// High speed o più: gli intervalli si contano in micro-frame.
    pub fn high(&self) -> bool {
        self.path.speed >= haiku_usb::hub::HIGH
    }

    /// Accoda una richiesta di controllo con i dati a `buf`; gli eventi vanno all'interrupter `ir`.
    /// Ritorna il TRB che la chiude e il posto dopo. Il campanello (1) lo suona chi chiama. Una webcam la usano in
    /// due, la Fotocamera e il motore audio: la si chiama da un giro del motore, o coi giri fermi (`snd::hold`).
    pub fn request(&self, setup: [u8; 8], buf: u64, ir: u32) -> (u64, u64) {
        // SAFETY: uno alla volta, come sopra; il riferimento finisce qui.
        let ep0 = unsafe { &mut *self.ep0.get() };
        let len = u16::from_le_bytes([setup[6], setup[7]]) as u32;
        let input = setup[0] & 0x80 != 0;
        let trt = if len == 0 { 0 } else if input { 3 } else { 2 };
        ep0.push(u64::from_le_bytes(setup), 8 | ir << 22, TRB_SETUP << 10 | IDT | trt << 16);
        if len > 0 {
            ep0.push(buf, len | ir << 22, TRB_DATA << 10 | (input as u32) << 16 | ISP);
        }
        let dir = if len > 0 && input { 0 } else { 1 };
        (ep0.push(0, ir << 22, TRB_STATUS << 10 | dir << 16 | IOC), ep0.enqueue())
    }
}

/// Basi dei controller già presi (0 = libero).
static CLAIMED: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

pub struct Hc {
    base: u64,
    op: usize,
    rt: usize,
    db: usize,
    mem: Dma,
    _scratch: Option<(Dma, Dma)>,
    ctx: usize,
    events: Events,
    /// Eventi arrivati mentre `wait` ne aspettava un altro: sono di chi legge dopo.
    late: VecDeque<Event>,
    /// Interrupter dati (un bit l'uno) e quanti ce ne sono.
    lanes: (u32, u32),
    cmd: Ring,
    /// Posti di una tabella di flussi, al massimo (0: il controller non ne ha).
    pub streams: usize,
    pub ports: usize,
    /// Memoria DMA per il controller e per i suoi dispositivi.
    pub pool: Mem,
}

impl Hc {
    fn at(&self, off: usize) -> usize {
        self.mem.phys as usize + off
    }
    fn opr(&self, o: usize) -> u32 {
        unsafe { read_volatile((self.op + o) as *const u32) }
    }
    fn opw(&self, o: usize, v: u32) {
        unsafe { write_volatile((self.op + o) as *mut u32, v) }
    }
    fn opw64(&self, o: usize, v: u64) {
        self.opw(o, v as u32);
        self.opw(o + 4, (v >> 32) as u32);
    }
    pub fn ring_db(&self, slot: u8, target: u32) {
        barrier();
        unsafe { write_volatile((self.db + 4 * slot as usize) as *mut u32, target) }
    }

    /// Controller xHCI liberi, in ordine PCI: `f` ne riceve la base MMIO.
    pub fn each(mut f: impl FnMut(u64) -> bool) {
        let mut list = [None; 8];
        let mut n = 0;
        pci::scan(|d| {
            if d.class == 0x0C && d.sub == 0x03 && d.prog_if == 0x30 && n < list.len() {
                list[n] = Some(d);
                n += 1;
            }
        });
        for d in list.into_iter().flatten() {
            let lo = pci::read(d.bus, d.dev, d.func, 0x10);
            if lo & 1 != 0 {
                continue;
            }
            let hi = if lo & 0x6 == 0x4 { pci::read(d.bus, d.dev, d.func, 0x14) } else { 0 };
            let Some(base) = window((hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64, 0x1_0000).map(|b| b as u64) else { continue };
            if CLAIMED.iter().any(|c| c.load(Ordering::Relaxed) == base) {
                continue;
            }
            // Memoria e bus master.
            pci::write(d.bus, d.dev, d.func, 0x04, pci::read(d.bus, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
            intel_ports(d);
            if f(base) {
                return;
            }
        }
    }

    /// Prende il controller a `base`: lo toglie al firmware, lo reimposta e lo avvia.
    pub fn init(base: u64) -> Option<Hc> {
        Hc::init_in(base, 0, Mem::System)
    }

    /// Controller collegato da fuori, registri lunghi `len`: memoria DMA solo da `pool`, e gli
    /// scostamenti che dichiara devono stare nei suoi registri.
    pub fn hot(base: u64, len: u64, pool: Mem) -> Option<Hc> {
        Hc::init_in(base, len as usize, pool)
    }

    fn init_in(base: u64, len: usize, pool: Mem) -> Option<Hc> {
        let b = base as usize;
        let cap = |o: usize| unsafe { read_volatile((b + o) as *const u32) };
        let (caplen, hcs1, hcs2, hcc1) = (cap(0) & 0xFF, cap(0x04), cap(0x08), cap(0x10));
        if pool.external() {
            let (db, rt) = ((cap(0x14) & !3) as usize, (cap(0x18) & !0x1F) as usize);
            let ports = caplen as usize + 0x400 + 0x10 * (hcs1 >> 24) as usize;
            // Campanelli: 256 da 4 byte. Interrupter: 32 da 32 byte dopo i primi 0x20.
            if hcs1 == u32::MAX || db.max(ports) + 0x400 > len || rt + 0x420 > len {
                return None;
            }
        }
        legacy_handoff(b, hcc1, if pool.external() { len } else { usize::MAX });
        let mem = pool.alloc(3)?;
        let (rt, m) = (b + (cap(0x18) & !0x1F) as usize, mem.phys as usize);
        let mut u = Hc {
            base,
            op: b + caplen as usize,
            rt,
            db: b + (cap(0x14) & !0x3) as usize,
            ctx: if hcc1 & 1 << 2 != 0 { 64 } else { 32 },
            cmd: Ring::new(mem.phys as usize + CMD_RING),
            mem,
            _scratch: None,
            events: Events { base: m + EVT_RING, len: RING, next: 0, cycle: 1, erdp: rt + 0x38 },
            late: VecDeque::new(),
            lanes: (1, (hcs1 >> 8 & 0x7FF).min(32)),
            streams: if hcc1 >> 12 & 0xF == 0 { 0 } else { 2 << (hcc1 >> 12 & 0xF) },
            ports: (hcs1 >> 24) as usize,
            pool,
        };
        // Ferma e reimposta il controller.
        u.opw(0, u.opr(0) & !1);
        if !wait_until(100_000, || u.opr(4) & 1 != 0) {
            return None;
        }
        u.opw(0, 1 << 1);
        if !wait_until(500_000, || u.opr(0) & 1 << 1 == 0 && u.opr(4) & 1 << 11 == 0) {
            return None;
        }
        u.opw(0x38, (hcs1 & 0xFF).min(64));
        // Pagine di appoggio chieste dal controller (scratchpad).
        let n_scratch = ((hcs2 >> 27) & 0x1F | ((hcs2 >> 21) & 0x1F) << 5) as usize;
        if n_scratch > 0 {
            if n_scratch > 64 {
                return None;
            }
            let arr = u.pool.alloc(0)?;
            let pages = u.pool.alloc(6)?;
            for i in 0..n_scratch {
                unsafe { write_volatile((arr.phys as usize + 8 * i) as *mut u64, pages.phys + 4096 * i as u64) };
            }
            unsafe { write_volatile(u.at(DCBAA) as *mut u64, arr.phys) };
            u._scratch = Some((arr, pages));
        }
        u.opw64(0x30, u.at(DCBAA) as u64);
        u.opw64(0x18, u.at(CMD_RING) as u64 | 1);
        // Anello degli eventi: un segmento.
        u.events = Events::new(u.rt + 0x20, u.at(ERST), u.at(EVT_RING), RING);
        u.opw(0, 1);
        if !wait_until(100_000, || u.opr(4) & 1 == 0) {
            return None;
        }
        let slot = CLAIMED.iter().find(|c| c.compare_exchange(0, base, Ordering::SeqCst, Ordering::SeqCst).is_ok());
        slot.map(|_| u)
    }

    /// Prossimo evento del ciclo principale, se c'è.
    pub fn event(&mut self) -> Option<Event> {
        self.late.pop_front().or_else(|| self.events.next())
    }

    /// Un anello di eventi tutto di chi chiama, col suo numero di interrupter. `mem`: una tabella di 64
    /// byte, poi i TRB; azzerata. `None`: il controller non ne ha altri.
    pub fn lane(&mut self, mem: &Dma) -> Option<(u32, Events)> {
        let n = self.lanes.0.trailing_ones();
        if n >= self.lanes.1 {
            return None;
        }
        self.lanes.0 |= 1 << n;
        let at = mem.phys as usize;
        Some((n, Events::new(self.rt + 0x20 + 32 * n as usize, at, at + 64, (mem.len() - 64) / 16)))
    }

    /// Il dispositivo che usava l'interrupter `n` non c'è più.
    pub fn end_lane(&mut self, n: u32) {
        self.lanes.0 &= !(1 << n);
    }

    /// Registro del campanello di uno slot, per chi lo suona da un interrupt.
    pub fn doorbell(&self, slot: u8) -> usize {
        self.db + 4 * slot as usize
    }

    /// Il dispositivo non è più sulla sua porta del controller. Dietro un hub lo dicono i suoi trasferimenti,
    /// che falliscono da soli.
    pub fn gone(&self, d: &Dev) -> bool {
        self.opr(0x400 + 0x10 * (d.path.root as usize - 1)) & 1 == 0
    }

    /// Aspetta un evento che soddisfa `ok`; quelli di altri endpoint restano per chi legge dopo.
    pub fn wait(&mut self, us: u64, ok: impl Fn(&Event) -> bool) -> Option<Event> {
        let end = crate::timer::now_us() + us;
        loop {
            match self.events.next() {
                Some(e) if ok(&e) => return Some(e),
                Some(e) => {
                    if e.kind() != EVT_COMMAND && e.ep() != 1 && self.late.len() < 64 {
                        self.late.push_back(e);
                    }
                    // Un controller che non smette di mandare eventi non ci tiene qui.
                    if crate::timer::now_us() > end {
                        return None;
                    }
                }
                // Staccato: non risponderà più.
                None if self.pool.external() && self.opr(4) == u32::MAX => return None,
                None if crate::timer::now_us() > end => return None,
                None => core::hint::spin_loop(),
            }
        }
    }

    fn command(&mut self, param: u64, control: u32) -> Option<Event> {
        self.command_on(param, 0, control)
    }

    /// `status`: il flusso, per Set TR Dequeue Pointer (bit 16-31).
    fn command_on(&mut self, param: u64, status: u32, control: u32) -> Option<Event> {
        self.cmd.push(param, status, control);
        self.ring_db(0, 0);
        let e = self.wait(500_000, |e| e.kind() == EVT_COMMAND)?;
        (e.code() == 1).then_some(e)
    }

    /// Richiesta di controllo su EP0 di `d`. `len` byte di dati (IN se `rt & 0x80`) nel buffer di
    /// controllo (`ctrl_buf`). Byte trasferiti.
    pub fn control(&mut self, d: &Dev, rt: u8, req: u8, value: u16, index: u16, len: u16) -> Option<usize> {
        let ([v0, v1], [i0, i1], [l0, l1]) = (value.to_le_bytes(), index.to_le_bytes(), len.to_le_bytes());
        let (status, after) = crate::snd::hold(|| d.request([rt, req, v0, v1, i0, i1, l0, l1], self.at(CTRL_BUF) as u64, 0));
        self.ring_db(d.slot, 1);
        // Con ISP il dato corto genera un evento a parte: si aspetta quello dello stato.
        let slot = d.slot;
        let mut got = len as usize;
        let end = crate::timer::now_us() + 500_000;
        loop {
            let Some(e) = self.wait(5_000, |e| e.kind() == EVT_TRANSFER && e.slot() == slot && e.ep() == 1) else {
                // Forse è ferma dietro una del motore audio, rifiutata.
                if self.mend(d) || crate::timer::now_us() < end {
                    continue;
                }
                return None;
            };
            match e.code() {
                1 if e.param == status => return Some(got),
                1 => {}
                13 => got = (len as usize).saturating_sub((e.status & 0xFF_FFFF) as usize),
                _ => {
                    // Richiesta rifiutata: EP0 è fermo, e deve servire alla prossima.
                    self.revive(d, after);
                    return None;
                }
            }
        }
    }

    pub fn ctrl_buf(&self, n: usize) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.at(CTRL_BUF) as *const u8, n.min(4096)) }
    }

    /// Buffer di controllo da riempire prima di una richiesta OUT.
    pub fn ctrl_buf_mut(&mut self, n: usize) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.at(CTRL_BUF) as *mut u8, n.min(4096)) }
    }

    /// Scrive un contesto (8 dword) nel contesto di ingresso, all'indice `i` (0 = controllo).
    fn in_ctx(&self, i: usize, dw: [u32; 8]) {
        let at = self.at(IN_CTX) + i * self.ctx;
        for (k, v) in dw.iter().enumerate() {
            unsafe { write_volatile((at + 4 * k) as *mut u32, *v) };
        }
    }

    fn clear_in_ctx(&self) {
        unsafe { core::ptr::write_bytes(self.at(IN_CTX) as *mut u8, 0, 33 * self.ctx) };
    }

    /// La porta `p` (da 1): c'è qualcosa, e se da allora è stato staccato o collegato. Lo dice una volta.
    pub fn port(&mut self, p: usize) -> (bool, bool) {
        let at = 0x400 + 0x10 * (p - 1);
        let sc = self.opr(at);
        self.opw(at, sc & !RW1C | sc & CHANGES);
        (sc & 1 != 0, sc & 1 << 17 != 0)
    }

    /// Porta `p` (da 1): reset, slot, indirizzo, pacchetto massimo di EP0 dal dispositivo.
    pub fn address(&mut self, p: usize) -> Option<Dev> {
        let at = 0x400 + 0x10 * (p - 1);
        let sc = self.opr(at);
        if sc & 1 == 0 {
            return None;
        }
        // Sempre: un dispositivo che ha già un indirizzo (riavvio dopo un guasto) non risponde al nuovo.
        self.opw(at, (sc & !RW1C) | 1 << 21);
        self.opw(at, (sc & !RW1C) | 1 << 4);
        if !wait_until(500_000, || self.opr(at) & 1 << 21 != 0) {
            return None;
        }
        let sc = self.opr(at);
        self.opw(at, (sc & !RW1C) | CHANGES);
        if sc & 2 == 0 {
            return None;
        }
        self.open(Path::root(p as u8, (sc >> 10 & 0xF) as u8), p)
    }

    /// Slot, indirizzo e pacchetto di EP0 per il dispositivo appena resettato in fondo a `path`.
    pub fn open(&mut self, path: Path, port: usize) -> Option<Dev> {
        // Dopo il reset il dispositivo ha 10 ms per riprendersi.
        wait_until(10_000, || false);
        let speed = path.speed;
        let e = self.command(0, TRB_ENABLE_SLOT << 10)?;
        let mem = self.pool.alloc(2)?;
        let mut d = Dev { slot: e.slot(), port, path, hub: None, ep0: UnsafeCell::new(Ring::new(mem.phys as usize + EP0_RING)), broken: AtomicU64::new(0), mem };
        unsafe { write_volatile((self.at(DCBAA) + 8 * d.slot as usize) as *mut u64, d.mem.phys) };
        let mps0 = match speed {
            2 => 8,
            4.. => 512,
            _ => 64,
        };
        self.clear_in_ctx();
        self.in_ctx(0, [0, 0b11, 0, 0, 0, 0, 0, 0]);
        let [s0, s1, s2] = path.slot();
        self.in_ctx(1, [s0, s1, s2, 0, 0, 0, 0, 0]);
        let deq = d.at(EP0_RING) as u64 | 1;
        self.in_ctx(2, [0, 3 << 1 | 4 << 3 | mps0 << 16, deq as u32, (deq >> 32) as u32, 8, 0, 0, 0]);
        if self.command(self.at(IN_CTX) as u64, TRB_ADDRESS << 10 | (d.slot as u32) << 24).is_none() {
            self.disable(d);
            return None;
        }
        // Full speed: molte tastiere hanno EP0 da 8 byte, non 64. Si legge e si corregge.
        if speed == 1 {
            let real = match self.control(&mut d, 0x80, 6, 0x0100, 0, 8) {
                Some(8) => self.ctrl_buf(8)[7] as u32,
                _ => {
                    self.disable(d);
                    return None;
                }
            };
            if real != mps0 && matches!(real, 8 | 16 | 32) {
                self.clear_in_ctx();
                self.in_ctx(0, [0, 0b10, 0, 0, 0, 0, 0, 0]);
                self.in_ctx(2, [0, 3 << 1 | 4 << 3 | real << 16, deq as u32, (deq >> 32) as u32, 8, 0, 0, 0]);
                if self.command(self.at(IN_CTX) as u64, TRB_EVALUATE << 10 | (d.slot as u32) << 24).is_none() {
                    self.disable(d);
                    return None;
                }
            }
        }
        Some(d)
    }

    /// Endpoint `dci` fermo dopo uno stallo: Reset Endpoint, poi riparte da dove `ring` accoda.
    pub fn reset_endpoint(&mut self, d: &Dev, dci: u32, ring: &Ring) -> bool {
        let c = (d.slot as u32) << 24 | dci << 16;
        self.command(0, TRB_RESET_EP << 10 | c).is_some() && self.command(ring.enqueue(), TRB_SET_DEQUEUE << 10 | c).is_some()
    }

    /// Il flusso `stream` dell'endpoint `dci` ha un trasferimento che non finirà: si toglie, e riparte da
    /// dove `ring` accoda. Gli altri flussi riprendono al prossimo campanello.
    pub fn cancel(&mut self, d: &Dev, dci: u32, stream: u32, ring: &Ring) -> bool {
        let c = (d.slot as u32) << 24 | dci << 16;
        let _ = self.command(0, TRB_STOP_EP << 10 | c);
        // Bit 1: anello di un flusso primario.
        let at = ring.enqueue() | if stream != 0 { 1 << 1 } else { 0 };
        self.command_on(at, stream << 16, TRB_SET_DEQUEUE << 10 | c).is_some()
    }

    /// Rimette in moto EP0 dopo una richiesta rifiutata, da `after`: ciò che aspettava dietro riparte.
    fn revive(&mut self, d: &Dev, after: u64) {
        let c = (d.slot as u32) << 24 | 1 << 16;
        let _ = self.command(0, TRB_RESET_EP << 10 | c);
        let _ = self.command(after, TRB_SET_DEQUEUE << 10 | c);
        self.ring_db(d.slot, 1);
    }

    /// Lo stesso, se a farsi rifiutare è stato il motore audio.
    pub fn mend(&mut self, d: &Dev) -> bool {
        let after = d.broken.swap(0, Ordering::Relaxed);
        if after != 0 {
            self.revive(d, after);
        }
        after != 0
    }

    /// Libera lo slot del dispositivo (non lo si usa): il controller non scrive più nella sua memoria.
    pub fn disable(&mut self, d: Dev) {
        self.free_slot(d.slot);
    }

    /// Uno in meno a usare `d`, coi suoi endpoint `eps`: l'ultimo libera lo slot.
    pub fn leave(&mut self, d: &Arc<Dev>, eps: &[u8]) {
        if Arc::strong_count(d) == 1 {
            self.free_slot(d.slot);
        } else if !eps.is_empty() {
            self.endpoints(d, &[], eps);
        }
    }

    pub fn free_slot(&mut self, slot: u8) {
        let _ = self.command(0, TRB_DISABLE_SLOT << 10 | (slot as u32) << 24);
        unsafe { write_volatile((self.at(DCBAA) + 8 * slot as usize) as *mut u64, 0) };
    }

    /// Configurazione `n` intera (descrittori). `None` se non arriva.
    pub fn config_desc(&mut self, d: &mut Dev, n: u8) -> Option<usize> {
        self.control(d, 0x80, 6, 0x0200 | n as u16, 0, 9)?;
        let total = u16::from_le_bytes([self.ctrl_buf(4)[2], self.ctrl_buf(4)[3]]).clamp(9, 4096);
        self.control(d, 0x80, 6, 0x0200 | n as u16, 0, total).map(|got| got.min(total as usize))
    }

    /// Attiva gli endpoint `eps` = (indirizzo, tipo xHCI, pacchetto max, intervallo, anello) e la
    /// configurazione `config`. Tipi: 1 isocrono OUT, 2 bulk OUT, 3 interrupt OUT, 5 isocrono IN, 6 bulk IN, 7 interrupt IN.
    pub fn configure(&mut self, d: &Dev, config: u8, eps: &[(u8, u32, u32, u32, u64)]) -> bool {
        self.endpoints(d, eps, &[]) && self.control(d, 0x00, 9, config as u16, 0, 0).is_some()
    }

    /// Aggiunge gli endpoint `add` e toglie quelli in `drop` (indirizzi), senza toccare la
    /// configurazione: per le impostazioni alternative (webcam). Il pacchetto max è quello del
    /// descrittore: i bit 11-12 sono le transazioni in più per micro-frame (isocrono high speed).
    /// I bit 16-19 sono la raffica SuperSpeed (pacchetti in più senza conferma, `ss_burst`); i bit 24-27,
    /// se non sono zero, dicono che al posto dell'anello c'è una tabella di `2 << n` flussi.
    pub fn endpoints(&mut self, d: &Dev, add: &[(u8, u32, u32, u32, u64)], drop: &[u8]) -> bool {
        let dci = |addr: u8| 2 * (addr & 0xF) as u32 + (addr >> 7) as u32;
        for &e in drop {
            // Fermo prima di toglierlo: può avere trasferimenti in coda.
            let _ = self.command(0, TRB_STOP_EP << 10 | (d.slot as u32) << 24 | dci(e) << 16);
            // Ciò che aveva finito non è di chi lo riaccende: l'anello riparte dagli stessi posti.
            self.late.retain(|x| (x.slot(), x.ep()) != (d.slot, dci(e)));
        }
        self.clear_in_ctx();
        let a = add.iter().fold(1u32, |m, e| m | 1 << dci(e.0));
        let dr = drop.iter().fold(0u32, |m, &e| m | 1 << dci(e));
        self.in_ctx(0, [dr, a, 0, 0, 0, 0, 0, 0]);
        // Slot: copia dal contesto di uscita, con le voci che servono.
        let slot0 = unsafe { read_volatile(d.at(0) as *const u32) };
        // Le altre due (porta, traduttore dell'hub) non cambiano.
        let [_, slot1, slot2] = d.path.slot();
        let (hub, ports, think) = d.hub.map_or((0, 0, 0), |(n, t)| (1 << 26, (n as u32) << 24, (t as u32) << 16));
        let last = add.iter().map(|e| dci(e.0)).max().unwrap_or(1).max(slot0 >> 27);
        self.in_ctx(1, [(slot0 & !(0x1F << 27)) | hub | last << 27, slot1 | ports, slot2 | think, 0, 0, 0, 0, 0]);
        for &(addr, kind, w, interval, ring) in add {
            let (mps, burst) = (w & 0x7FF, (w >> 11 & 3).max(w >> 16 & 0xF));
            let iso = kind & 3 == 1;
            let avg = match kind & 3 {
                3 => 8 | mps << 16,
                1 => mps * (burst + 1) << 16 | mps * (burst + 1),
                _ => 1024,
            };
            let cerr = if iso { 0 } else { 3 };
            let flows = w >> 24 & 0xF;
            let deq = ring | (flows == 0) as u64;
            // Tabella lineare (LSA): ogni posto è un anello.
            let table = if flows > 0 { flows << 10 | 1 << 15 } else { 0 };
            self.in_ctx(1 + dci(addr) as usize, [interval << 16 | table, cerr << 1 | kind << 3 | burst << 8 | mps << 16, deq as u32, (deq >> 32) as u32, avg, 0, 0, 0]);
        }
        self.command(self.at(IN_CTX) as u64, TRB_CONFIGURE << 10 | (d.slot as u32) << 24).is_some()
    }
}

impl Drop for Hc {
    /// Controller fermo prima di liberare la sua memoria: niente DMA in pagine riusate.
    fn drop(&mut self) {
        self.opw(0, self.opr(0) & !1);
        wait_until(100_000, || self.opr(4) & 1 != 0);
        if let Some(c) = CLAIMED.iter().find(|c| c.load(Ordering::Relaxed) == self.base) {
            c.store(0, Ordering::SeqCst);
        }
    }
}

/// Chipset Intel 7 e 8 (Ivy Bridge, Haswell; anche i MacBook del 2013): le porte possono essere ancora
/// sull'EHCI, che non guidiamo. Si passano all'xHCI quelle che il chipset dice commutabili (da Linux).
fn intel_ports(d: pci::Dev) {
    let device = pci::read(d.bus, d.dev, d.func, 0) >> 16;
    if d.vendor != 0x8086 || !matches!(device, 0x1E31 | 0x8C31 | 0x9C31) {
        return;
    }
    let cfg = |r| pci::read(d.bus, d.dev, d.func, r);
    pci::write(d.bus, d.dev, d.func, 0xD8, cfg(0xDC)); // SuperSpeed
    pci::write(d.bus, d.dev, d.func, 0xD0, cfg(0xD4)); // USB 2
    // I dispositivi ci mettono un attimo a comparire sulle porte nuove.
    wait_until(200_000, || false);
}

/// Il firmware usa il controller per la tastiera del BIOS (USB legacy): lo si chiede (bit OS) e si
/// spengono i suoi SMI. Senza, sui PC veri il firmware continua a scrivere nei registri.
fn legacy_handoff(b: usize, hcc1: u32, len: usize) {
    let mut off = ((hcc1 >> 16) as usize) << 2;
    // Un controller esterno può mentire: si resta nei suoi registri, e si va solo avanti.
    while off != 0 && off + 8 <= len {
        let at = b + off;
        let v = unsafe { read_volatile(at as *const u32) };
        if v & 0xFF == 1 {
            unsafe { write_volatile(at as *mut u32, v | 1 << 24) };
            wait_until(1_000_000, || unsafe { read_volatile(at as *const u32) } & 1 << 16 == 0);
            // SMI spenti, eventi già segnalati azzerati (scrivendo 1).
            unsafe { write_volatile((at + 4) as *mut u32, 0xE000_0000) };
            return;
        }
        let next = ((v >> 8) & 0xFF) as usize;
        off = if next == 0 { 0 } else { off + (next << 2) };
    }
}

/// Intervallo xHCI (esponente, unità 125 µs) da `bInterval` del descrittore.
pub fn interval(speed_hs: bool, b_interval: u8) -> u32 {
    if speed_hs {
        (b_interval.clamp(1, 16) - 1) as u32
    } else {
        // Full/low speed: millisecondi → 125 µs, poi log2.
        let units = (b_interval.max(1) as u32) * 8;
        (31 - units.leading_zeros()).clamp(3, 10)
    }
}
