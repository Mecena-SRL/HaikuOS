//! Memoria unificata nel kernel (motore: `unimem/`; progetto: docs/fusion-memory.md, sezione 7).
//!
//! - **Zona**: PML4[2], indirizzi da 1 TB. Chi chiede memoria riceve un intervallo di pagine
//!   assenti; la prima volta che le tocca, la CPU dà un errore di pagina e qui si dà il frame.
//! - **RAM**: tutta quella che il resto del kernel non usa, cioè sopra l'heap grande e la riserva dei
//!   programmi Linux (`mem::high_start`), anche oltre 4 GB, vista da PML4[3]. Con poca RAM, qualche MB dell'allocatore di pagine.
//! - **RAM compressa, VRAM libera, disco di scambio**: dove vanno le pagine che non si usano. VRAM
//!   solo se la scheda la dichiara (VBE Bochs/QEMU/VirtualBox): su una GPU vera non si sa cosa sia
//!   libero senza il suo driver. Disco solo se marcato apposta (`blk-area.py --scambio`): mai i
//!   dischi dell'utente.
//! - **App in ring 3**: le loro pagine stanno nella zona. Le tabelle dell'app sono una seconda vista
//!   degli stessi frame, riempita al primo uso e svuotata insieme alla prima.
//! - **Più core**: tolta una pagina, gli altri core dimenticano la traduzione con un NMI. Un NMI
//!   arriva anche a interrupt spenti: nessuno stallo con chi aspetta un lucchetto.
//!
//! - **Schede**: `pin` ferma delle pagine finché una scheda ci lavora (`fusione.rs`).
//!
//! Regola per chi usa la zona nel kernel: fuori da `pin` niente DMA né lavoro di un driver di dischi su questi
//! indirizzi (si copia in un buffer del heap), perché la pagina può andarsene o servire quel disco.

use core::arch::asm;
use core::mem::size_of;
use core::ptr::addr_of_mut;
use core::sync::atomic::{fence, AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use alloc::boxed::Box;
use haiku_blk::Block;
use haiku_mk::userland::MAX_APPS;
use haiku_unimem::{Back, Engine, Error, FrameMeta, Hw, PageBuf, PageMeta, SlotMeta, Stats, Work, EXPORT_MAX, PAGE};

use crate::{blkdev, console, fb, idt, kfs, mem, paging, smp, timer};

const MB: usize = 1 << 20;
const MB2: usize = 2 << 20;
/// Inizio della zona (PML4[2]) e vista di tutta la RAM (PML4[3]).
const ZONE: u64 = 2 << 39;
/// Sotto, indirizzi del kernel dove virtuale e fisico coincidono.
pub const BASE: u64 = ZONE;
const DIRECT: u64 = 3 << 39;
/// RAM presa al massimo: 64 GB. Le tabelle ne costano circa l'1%.
const RAM_MAX: usize = 64 << 30;
/// Posti sul disco al massimo: 64 GB.
const SSD_MAX: usize = (64 << 30) / PAGE;
const SAVE: &str = "/sistema/memoria";

const P: u64 = 1;
const W: u64 = 2;
const A: u64 = 1 << 5;
const PTE_ADDR: u64 = 0x000F_FFFF_FFFF_F000;

/// Un pezzo di RAM: `n` frame dal numero `first`, all'indirizzo fisico `phys`, visti a `virt`.
#[derive(Clone, Copy)]
struct Run {
    first: u32,
    n: u32,
    phys: u64,
    virt: u64,
}

/// Seconda vista di una regione: le pagine di un'app.
struct Alias {
    base: AtomicU32,
    n: AtomicU32,
}

static ALIAS: [Alias; MAX_APPS] = [const { Alias { base: AtomicU32::new(0), n: AtomicU32::new(0) } }; MAX_APPS];

struct Machine {
    runs: [Run; 32],
    nruns: usize,
    /// Tabelle delle pagine della zona, contigue: la voce della pagina `vp` è `ptes[vp]`.
    ptes: &'static [AtomicU64],
    nx: u64,
    vram: u64,
    disk: Option<(Box<dyn Block>, u64, u64)>,
}

impl Machine {
    fn at(&self, f: u32) -> (u64, u64) {
        let r = self.runs[..self.nruns].iter().find(|r| f >= r.first && f - r.first < r.n).expect("frame");
        let o = (f - r.first) as u64 * PAGE as u64;
        (r.phys + o, r.virt + o)
    }
    /// Voce della seconda vista di `vp`, se un'app la usa.
    fn alias(vp: u32) -> Option<(usize, &'static AtomicU64)> {
        ALIAS.iter().enumerate().find_map(|(app, a)| {
            let i = vp.checked_sub(a.base.load(Ordering::Acquire))?;
            (i < a.n.load(Ordering::Acquire)).then(|| (app, paging::app_pte(app, i as usize)))
        })
    }
}

impl Hw for Machine {
    fn frame(&mut self, f: u32) -> *mut PageBuf {
        self.at(f).1 as *mut PageBuf
    }
    fn map(&mut self, vp: u32, f: u32) {
        self.ptes[vp as usize].store(self.at(f).0 | P | W | self.nx, Ordering::Release);
    }
    fn unmap(&mut self, vp: u32) -> bool {
        let a = self.ptes[vp as usize].swap(0, Ordering::AcqRel);
        let b = Self::alias(vp).map_or(0, |(_, e)| e.swap(0, Ordering::AcqRel));
        (a | b) & A != 0
    }
    fn flush(&mut self) {
        shootdown();
    }
    fn accessed(&mut self, vp: u32) -> bool {
        // La traduzione già in uso può tenere il bit "vecchio" ancora per un po': va bene, è una stima.
        let a = self.ptes[vp as usize].fetch_and(!A, Ordering::AcqRel);
        let b = Self::alias(vp).map_or(0, |(_, e)| e.fetch_and(!A, Ordering::AcqRel));
        (a | b) & A != 0
    }
    fn read(&mut self, b: Back, slot: u32, buf: &mut PageBuf) -> bool {
        match (b, &mut self.disk) {
            (Back::Vram, _) => {
                let p = (self.vram + slot as u64 * PAGE as u64) as *const u64;
                for (i, w) in buf.chunks_exact_mut(8).enumerate() {
                    // SAFETY: posto dentro la VRAM libera, mappata.
                    w.copy_from_slice(&unsafe { p.add(i).read_volatile() }.to_ne_bytes());
                }
                true
            }
            (Back::Ssd, Some((d, start, per))) => d.read(*start + slot as u64 * *per, buf).is_ok(),
            _ => false,
        }
    }
    fn write(&mut self, b: Back, slot: u32, buf: &PageBuf) -> bool {
        match (b, &mut self.disk) {
            (Back::Vram, _) => {
                let p = (self.vram + slot as u64 * PAGE as u64) as *mut u64;
                for (i, w) in buf.chunks_exact(8).enumerate() {
                    // SAFETY: posto dentro la VRAM libera, mappata.
                    unsafe { p.add(i).write_volatile(u64::from_ne_bytes([w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]])) };
                }
                // SAFETY: svuota i buffer write-combining: un altro core può rileggere subito.
                unsafe { asm!("sfence", options(nostack)) };
                true
            }
            (Back::Ssd, Some((d, start, per))) => d.write(*start + slot as u64 * *per, buf).is_ok(),
            _ => false,
        }
    }
}

struct Mem {
    e: Engine,
    m: Machine,
}

static mut MEM: Option<Mem> = None;
static READY: AtomicBool = AtomicBool::new(false);
/// Core che tiene il motore, più uno (0 = libero).
static OWNER: AtomicUsize = AtomicUsize::new(0);
static mut WORK: Work = Work::NEW;

#[repr(C, align(4096))]
struct Table([u64; 512]);
static mut ZONE_PDPT: Table = Table([0; 512]);
static mut DIRECT_PDPT: Table = Table([0; 512]);

/// Lavora sul motore a interrupt spenti. `None` se è spento o se lo tiene già questo core (vorrebbe
/// dire che il motore stesso ha toccato la zona: un errore del kernel, meglio dirlo che bloccarsi).
fn with<R>(f: impl FnOnce(&mut Mem) -> R) -> Option<R> {
    if !READY.load(Ordering::Acquire) {
        return None;
    }
    let me = idt::cpu() + 1;
    if OWNER.load(Ordering::Relaxed) == me {
        return None;
    }
    let flags: u64;
    // SAFETY: si ripristinano sotto.
    unsafe { asm!("pushfq", "pop {}", "cli", out(reg) flags) };
    let mut late = Late::default();
    while OWNER.compare_exchange_weak(0, me, Ordering::Acquire, Ordering::Relaxed).is_err() {
        late.check(1 << (me - 1));
        core::hint::spin_loop();
    }
    // SAFETY: accesso esclusivo grazie a OWNER; scritto da `init` prima di READY.
    let r = f(unsafe { (*addr_of_mut!(MEM)).as_mut().expect("memoria unificata") });
    OWNER.store(0, Ordering::Release);
    if flags & 1 << 9 != 0 {
        // SAFETY: gli interrupt erano accesi.
        unsafe { asm!("sti", options(nomem, nostack)) };
    }
    Some(r)
}

// ---- più core ----

/// Core che devono ancora svuotare il TLB (un bit a testa).
static PENDING: AtomicU64 = AtomicU64::new(0);
/// Avvisi mandati dall'avvio.
static SHOTS: AtomicU32 = AtomicU32::new(0);

/// Chi aspetta a interrupt spenti e ha un avviso in sospeso da 1 ms. QEMU 8.2 senza KVM a volte lascia gli NMI
/// bloccati sul core 0 anche dopo l'`iretq` del gestore: li sblocca il prossimo `iretq`, cioè di solito il
/// timer. Qui il timer non può arrivare: il core che avvisa e questo si aspetterebbero per sempre.
#[derive(Default)]
struct Late(Option<u64>);

impl Late {
    /// `bit`: questo core in `PENDING`.
    fn check(&mut self, bit: u64) {
        if PENDING.load(Ordering::Relaxed) & bit == 0 {
            self.0 = None;
            return;
        }
        let now = timer::now_us();
        if now - *self.0.get_or_insert(now) >= 1000 {
            self.0 = None;
            idt::unmask_nmi();
        }
    }
}

/// I core che sono (o stanno per essere) in un programma Linux: tabelle e IDT non sono quelle del kernel.
static AWAY: AtomicU64 = AtomicU64::new(0);

/// Prima di entrare in un programma Linux (`linux.rs`), a interrupt spenti e ancora con la IDT del
/// kernel. Da qui a `back` niente NMI: questo core non tocca la zona, e tornando svuota il TLB.
pub fn away() {
    let bit = 1u64 << idt::cpu();
    AWAY.fetch_or(bit, Ordering::SeqCst);
    // Un avviso già partito deve arrivare adesso: la IDT del programma non saprebbe gestirlo.
    let mut late = Late::default();
    while PENDING.load(Ordering::SeqCst) & bit != 0 {
        late.check(bit);
        core::hint::spin_loop();
    }
}

/// Tornati dal programma Linux, con tabelle e IDT del kernel di nuovo al loro posto.
pub fn back() {
    AWAY.fetch_and(!(1 << idt::cpu()), Ordering::SeqCst);
    flush_local(); // ciò che è stato tolto mentre si era via
}

fn flush_local() {
    // SAFETY: ricaricare lo stesso CR3 svuota le traduzioni di questo core (nessuna pagina globale,
    // PCID spento).
    unsafe { asm!("mov {0}, cr3", "mov cr3, {0}", out(reg) _, options(nostack)) };
}

/// Ogni core dimentica le traduzioni tolte. Uno alla volta: lo chiama solo il motore.
fn shootdown() {
    fence(Ordering::SeqCst);
    flush_local();
    let me = idt::cpu();
    let mask = (0..idt::CPUS).filter(|&c| c != me && smp::online(c)).fold(0u64, |m, c| m | 1 << c);
    if mask == 0 {
        return;
    }
    PENDING.store(mask, Ordering::SeqCst);
    SHOTS.fetch_add(1, Ordering::Relaxed);
    for c in (0..idt::CPUS).filter(|c| mask & 1 << c != 0) {
        // L'ordine conta (tutto SeqCst): prima PENDING, poi AWAY; `away` fa il contrario. Così o si
        // vede che il core è via, o il core vede l'avviso e lo aspetta.
        if AWAY.load(Ordering::SeqCst) & 1 << c != 0 {
            PENDING.fetch_and(!(1 << c), Ordering::SeqCst);
        } else {
            smp::nmi(c);
        }
    }
    let end = timer::now_us() + 2_000_000;
    while PENDING.load(Ordering::SeqCst) != 0 {
        // Andare avanti con un core che vede ancora la vecchia pagina rovinerebbe i dati di altri.
        assert!(timer::now_us() < end, "un core non risponde all'NMI della memoria unificata");
        core::hint::spin_loop();
    }
}

/// NMI ricevuto (`idt::exception_entry`). Vero se era per svuotare il TLB.
pub fn on_nmi() -> bool {
    let bit = 1u64 << idt::cpu();
    if PENDING.load(Ordering::SeqCst) & bit == 0 {
        return false;
    }
    flush_local();
    PENDING.fetch_and(!bit, Ordering::SeqCst);
    true
}

// ---- avvio ----

/// Un intervallo di RAM allineato a 2 MB: (inizio, fine).
type Span = (u64, u64);

/// RAM che il resto del kernel non usa, a pezzi da 2 MB.
fn spans() -> ([Span; 32], usize) {
    let (mut out, mut n, mut total) = ([(0, 0); 32], 0, 0u64);
    mem::each_ram(|base, len| {
        let lo = base.max(mem::high_start() as u64).next_multiple_of(MB2 as u64);
        let hi = (base + len).min(1 << 39) & !(MB2 as u64 - 1);
        let hi = hi.min(lo.saturating_add((RAM_MAX as u64).saturating_sub(total)));
        if hi > lo && n < out.len() {
            out[n] = (lo, hi);
            n += 1;
            total += hi - lo;
        }
    });
    (out, n)
}

/// Mappa `[lo, hi)` nella vista della RAM, a pagine da 2 MB.
fn map_direct(lo: u64, hi: u64, nx: u64) -> bool {
    // SAFETY: tabelle della vista, usate solo qui all'avvio; le nuove vengono dall'allocatore (identità).
    unsafe {
        let pdpt = &mut *addr_of_mut!(DIRECT_PDPT);
        for a in (lo..hi).step_by(MB2) {
            let g = (a >> 30) as usize;
            if pdpt.0[g] == 0 {
                let Some(t) = mem::alloc_pages(0) else { return false };
                (*(t as *mut Table)).0 = [0; 512];
                pdpt.0[g] = t | P | W;
            }
            (*((pdpt.0[g] & PTE_ADDR) as *mut Table)).0[(a >> 21) as usize & 511] = a | P | W | 1 << 7 | nx;
        }
    }
    true
}

/// Prepara la memoria unificata. Dopo `smp::start` e i driver dei dischi, prima delle app.
/// Falso (e tutto resta com'era: app nel heap) se W^X è spento o la RAM non basta.
pub fn init() -> bool {
    let Some(nx) = paging::nx() else { return false };
    let mut runs = [Run { first: 0, n: 0, phys: 0, virt: 0 }; 32];
    let mut nruns = 0;
    let (sp, n) = spans();
    for &(lo, hi) in &sp[..n] {
        if !map_direct(lo, hi, nx) {
            break;
        }
        runs[nruns] = Run { first: 0, n: ((hi - lo) / PAGE as u64) as u32, phys: lo, virt: DIRECT + lo };
        nruns += 1;
    }
    // SAFETY: voci del PML4 mai usate prima; le tabelle sono statiche.
    unsafe { paging::set_top(3, addr_of_mut!(DIRECT_PDPT) as u64) };
    if nruns == 0 {
        // Poca RAM: due blocchi da 4 MB dell'allocatore, in identità.
        for _ in 0..2 {
            if let Some(a) = mem::alloc_pages(10) {
                runs[nruns] = Run { first: 0, n: 1024, phys: a, virt: a };
                nruns += 1;
            }
        }
    }
    let ram: usize = runs[..nruns].iter().map(|r| r.n as usize).sum();
    if ram < 1024 {
        return false;
    }
    let vram = fb::spare_vram();
    let disk = blkdev::take_swap();
    let nv = vram.map_or(0, |(_, n)| n as usize / PAGE);
    // Le tabelle di RAM e dischi restano sotto un ottavo della RAM.
    let ns = disk.as_ref().map_or(0, |&(_, _, _, n)| (n as usize).min(SSD_MAX)).min(ram * (PAGE / 8) / (size_of::<SlotMeta>() + 2 * size_of::<PageMeta>() + 16));
    // Pagine virtuali: il doppio dei posti, così una regione trova sempre un buco intero.
    let vps = ((ram + nv + ns) * 2).next_multiple_of(512);
    let pts = vps / 512;
    let pds = pts.div_ceil(512);
    let sizes = [vps * 8, pds * PAGE, vps * size_of::<PageMeta>(), ram * size_of::<FrameMeta>(), nv * size_of::<SlotMeta>(), ns * size_of::<SlotMeta>()].map(|b| b.next_multiple_of(PAGE));
    let carve = sizes.iter().sum::<usize>() / PAGE;
    // Le tabelle si prendono dal pezzo più grande, che deve restare per lo più libero.
    let Some(big) = (0..nruns).max_by_key(|&i| runs[i].n).filter(|&i| runs[i].n as usize > carve * 2) else { return false };
    let (tphys, tvirt) = (runs[big].phys, runs[big].virt);
    runs[big].n -= carve as u32;
    runs[big].phys += (carve * PAGE) as u64;
    runs[big].virt += (carve * PAGE) as u64;
    let mut first = 0;
    for r in &mut runs[..nruns] {
        r.first = first;
        first += r.n;
    }
    let mut off = [0usize; 6];
    for i in 1..6 {
        off[i] = off[i - 1] + sizes[i - 1];
    }
    let at = |i: usize| (tvirt as usize + off[i]) as *mut u8;
    // SAFETY: RAM appena riservata alle tabelle, mappata e di nessun altro; ogni pezzo si azzera
    // prima di farne un riferimento. `EMPTY` è un valore valido per ogni voce.
    let (ptes, pages, frames, vmeta, smeta) = unsafe {
        core::ptr::write_bytes(at(0), 0, sizes[0] + sizes[1]);
        fn table<T: Copy>(p: *mut u8, n: usize, v: T) -> &'static mut [T] {
            let p = p as *mut T;
            for i in 0..n {
                // SAFETY: vedi chi chiama.
                unsafe { p.add(i).write(v) };
            }
            // SAFETY: appena scritto.
            unsafe { core::slice::from_raw_parts_mut(p, n) }
        }
        let pd = at(1) as *mut u64;
        for i in 0..pts {
            pd.add(i).write(tphys + (off[0] + i * PAGE) as u64 | P | W);
        }
        for i in 0..pds {
            (*addr_of_mut!(ZONE_PDPT)).0[i] = tphys + (off[1] + i * PAGE) as u64 | P | W;
        }
        (
            core::slice::from_raw_parts(at(0) as *const AtomicU64, vps),
            table(at(2), vps, PageMeta::EMPTY),
            table(at(3), first as usize, FrameMeta::EMPTY),
            table(at(4), nv, SlotMeta::EMPTY),
            table(at(5), ns, SlotMeta::EMPTY),
        )
    };
    // SAFETY: come sopra; WORK è solo del motore.
    let mut e = unsafe {
        paging::set_top(2, addr_of_mut!(ZONE_PDPT) as u64);
        Engine::new(pages, frames, &mut *addr_of_mut!(WORK), &crate::rng::bytes32())
    };
    let mut m = Machine { runs, nruns, ptes, nx, vram: vram.map_or(0, |v| v.0), disk: disk.map(|(d, s, per, _)| (d, s, per)) };
    let mut cost = [None; 2];
    for (b, meta) in [(Back::Vram, vmeta), (Back::Ssd, smeta)] {
        if meta.is_empty() {
            continue;
        }
        cost[b as usize] = measure(&mut m, b, meta.len() as u32);
        if let Some(us) = cost[b as usize] {
            e.attach(b, meta, us);
        }
    }
    let line = |b: Back, name: &str, e: &Engine| match (cost[b as usize], e.slots(b).0) {
        (_, 0) => alloc::format!(", {name} no"),
        (us, n) => alloc::format!(", {name} {} MB ({} us per pagina)", n * PAGE / MB, us.unwrap_or(0)),
    };
    console::puts(&alloc::format!("[ok] memoria unificata: RAM {} MB{}{}\n", first as usize * PAGE / MB, line(Back::Vram, "VRAM libera", &e), line(Back::Ssd, "disco di scambio", &e)));
    // SAFETY: scritto una volta, prima di READY.
    unsafe { *addr_of_mut!(MEM) = Some(Mem { e, m }) };
    READY.store(true, Ordering::Release);
    true
}

/// Scrive e rilegge tre posti (primo, metà, ultimo): `None` se il livello non tiene i dati, se no i
/// µs per pagina. Tre valori diversi: se la scheda ripetesse la memoria a giro, si vedrebbe.
fn measure(m: &mut Machine, b: Back, n: u32) -> Option<u32> {
    let spots = [0, n / 2, n - 1];
    let mut buf = Box::new([0u8; PAGE]);
    let t0 = timer::now_us();
    for (k, &s) in spots.iter().enumerate() {
        for (i, x) in buf.iter_mut().enumerate() {
            *x = (i * 31 + k * 85 + i / 256) as u8;
        }
        if !m.write(b, s, &buf) {
            return None;
        }
    }
    for (k, &s) in spots.iter().enumerate() {
        if !m.read(b, s, &mut buf) || (n > 2 && buf.iter().enumerate().any(|(i, &x)| x != (i * 31 + k * 85 + i / 256) as u8)) {
            return None;
        }
    }
    Some(((timer::now_us() - t0) / 3) as u32)
}

// ---- uso ----

/// Memoria a zero di `pages` pagine per il programma `key`. Si occupa davvero solo ciò che si tocca.
pub fn alloc(key: u64, pages: usize) -> Option<*mut u8> {
    with(|s| s.e.alloc(key, pages).ok()).flatten().map(|vp| (ZONE + vp as u64 * PAGE as u64) as *mut u8)
}

/// Pagine che restano sempre alle app native: 64 MB, quattro app grandi.
const KEEP: usize = (64 << 20) / PAGE;

/// Pagine che i programmi Linux possono ancora avere in prestito.
pub fn spare() -> usize {
    with(|s| s.e.spare(KEEP)).unwrap_or(0)
}

/// Pagine in prestito adesso.
pub fn lent() -> usize {
    with(|s| s.e.lent()).unwrap_or(0)
}

/// Una pagina di RAM in prestito a un programma Linux o Windows: sta ferma finché non torna.
pub fn lend() -> Option<*mut u8> {
    with(|s| s.e.lend(KEEP).map(|f| s.m.at(f).1 as *mut u8)).flatten()
}

/// Riprende la pagina `p`; falso se non era un prestito.
pub fn unlend(p: *mut u8) -> bool {
    let Some(a) = (p as u64).checked_sub(DIRECT) else { return false };
    with(|s| {
        let r = s.m.runs[..s.m.nruns].iter().find(|r| a >= r.phys && a - r.phys < r.n as u64 * PAGE as u64).expect("frame");
        s.e.unlend(r.first + ((a - r.phys) / PAGE as u64) as u32);
    });
    true
}

/// Indirizzo fisico di una pagina data dall'heap o in prestito, e viceversa.
pub fn phys(v: u64) -> u64 {
    if v >= DIRECT { v - DIRECT } else { v }
}
pub fn virt(p: u64) -> u64 {
    if p >= mem::high_start() as u64 { p + DIRECT } else { p }
}

fn page_of(p: *mut u8) -> u32 {
    ((p as u64 - ZONE) / PAGE as u64) as u32
}

/// Prima pagina della memoria `p` data da `alloc`: così la chiama `fusione.rs`.
pub fn page(p: *mut u8) -> u32 {
    page_of(p)
}

/// Porta in RAM `n` pagine da `vp` e le ferma: dove la CPU le vede.
pub fn pin(vp: u32, n: u32) -> Result<usize, Error> {
    with(|s| s.e.pin(&mut s.m, vp, n)).unwrap_or(Err(Error::BadPage)).map(|_| (ZONE + vp as u64 * PAGE as u64) as usize)
}
pub fn unpin(vp: u32, n: u32, cold: bool) {
    with(|s| s.e.unpin(vp, n, cold));
}

/// Dove stanno in RAM, se di seguito, `len` byte della zona da `at`. Solo pagine ferme.
pub fn bus(at: u64, len: u64) -> Option<u64> {
    let first = at.checked_sub(ZONE)? / PAGE as u64;
    let last = (at + len.max(1) - 1).checked_sub(ZONE)? / PAGE as u64;
    with(|s| {
        let pte = |vp: u64| s.m.ptes.get(vp as usize).map(|e| e.load(Ordering::Acquire)).filter(|e| e & P != 0).map(|e| e & PTE_ADDR);
        let base = pte(first)?;
        (first..=last).all(|vp| pte(vp) == Some(base + (vp - first) * PAGE as u64)).then_some(base + at % PAGE as u64)
    })?
}

/// Un lavoro di una scheda le ha usate; e ciò che si sapeva da prima.
pub fn gpu_used(vp: u32, n: u32) {
    with(|s| s.e.gpu_used(vp, n));
}
pub fn gpu_learned(vp: u32) -> Option<u8> {
    with(|s| s.e.gpu_learned(vp))?
}

/// Restituisce la memoria e impara com'è stata usata.
pub fn free(p: *mut u8) {
    with(|s| s.e.free(&mut s.m, page_of(p)));
}

/// Errore di pagina del kernel a `va`: vero se era una pagina della zona, ora presente.
pub fn kernel_fault(va: u64) -> bool {
    let _t = crate::misure::qui(crate::misure::MK_MEM);
    let Some(o) = va.checked_sub(ZONE).filter(|&o| o < 1 << 39) else { return false };
    let vp = (o / PAGE as u64) as u32;
    with(|s| match s.e.fault(&mut s.m, vp) {
        Ok(_) => true,
        Err(Error::Lost) => {
            // Pagina di un'app perduta mentre il kernel la leggeva: si chiude l'app, il kernel legge
            // zeri e continua.
            let Some((app, _)) = Machine::alias(vp) else { return false };
            crate::user::doom(app as u8);
            s.e.forget(vp);
            s.e.fault(&mut s.m, vp).is_ok()
        }
        Err(_) => false,
    })
    .unwrap_or(false)
}

/// Le pagine di `p` diventano anche quelle dell'app `app` (`paging::app_space` ha già le tabelle).
pub fn share(app: usize, p: *mut u8, n: usize) {
    ALIAS[app].base.store(page_of(p), Ordering::Release);
    ALIAS[app].n.store(n as u32, Ordering::Release);
}

/// L'app non usa più le pagine condivise. Con l'app ferma.
pub fn unshare(app: usize) {
    ALIAS[app].n.store(0, Ordering::Release);
}

/// Errore di pagina dell'app `app` sulla sua pagina `i`: vero se ora è presente.
pub fn app_fault(app: usize, i: usize) -> bool {
    let _t = crate::misure::qui(crate::misure::MK_MEM);
    let a = &ALIAS[app];
    if i >= a.n.load(Ordering::Acquire) as usize {
        return false;
    }
    let vp = a.base.load(Ordering::Acquire) + i as u32;
    with(|s| match s.e.fault(&mut s.m, vp) {
        Ok(f) => {
            paging::app_pte(app, i).store(s.m.at(f).0 | paging::app_flags(app, i), Ordering::Release);
            true
        }
        Err(_) => false,
    })
    .unwrap_or(false)
}

/// Profili imparati negli avvii di prima. Dopo `kfs::boot`.
pub fn load() {
    let Some(b) = kfs::read(SAVE) else { return };
    if let Some(Some(n)) = with(|s| s.e.import(&b)) {
        console::puts(&alloc::format!("[ok] memoria unificata: {n} profili di programmi ricordati\n"));
    }
}

/// Salva ciò che si è imparato, se c'è qualcosa di nuovo.
pub fn save() {
    let mut buf = Box::new([0u8; EXPORT_MAX]);
    let n = with(|s| s.e.take_learned().then(|| s.e.export(&mut buf))).flatten();
    if let Some(n) = n.filter(|_| kfs::ready()) {
        kfs::write(SAVE, &buf[..n]);
    }
}

/// Lavoro a tempo perso, dal ciclo della scrivania: al massimo ogni 16 ms, salvataggi ogni 30 s.
pub fn idle() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static SAVE_AT: AtomicU64 = AtomicU64::new(0);
    let now = timer::now_us();
    if now < NEXT.load(Ordering::Relaxed) {
        return;
    }
    NEXT.store(now + 16_000, Ordering::Relaxed);
    let _t = crate::misure::per(0, crate::misure::MK_MEM);
    with(|s| s.e.idle(&mut s.m, 64));
    if now >= SAVE_AT.load(Ordering::Relaxed) {
        SAVE_AT.store(now + 30_000_000, Ordering::Relaxed);
        save();
    }
}

/// Prima della sospensione: la VRAM si spegne, le sue pagine vanno altrove. Falso se non c'è posto.
pub fn sleep() -> bool {
    let ok = with(|s| s.e.evacuate(&mut s.m, Back::Vram)).unwrap_or(true);
    if !ok {
        wake();
    }
    ok
}

/// Dopo il risveglio (o una sospensione mancata).
pub fn wake() {
    with(|s| s.e.resume(Back::Vram));
}

/// Lascia al motore solo `n` frame (`None` = tutti). Solo a memoria tutta restituita: serve alle prove.
pub fn limit(n: Option<usize>) -> bool {
    with(|s| {
        let all = s.m.runs[..s.m.nruns].iter().map(|r| r.n as usize).sum();
        s.e.set_limit(n.unwrap_or(all))
    })
    .unwrap_or(false)
}

/// Pagine che si possono promettere ora.
pub fn capacity() -> usize {
    with(|s| s.e.capacity()).unwrap_or(0)
}

/// Dove stanno le pagine, per il Monitor attività.
#[derive(Default)]
pub struct Conti {
    /// In prestito ai programmi di altri sistemi, delle app isolate, occupate da quelle compresse.
    pub prestate: usize,
    pub app: usize,
    pub strette: usize,
    /// Mandate sulla scheda grafica e sul disco di scambio.
    pub scheda: usize,
    pub disco: usize,
}

pub fn conti() -> Option<Conti> {
    with(|s| {
        let (nostre, libere, strette) = s.e.ram();
        let via = |b| s.e.slots(b).0 - s.e.slots(b).1;
        Conti { prestate: s.e.lent(), app: nostre - libere - strette, strette, scheda: via(Back::Vram), disco: via(Back::Ssd) }
    })
}

/// Pagine di RAM che l'app usa adesso.
pub fn usate(app: usize) -> usize {
    with(|s| s.e.residency(ALIAS[app].base.load(Ordering::Acquire))[0]).unwrap_or(0)
}

pub fn stats() -> Option<Stats> {
    with(|s| s.e.stats())
}

// ---- prova ----

/// Pagine e frame della prova: quattro volte la RAM che le si lascia.
const TEST_FRAMES: usize = 192;
const TEST_PAGES: usize = 768;

/// Contenuto della parola `w` della pagina `p` al giro `r`: un terzo casuale, un terzo testo, un
/// terzo quasi tutto a zero.
fn word(p: usize, w: usize, r: usize) -> u64 {
    let mix = |x: u64| (x ^ x >> 29).wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ x >> 32;
    match p % 3 {
        0 => mix(((p << 20 | w << 4 | r) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)),
        1 => u64::from_le_bytes(*b"haikuos ") ^ (w as u64 / 64) << 8 ^ (p * 7 + r) as u64,
        _ if w == 0 => (p * 7 + r) as u64,
        _ => 0,
    }
}

static TEST: AtomicU64 = AtomicU64::new(0);

/// Lavoro di un core: le sue pagine (`arg` = inizio << 32 | quante) scritte e rilette, passando ogni
/// tanto su quelle comuni (le ultime 16, che nessuno scrive). Torna gli errori trovati.
fn test_job(arg: usize) -> usize {
    let (at, n) = (arg >> 32, arg & 0xffff_ffff);
    let base = TEST.load(Ordering::Acquire) as *mut u64;
    // SAFETY: memoria della prova; ogni core scrive solo le sue pagine.
    let cell = |p: usize, w: usize| unsafe { base.add(p * 512 + w) };
    let mut bad = 0;
    for r in 0..2 {
        for p in at..at + n {
            for w in 0..512 {
                unsafe { cell(p, w).write_volatile(word(p, w, r)) };
            }
        }
        for p in at..at + n {
            bad += (0..512).filter(|&w| unsafe { cell(p, w).read_volatile() } != word(p, w, r)).count();
            let c = TEST_PAGES - 16 + p % 16;
            bad += (0..512).step_by(64).filter(|&w| unsafe { cell(c, w).read_volatile() } != word(c, w, 9)).count();
        }
    }
    bad
}

/// Esegue `f` sul core di avvio mentre un altro core fa andare e venire pagine senza sosta: ogni volta
/// gli altri core ricevono un NMI. Torna l'esito di `f` e gli avvisi mandati; `None` se manca un core
/// libero o un posto fuori dalla RAM, o se una pagina torna sbagliata. A memoria tutta restituita.
pub fn under_fire(f: impl FnOnce() -> bool) -> Option<(bool, u32)> {
    static STOP: AtomicBool = AtomicBool::new(false);
    fn job(n: usize) -> usize {
        let mut bad = 0;
        while !STOP.load(Ordering::Acquire) {
            bad += test_job(n);
        }
        bad
    }
    const N: usize = 3 * TEST_FRAMES / 2;
    let c = (1..idt::CPUS).find(|&c| smp::online(c) && !smp::POOL.busy(c))?;
    if !limit(Some(TEST_FRAMES)) {
        return None;
    }
    let r = (|| {
        // `test_job` rilegge anche le ultime 16 pagine della prova: qui si riempiono allo stesso modo.
        let p = (capacity() >= TEST_PAGES).then(|| alloc(haiku_unimem::key("prova", "fuoco"), TEST_PAGES))??;
        TEST.store(p as u64, Ordering::Release);
        for q in TEST_PAGES - 16..TEST_PAGES {
            for w in 0..512 {
                // SAFETY: memoria appena presa.
                unsafe { (p as *mut u64).add(q * 512 + w).write_volatile(word(q, w, 9)) };
            }
        }
        STOP.store(false, Ordering::Release);
        let before = SHOTS.load(Ordering::Relaxed);
        let started = smp::POOL.submit(c, job, N);
        smp::wake();
        let ok = started && f();
        STOP.store(true, Ordering::Release);
        let bad = loop {
            match smp::POOL.take(c) {
                _ if !started => break 0,
                Some(v) => break v,
                None => core::hint::spin_loop(),
            }
        };
        free(p);
        (started && bad == 0).then(|| (ok, SHOTS.load(Ordering::Relaxed) - before))
    })();
    limit(None);
    r
}

/// Prova lunga (`scripts/test-nmi.sh`): ogni core avvisa tutti gli altri senza sosta, col timer acceso sul
/// core 0. Torna gli avvisi mandati e i ms; se un core non risponde, `shootdown` ferma il sistema.
#[cfg(feature = "prova-nmi")]
pub fn storm(cores: u32, each: usize) -> (u32, u64) {
    fn job(n: usize) -> usize {
        for _ in 0..n & 0xffff_ffff {
            with(|_| shootdown());
        }
        0
    }
    let (before, t) = (SHOTS.load(Ordering::Relaxed), timer::now_us());
    let mask = (1..cores as usize).filter(|&c| !smp::POOL.busy(c)).fold(1u64, |m, c| m | 1 << c);
    smp::run(mask, job, each * mask.count_ones() as usize);
    (SHOTS.load(Ordering::Relaxed) - before, (timer::now_us() - t) / 1000)
}

/// Prova all'avvio, con tutti i core insieme e un quarto della RAM che servirebbe: ogni pagina va e
/// torna da RAM compressa, VRAM o disco, e deve tornare uguale. Senza VRAM né disco (`Some(false)`)
/// la prova sta tutta in RAM. `None` se qualcosa non torna.
pub fn selftest(cores: u32) -> Option<bool> {
    let Some((full, room)) = with(|s| {
        let full = s.e.ram().0;
        s.e.set_limit(TEST_FRAMES);
        (full, s.e.capacity() >= TEST_PAGES)
    }) else {
        return None;
    };
    // Non si promette più di RAM + VRAM + disco: senza gli ultimi due serve tutta la RAM.
    if !room {
        with(|s| s.e.set_limit(TEST_PAGES));
    }
    let ok = (|| {
        let before = stats()?;
        let p = alloc(haiku_unimem::key("prova", "avvio"), TEST_PAGES)?;
        TEST.store(p as u64, Ordering::Release);
        for q in TEST_PAGES - 16..TEST_PAGES {
            for w in 0..512 {
                // SAFETY: memoria appena presa.
                unsafe { (p as *mut u64).add(q * 512 + w).write_volatile(word(q, w, 9)) };
            }
        }
        // Un core per volta, non `smp::run`: quelli con un lavoro fisso (la rete) si saltano.
        let mask = (1..cores as usize).filter(|&c| !smp::POOL.busy(c)).fold(1u64, |m, c| m | 1 << c);
        let t0 = timer::now_us();
        let bad = smp::run(mask, test_job, TEST_PAGES - 16);
        let us = timer::now_us() - t0;
        let audit = with(|s| s.e.audit(&mut s.m))?;
        free(p);
        let after = stats()?;
        let d = |a: fn(&Stats) -> u64| a(&after) - a(&before);
        console::puts(&alloc::format!(
            "[memoria] prova: {} core, {} errori di pagina, {} us l'uno; tornate da RAM compressa {}, VRAM {}, disco {}\n",
            mask.count_ones(),
            d(|s| s.faults),
            us / d(|s| s.faults).max(1),
            d(|s| s.from_zram),
            d(|s| s.from_vram),
            d(|s| s.from_ssd),
        ));
        if bad != 0 || audit.is_err() {
            console::puts(&alloc::format!("[memoria] parole sbagliate {bad}, conti {audit:?}\n"));
        }
        let moved = !room || d(|s| s.from_vram) + d(|s| s.from_ssd) > 0;
        Some(bad == 0 && audit.is_ok() && moved && with(|s| s.e.committed()) == Some(0))
    })();
    with(|s| s.e.set_limit(full));
    (ok == Some(true)).then_some(room)
}
